//! The section parser: drives [`Lexer`] over one patch payload and builds
//! the typed IR ([`DehDocument`]). One mutation per patch section, in file
//! order; problems surface as line/column diagnostics instead of aborts,
//! mirroring the reference parser's warn-and-continue posture.
//!
//! ## Reference fidelity
//!
//! - Signature check on the raw first line, case-insensitive, non-fatal
//!   when absent (`deh_main.c:40-45`, `:238-264` -- a mismatched line is
//!   re-processed as a potential section start).
//! - Line routing (`deh_main.c:298-364`): leading C whitespace stripped;
//!   `#` lines skipped everywhere (they do not end a section); an
//!   all-whitespace line ends the current section; anything else is either
//!   a section body line or, with no section open, a section start.
//! - Assignments split on the FIRST `=`, both sides cleaned
//!   (`DEH_ParseAssignment`, `deh_main.c:214-233`).
//! - Extended (backslash) lexing only while `[STRINGS]` is open
//!   (`deh_main.c:284-286`).
//! - `[TEXT]` consumes its counted runs immediately and leaves a no-op
//!   section open until the next blank line (`deh_text.c:124-171` -- the
//!   section start returns 0 and its line parser ignores everything).
//! - Failed section starts swallow body lines until the next blank line
//!   (the reference's `tag == -1` states).
//! - Known-unsupported sections (`Sprite`, boom `d_deh.c:1900-1929`) and
//!   fully unknown sections are captured raw into `DehMutation::Unknown`
//!   with a Warning -- our spec's "never silently dropped" rule replaces
//!   the reference's skip (woof `deh_main.c:358-361`).
//!
//! ## Deviations (documented, deliberate)
//!
//! - Integer values keep the reference's `atoi` tolerance (prefix parse,
//!   0 on garbage) but a malformed value ALSO emits a Warning, so bad
//!   patches are visible without changing what the applier would write.
//! - A truncated `[TEXT]` run keeps the reference's silent-apply outcome
//!   (woof/chocolate pad the short read with `0xFF` bytes via
//!   `DEH_GetChar` -> -1, boom short-reads until `feof`, `d_deh.c:2201`;
//!   the landed capture is boom-shaped -- the clean short read) but emits
//!   a Warning: additive visibility, never the rejection no reference
//!   performs.
//! - Index upper bounds (`NUMMOBJTYPES`, `NUMAMMO`, `NUMWEAPONS`,
//!   `NUMSTATES`) are engine knowledge, validated applier-side; the
//!   parser rejects only negative indexes, like the reference's shared
//!   front half of those checks.
//! - `[CODEPTR]` mnemonic and `[STRINGS]` key validation need the
//!   engine's action-pointer/string tables, which live with the applier
//!   (F3-A T4); the parser records values verbatim.
//! - The crispy "previous BEX section" retry (`deh_main.c:319-328`) is
//!   not modeled: an unrecognized line after a BEX section is captured as
//!   an unknown section instead, which is the lossless superset.
//!
//! ## The mbf21 keys (F3-C C2)
//!
//! The `Thing` / `Frame` / `Weapon` key tables grew the mbf21 rows
//! additively (dsda `d_deh.c:1141-1147`, `:1319-1327`, `:1357-1358` --
//! the field tables; parse arms `:2098-2148`, `:2229-2302`,
//! `:2512-2557`). Every new key follows the landed conventions: the
//! tolerant atoi value plus a Warning on malformed input, and the raw
//! capture for everything semantic (group offsets, flag decodes, the
//! Args `defined_codeptr_args` bits) is applier-side. mbf21 adds no
//! patch sections, so section dispatch is unchanged; a numeric-vs-
//! mnemonic `MBF21 Bits` value routes exactly like the vanilla `Bits`
//! key (numeric -> the plain slot, mnemonic -> the `_mnemonics` slot).

use super::ir::{
    DehAmmo, DehBexCodepointers, DehBexInclude, DehBexPars, DehBexStrings, DehCheat,
    DehCodepointerEntry, DehDiagnostic, DehDocument, DehField, DehFrame, DehHeader, DehMisc,
    DehMutation, DehParEntry, DehPointer, DehRawLine, DehSeverity, DehSound, DehStringEntry,
    DehText, DehThing, DehUnknown, DehVersion, DehWeapon
};
use super::lexer::{DehLine, Lexer};

/// The accepted patch signatures (`deh_main.c:40-45`).
const SIGNATURES: [(&str, DehVersion); 2] = [
    ("Patch File for DeHackEd v2.3", DehVersion::V23),
    ("Patch File for DeHackEd v3.0", DehVersion::V30)
];

/// Cheat sequence capacity (`MAX_CHEAT_LEN`, woof `m_cheat.h:51`). The
/// reference subtracts the per-cheat parameter count, which the parser
/// does not know -- the cap here is the shared upper bound and only
/// influences the diagnostic, never the captured data.
const MAX_CHEAT_LEN: usize = 25;

/// Parses one `.deh`/`.bex` payload into a typed document. Never panics on
/// hostile input; problems land in `DehDocument::diagnostics`
/// (`DehDocument::is_ok` reports whether any Error-severity one fired).
pub fn parse_document(source: &str, input: &[u8]) -> DehDocument
{
    Parser::new(source, input).run()
}

/// The section currently open, accumulating its payload.
enum Current
{
    Ammo(DehAmmo),
    Cheat(DehCheat),
    Frame(DehFrame),
    Misc(DehMisc),
    Pointer(DehPointer),
    Sound(DehSound),
    Thing(DehThing),
    Weapon(DehWeapon),
    Codepointers(DehBexCodepointers),
    Strings(DehBexStrings),
    Pars(DehBexPars),
    /// A section whose start failed (or `[TEXT]`, which consumed its body
    /// inline): body lines are ignored until the next blank line, exactly
    /// like the reference's `tag == -1` / no-op line parsers.
    Swallow,
    /// Raw capture for an unknown (or known-unsupported) section.
    Raw(DehUnknown)
}

struct Parser<'a>
{
    lexer: Lexer<'a>,
    document: DehDocument,
    current: Option<Current>
}

impl<'a> Parser<'a>
{
    fn new(source: &str, input: &'a [u8]) -> Parser<'a>
    {
        Parser {
            lexer: Lexer::new(input),
            document: DehDocument {
                source: source.to_string(),
                mutations: Vec::new(),
                diagnostics: Vec::new()
            },
            current: None
        }
    }

    fn run(mut self) -> DehDocument
    {
        let mut first_line = true;

        while let Some(line) = self.lexer.next_line(self.extended())
        {
            if first_line
            {
                first_line = false;
                if let Some(header) = signature_header(&line)
                {
                    self.document.mutations.push(DehMutation::Header(header));
                    continue;
                }
            }

            // Leading C whitespace strip (deh_main.c:298-301), then the
            // comment check before the blank check (deh_main.c:304-310):
            // a comment inside a section never ends it.
            let text = line.text.trim_start_matches(is_c_space_char);

            if text.starts_with('#')
            {
                continue;
            }

            if text.is_empty()
            {
                self.flush();
                continue;
            }

            self.feed_line(&line, text);
        }

        self.flush();
        self.document
    }

    /// The lexer's extended (backslash) mode is active exactly while a
    /// `[STRINGS]` section is open (`deh_main.c:284-286`).
    fn extended(&self) -> bool { matches!(self.current, Some(Current::Strings(_))) }

    /// Closes the open section into the mutation stream.
    fn flush(&mut self)
    {
        let mutation = match self.current.take()
        {
            None => return,
            Some(Current::Ammo(m)) => Some(DehMutation::Ammo(m)),
            Some(Current::Cheat(m)) => Some(DehMutation::Cheat(m)),
            Some(Current::Frame(m)) => Some(DehMutation::Frame(m)),
            Some(Current::Misc(m)) => Some(DehMutation::Misc(m)),
            Some(Current::Pointer(m)) => Some(DehMutation::Pointer(m)),
            Some(Current::Sound(m)) => Some(DehMutation::Sound(m)),
            Some(Current::Thing(m)) => Some(DehMutation::Thing(m)),
            Some(Current::Weapon(m)) => Some(DehMutation::Weapon(m)),
            Some(Current::Codepointers(m)) => Some(DehMutation::BexCodepointers(m)),
            Some(Current::Strings(m)) => Some(DehMutation::BexStrings(m)),
            Some(Current::Pars(m)) => Some(DehMutation::BexPars(m)),
            Some(Current::Swallow) => None,
            Some(Current::Raw(m)) => Some(DehMutation::Unknown(m))
        };

        if let Some(m) = mutation
        {
            self.document.mutations.push(m);
        }
    }

    /// Routes one non-blank, non-comment line: into the open section's
    /// body, or into section-start detection.
    fn feed_line(&mut self, line: &DehLine, text: &str)
    {
        match self.current.take()
        {
            None => self.start_section(line, text),
            Some(Current::Swallow) => self.current = Some(Current::Swallow),
            Some(Current::Raw(mut u)) =>
            {
                u.body.push(DehRawLine {
                    number: line.number,
                    text: text.to_string()
                }
                );
                self.current = Some(Current::Raw(u));
            }
            Some(Current::Ammo(mut m)) =>
            {
                self.ammo_line(&mut m, line, text);
                self.current = Some(Current::Ammo(m));
            }
            Some(Current::Cheat(mut m)) =>
            {
                self.cheat_line(&mut m, line, text);
                self.current = Some(Current::Cheat(m));
            }
            Some(Current::Frame(mut m)) =>
            {
                self.frame_line(&mut m, line, text);
                self.current = Some(Current::Frame(m));
            }
            Some(Current::Misc(mut m)) =>
            {
                self.misc_line(&mut m, line, text);
                self.current = Some(Current::Misc(m));
            }
            Some(Current::Pointer(mut m)) =>
            {
                self.pointer_line(&mut m, line, text);
                self.current = Some(Current::Pointer(m));
            }
            Some(Current::Sound(mut m)) =>
            {
                self.sound_line(&mut m, line, text);
                self.current = Some(Current::Sound(m));
            }
            Some(Current::Thing(mut m)) =>
            {
                self.thing_line(&mut m, line, text);
                self.current = Some(Current::Thing(m));
            }
            Some(Current::Weapon(mut m)) =>
            {
                self.weapon_line(&mut m, line, text);
                self.current = Some(Current::Weapon(m));
            }
            Some(Current::Codepointers(mut m)) =>
            {
                self.codepointer_line(&mut m, line, text);
                self.current = Some(Current::Codepointers(m));
            }
            Some(Current::Strings(mut m)) =>
            {
                self.strings_line(&mut m, line, text);
                self.current = Some(Current::Strings(m));
            }
            Some(Current::Pars(mut m)) =>
            {
                self.pars_line(&mut m, line, text);
                self.current = Some(Current::Pars(m));
            }
        }
    }

    // ---------------------------------------------------------------
    // Section starts (`deh_main.c:342-357`: leading token, matched
    // case-insensitively against the section table).

    fn start_section(&mut self, line: &DehLine, text: &str)
    {
        let token = line.leading_token().unwrap_or_default().to_string();
        match token.to_ascii_lowercase().as_str()
        {
            "[codeptr]" =>
            {
                self.current = Some(Current::Codepointers(DehBexCodepointers {
                    line: line.number,
                    entries: Vec::new()
                }
                )
                );
            }
            "[strings]" =>
            {
                self.current = Some(Current::Strings(DehBexStrings {
                    line: line.number,
                    entries: Vec::new()
                }
                )
                );
            }
            "[pars]" =>
            {
                self.current = Some(Current::Pars(DehBexPars {
                    line: line.number,
                    entries: Vec::new()
                }
                )
                );
            }
            "include" => self.start_include(line, text),
            "thing" => self.start_thing(line, text),
            "frame" => self.start_frame(line, text),
            "pointer" => self.start_pointer(line, text),
            "sound" => self.start_sound(line, text),
            "ammo" => self.start_ammo(line, text),
            "weapon" => self.start_weapon(line, text),
            "cheat" =>
            {
                // The start line's number is ignored entirely
                // (deh_cheat.c:43-46); "Cheat 0" is convention.
                self.current = Some(Current::Cheat(DehCheat {
                    line: line.number,
                    sequences: Vec::new()
                }
                )
                );
            }
            "misc" =>
            {
                self.current = Some(Current::Misc(DehMisc {
                    line: line.number,
                    initial_health: None,
                    initial_bullets: None,
                    max_health: None,
                    max_armor: None,
                    green_armor_class: None,
                    blue_armor_class: None,
                    max_soulsphere: None,
                    soulsphere_health: None,
                    megasphere_health: None,
                    god_mode_health: None,
                    idfa_armor: None,
                    idfa_armor_class: None,
                    idkfa_armor: None,
                    idkfa_armor_class: None,
                    bfg_cells_per_shot: None,
                    monsters_infight: None,
                    unknown_keys: Vec::new()
                }
                )
                );
            }
            "text" => self.start_text(line, text),
            "sprite" =>
            {
                // Known but unsupported (boom d_deh.c:1900-1929): raw
                // capture with a naming warning.
                self.warn_at(line, "known but unsupported section 'Sprite', captured raw");
                self.current = Some(Current::Raw(DehUnknown {
                    line: line.number,
                    name: token,
                    body: Vec::new()
                }
                )
                );
            }
            _ =>
            {
                self.warn_at(line, &format!("unknown section '{token}', captured raw"));
                self.current = Some(Current::Raw(DehUnknown {
                    line: line.number,
                    name: token,
                    body: Vec::new()
                }
                )
                );
            }
        }
    }

    fn start_thing(&mut self, line: &DehLine, text: &str)
    {
        let Some(index) = self.numbered_start(line, text, "Thing") else { return };
        self.current = Some(Current::Thing(DehThing {
            line: line.number,
            index: index as u32,
            id: None,
            initial_frame: None,
            hit_points: None,
            first_moving_frame: None,
            alert_sound: None,
            reaction_time: None,
            attack_sound: None,
            injury_frame: None,
            pain_chance: None,
            pain_sound: None,
            close_attack_frame: None,
            far_attack_frame: None,
            death_frame: None,
            exploding_frame: None,
            death_sound: None,
            speed: None,
            width: None,
            height: None,
            mass: None,
            missile_damage: None,
            action_sound: None,
            bits: None,
            bits_mnemonics: None,
            respawn_frame: None,
            infighting_group: None,
            projectile_group: None,
            splash_group: None,
            mbf21_bits: None,
            mbf21_bits_mnemonics: None,
            rip_sound: None,
            fast_speed: None,
            melee_range: None,
            unknown_keys: Vec::new()
        }
        )
        );
    }

    fn start_frame(&mut self, line: &DehLine, text: &str)
    {
        let Some(index) = self.numbered_start(line, text, "Frame") else { return };
        self.current = Some(Current::Frame(DehFrame {
            line: line.number,
            index: index as u32,
            sprite_number: None,
            sprite_subnumber: None,
            duration: None,
            next_frame: None,
            codep_frame: None,
            unknown1: None,
            unknown2: None,
            args: [None; 8],
            mbf21_bits: None,
            mbf21_bits_mnemonics: None,
            unknown_keys: Vec::new()
        }
        )
        );
    }

    fn start_pointer(&mut self, line: &DehLine, text: &str)
    {
        // `Pointer %*i (%*s %i)` (deh_pointer.c:35): ordinal, then a
        // parenthesized word, then the target frame. The parenthesized
        // word's literal is not verified (the reference's own FIXME,
        // deh_pointer.c:31).
        let mut tokens = text.split_whitespace();
        let _keyword = tokens.next();
        let ordinal = sscanf_int(tokens.next());
        let paren_word = tokens.next().is_some_and(|t| t.starts_with('('));
        let frame = sscanf_int(tokens.next());

        match (ordinal, paren_word, frame)
        {
            (Some(ordinal), true, Some(frame)) if frame >= 0 =>
            {
                self.current = Some(Current::Pointer(DehPointer {
                    line: line.number,
                    index: ordinal as u32,
                    frame: frame as u32,
                    codep_frame: None,
                    unknown_keys: Vec::new()
                }
                )
                );
            }
            (_, _, Some(frame)) =>
            {
                self.warn_at(line, &format!("invalid Pointer frame: {frame}"));
                self.current = Some(Current::Swallow);
            }
            _ =>
            {
                self.warn_at(line, "parse error on section start");
                self.current = Some(Current::Swallow);
            }
        }
    }

    fn start_sound(&mut self, line: &DehLine, text: &str)
    {
        let Some(index) = self.numbered_start(line, text, "Sound") else { return };
        self.current = Some(Current::Sound(DehSound {
            line: line.number,
            index: index as u32,
            zero_one: None,
            value: None,
            link: None,
            unknown_keys: Vec::new()
        }
        )
        );
    }

    fn start_ammo(&mut self, line: &DehLine, text: &str)
    {
        let Some(index) = self.numbered_start(line, text, "Ammo") else { return };
        self.current = Some(Current::Ammo(DehAmmo {
            line: line.number,
            index: index as u32,
            max_ammo: None,
            per_ammo: None,
            unknown_keys: Vec::new()
        }
        )
        );
    }

    fn start_weapon(&mut self, line: &DehLine, text: &str)
    {
        let Some(index) = self.numbered_start(line, text, "Weapon") else { return };
        self.current = Some(Current::Weapon(DehWeapon {
            line: line.number,
            index: index as u32,
            ammo_type: None,
            deselect_frame: None,
            select_frame: None,
            bobbing_frame: None,
            shooting_frame: None,
            firing_frame: None,
            ammopershot: None,
            mbf21_bits: None,
            mbf21_bits_mnemonics: None,
            unknown_keys: Vec::new()
        }
        )
        );
    }

    fn start_text(&mut self, line: &DehLine, text: &str)
    {
        let mut tokens = text.split_whitespace();
        let _keyword = tokens.next();
        let from_len = sscanf_int(tokens.next());
        let to_len = sscanf_int(tokens.next());

        let (Some(from_len), Some(to_len)) = (from_len, to_len) else
        {
            self.warn_at(line, "parse error on section start");
            self.current = Some(Current::Swallow);
            return;
        };

        if from_len < 0 || to_len < 0
        {
            self.warn_at(line, "invalid Text run length");
            self.current = Some(Current::Swallow);
            return;
        }

        let (from_len, to_len) = (from_len as u32, to_len as u32);
        let (from, got_from) = self.lexer.read_chars(from_len);
        let (to, got_to) = self.lexer.read_chars(to_len);
        let truncated = got_from < from_len || got_to < to_len;

        if truncated
        {
            // Every in-tree reference applies the truncated replacement
            // silently (woof/chocolate pad the short read with 0xFF, boom
            // short-reads until feof -- ours is boom-shaped, see
            // `DehText::truncated`): the Warning is data-preserving
            // visibility, matching the malformed-int precedent above.
            self.warn_at(line, "truncated Text section: input ended inside the counted run");
        }

        self.document.mutations.push(DehMutation::Text(DehText {
            line: line.number,
            from_len,
            to_len,
            from,
            to,
            truncated
        }
        )
        );

        // The reference establishes a no-op section whose line parser
        // ignores everything until the next blank line
        // (deh_text.c:173-176 via deh_main.c:347-350).
        self.current = Some(Current::Swallow);
    }

    fn start_include(&mut self, line: &DehLine, text: &str)
    {
        // The leading token is exactly seven ASCII bytes here
        // ("include" modulo ASCII case).
        let rest = text["include".len()..].trim_start_matches(is_c_space_char);
        let (notext, rest) = match rest.strip_prefix("NOTEXT")
        {
            // The sscanf literals are case-sensitive
            // (deh_bex_includes.c:48-52); the section name itself matched
            // case-insensitively in start_section.
            Some(rest) => (true, rest.trim_start_matches(is_c_space_char)),
            None => (false, rest)
        };

        match rest.split_whitespace().next()
        {
            Some(file) =>
            {
                self.document.
                    mutations.
                    push(DehMutation::BexInclude(DehBexInclude {
                        line: line.number,
                        notext,
                        file: file.to_string()
                    }
                    )
                    );
            }
            None =>
            {
                self.warn_at(line, "parse error on section start");
                self.current = Some(Current::Swallow);
            }
        }
    }

    /// Common `<Kind> <n>` section-start scan (`sscanf("<Kind> %i")`).
    /// `Some(index)` opens the section; `None` leaves the swallow state in
    /// place after warning (negative numbers are rejected here exactly
    /// like the reference's front-half checks; upper bounds are
    /// applier-side).
    fn numbered_start(&mut self, line: &DehLine, text: &str, kind: &str) -> Option<i32>
    {
        let mut tokens = text.split_whitespace();
        let _keyword = tokens.next();

        match sscanf_int(tokens.next())
        {
            Some(n) if n >= 0 => Some(n),
            Some(n) =>
            {
                self.warn_at(line, &format!("invalid {kind} number: {n}"));
                self.current = Some(Current::Swallow);
                None
            }
            None =>
            {
                self.warn_at(line, "parse error on section start");
                self.current = Some(Current::Swallow);
                None
            }
        }
    }

    // ---------------------------------------------------------------
    // Section body lines.

    /// `Ammo` keys (`deh_ammo.c:94-105`).
    fn ammo_line(&mut self, m: &mut DehAmmo, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Per ammo")
        {
            m.per_ammo = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Max ammo")
        {
            m.max_ammo = Some(self.int_field(line, key, value));
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Cheat` keys (`deh_cheat.c:48-92`): any assignment line is a
    /// `(cheat name, sequence)` pair; the name table is applier-side.
    ///
    /// The 0xff padding truncates HERE, before the length diagnostic:
    /// machine-saved classic patches extend every cheat value to the
    /// original cheat's length with 0xff bytes, and both references stop
    /// the sequence at the first one (boom rewrites each 0xff to NUL and
    /// strdups the resulting C string, `d_deh.c:2060-2067`; woof breaks
    /// the copy, `deh_cheat.c:68`). The lexer is lossy
    /// (`from_utf8_lossy`), so a 0xff byte is observable only as U+FFFD
    /// -- cutting at the first replacement char lands the truncated
    /// sequence the references apply, instead of a 3-byte expansion that
    /// trips the over-long diagnostic and silently drops the cheat.
    /// (Documented edge: any invalid byte truncates, where boom would
    /// keep its raw byte -- real sequences are ASCII.)
    fn cheat_line(&mut self, m: &mut DehCheat, line: &DehLine, text: &str)
    {
        let Some((name, sequence)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        let sequence = match sequence.find('\u{FFFD}')
        {
            Some(cut) => &sequence[..cut],
            None => sequence
        };

        if sequence.len() > MAX_CHEAT_LEN
        {
            self.error_at(line, "cheat sequence too long");
        }

        m.sequences.push((name.to_string(), sequence.to_string()));
    }

    /// `Frame` keys (`deh_frame.c:72-95`; boom `d_deh.c:1038-1048`).
    fn frame_line(&mut self, m: &mut DehFrame, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Sprite number")
        {
            m.sprite_number = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Sprite subnumber")
        {
            m.sprite_subnumber = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Duration")
        {
            m.duration = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Next frame")
        {
            m.next_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Codep frame")
        {
            m.codep_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Unknown 1")
        {
            m.unknown1 = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Unknown 2")
        {
            m.unknown2 = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Args1")
            || key.eq_ignore_ascii_case("Args2")
            || key.eq_ignore_ascii_case("Args3")
            || key.eq_ignore_ascii_case("Args4")
            || key.eq_ignore_ascii_case("Args5")
            || key.eq_ignore_ascii_case("Args6")
            || key.eq_ignore_ascii_case("Args7")
            || key.eq_ignore_ascii_case("Args8")
        {
            // mbf21 codepointer args (dsda d_deh.c:2229-2276): the slot
            // ordinal comes from the key itself; presence marks the
            // reference's `defined_codeptr_args` bit, which the applier
            // accumulates for the post-parse default fill.
            let slot = key.chars().last().unwrap_or('1');
            let index = (slot as u8 - b'1').min(7) as usize;
            m.args[index] = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("MBF21 Bits")
        {
            // The state-flag decode (dsda d_deh.c:2277-2302): numeric is
            // the bit-position encoding, non-numeric the mnemonic list;
            // both decode applier-side.
            match self.numeric_value(value)
            {
                Some(parsed) => m.mbf21_bits = Some(parsed),
                None =>
                {
                    self.warn_at(line, &format!("non-integer value '{value}' for '{key}'"));
                    m.mbf21_bits_mnemonics = Some(value.to_string());
                }
            }
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Misc` keys (`deh_misc.c:129-166`, `Monsters Infight` special at
    /// `:184-201`).
    fn misc_line(&mut self, m: &mut DehMisc, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Initial Health")
        {
            m.initial_health = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Initial Bullets")
        {
            m.initial_bullets = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Max Health")
        {
            m.max_health = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Max Armor")
        {
            m.max_armor = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Green Armor Class")
        {
            m.green_armor_class = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Blue Armor Class")
        {
            m.blue_armor_class = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Max Soulsphere")
        {
            m.max_soulsphere = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Soulsphere Health")
        {
            m.soulsphere_health = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Megasphere Health")
        {
            m.megasphere_health = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("God Mode Health")
        {
            m.god_mode_health = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("IDFA Armor")
        {
            m.idfa_armor = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("IDFA Armor Class")
        {
            m.idfa_armor_class = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("IDKFA Armor")
        {
            m.idkfa_armor = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("IDKFA Armor Class")
        {
            m.idkfa_armor_class = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("BFG Cells/Shot")
        {
            m.bfg_cells_per_shot = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Monsters Infight")
        {
            // The raw 202/221 value; the magic-value decode is
            // applier-side (see `DehMisc::monsters_infight`).
            m.monsters_infight = Some(self.int_field(line, key, value));
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Pointer` keys (`deh_pointer.c:71-91`).
    fn pointer_line(&mut self, m: &mut DehPointer, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Codep frame")
        {
            m.codep_frame = Some(self.int_field(line, key, value));
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Sound` keys (`deh_sound.c:37-49`).
    fn sound_line(&mut self, m: &mut DehSound, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Zero/One")
        {
            m.zero_one = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Value")
        {
            m.value = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Link")
        {
            m.link = Some(self.int_field(line, key, value));
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Thing` keys (`deh_thing.c:109-175`; boom `d_deh.c:956-983`).
    fn thing_line(&mut self, m: &mut DehThing, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("ID #")
        {
            m.id = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Initial frame")
        {
            m.initial_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Hit points")
        {
            m.hit_points = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("First moving frame")
        {
            m.first_moving_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Alert sound")
        {
            m.alert_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Reaction time")
        {
            m.reaction_time = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Attack sound")
        {
            m.attack_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Injury frame")
        {
            m.injury_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Pain chance")
        {
            m.pain_chance = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Pain sound")
        {
            m.pain_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Close attack frame")
        {
            m.close_attack_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Far attack frame")
        {
            m.far_attack_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Death frame")
        {
            m.death_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Exploding frame")
        {
            m.exploding_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Death sound")
        {
            m.death_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Speed")
        {
            m.speed = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Width")
        {
            m.width = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Height")
        {
            m.height = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Mass")
        {
            m.mass = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Missile damage")
        {
            m.missile_damage = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Action sound")
        {
            m.action_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Bits")
        {
            // Numeric values land in `bits`; a non-numeric value is the
            // boom `+`-separated mnemonic list (`d_deh.c:1560-1590`), kept
            // raw for the applier's decoder (atoi on it yields 0, so the
            // plain-int slot would silently lose the data).
            let (parsed, well_formed) = atoi(value);
            if well_formed
            {
                m.bits = Some(parsed);
            }
            else
            {
                self.warn_at(line, &format!("non-integer value '{value}' for '{key}'"));
                m.bits_mnemonics = Some(value.to_string());
            }
        }
        else if key.eq_ignore_ascii_case("Respawn frame")
        {
            m.respawn_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Infighting group")
        {
            // The raw patch value; the >= 0 validation and the + IG_END
            // engine offset are applier-side (dsda d_deh.c:1997-2005).
            m.infighting_group = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Projectile group")
        {
            // The raw patch value; the GROUPLESS decode and the + PG_END
            // offset are applier-side (dsda d_deh.c:2006-2012).
            m.projectile_group = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Splash group")
        {
            // The raw patch value; the >= 0 validation and the + SG_END
            // engine offset are applier-side (dsda d_deh.c:2013-2021).
            m.splash_group = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("MBF21 Bits")
        {
            // The vanilla `Bits` shape (dsda d_deh.c:2098-2108): a
            // numeric value is the bit-position encoding
            // (deh_translate_bits), a non-numeric value the mnemonic
            // list; both decode applier-side.
            match self.numeric_value(value)
            {
                Some(parsed) => m.mbf21_bits = Some(i64::from(parsed)),
                None =>
                {
                    self.warn_at(line, &format!("non-integer value '{value}' for '{key}'"));
                    m.mbf21_bits_mnemonics = Some(value.to_string());
                }
            }
        }
        else if key.eq_ignore_ascii_case("Rip sound")
        {
            m.rip_sound = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Fast speed")
        {
            m.fast_speed = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Melee range")
        {
            m.melee_range = Some(self.int_field(line, key, value));
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `Weapon` keys (`deh_weapon.c:39-62`; boom `d_deh.c:1099-1107`).
    fn weapon_line(&mut self, m: &mut DehWeapon, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        if key.eq_ignore_ascii_case("Ammo type")
        {
            m.ammo_type = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Deselect frame")
        {
            m.deselect_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Select frame")
        {
            m.select_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Bobbing frame")
        {
            m.bobbing_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Shooting frame")
        {
            m.shooting_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Firing frame")
        {
            m.firing_frame = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("Ammo per shot")
        {
            // mbf21 (dsda d_deh.c:2527-2531): the write also raises the
            // weapon's WIF_ENABLEAPS intflag, which the applier owns.
            m.ammopershot = Some(self.int_field(line, key, value));
        }
        else if key.eq_ignore_ascii_case("MBF21 Bits")
        {
            // The weapon-flag decode (dsda d_deh.c:2532-2556): numeric is
            // the bit-position encoding, non-numeric the mnemonic list;
            // both decode applier-side.
            match self.numeric_value(value)
            {
                Some(parsed) => m.mbf21_bits = Some(parsed),
                None =>
                {
                    self.warn_at(line, &format!("non-integer value '{value}' for '{key}'"));
                    m.mbf21_bits_mnemonics = Some(value.to_string());
                }
            }
        }
        else if key.eq_ignore_ascii_case("Decal")
            || key.eq_ignore_ascii_case("Ammo use")
            || key.eq_ignore_ascii_case("Min ammo")
        {
            // Silently ignored by woof (deh_weapon.c:73-74); captured raw
            // here to stay lossless, without the unknown-key warning.
            m.unknown_keys.push(DehField {
                line: line.number,
                key: key.to_string(),
                value: value.to_string()
            }
            );
        }
        else
        {
            self.unknown_field(&mut m.unknown_keys, line, key, value);
        }
    }

    /// `[CODEPTR]` body: `FRAME <n> = <mnemonic>`
    /// (`deh_bex_pointers.c:351-392`).
    fn codepointer_line(&mut self, m: &mut DehBexCodepointers, line: &DehLine, text: &str)
    {
        let Some((variable, mnemonic)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        let mut tokens = variable.split_whitespace();
        let keyword = tokens.next();
        let number = tokens.next();

        if !keyword.is_some_and(|kw| kw.eq_ignore_ascii_case("FRAME"))
        {
            self.warn_at(line, "CODEPTR entry must be 'FRAME <n> = <mnemonic>'");
            return;
        }

        let Some(frame) = sscanf_int(number)
        else
        {
            self.warn_at(line, "failed to parse CODEPTR frame number");
            return;
        };

        if frame < 0
        {
            self.warn_at(line, &format!("invalid CODEPTR frame: {frame}"));
            return;
        }

        m.entries.push(DehCodepointerEntry {
            line: line.number,
            frame,
            mnemonic: mnemonic.to_string()
        }
        );
    }

    /// `[STRINGS]` body (`deh_bex_strings.c:557-582`); key validity is
    /// applier-side.
    fn strings_line(&mut self, m: &mut DehBexStrings, line: &DehLine, text: &str)
    {
        let Some((key, value)) = split_assignment(text)
        else
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        };

        m.entries.push(DehStringEntry {
            line: line.number,
            key: key.to_string(),
            value: value.to_string()
        }
        );
    }

    /// `[PARS]` body (`deh_bex_partimes.c:57-94`): `par E M T` or
    /// `par M T`. Boom lowercases the line before matching
    /// (`d_deh.c:1965`), woof's `sscanf` literal is exact -- the
    /// case-insensitive keyword here is boom's superset.
    fn pars_line(&mut self, m: &mut DehBexPars, line: &DehLine, text: &str)
    {
        let mut tokens = text.split_whitespace();
        let keyword = tokens.next();

        if !keyword.is_some_and(|kw| kw.eq_ignore_ascii_case("par"))
        {
            self.warn_at(line, "failed to parse assignment");
            return;
        }

        // Leading numeric tokens only: `sscanf` stops at the first
        // non-number exactly like this loop, and ignores any trailing
        // remainder once a form matched.
        let mut ints: Vec<i32> = Vec::new();
        for token in tokens
        {
            match sscanf_int(Some(token))
            {
                Some(value) => ints.push(value),
                None => break
            }
        }

        match ints.as_slice()
        {
            [episode, map, partime, ..] =>
            {
                m.entries.push(DehParEntry {
                    line: line.number,
                    episode: Some(*episode),
                    map: *map,
                    partime: *partime
                }
                );
            }
            [map, partime, ..] =>
            {
                m.entries.push(DehParEntry {
                    line: line.number,
                    episode: None,
                    map: *map,
                    partime: *partime
                }
                );
            }
            _ =>
            {
                self.warn_at(line, "failed to parse assignment");
            }
        }
    }

    // ---------------------------------------------------------------
    // Diagnostics + typed-field helpers.

    /// Integer field with the reference's `atoi` tolerance plus a Warning
    /// on malformed input (see the module deviations).
    fn int_field(&mut self, line: &DehLine, key: &str, value: &str) -> i32
    {
        let (parsed, well_formed) = atoi(value);
        if !well_formed
        {
            self.warn_at(line, &format!("non-integer value '{value}' for '{key}'"));
        }
        parsed
    }

    /// The numeric half of the mbf21 `MBF21 Bits` keys: `Some` when the
    /// value parses as a well-formed integer (the reference's
    /// `bGetData == 1` numeric arm, `d_deh.c:2099`), `None` when it is a
    /// mnemonic list (`bGetData == 2`); the caller warns on `None` like
    /// the vanilla `Bits` arm does. No diagnostic of its own.
    fn numeric_value(&self, value: &str) -> Option<i32>
    {
        let (parsed, well_formed) = atoi(value);
        if well_formed { Some(parsed) } else { None }
    }

    /// Unmodeled key inside a known section: raw-captured and reported,
    /// never silently dropped (F3-A spec).
    fn unknown_field(&mut self, sink: &mut Vec<DehField>, line: &DehLine, key: &str, value: &str)
    {
        self.warn_at(line, &format!("unknown variable '{key}', captured raw"));
        sink.push(DehField {
            line: line.number,
            key: key.to_string(),
            value: value.to_string()
        }
        );
    }

    fn warn_at(&mut self, line: &DehLine, message: &str)
    {
        self.diagnostic(DehSeverity::Warning, line.number, line.column, message);
    }

    fn error_at(&mut self, line: &DehLine, message: &str)
    {
        self.diagnostic(DehSeverity::Error, line.number, line.column, message);
    }

    fn diagnostic(&mut self, severity: DehSeverity, line: u32, column: u32, message: &str)
    {
        self.document.diagnostics.push(DehDiagnostic {
            severity,
            line,
            column,
            message: message.to_string()
        }
        );
    }
}

/// The signature check on the raw first line (`deh_main.c:238-264`,
/// strcasecmp against `deh_signatures`). `None` means the line falls
/// through to normal processing.
fn signature_header(line: &DehLine) -> Option<DehHeader>
{
    SIGNATURES.
        iter().
        find(|(signature, _)| line.text.eq_ignore_ascii_case(signature)).
        map(|(signature, version)| DehHeader {
            line: line.number,
            signature: signature.to_string(),
            version: Some(*version)
        })
}

/// C `atoi`: optional sign, then leading decimal digits, 0 when none.
/// Returns the value plus whether the entire string was a well-formed
/// integer, so callers keep the vanilla-tolerant value while still
/// reporting malformed input.
///
/// Overflow behavior: C `atoi` is UB past `INT_MAX`/`INT_MIN`
/// (unreproducible by design), so the accumulation saturates and the
/// SIGNED value clamps at the `i32` bounds -- `"-2147483648"` therefore
/// round-trips to `i32::MIN` exactly instead of saturating the magnitude
/// before negation.
fn atoi(value: &str) -> (i32, bool)
{
    let bytes = value.as_bytes();
    let mut i = usize::from(matches!(bytes.first(), Some(b'+') | Some(b'-')));
    let digits_start = i;
    let mut acc: i64 = 0;

    while i < bytes.len() && bytes[i].is_ascii_digit()
    {
        acc = acc.saturating_mul(10).saturating_add(i64::from(bytes[i] - b'0'));
        i += 1;
    }

    if i == digits_start
    {
        return (0, false);
    }

    let signed = if bytes.first() == Some(&b'-') { -acc } else { acc };
    (signed.clamp(i32::MIN as i64, i32::MAX as i64) as i32, i == bytes.len())
}

/// `sscanf` `%i` over one whitespace token: `Some` when the token STARTS
/// with an optionally-signed number, `None` when it does not (a failed
/// scan for the reference). The value is a prefix parse
/// (`sscanf("34)")` -> 34) in C `%i` base detection -- `strtol` base 0:
/// a `0x`/`0X` prefix switches to hex, a leading `0` makes the rest
/// octal, anything else is decimal. A prefix that runs out of valid
/// digits just ends the number (`"09"` scans as 0, `"0x"` scans as 0),
/// exactly like `strtol`; overflow clamps at the `i32` bounds like
/// `atoi` below -- deterministic where C is UB, and `"-2147483648"`
/// (defined C on LP64) round-trips to `i32::MIN` exactly because the
/// sign applies before the single signed clamp.
fn sscanf_int(token: Option<&str>) -> Option<i32>
{
    let token = token?;
    let bytes = token.as_bytes();
    let sign_len = usize::from(matches!(bytes.first(), Some(b'+') | Some(b'-')));
    let negative = bytes.first() == Some(&b'-');

    let (radix, digits_start) = if bytes.len() > sign_len && bytes[sign_len] == b'0'
    {
        if bytes.len() > sign_len + 2
            && (bytes[sign_len + 1] | 0x20) == b'x'
            && bytes[sign_len + 2].is_ascii_hexdigit()
        {
            (16, sign_len + 2)
        }
        else
        {
            (8, sign_len)
        }
    }
    else
    {
        (10, sign_len)
    };

    if digits_start >= bytes.len() || !bytes[digits_start].is_ascii_digit()
    {
        return None;
    }

    // The magnitude accumulates saturating and UNCLAMPED; the sign and the
    // one signed clamp come after, mirroring `atoi` so the INT_MIN edge
    // lands exactly instead of saturating the magnitude before negation.
    let mut acc: i64 = 0;
    let mut i = digits_start;

    while i < bytes.len()
    {
        match (bytes[i] as char).to_digit(radix)
        {
            Some(digit) =>
            {
                acc = acc.saturating_mul(i64::from(radix)).saturating_add(i64::from(digit));
            }
            None => break
        }
        i += 1;
    }

    let signed = if negative { -acc } else { acc };
    Some(signed.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

/// `DEH_ParseAssignment` (`deh_main.c:214-233`): split on the FIRST `=`,
/// both sides cleaned of leading/trailing C whitespace.
fn split_assignment(text: &str) -> Option<(&str, &str)>
{
    let (key, value) = text.split_once('=')?;
    Some((clean_string(key), clean_string(value)))
}

/// `CleanString` (`deh_main.c:186-203`): trim leading/trailing C
/// whitespace.
fn clean_string(s: &str) -> &str { s.trim_matches(is_c_space_char) }

/// The C `isspace` class over `char`.
fn is_c_space_char(c: char) -> bool { matches!(c, ' ' | '\t' | '\x0b' | '\x0c' | '\r') }

#[cfg(test)]
mod tests
{
    use super::parse_document;
    use crate::doom::deh::ir::{
        DehCodepointerEntry, DehField, DehMutation, DehParEntry, DehSeverity, DehStringEntry,
        DehVersion
    };

    fn parse(src: &str) -> crate::doom::deh::ir::DehDocument
    {
        parse_document("test.deh", src.as_bytes())
    }

    /// Authentic vanilla-shaped patch: the DEHACKED v3.0 preamble
    /// (signature, editor comment, the `Doom version`/`Patch format`
    /// key-value lines every `DEHACKED.EXE`-emitted patch carries) plus
    /// one of every classic section, in the layout DeHackEd-style editors
    /// emit.
    const FIXTURE: &str = "\
Patch File for DeHackEd v3.0

# Note: use the pound sign ('#') to start comment lines.

Doom version = 1.9
Patch format = 6

Thing 1 (Zombie Man)
ID # = 3004
Initial frame = 1527
Hit points = 20
Reaction time = 8

Frame 34
Sprite number = 6
Sprite subnumber = 329
Duration = 2
Next frame = 35
Unknown 1 = 0
Unknown 2 = 0

Pointer 0 (Frame 34)
Codep frame = 1

Sound 0
Zero/One = 1
Value = 20

Ammo 0
Max ammo = 200
Per ammo = 10

Weapon 2
Ammo type = 3
Deselect frame = 13
Select frame = 13
Bobbing frame = 12
Shooting frame = 14
Firing frame = 15

Cheat 0
God mode = cramorbocilitis
No Clipping 1 = suehopgood

Misc
Initial Health = 150
Max Soulsphere = 200
BFG Cells/Shot = 40
Monsters Infight = 221

Text 7 8
Zombie
Shambler

[CODEPTR]
FRAME 34 = FirePistol

[STRINGS]
HUSTR_E1M1 = Hangar

[PARS]
par 1 1 30
";

    #[test]
    fn fixture_parses_to_expected_ir()
    {
        let doc = parse(FIXTURE);
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);
        assert_eq!(doc.mutations.len(), 14);

        let mut it = doc.mutations.iter();

        match it.next().unwrap()
        {
            DehMutation::Header(h) =>
            {
                assert_eq!(h.line, 1);
                assert_eq!(h.version, Some(DehVersion::V30));
            }
            other => panic!("expected header, got {other:?}")
        }

        // The DEHACKED-3.0 preamble lines are consumed before the first
        // section: woof silently drops them when no section matches and
        // no BEX retry applies (deh_main.c:352-361, the `DEH_Debug` is
        // commented out) -- the raw capture here is the documented
        // lossless superset of that skip.
        match it.next().unwrap()
        {
            DehMutation::Unknown(u) =>
            {
                assert_eq!(u.line, 5);
                assert_eq!(u.name, "Doom");
                assert_eq!(u.body.len(), 1);
                assert_eq!(u.body[0].number, 6);
                assert_eq!(u.body[0].text, "Patch format = 6");
            }
            other => panic!("expected preamble capture, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Thing(t) =>
            {
                assert_eq!(t.line, 8);
                assert_eq!(t.index, 1);
                assert_eq!(t.id, Some(3004));
                assert_eq!(t.initial_frame, Some(1527));
                assert_eq!(t.hit_points, Some(20));
                assert_eq!(t.reaction_time, Some(8));
                assert!(t.unknown_keys.is_empty());
            }
            other => panic!("expected thing, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                assert_eq!(f.line, 14);
                assert_eq!(f.index, 34);
                assert_eq!(f.sprite_number, Some(6));
                assert_eq!(f.sprite_subnumber, Some(329));
                assert_eq!(f.duration, Some(2));
                assert_eq!(f.next_frame, Some(35));
                assert_eq!(f.unknown1, Some(0));
                assert_eq!(f.unknown2, Some(0));
            }
            other => panic!("expected frame, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Pointer(p) =>
            {
                assert_eq!(p.line, 22);
                assert_eq!(p.index, 0);
                assert_eq!(p.frame, 34);
                assert_eq!(p.codep_frame, Some(1));
            }
            other => panic!("expected pointer, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Sound(s) =>
            {
                assert_eq!(s.line, 25);
                assert_eq!(s.index, 0);
                assert_eq!(s.zero_one, Some(1));
                assert_eq!(s.value, Some(20));
            }
            other => panic!("expected sound, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Ammo(a) =>
            {
                assert_eq!(a.line, 29);
                assert_eq!(a.index, 0);
                assert_eq!(a.max_ammo, Some(200));
                assert_eq!(a.per_ammo, Some(10));
            }
            other => panic!("expected ammo, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Weapon(w) =>
            {
                assert_eq!(w.line, 33);
                assert_eq!(w.index, 2);
                assert_eq!(w.ammo_type, Some(3));
                assert_eq!(w.deselect_frame, Some(13));
                assert_eq!(w.select_frame, Some(13));
                assert_eq!(w.bobbing_frame, Some(12));
                assert_eq!(w.shooting_frame, Some(14));
                assert_eq!(w.firing_frame, Some(15));
            }
            other => panic!("expected weapon, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Cheat(c) =>
            {
                assert_eq!(c.line, 41);
                assert_eq!(
                    c.sequences,
                    vec![
                        ("God mode".to_string(), "cramorbocilitis".to_string()),
                        ("No Clipping 1".to_string(), "suehopgood".to_string())
                    ]
                );
            }
            other => panic!("expected cheat, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Misc(m) =>
            {
                assert_eq!(m.line, 45);
                assert_eq!(m.initial_health, Some(150));
                assert_eq!(m.max_soulsphere, Some(200));
                assert_eq!(m.bfg_cells_per_shot, Some(40));
                // The raw 202/221 value; decoding is applier-side.
                assert_eq!(m.monsters_infight, Some(221));
            }
            other => panic!("expected misc, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::Text(t) =>
            {
                assert_eq!(t.line, 51);
                assert_eq!(t.from_len, 7);
                assert_eq!(t.to_len, 8);
                // Counted-run semantics: the from run includes its
                // trailing newline, the to run stops before the next one.
                assert_eq!(t.from, "Zombie\n");
                assert_eq!(t.to, "Shambler");
                assert!(!t.truncated);
            }
            other => panic!("expected text, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::BexCodepointers(c) =>
            {
                assert_eq!(c.line, 55);
                assert_eq!(
                    c.entries,
                    vec![DehCodepointerEntry {
                        line: 56,
                        frame: 34,
                        mnemonic: "FirePistol".to_string()
                    }
                    ]
                );
            }
            other => panic!("expected codepointers, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::BexStrings(s) =>
            {
                assert_eq!(s.line, 58);
                assert_eq!(
                    s.entries,
                    vec![DehStringEntry {
                        line: 59,
                        key: "HUSTR_E1M1".to_string(),
                        value: "Hangar".to_string()
                    }
                    ]
                );
            }
            other => panic!("expected strings, got {other:?}")
        }

        match it.next().unwrap()
        {
            DehMutation::BexPars(p) =>
            {
                assert_eq!(p.line, 61);
                assert_eq!(
                    p.entries,
                    vec![DehParEntry {
                        line: 62,
                        episode: Some(1),
                        map: 1,
                        partime: 30
                    }
                    ]
                );
            }
            other => panic!("expected pars, got {other:?}")
        }

        assert!(it.next().is_none());

        // The preamble's unmodeled key-value lines warn once (the section
        // start) but never threaten loadability.
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].severity, DehSeverity::Warning);
        assert_eq!(doc.diagnostics[0].line, 5);
    }

    #[test]
    fn truncated_text_section_warns_and_keeps_the_partial_capture()
    {
        // F1: the references apply a truncated run silently (woof/chocolate
        // pad with 0xFF, boom short-reads until feof) -- our Warning is
        // additive visibility, never the rejection no reference performs.
        let doc = parse("Patch File for DeHackEd v3.0\n\nText 20 5\nshort\n");
        assert!(doc.is_ok());

        let text = doc.
            mutations.
            iter().
            find_map(|m| match m
            {
                DehMutation::Text(t) => Some(t),
                _ => None
            }).
            unwrap();
        assert_eq!(text.line, 3);
        assert_eq!(text.from_len, 20);
        assert_eq!(text.from, "short\n");
        assert!(text.truncated);

        let warning = doc.diagnostics.iter().find(|d| d.message.contains("truncated")).expect("truncation must be visible");
        assert_eq!(warning.severity, DehSeverity::Warning);
        assert_eq!(warning.line, 3);
    }

    #[test]
    fn truncated_to_run_crossing_eof_warns_once()
    {
        // The from run completes; the input ends inside the to run, so
        // the target captures empty like boom's short-read would.
        let doc = parse("Text 3 10\nabc");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Text(t) =>
            {
                assert_eq!(t.from, "abc");
                assert_eq!(t.to, "");
                assert_eq!(t.from_len, 3);
                assert_eq!(t.to_len, 10);
                assert!(t.truncated);
            }
            other => panic!("expected text, got {other:?}")
        }
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].severity, DehSeverity::Warning);
    }

    #[test]
    fn zero_count_text_run_reads_nothing()
    {
        // "Text 0 0" consumes nothing and still leaves the reference's
        // no-op section: the stray line is swallowed until the blank.
        let doc = parse("Text 0 0\nstray\n\nAmmo 0\nMax ammo = 5\n");
        assert!(doc.is_ok());
        assert_eq!(doc.mutations.len(), 2);

        match doc.mutations.first().unwrap()
        {
            DehMutation::Text(t) =>
            {
                assert_eq!(t.from, "");
                assert_eq!(t.to, "");
                assert!(!t.truncated);
            }
            other => panic!("expected empty text, got {other:?}")
        }
        assert!(matches!(doc.mutations.get(1).unwrap(), DehMutation::Ammo(_)));
        assert!(doc.diagnostics.is_empty());
    }

    #[test]
    fn unknown_key_in_known_section_is_captured_and_warned()
    {
        let doc = parse("Ammo 0\nPer ammo = 10\nBogus = 5\n");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Ammo(a) =>
            {
                assert_eq!(a.per_ammo, Some(10));
                assert_eq!(
                    a.unknown_keys,
                    vec![DehField {
                        line: 3,
                        key: "Bogus".to_string(),
                        value: "5".to_string()
                    }
                    ]
                );
            }
            other => panic!("expected ammo, got {other:?}")
        }

        let warning = &doc.diagnostics[0];
        assert_eq!(warning.severity, DehSeverity::Warning);
        assert_eq!(warning.line, 3);
        assert_eq!(warning.column, 1);
        assert!(warning.message.contains("Bogus"));
    }

    #[test]
    fn malformed_int_keeps_vanilla_tolerant_value_and_warns()
    {
        let doc = parse("Frame 0\nDuration = ten\nNext frame = 35x\n");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                // atoi("ten") == 0, atoi("35x") == 35.
                assert_eq!(f.duration, Some(0));
                assert_eq!(f.next_frame, Some(35));
            }
            other => panic!("expected frame, got {other:?}")
        }

        assert_eq!(doc.diagnostics.len(), 2);
        assert_eq!(doc.diagnostics[0].line, 2);
        assert_eq!(doc.diagnostics[1].line, 3);
    }

    #[test]
    fn section_start_numbers_accept_c_hex_and_octal()
    {
        // F4: woof scans section starts with sscanf %i (strtol base 0) --
        // "Frame 0x10" opens state 16, "Sound 010" opens sfx 8, and a
        // bare "0x" scans as 0 like strtol stopping after the zero.
        let doc = parse("Frame 0x10\nDuration = 5\n\nSound 010\nZero/One = 1\n\nAmmo 0x\nMax ammo = 1\n");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                assert_eq!(f.index, 16);
                assert_eq!(f.duration, Some(5));
            }
            other => panic!("expected frame, got {other:?}")
        }
        match doc.mutations.get(1).unwrap()
        {
            DehMutation::Sound(s) => assert_eq!(s.index, 8),
            other => panic!("expected sound, got {other:?}")
        }
        match doc.mutations.get(2).unwrap()
        {
            DehMutation::Ammo(a) => assert_eq!(a.index, 0),
            other => panic!("expected ammo, got {other:?}")
        }
    }

    #[test]
    fn sscanf_int_models_c_base_detection()
    {
        use super::sscanf_int;

        assert_eq!(sscanf_int(Some("0x10")), Some(16));
        assert_eq!(sscanf_int(Some("-0x10")), Some(-16));
        assert_eq!(sscanf_int(Some("010")), Some(8));
        // Octal breaks at '9'; "0x" without a hex digit scans the bare 0.
        assert_eq!(sscanf_int(Some("09")), Some(0));
        assert_eq!(sscanf_int(Some("0x")), Some(0));
        assert_eq!(sscanf_int(Some("+5")), Some(5));
        assert_eq!(sscanf_int(Some("x10")), None);
        assert_eq!(sscanf_int(Some("(null)")), None);
        assert_eq!(sscanf_int(Some("")), None);
        // Still a prefix parse: the scan ends at the first non-digit.
        assert_eq!(sscanf_int(Some("34)")), Some(34));
        // G4: the INT_MIN edge is a signed clamp after magnitude
        // accumulation, exactly like `atoi` (defined C on LP64).
        assert_eq!(sscanf_int(Some("-2147483648")), Some(i32::MIN));
        assert_eq!(sscanf_int(Some("-9999999999")), Some(i32::MIN));
        assert_eq!(sscanf_int(Some("9999999999")), Some(i32::MAX));
    }

    #[test]
    fn int_min_round_trips_through_the_tolerant_atoi()
    {
        // F5: the magnitude no longer saturates before negation, so
        // atoi("-2147483648") lands on i32::MIN exactly; positive overflow
        // clamps at i32::MAX where C is UB.
        let doc = parse("Frame 0\nDuration = -2147483648\nNext frame = 9999999999\n");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                assert_eq!(f.duration, Some(i32::MIN));
                assert_eq!(f.next_frame, Some(i32::MAX));
            }
            other => panic!("expected frame, got {other:?}")
        }
        assert!(doc.diagnostics.is_empty());
    }

    #[test]
    fn cheat_ff_padding_truncates_before_the_length_check()
    {
        // M2 (boom d_deh.c:2060-2067, woof deh_cheat.c:68): classic
        // machine-saved patches pad cheat values to the original cheat's
        // length with 0xff, and the references stop the sequence there.
        // The lossy lexer expands each 0xff to a 3-byte U+FFFD -- without
        // the parser-side cut this fixture parsed to 65 bytes and tripped
        // the over-long Error.
        let mut patch = b"Cheat 0\nGod mode = iddqd".to_vec();
        patch.extend(std::iter::repeat_n(0xff, 20));
        patch.extend_from_slice(b"\n");

        let doc = parse_document("test.deh", &patch);
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);

        match doc.mutations.first().unwrap()
        {
            DehMutation::Cheat(c) =>
            {
                assert_eq!(
                    c.sequences,
                    vec![("God mode".to_string(), "iddqd".to_string())]
                );
            }
            other => panic!("expected cheat, got {other:?}")
        }
    }

    #[test]
    fn unknown_section_is_captured_raw()
    {
        let src = "Patch File for DeHackEd v3.0\n\n[UNKNOWN-FUTURE]\nSome = raw content\nMore stuff\n\nFrame 0\nDuration = 9\n";
        let doc = parse(src);

        assert!(doc.is_ok());
        match doc.mutations.get(1).unwrap()
        {
            DehMutation::Unknown(u) =>
            {
                assert_eq!(u.line, 3);
                assert_eq!(u.name, "[UNKNOWN-FUTURE]");
                assert_eq!(u.body.len(), 2);
                assert_eq!(u.body[0].number, 4);
                assert_eq!(u.body[0].text, "Some = raw content");
                assert_eq!(u.body[1].number, 5);
                assert_eq!(u.body[1].text, "More stuff");
            }
            other => panic!("expected unknown, got {other:?}")
        }

        // The blank line ends the unknown section; parsing resumes.
        match doc.mutations.get(2).unwrap()
        {
            DehMutation::Frame(f) => assert_eq!(f.duration, Some(9)),
            other => panic!("expected frame, got {other:?}")
        }

        assert_eq!(doc.diagnostics[0].line, 3);
    }

    #[test]
    fn codeptr_frame_form_parses_and_validates()
    {
        let src = "[CODEPTR]\nFRAME 34 = FirePistol\nframe 35 = (NULL)\nSTATE 3 = Foo\nFRAME x = Foo\n";
        let doc = parse(src);

        match doc.mutations.first().unwrap()
        {
            DehMutation::BexCodepointers(c) =>
            {
                assert_eq!(c.entries.len(), 2);
                assert_eq!(c.entries[0].frame, 34);
                assert_eq!(c.entries[0].mnemonic, "FirePistol");
                // Case-insensitive FRAME keyword, case-preserving value.
                assert_eq!(c.entries[1].frame, 35);
                assert_eq!(c.entries[1].mnemonic, "(NULL)");
            }
            other => panic!("expected codepointers, got {other:?}")
        }

        // The two malformed lines warn and are skipped.
        assert_eq!(doc.diagnostics.len(), 2);
        assert_eq!(doc.diagnostics[0].line, 4);
        assert_eq!(doc.diagnostics[1].line, 5);
    }

    #[test]
    fn text_runs_count_crlf_as_one_character()
    {
        let doc = parse("Text 7 8\r\nZombie\r\nShambler\r\nafter\n");
        match doc.mutations.first().unwrap()
        {
            DehMutation::Text(t) =>
            {
                assert_eq!(t.from, "Zombie\n");
                assert_eq!(t.to, "Shambler");
                assert!(!t.truncated);
            }
            other => panic!("expected text, got {other:?}")
        }

        // The run leaves the reader mid-line; the remainder of the
        // Shambler line is the swallowed section (ended by its own LF),
        // and the next line resumes as an unknown section capture.
        match doc.mutations.get(1)
        {
            Some(DehMutation::Unknown(u)) => assert_eq!(u.name, "after"),
            other => panic!("expected swallow capture, got {other:?}")
        }
    }

    #[test]
    fn missing_signature_still_parses()
    {
        // A missing signature is non-fatal (deh_main.c:275-279): the line
        // is reprocessed as a potential section start.
        let doc = parse("Ammo 0\nMax ammo = 200\n");
        assert!(doc.is_ok());
        assert!(matches!(doc.mutations.first().unwrap(), DehMutation::Ammo(_)));
    }

    #[test]
    fn lowercase_signature_matches_case_insensitively()
    {
        let doc = parse("patch file for dehacked v2.3\n");
        assert!(matches!(doc.mutations.first().unwrap(), DehMutation::Header(_)));
    }

    #[test]
    fn failed_section_start_swallows_until_blank_line()
    {
        let src = "Frame abc\nDuration = 2\n\nFrame 1\nDuration = 3\n";
        let doc = parse(src);

        assert_eq!(doc.diagnostics[0].line, 1);
        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                assert_eq!(f.index, 1);
                assert_eq!(f.duration, Some(3));
            }
            other => panic!("expected frame, got {other:?}")
        }
    }

    #[test]
    fn comments_do_not_end_sections_and_blank_lines_do()
    {
        let src = "Ammo 0\n# a comment inside the section\nPer ammo = 10\n\nMax ammo = 200\n";
        let doc = parse(src);

        // The blank line closed the Ammo section, so the trailing
        // assignment starts (and fails to open) a new section.
        assert_eq!(doc.diagnostics[0].line, 5);
        match doc.mutations.first().unwrap()
        {
            DehMutation::Ammo(a) => assert_eq!(a.per_ammo, Some(10)),
            other => panic!("expected ammo, got {other:?}")
        }
    }

    #[test]
    fn strings_section_uses_extended_lexing()
    {
        let src = "[STRINGS]\nQUITMSG = quit?\\n\\nsure\nLONGMSG = a very \\\n    long message\n";
        let doc = parse(src);

        match doc.mutations.first().unwrap()
        {
            DehMutation::BexStrings(s) =>
            {
                assert_eq!(s.entries.len(), 2);
                assert_eq!(s.entries[0].value, "quit?\n\nsure");
                // The blank before the backslash is kept; the
                // continuation's indentation is dropped.
                assert_eq!(s.entries[1].value, "a very long message");
            }
            other => panic!("expected strings, got {other:?}")
        }
    }

    #[test]
    fn pars_accepts_both_forms_and_rejects_garbage()
    {
        let doc = parse("[PARS]\npar 2 7 150\npar 14 230\npar bogus\n");
        match doc.mutations.first().unwrap()
        {
            DehMutation::BexPars(p) =>
            {
                assert_eq!(p.entries.len(), 2);
                assert_eq!(p.entries[0].episode, Some(2));
                assert_eq!(p.entries[0].map, 7);
                assert_eq!(p.entries[1].episode, None);
                assert_eq!(p.entries[1].map, 14);
                assert_eq!(p.entries[1].partime, 230);
            }
            other => panic!("expected pars, got {other:?}")
        }
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].line, 4);
    }

    #[test]
    fn include_directive_is_recorded()
    {
        let doc = parse("INCLUDE NOTEXT extra.deh\nINCLUDE plain.bex\nINCLUDE\n");
        assert_eq!(doc.mutations.len(), 2);

        match &doc.mutations[0]
        {
            DehMutation::BexInclude(i) =>
            {
                assert_eq!(i.line, 1);
                assert!(i.notext);
                assert_eq!(i.file, "extra.deh");
            }
            other => panic!("expected include, got {other:?}")
        }
        match &doc.mutations[1]
        {
            DehMutation::BexInclude(i) =>
            {
                assert!(!i.notext);
                assert_eq!(i.file, "plain.bex");
            }
            other => panic!("expected include, got {other:?}")
        }
        // The file-less include warns and swallows.
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].line, 3);
    }

    #[test]
    fn sprite_section_is_known_but_captured_raw()
    {
        let src = "Sprite 7\nOffset = 1\n\nAmmo 0\nMax ammo = 10\n";
        let doc = parse(src);

        match doc.mutations.first().unwrap()
        {
            DehMutation::Unknown(u) =>
            {
                assert_eq!(u.name, "Sprite");
                assert_eq!(u.body.len(), 1);
            }
            other => panic!("expected raw sprite, got {other:?}")
        }
        assert!(matches!(doc.mutations.get(1).unwrap(), DehMutation::Ammo(_)));
    }

    #[test]
    fn thing_numbering_stays_file_verbatim()
    {
        // "dehacked files are indexed from 1" (deh_thing.c:233-234); the
        // IR keeps the file index, the applier applies the offset.
        let doc = parse("Thing 1 (Zombie Man)\nID # = 3004\n");
        match doc.mutations.first().unwrap()
        {
            DehMutation::Thing(t) => assert_eq!(t.index, 1),
            other => panic!("expected thing, got {other:?}")
        }
    }

    #[test]
    fn thing_zero_contract_belongs_to_the_applier()
    {
        // T4 contract (woof deh_thing.c:228-239): the reference decrements
        // FIRST ("indexed from 1") and rejects the post-decrement
        // negative, so file index 0 never reaches the engine there. The
        // parser only rejects syntactic negatives; the applier owns both
        // the -1 offset and the "Thing 0" rejection.
        let doc = parse("Thing 0 (Phantom)\nID # = 1\n");
        assert!(doc.is_ok());
        match doc.mutations.first().unwrap()
        {
            DehMutation::Thing(t) => assert_eq!(t.index, 0),
            other => panic!("expected thing, got {other:?}")
        }
    }

    #[test]
    fn stray_line_after_bex_blank_captures_raw_instead_of_retry()
    {
        // T1 review pin: the crispy prev_section retry
        // (deh_main.c:319-328) is not modeled. A body line arriving after
        // the blank that closed a BEX section opens an unknown section --
        // the lossless superset of feeding it back to the old parser.
        let doc = parse("[STRINGS]\nA = b\n\nstray line\nmore raw\n\nAmmo 0\nMax ammo = 1\n");
        assert_eq!(doc.mutations.len(), 3);

        match doc.mutations.get(1).unwrap()
        {
            DehMutation::Unknown(u) =>
            {
                assert_eq!(u.line, 4);
                assert_eq!(u.name, "stray");
                assert_eq!(u.body.len(), 1);
                assert_eq!(u.body[0].number, 5);
                assert_eq!(u.body[0].text, "more raw");
            }
            other => panic!("expected raw capture, got {other:?}")
        }
        assert!(matches!(doc.mutations.get(2).unwrap(), DehMutation::Ammo(_)));
    }

    #[test]
    fn eternity_bex_sections_capture_raw()
    {
        // F6: woof's Eternity BEX set ([HELPER]/[MUSIC]/[SOUNDS]/[SPRITES],
        // deh_main.c:52-56) sits outside the vanilla-first accept set;
        // raw capture + warning keeps it lossless until F3-C decides on
        // typed variants.
        let doc = parse("[HELPER]\ndog = 1\n\n[MUSIC]\nmusic = 1\n");
        assert!(doc.is_ok());
        assert_eq!(doc.mutations.len(), 2);
        assert!(matches!(doc.mutations[0], DehMutation::Unknown(_)));
        assert!(matches!(doc.mutations[1], DehMutation::Unknown(_)));
        assert_eq!(doc.diagnostics.len(), 2);
        assert_eq!(doc.diagnostics[0].line, 1);
        assert_eq!(doc.diagnostics[1].line, 4);
    }

    #[test]
    fn last_section_flushes_at_eof_without_trailing_blank()
    {
        let doc = parse("Ammo 0\nPer ammo = 10");
        assert!(matches!(doc.mutations.first().unwrap(), DehMutation::Ammo(_)));
        assert!(doc.is_ok());
    }

    // -------------------------------------------------------------------
    // The mbf21 extension keys (F3-C C2).
    //
    // The fixture shapes are the mbf21 spec's own dehacked examples
    // (`reference/mbf21/docs/spec.md:77-108`, `:155`, `:208`, `:217`)
    // against the dsda key tables (`d_deh.c:1141-1147`, `:1319-1327`,
    // `:1357-1358`).

    /// The mbf21 Thing example block: the spec's Imp/Baron groups
    /// (spec.md:77-81) plus every new Thing key, one of them in the
    /// numeric `MBF21 Bits` form.
    const MBF21_THING_FIXTURE: &str = "\
Thing 12 (Imp)
ID # = 3001
Projectile group = -1
Splash group = 0
Infighting group = 4
MBF21 Bits = LOGRAV+DMGIGNORED+MAP07BOSS1
Rip sound = 3
Fast speed = 16
Melee range = 65536

Thing 17 (Baron)
MBF21 Bits = 9
";

    #[test]
    fn mbf21_thing_keys_parse_typed_with_no_raw_capture()
    {
        let doc = parse(MBF21_THING_FIXTURE);
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);
        assert_eq!(doc.mutations.len(), 2);

        // The DSDHacked-additive contract, half one: every mbf21 key
        // lands in its typed slot -- nothing falls into the raw captures
        // (no Unknown mutation, no unknown_keys field).
        match doc.mutations.first().unwrap()
        {
            DehMutation::Thing(t) =>
            {
                assert_eq!(t.index, 12);
                assert_eq!(t.id, Some(3001));
                assert_eq!(t.projectile_group, Some(-1));
                assert_eq!(t.splash_group, Some(0));
                assert_eq!(t.infighting_group, Some(4));
                assert_eq!(t.mbf21_bits, None);
                assert_eq!(
                    t.mbf21_bits_mnemonics.as_deref(),
                    Some("LOGRAV+DMGIGNORED+MAP07BOSS1")
                );
                assert_eq!(t.rip_sound, Some(3));
                assert_eq!(t.fast_speed, Some(16));
                assert_eq!(t.melee_range, Some(65536));
                assert!(t.unknown_keys.is_empty());
            }
            other => panic!("expected thing, got {other:?}")
        }

        // The numeric `MBF21 Bits` form takes the plain slot (the
        // reference's bGetData==1 arm); the raw value rides to the
        // applier's bit-position decode.
        match doc.mutations.get(1).unwrap()
        {
            DehMutation::Thing(t) =>
            {
                assert_eq!(t.index, 17);
                assert_eq!(t.mbf21_bits, Some(9));
                assert_eq!(t.mbf21_bits_mnemonics, None);
            }
            other => panic!("expected second thing, got {other:?}")
        }

        // The mnemonic form warns once per use, exactly like the vanilla
        // `Bits` mnemonic arm (additive visibility over the reference's
        // silent deh_GetData==2 path) -- and never threatens loadability.
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].severity, DehSeverity::Warning);
        assert_eq!(doc.diagnostics[0].line, 6);
        assert!(doc.diagnostics[0].message.contains("MBF21 Bits"));
    }

    #[test]
    fn mbf21_frame_args_and_bits_parse_typed()
    {
        let doc = parse("Frame 6\nArgs1 = 12\nArgs8 = -45\nMBF21 Bits = SKILL5FAST\n");
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);

        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) =>
            {
                assert_eq!(f.index, 6);
                let mut args = [None; 8];
                args[0] = Some(12);
                args[7] = Some(-45);
                assert_eq!(f.args, args);
                assert_eq!(f.mbf21_bits, None);
                assert_eq!(f.mbf21_bits_mnemonics.as_deref(), Some("SKILL5FAST"));
                assert!(f.unknown_keys.is_empty());
            }
            other => panic!("expected frame, got {other:?}")
        }

        // The numeric state-flag form.
        let doc = parse("Frame 6\nMBF21 Bits = 1\n");
        match doc.mutations.first().unwrap()
        {
            DehMutation::Frame(f) => assert_eq!(f.mbf21_bits, Some(1)),
            other => panic!("expected frame, got {other:?}")
        }
        assert!(doc.is_ok());
    }

    #[test]
    fn mbf21_weapon_keys_parse_typed()
    {
        let doc = parse("Weapon 6\nAmmo per shot = 40\nMBF21 Bits = SILENT+NOAUTOFIRE\n");
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);

        match doc.mutations.first().unwrap()
        {
            DehMutation::Weapon(w) =>
            {
                assert_eq!(w.index, 6);
                assert_eq!(w.ammopershot, Some(40));
                assert_eq!(w.mbf21_bits, None);
                assert_eq!(w.mbf21_bits_mnemonics.as_deref(), Some("SILENT+NOAUTOFIRE"));
                assert!(w.unknown_keys.is_empty());
            }
            other => panic!("expected weapon, got {other:?}")
        }

        // The numeric weapon-flag form.
        let doc = parse("Weapon 0\nMBF21 Bits = 56\n");
        match doc.mutations.first().unwrap()
        {
            DehMutation::Weapon(w) => assert_eq!(w.mbf21_bits, Some(56)),
            other => panic!("expected weapon, got {other:?}")
        }
        assert!(doc.is_ok());
    }

    #[test]
    fn mbf21_malformed_values_keep_the_tolerant_zero_and_warn()
    {
        // The standing atoi-tolerance convention extends to the new keys:
        // the value lands (0), the Warning names the key.
        let doc = parse("Thing 1 (Imp)\nMelee range = ten\nInfighting group = 2\n");
        assert!(doc.is_ok());

        match doc.mutations.first().unwrap()
        {
            DehMutation::Thing(t) =>
            {
                assert_eq!(t.melee_range, Some(0));
                assert_eq!(t.infighting_group, Some(2));
            }
            other => panic!("expected thing, got {other:?}")
        }
        assert_eq!(doc.diagnostics.len(), 1);
        assert_eq!(doc.diagnostics[0].severity, DehSeverity::Warning);
        assert_eq!(doc.diagnostics[0].line, 2);
    }
}

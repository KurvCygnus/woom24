//! The typed DeHacked mutation IR: one `DehMutation` variant per classic
//! patch section, payload fields typed per the reference parsers'
//! interpretation, plus the raw captures that keep forward compatibility
//! lossless (unknown sections and unmodeled keys inside known sections are
//! preserved, never silently dropped).
//!
//! ## Shape decision (F3-A spec, decision 1)
//!
//! Strongly-typed per-section enum: `super::parser` produces this IR, the
//! F3-A applier matches variants and writes the engine's seeded statics,
//! and the applier does zero string interpretation. DSDHacked-readiness is
//! structural: mbf21/ID24 sections land as NEW variants, their keys as NEW
//! payload fields, both additively. `DehMutation::Unknown` and
//! `DehField` (unknown keys) carry anything the vanilla-first IR does not
//! model yet, so a newer patch round-trips without data loss.
//!
//! ## Reference authority
//!
//! Section and key sets follow the woof reference parser's accepted set
//! (`reference/woof/src/deh_*.c`), cross-checked against boom
//! (`reference/boom/src/d_deh.c:929-943` block table) and the
//! chocolate-doom vanilla checklist; `super::mod` carries the full
//! file:line citation table. Indexes (`DehThing::index`,
//! `DehFrame::index`, ...) are stored **file-verbatim**; the vanilla
//! thing-numbering offset ("dehacked files are indexed from 1",
//! `deh_thing.c:233-234`) and range validation belong to the applier.
//!
//! ## The mbf21 extension surface (F3-C C2)
//!
//! mbf21 defines NO new patch sections: the surface is new keys inside
//! the existing `Thing` / `Frame` / `Weapon` blocks (the dsda field
//! tables, `reference/dsda-doom/prboom2/src/d_deh.c:1141-1147`,
//! `:1319-1327`, `:1357-1358`) plus 28 new `[CODEPTR]` mnemonics
//! (`:1514-1542`, resolved applier-side) and the `BFG Cells/Shot` misc
//! alias (`:2803-2807`). Per the DSDHacked-additive contract the vanilla
//! payloads above are untouched; the new keys are NEW payload fields.
//! Two fields need the raw-vs-decoded split the vanilla `Bits` pair
//! pioneered: a `MBF21 Bits` value that parses as a number is the
//! reference's bit-position encoding (`deh_translate_bits`,
//! `d_deh.c:1169-1183`) and lands in the plain slot; a non-numeric value
//! is the `+`/`,`/`|`/space-separated mnemonic list
//! (`deh_stringToFlags`, `d_deh.c:1556-1575`) and lands in the
//! `_mnemonics` slot for the applier's decoder. The thing group values
//! are stored **patch-verbatim**: the reference's engine-side offsets
//! (`+ IG_END` / `PG_END` / `SG_END`, `d_deh.c:1997-2021`) are semantic
//! and decode applier-side, exactly like `DehMisc::monsters_infight`.

/// A parse-time problem with its source position. Warnings mirror the
/// reference parser's `DEH_Warning` (keep parsing, keep the data) plus
/// additive visibility over behavior the references apply silently
/// (malformed ints, truncated `[TEXT]` runs); errors mark the reference's
/// `DEH_Error` paths (the over-long cheat sequence) where the patch
/// cannot be applied exactly as written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehDiagnostic
{
    pub severity: DehSeverity,
    pub line: u32,
    pub column: u32,
    pub message: String
}

/// Severity of a [`DehDiagnostic`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DehSeverity
{
    /// The reference warns and continues (`DEH_Warning`), or the finding
    /// is additive visibility over a condition the references apply
    /// silently; the IR captures whatever could be salvaged.
    Warning,
    /// The reference reports at error level (`DEH_Error`, which woof
    /// merely prints, `deh_io.h:36`); the IR keeps the partial data and
    /// the caller decides.
    Error
}

/// A `key = value` line that the vanilla-first IR does not model: raw
/// capture, reported, never dropped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehField
{
    pub line: u32,
    pub key: String,
    pub value: String
}

/// One raw body line of an unknown/unsupported section.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehRawLine
{
    pub number: u32,
    pub text: String
}

/// The `Patch File for DeHackEd vN.N` header line (`deh_main.c:40-45`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehHeader
{
    pub line: u32,
    /// The exact signature line as written.
    pub signature: String,
    /// Which of the two known signatures matched, if either.
    pub version: Option<DehVersion>
}

/// The known DeHackEd patch-format signatures (`deh_main.c:40-45`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DehVersion
{
    V23,
    V30
}

/// `Ammo <n>` block: ammo pool sizes (`deh_ammo.c:94-105`, keys per boom
/// `d_deh.c:1089-1093`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehAmmo
{
    pub line: u32,
    /// The `Ammo <n>` index, file-verbatim.
    pub index: u32,
    pub max_ammo: Option<i32>,
    pub per_ammo: Option<i32>,
    pub unknown_keys: Vec<DehField>
}

/// `Cheat <0>` block: cheat sequence replacements
/// (`deh_cheat.c:48-92`). Values are strings; sequence-length capping and
/// the name lookup against the engine cheat table happen applier-side.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehCheat
{
    pub line: u32,
    /// `(cheat name, sequence)` pairs in file order.
    pub sequences: Vec<(String, String)>
}

/// `Frame <n>` block: one `state_t` mutation
/// (`deh_frame.c:72-95` key set; boom `d_deh.c:1038-1048`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehFrame
{
    pub line: u32,
    /// The `Frame <n>` index, file-verbatim (0-based state index).
    pub index: u32,
    pub sprite_number: Option<i32>,
    pub sprite_subnumber: Option<i32>,
    pub duration: Option<i32>,
    pub next_frame: Option<i32>,
    /// `Codep frame`: the action-pointer index. Vanilla patches carry it
    /// here and in `Pointer` blocks; resolution against the pointer table
    /// is applier-side.
    pub codep_frame: Option<i32>,
    /// `Unknown 1` / `Unknown 2` (`misc1` / `misc2`).
    pub unknown1: Option<i32>,
    pub unknown2: Option<i32>,
    /// mbf21 `Args1..Args8` (`state_t::args[0..7]`), file-verbatim
    /// integers (`d_deh.c:1319-1326`, parse `:2229-2276`). Presence marks
    /// the reference's `defined_codeptr_args` bit: the post-parse pass
    /// default-fills only the args the patch never set
    /// (`d_deh.c:3440-3443`). The engine slot is `statearg_t` = `long
    /// long` (`info.h:5755`); the deh value is int-width and the applier
    /// sign-extends, so the IR keeps the parsed i32.
    pub args: [Option<i32>; 8],
    /// mbf21 `MBF21 Bits` (`state_t::flags`) as the numeric bit-position
    /// encoding when the value was numeric (`d_deh.c:2277-2301`); the
    /// only defined flag is `STATEF_SKILL5FAST` (`info.h:5769`).
    pub mbf21_bits: Option<i32>,
    /// mbf21 `MBF21 Bits` as written when the value was NOT numeric: the
    /// mnemonic list decodes against the `deh_stateflags_mbf21` table
    /// (`d_deh.c:1330-1333`, `:2285-2298`) applier-side.
    pub mbf21_bits_mnemonics: Option<String>,
    pub unknown_keys: Vec<DehField>
}

/// `Misc` block: the gameplay globals
/// (`deh_misc.c:129-166` key table).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehMisc
{
    pub line: u32,
    pub initial_health: Option<i32>,
    pub initial_bullets: Option<i32>,
    pub max_health: Option<i32>,
    pub max_armor: Option<i32>,
    pub green_armor_class: Option<i32>,
    pub blue_armor_class: Option<i32>,
    pub max_soulsphere: Option<i32>,
    pub soulsphere_health: Option<i32>,
    pub megasphere_health: Option<i32>,
    pub god_mode_health: Option<i32>,
    pub idfa_armor: Option<i32>,
    pub idfa_armor_class: Option<i32>,
    pub idkfa_armor: Option<i32>,
    pub idkfa_armor_class: Option<i32>,
    pub bfg_cells_per_shot: Option<i32>,
    /// `Monsters Infight`: the RAW patch value (202 = off, 221 = on).
    /// The reference maps the two magic values at parse time
    /// (`deh_misc.c:184-201`); the mapping is semantic, so the IR stores
    /// the raw integer and the applier decodes it.
    pub monsters_infight: Option<i32>,
    pub unknown_keys: Vec<DehField>
}

/// `Pointer <n> (Frame <m>)` block: action-pointer swap
/// (`deh_pointer.c:29-51` header, `:71-91` body).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehPointer
{
    pub line: u32,
    /// The `Pointer <n>` ordinal, file-verbatim (informational).
    pub index: u32,
    /// The `(Frame <m>)` target state index.
    pub frame: u32,
    /// `Codep frame`: the index into the original action-pointer table.
    pub codep_frame: Option<i32>,
    pub unknown_keys: Vec<DehField>
}

/// `Sound <n>` block: `sfxinfo_t` fields the reference supports
/// (`deh_sound.c:37-49`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehSound
{
    pub line: u32,
    /// The `Sound <n>` index, file-verbatim.
    pub index: u32,
    /// `Zero/One` (`singularity`).
    pub zero_one: Option<i32>,
    /// `Value` (`priority`).
    pub value: Option<i32>,
    /// `Link` (Woof extension, `deh_sound.c:48`).
    pub link: Option<i32>,
    /// The known-unsupported keys (`Offset`, `Zero 1`..`Zero 4`,
    /// `Neg. One 1`/`Neg. One 2`, boom `d_deh.c:1059-1070`) and anything
    /// else.
    pub unknown_keys: Vec<DehField>
}

/// `Text <from_len> <to_len>` block: the counted string-replacement run
/// (`deh_text.c:124-171`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehText
{
    pub line: u32,
    /// The `from` run's declared character count.
    pub from_len: u32,
    /// The `to` run's declared character count.
    pub to_len: u32,
    /// The replacement source. Counted-run semantics: exactly `from_len`
    /// normalized characters (CRLF = one LF), spanning line boundaries --
    /// the classic convention counts the `from` string's trailing newline
    /// in `from_len`.
    pub from: String,
    /// The replacement target, `to_len` normalized characters.
    pub to: String,
    /// True when the input ended inside a run. The capture is the
    /// boom-shaped clean short read -- read until EOF, NUL-terminated, no
    /// padding (`d_deh.c:2201`); woof and chocolate instead pad the short
    /// tail with `0xFF` bytes, which is named but not ours (practically
    /// equivalent: a replacement containing `0xFF` can never match a real
    /// game string). Never a rejection; a Warning diagnostic accompanies
    /// the mutation.
    pub truncated: bool
}

/// `Thing <n> (name)` block: one `mobjinfo_t` mutation
/// (`deh_thing.c:109-175` key set; boom `d_deh.c:956-983`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehThing
{
    pub line: u32,
    /// The `Thing <n>` index, file-verbatim -- patches number things from
    /// 1; the applier applies the offset.
    pub index: u32,
    /// `ID #` (`doomednum`).
    pub id: Option<i32>,
    /// `Initial frame` (`spawnstate`).
    pub initial_frame: Option<i32>,
    /// `Hit points` (`spawnhealth`).
    pub hit_points: Option<i32>,
    /// `First moving frame` (`seestate`).
    pub first_moving_frame: Option<i32>,
    /// `Alert sound` (`seesound`).
    pub alert_sound: Option<i32>,
    /// `Reaction time` (`reactiontime`).
    pub reaction_time: Option<i32>,
    /// `Attack sound` (`attacksound`).
    pub attack_sound: Option<i32>,
    /// `Injury frame` (`painstate`).
    pub injury_frame: Option<i32>,
    /// `Pain chance` (`painchance`).
    pub pain_chance: Option<i32>,
    /// `Pain sound` (`painsound`).
    pub pain_sound: Option<i32>,
    /// `Close attack frame` (`meleestate`).
    pub close_attack_frame: Option<i32>,
    /// `Far attack frame` (`missilestate`).
    pub far_attack_frame: Option<i32>,
    /// `Death frame` (`deathstate`).
    pub death_frame: Option<i32>,
    /// `Exploding frame` (`xdeathstate`).
    pub exploding_frame: Option<i32>,
    /// `Death sound` (`deathsound`).
    pub death_sound: Option<i32>,
    /// `Speed`.
    pub speed: Option<i32>,
    /// `Width` (`radius`).
    pub width: Option<i32>,
    /// `Height`.
    pub height: Option<i32>,
    /// `Mass`.
    pub mass: Option<i32>,
    /// `Missile damage` (`damage`).
    pub missile_damage: Option<i32>,
    /// `Action sound` (`activesound`).
    pub action_sound: Option<i32>,
    /// `Bits` (`flags`) as a plain integer, when the value was numeric.
    pub bits: Option<i32>,
    /// `Bits` as written when the value was NOT numeric: boom decodes the
    /// `+`-separated flag-mnemonic list at apply time (`d_deh.c:1560-1590`,
    /// the `value==0` arm), so the raw string is carried here for the
    /// applier's decoder.
    pub bits_mnemonics: Option<String>,
    /// `Respawn frame` (`raisestate`).
    pub respawn_frame: Option<i32>,
    /// mbf21 `Infighting group`: the RAW patch value; the applier applies
    /// the reference's `>= 0` validation (a hard error, dsda
    /// `d_deh.c:1997-2005`) and the `+ IG_END` engine offset.
    pub infighting_group: Option<i32>,
    /// mbf21 `Projectile group`: the RAW patch value; negative means
    /// `PG_GROUPLESS`, anything else gains the `+ PG_END` offset (dsda
    /// `d_deh.c:2006-2012`).
    pub projectile_group: Option<i32>,
    /// mbf21 `Splash group`: the RAW patch value; the applier applies the
    /// reference's `>= 0` validation (a hard error, dsda
    /// `d_deh.c:2013-2021`) and the `+ SG_END` engine offset.
    pub splash_group: Option<i32>,
    /// mbf21 `MBF21 Bits` (`flags2`, the 19 `MF2_*` bits) as the
    /// reference's numeric bit-position encoding when the value was
    /// numeric (`deh_translate_bits`, `d_deh.c:2098-2108`). The engine
    /// field is `u64` (`info.h:6576`), hence the i64 slot.
    pub mbf21_bits: Option<i64>,
    /// mbf21 `MBF21 Bits` as written when the value was NOT numeric: the
    /// mnemonic list decodes against the `deh_mobjflags_mbf21` table
    /// (`d_deh.c:1266-1287`, `:2105`) applier-side.
    pub mbf21_bits_mnemonics: Option<String>,
    /// mbf21 `Rip sound` (`ripsound`): the sound a RIP projectile plays
    /// ripping through a target (`d_deh.c:2022`, spec.md:133-136).
    pub rip_sound: Option<i32>,
    /// mbf21 `Fast speed` (`altspeed`): the nightmare/-fast speed; the
    /// vanilla-neutral default is `NO_ALTSPEED` = -1 (dsda
    /// `mobjinfo.c:41`, spec.md:138-141).
    pub fast_speed: Option<i32>,
    /// mbf21 `Melee range` (`meleerange`), fixed-point like `Radius`
    /// (`d_deh.c:2024`, spec.md:143-148).
    pub melee_range: Option<i32>,
    pub unknown_keys: Vec<DehField>
}

/// `Weapon <n>` block: one `weaponinfo_t` mutation
/// (`deh_weapon.c:39-62`; boom `d_deh.c:1099-1107`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehWeapon
{
    pub line: u32,
    /// The `Weapon <n>` index, file-verbatim.
    pub index: u32,
    /// `Ammo type`.
    pub ammo_type: Option<i32>,
    /// `Deselect frame` (`upstate`).
    pub deselect_frame: Option<i32>,
    /// `Select frame` (`downstate`).
    pub select_frame: Option<i32>,
    /// `Bobbing frame` (`readystate`).
    pub bobbing_frame: Option<i32>,
    /// `Shooting frame` (`atkstate`).
    pub shooting_frame: Option<i32>,
    /// `Firing frame` (`flashstate`).
    pub firing_frame: Option<i32>,
    /// mbf21 `Ammo per shot` (`ammopershot`): fire feasibility, refire
    /// and native subtract read it only when the weapon's
    /// `WIF_ENABLEAPS` intflag is set, which the applier raises on this
    /// key (`d_deh.c:2527-2531`, `d_items.h:43`; spec.md:190-201). The
    /// engine default row carries the spec-default values UNSET
    /// (`intflags` 0).
    pub ammopershot: Option<i32>,
    /// mbf21 `MBF21 Bits` (the 6 `WPF_*` weapon flags) as the numeric
    /// bit-position encoding when the value was numeric
    /// (`d_deh.c:2532-2556`).
    pub mbf21_bits: Option<i32>,
    /// mbf21 `MBF21 Bits` as written when the value was NOT numeric: the
    /// mnemonic list decodes against the `deh_weaponflags_mbf21` table
    /// (`d_deh.c:1289-1297`, `:2540-2553`) applier-side.
    pub mbf21_bits_mnemonics: Option<String>,
    pub unknown_keys: Vec<DehField>
}

/// `[CODEPTR]` BEX section: `FRAME <n> = <mnemonic>` entries
/// (`deh_bex_pointers.c:351-392`). Mnemonic validity is checked
/// applier-side against the action-pointer name table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehBexCodepointers
{
    pub line: u32,
    pub entries: Vec<DehCodepointerEntry>
}

/// One `FRAME <n> = <mnemonic>` line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehCodepointerEntry
{
    pub line: u32,
    pub frame: i32,
    /// The mnemonic as written (`"(NULL)"` and `"NULL"` included).
    pub mnemonic: String
}

/// `INCLUDE` / `INCLUDE NOTEXT <file>` BEX directive
/// (`deh_bex_includes.c:48-52`). File resolution and the lump/nesting
/// restrictions are applier-side (T4); the IR records the directive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehBexInclude
{
    pub line: u32,
    /// The `NOTEXT` modifier: skip `[TEXT]` blocks in the included file
    /// (`deh_text.c:121-122`).
    pub notext: bool,
    pub file: String
}

/// `[STRINGS]` BEX section: `<mnemonic> = <value>` entries
/// (`deh_bex_strings.c:557-582`); the only section with the lexer's
/// extended (backslash) mode.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehBexStrings
{
    pub line: u32,
    pub entries: Vec<DehStringEntry>
}

/// One `[STRINGS]` assignment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehStringEntry
{
    pub line: u32,
    pub key: String,
    pub value: String
}

/// `[PARS]` BEX section: `par <episode> <map> <partime>` /
/// `par <map> <partime>` lines (`deh_bex_partimes.c:57-94`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehBexPars
{
    pub line: u32,
    pub entries: Vec<DehParEntry>
}

/// One `par` line. Range validation (episode 1..=6, map bounds) is
/// applier-side, mirroring the reference's post-parse checks.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehParEntry
{
    pub line: u32,
    /// `Some` for the episode form (`par E M T`), `None` for the
    /// commercial-map form (`par M T`).
    pub episode: Option<i32>,
    pub map: i32,
    pub partime: i32
}

/// A section the vanilla-first IR does not model -- either fully unknown
/// (forward compatibility: mbf21/ID24 patches capture raw) or known but
/// unsupported (`Sprite`, boom `d_deh.c:1900-1929`). Never silently
/// dropped; the parser emits a Warning naming it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehUnknown
{
    /// The section-header line.
    pub line: u32,
    /// The section's leading token as written (e.g. `[UNKNOWN-FUTURE]`).
    pub name: String,
    /// The body lines up to (not including) the terminating blank line.
    pub body: Vec<DehRawLine>
}

/// One parsed mutation: one patch section (plus the header line).
///
/// DSDHacked-ready per the F3-A spec decision 2: mbf21/ID24 sections
/// extend this enum additively as new variants; new keys extend the
/// payload structs (with unknown keys meanwhile landing in each payload's
/// `unknown_keys` capture).
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DehMutation
{
    Header(DehHeader),
    Ammo(DehAmmo),
    Cheat(DehCheat),
    Frame(DehFrame),
    Misc(DehMisc),
    Pointer(DehPointer),
    Sound(DehSound),
    Text(DehText),
    Thing(DehThing),
    Weapon(DehWeapon),
    BexCodepointers(DehBexCodepointers),
    BexInclude(DehBexInclude),
    BexStrings(DehBexStrings),
    BexPars(DehBexPars),
    Unknown(DehUnknown)
}

impl DehMutation
{
    /// The source line the mutation's section starts on.
    pub fn line(&self) -> u32
    {
        match self
        {
            DehMutation::Header(m) => m.line,
            DehMutation::Ammo(m) => m.line,
            DehMutation::Cheat(m) => m.line,
            DehMutation::Frame(m) => m.line,
            DehMutation::Misc(m) => m.line,
            DehMutation::Pointer(m) => m.line,
            DehMutation::Sound(m) => m.line,
            DehMutation::Text(m) => m.line,
            DehMutation::Thing(m) => m.line,
            DehMutation::Weapon(m) => m.line,
            DehMutation::BexCodepointers(m) => m.line,
            DehMutation::BexInclude(m) => m.line,
            DehMutation::BexStrings(m) => m.line,
            DehMutation::BexPars(m) => m.line,
            DehMutation::Unknown(m) => m.line
        }
    }
}

/// The parse result for one patch file: the mutation stream in file order
/// plus every diagnostic. `source` names the payload for later
/// diagnostics (`-deh <file>` may load several).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehDocument
{
    pub source: String,
    pub mutations: Vec<DehMutation>,
    pub diagnostics: Vec<DehDiagnostic>
}

impl DehDocument
{
    /// True when no Error-severity diagnostic was emitted.
    ///
    /// Diagnostic metadata, NOT a load gate: no in-tree reference rejects
    /// a patch over any parse condition (woof's `DEH_Error` is an
    /// error-level print, `deh_io.h:36`; boom's deh reader has no
    /// `I_Error` path at all), so the T4 applier applies Warning AND
    /// Error documents and merely surfaces the diagnostics.
    pub fn is_ok(&self) -> bool
    {
        !self.diagnostics.iter().any(|d| d.severity == DehSeverity::Error)
    }
}

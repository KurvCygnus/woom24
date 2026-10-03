//! F3-A -- the DeHacked typed mutation pipeline: parse classic
//! `.deh`/`.bex` patches into a strongly-typed mutation IR so a later
//! stage can apply them to the engine's seeded statics, with the IR shaped
//! for additive MBF21/DSDHacked extension (new sections -> new variants,
//! new keys -> new payload fields, unknown sections -> raw capture).
//! Design spec: local working doc `docs/specs/2026-10-02-f3a-deh-pipeline.md`.
//!
//! ## Submodule responsibility
//!
//! - `lexer` -- the byte-level text reader: line splitting with
//!   line/column tracking, the `[STRINGS]` backslash-escape mode, and the
//!   `[TEXT]` counted character runs.
//! - `ir` -- `DehMutation` (one variant per section) with typed payload
//!   structs, `DehUnknown` raw capture, `DehDocument` root, and the
//!   diagnostic type.
//! - `parser` -- the section parser: signature check, section dispatch,
//!   per-section key tables, and the line-numbered diagnostics.
//! - `apply` -- the applier: matches `DehMutation` variants and writes
//!   the engine's seeded statics (`states`/`mobjinfo`/`weaponinfo`/
//!   `S_sfx`/ammo and par tables/cheat sequences/misc globals), plus the
//!   `-deh <file>` loader (multi-file, post-IWAD, INCLUDE + NOTEXT).
//! - `texttable` -- the runtime string table behind the tree's
//!   `deh_string()` / `DEH_String()` seams: patches install replacements
//!   keyed by the built-in literal, and without a table the seams stay
//!   byte-identical to identity. The applier is the only writer.
//!
//! The applier is wired into boot (`d_main` calls
//! `apply::load_from_command_line` right after the IWAD/PWAD load);
//! without `-deh` on the command line nothing in this module runs.
//!
//! ## Format authority (section + key tables)
//!
//! The classic DeHacked format has unbracketed vanilla section headers
//! (`Thing`, `Frame`, `Pointer`, `Sound`, `Ammo`, `Weapon`, `Sprite`,
//! `Cheat`, `Misc`, `Text`) plus Boom's bracketed BEX sections
//! (`[STRINGS]`, `[PARS]`, `[CODEPTR]`) and the unbracketed `INCLUDE`
//! directive -- NOT the bracketed-all-over naming some summaries use.
//! Every accepted section and key below cites its reference parser line;
//! all under `reference/` (read-only) unless noted:
//!
//! | Section | Header form | Keys (reference) |
//! |---|---|---|
//! | Thing | `Thing <n> (name)`, 1-based in file | 21 vanilla keys + `Bits`/`Respawn frame` (23 total) -- woof `deh_thing.c:109-175`, boom `d_deh.c:956-983`; index offset `deh_thing.c:233-234` |
//! | Frame | `Frame <n>` | `Sprite number`, `Sprite subnumber`, `Duration`, `Next frame`, `Codep frame`, `Unknown 1`, `Unknown 2` -- woof `deh_frame.c:72-95`, boom `d_deh.c:1038-1048` |
//! | Pointer | `Pointer <n> (Frame <m>)` | `Codep frame` -- woof `deh_pointer.c:29-91` |
//! | Sound | `Sound <n>` | `Zero/One`, `Value` (+ woof `Link`); `Offset`, `Zero 1..4`, `Neg. One 1..2` unsupported -- woof `deh_sound.c:37-49`, boom `d_deh.c:1059-1070` |
//! | Ammo | `Ammo <n>` | `Per ammo`, `Max ammo` -- woof `deh_ammo.c:94-105`, boom `d_deh.c:1089-1093` |
//! | Weapon | `Weapon <n>` | `Ammo type`, `Deselect frame`, `Select frame`, `Bobbing frame`, `Shooting frame`, `Firing frame` -- woof `deh_weapon.c:39-62`, boom `d_deh.c:1099-1107` |
//! | Cheat | `Cheat 0` | cheat names -> sequences -- woof `deh_cheat.c:43-92` |
//! | Misc | `Misc` (often `Misc 0`) | the 15 gameplay globals + `Monsters Infight` -- woof `deh_misc.c:129-166,184-201`, boom `d_deh.c:1120-1135` |
//! | Text | `Text <from_len> <to_len>` + counted runs | woof `deh_text.c:124-171` |
//! | Sprite | `Sprite <n>` | known-unsupported, raw capture -- boom `d_deh.c:1900-1929` |
//! | `[CODEPTR]` | `FRAME <n> = <mnemonic>` | woof `deh_bex_pointers.c:351-392` (mnemonic table `:43-163`, applier-side) |
//! | `[STRINGS]` | `<mnemonic> = <value>` (extended lexing) | woof `deh_bex_strings.c:557-582`; backslash rules `deh_io.c:264-335` + boom `docs/boomdeh.txt:355-360` |
//! | `[PARS]` | `par <e> <m> <t>` / `par <m> <t>` | woof `deh_bex_partimes.c:57-94` |
//! | `INCLUDE` | `INCLUDE [NOTEXT] <file>` | woof `deh_bex_includes.c:48-52` |
//!
//! Structural rules (comment/blank/assignment, signature, line routing)
//! live in `parser`'s module docs with their `deh_main.c` citations.

pub mod apply;
pub mod ir;
pub mod lexer;
pub mod parser;
pub mod texttable;

pub use apply::{apply_document, load_file, load_from_command_line};
pub use ir::{DehDiagnostic, DehDocument, DehMutation, DehSeverity};
pub use lexer::{DehLine, Lexer};
pub use parser::parse_document;

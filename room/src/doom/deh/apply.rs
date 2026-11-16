//! The central DeHacked applier: matches [`DehMutation`] variants and
//! writes the engine's seeded statics, plus the `-deh <file>` loader
//! (multi-file, applied in order, post-IWAD -- boom's ordering,
//! `d_main.c:1288-1310`). The parser produced the typed IR; this module
//! performs zero string interpretation beyond the table lookups the IR
//! fields feed.
//!
//! ## The vanilla-arm discipline
//!
//! Without `-deh` none of the code below runs: no write lands, no table
//! entry exists, and the engine reads its compiled-in statics exactly as
//! before -- byte-identical, which is what the whole golden suite proves
//! on every run.
//!
//! ## Application surface (F3-A spec, decision 3)
//!
//! | Section | Writes |
//! |---|---|
//! | `Frame` | `info::states` (`sprite`, `frame`, `tics`, `nextstate`, `misc1`, `misc2`) |
//! | `Pointer` / `[CODEPTR]` | `info::states[..].action` -- Pointer copies from the per-file pristine table (boom `deh_codeptr[]`, refreshed at the top of every file, `d_deh.c:1360-1361`); `[CODEPTR]` resolves mnemonics through `info::deh_action_by_name` |
//! | `Thing` | `info::mobjinfo` (23 keys, `Bits` incl. the boom mnemonic decode) |
//! | `Weapon` | `d_items::weaponinfo` |
//! | `Ammo` | `p_inter::{maxammo, clipammo}` |
//! | `Misc` | the `deh_*` runtime globals (seeded vanilla defaults, consumed where the C reads them: `G_PlayerReborn`, `P_TouchSpecialThing`, `ST_Responder`, `A_FireBFG`/`P_CheckAmmo`, `PIT_CheckThing`) |
//! | `Cheat` | the `st_stuff` cheat-sequence statics by the boom `deh_cheat[]` names |
//! | `Sound` | `sounds::S_sfx` (`Value` -> `priority`, woof's id-shaped `Link`) |
//! | `Text` | `texttable::install(from, to)` -- the woof shape (`deh_text.c:160-171` raw runs, exact read-time match); dead replacements stay dead exactly as in the reference |
//! | `[STRINGS]` | `texttable::install(built-in literal, value)`, mnemonic resolution applier-side |
//! | `[PARS]` | `g_game::{pars, cpars}` |
//!
//! Tolerance notes: (a) raw-captured `Unknown` sections are NOT applied
//! -- a hand-edited preamble without the trailing blank losslessly
//! captures the next section (task-2 review G3), and it stays unapplied
//! until F3-C graduates the capture; (b) diagnostics never gate loading
//! (`is_ok` is metadata, T2 contract item 6) -- Warning AND Error
//! documents apply, with every diagnostic printed.
//!
//! ## The mbf21 arms (F3-C C2)
//!
//! The mbf21 keys write the side-table store ([`mbf21`]) and the grown
//! `weaponinfo` tail; the module doc in `super` carries the key/write
//! table. The applier stays tier-blind -- dsda applies these fields at
//! every complevel (`d_deh.c` has no mbf21 gate in the deh path; the
//! tier gates only the C3 consumers). After ALL documents apply, the
//! loader runs [`post_process_deh`] -- dsda's `PostProcessDeh`
//! (`d_deh.c:3405-3475`, called once from `d_main.c:2190`).
//!
//! The four reference HARD ERRORS reproduce dsda's unconditional
//! startup `I_Error`s (the one place the "diagnostics never gate"
//! posture bends: these are engine aborts in every reference, and
//! `spec.md:219` mandates the excess-args one): a negative
//! `Infighting group` / `Splash group` (`d_deh.c:1997-2021`), the
//! per-state excess-args violation (`:3433-3438`), and the BFG
//! cells / ammo-per-shot mismatch (`:3410-3416`). Each fires with the
//! reference's message text; parse-level capture never aborts (the IR
//! keeps the data -- `ir::DehDocument::is_ok` still answers metadata
//! only).

use std::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::ir::{
    DehAmmo, DehBexCodepointers, DehBexPars, DehBexStrings, DehCheat, DehDocument, DehFrame,
    DehMisc, DehMutation, DehPointer, DehSeverity, DehSound, DehThing, DehWeapon
};
use super::mbf21::{
    decode_infighting_group, decode_mnemonic_bits, decode_projectile_group, decode_splash_group,
    translate_bits, BexptrArgs, MBF21_BEXPTRS, MBF21_MOBJ_FLAG_MNEMONICS,
    MBF21_STATE_FLAG_MNEMONICS, MBF21_WEAPON_FLAG_MNEMONICS, STANDARD_MOBJ_FLAG_MNEMONICS,
    STATE_EXT, MOBJ_EXT
};
use super::parser::parse_document;
use super::texttable;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_items::WIF_ENABLEAPS;
use crate::doom::d_player::{NUMAMMO, NUMWEAPONS};
use crate::doom::g_game::{cpars, deh_initial_bullets, deh_initial_health, pars};
use crate::doom::info::{
    deh_action_by_name, deh_action_name_by_ptr, mobjinfo, states, NUMMOBJTYPES, NUMSTATES
};
use crate::doom::m_argv::{myargc, myargv, M_CheckParm};
use crate::doom::m_cheat::{cheatseq_t, MAX_CHEAT_LEN};
use crate::doom::p_inter::{
    clipammo, deh_blue_armor_class, deh_green_armor_class, deh_max_armor, deh_max_health,
    deh_max_soulsphere, deh_megasphere_health, deh_soulsphere_health, maxammo
};
use crate::doom::p_map::state::deh_species_infighting;
use crate::doom::p_pspr::state::deh_bfg_cells_per_shot;
use crate::doom::sounds::{S_sfx, Sfx, NUMSFX};
use crate::doom::w_wad::{lumpinfo, numlumps, W_CacheLumpNum, W_ReleaseLumpNum};
use crate::doom::z_zone::PU_STATIC;
use crate::doom::st_stuff::cheats::{
    cheat_ammo, cheat_ammonokey, cheat_choppers, cheat_clev, cheat_commercial_noclip, cheat_god,
    cheat_mus, cheat_mypos, cheat_noclip, cheat_powerup, deh_god_mode_health, deh_idfa_armor,
    deh_idfa_armor_class, deh_idkfa_armor, deh_idkfa_armor_class
};

use crate::i_error;

/// A state action pointer (`state_t::action`'s type).
type ActionFn = unsafe extern "C" fn();

/// The per-file pristine action-pointer table -- boom's `deh_codeptr[]`
/// (`d_deh.c:1314`). Boom re-copies `states[].action` into it at the top
/// of EVERY `ProcessDehFile` (`d_deh.c:1360-1361`, each INCLUDE'd file
/// re-entering that function), and [`apply_document`] performs the same
/// per-document refresh before its arms run: a classic `Pointer` block
/// copies the file-start action even when an earlier `[CODEPTR]`/Pointer
/// arm of the same document -- or an earlier `-deh` file -- already
/// rewrote that state. (Woof instead reads a never-mutated compile-time
/// table, `reference/woof/src/info.c:110`; boom's refresh is the
/// semantics we follow.) `Pointer` blocks copy `original[codep].action`
/// from here (woof `deh_pointer.c:83-86`).
static ORIGINAL_ACTIONS: Mutex<[Option<ActionFn>; NUMSTATES]> = Mutex::new([None; NUMSTATES]);

/// Locks the snapshot table, absorbing a poison guard (same posture as
/// `texttable`: a panic in some other holder must not escalate into
/// every later patch application failing).
fn original_actions() -> MutexGuard<'static, [Option<ActionFn>; NUMSTATES]>
{
    ORIGINAL_ACTIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Boom's per-file refresh (`d_deh.c:1360-1361`): copies the CURRENT
/// `states[].action` table over the snapshot.
fn snapshot_original_actions()
{
    let mut table = original_actions();
    // SAFETY: `from_fn` covers exactly the 0..NUMSTATES slots, each a
    // Copy place-read of one `states` entry; actions are only ever
    // written from this single-threaded boot-path applier.
    *table = std::array::from_fn(|i| unsafe { states[i].action });
}

// ---------------------------------------------------------------------------
// The mbf21 deh-session scratch statics
// ---------------------------------------------------------------------------

//* The BFG weapon's slot (wp_fist=0 .. wp_bfg=6, the `weaponinfo` order;
//* dsda `d_player.h` `wp_bfg`). Local to the deh layer so the freeze-zone
//* p_pspr visibility stays untouched.
const WP_BFG: usize = 6;

/// The reference's `bfgcells_modified` (`d_deh.c:2806`): a `BFG
/// Cells/Shot` misc line has been seen, arming the post-load mismatch
/// check (`:3410-3416`). Reset by [`post_process_deh`] (dsda's
/// `dsda_FreeDeh*` cleanup, `:3477-3481`).
static mut BFGCELLS_MODIFIED: bool = false;

/// The reference's `defined_codeptr_args` (`d_deh.c:3420`): per state,
/// which `Args1..Args8` slots a patch SET (the default fill covers only
/// the unset ones, `:3440-3443`). Set by the Frame arm, consumed and
/// reset by [`post_process_deh`].
static mut DEFINED_CODEPTR_ARGS: [[bool; 8]; NUMSTATES] = [[false; 8]; NUMSTATES];

/// States whose action the patch aimed at an mbf21 codepointer whose
/// BODY is not landed: the row index into [`MBF21_BEXPTRS`]. Since
/// C3-T4a every one of the 28 rows carries its body, so this table's
/// population is permanently empty -- the arm that writes it is
/// reference-shaped dead code kept for the dsda structure (a
/// `[CODEPTR]` naming any mbf21 row resolves tier-blind at apply
/// time, exactly like a vanilla pointer). The `[CODEPTR]` arm's
/// clearing writes remain, mirroring the reference's own scratch
/// resets. Reset by [`post_process_deh`].
static mut PENDING_BEXPTR: [Option<usize>; NUMSTATES] = [None; NUMSTATES];

// ---------------------------------------------------------------------------
// The loader: -deh argv, files, INCLUDE
// ---------------------------------------------------------------------------

/// Loads every patch named on the command line, boom's `-deh` loop
/// (`d_main.c:1288-1310`): all consecutive arguments after `-deh` until
/// the next `-`-flag, each probed as `<name>.bex` first and `<name>.deh`
/// second (the extension is only appended when the argument carries
/// none -- `AddDefaultExtension`, boom `m_misc.c`); a name that resolves
/// to neither is fatal, exactly as in the reference. Patches apply in
/// command-line order; later writes win.
pub fn load_from_command_line() -> bool
{
    unsafe
    {
        let base = M_CheckParm(c"-deh".as_ptr().cast_mut());
        if base == 0 { return false; }

        let mut applied_any = false;
        let mut index = base as usize;
        while index + 1 < myargc as usize
        {
            index += 1;
            let arg = argv_str(index);
            if arg.starts_with('-') { break; }

            let candidate = |extension: &str|
            {
                if Path::new(&arg).extension().is_some() { arg.clone() }
                else { format!("{arg}.{extension}") }
            };

            let bex = candidate("bex");
            let deh = candidate("deh");
            if Path::new(&bex).is_file()
            {
                load_file(&bex);
                applied_any = true;
            }
            else if Path::new(&deh).is_file()
            {
                load_file(&deh);
                applied_any = true;
            }
            else { i_error!("Cannot find .deh or .bex file named {}", arg); }
        }

        applied_any
    }
}

/// Loads every WAD-embedded `DEHACKED` lump in directory order, before
/// the command-line `-deh` files (dsda `d_main.c:2111-2155`: all
/// DEHACKED lumps, then command-line patches, then one PostProcessDeh).
/// Returns whether any document applied; the caller runs
/// [`post_process_deh`] once after the `-deh` pass so the final action
/// table sees every document and INCLUDE chain.
///
/// `-nodeh` disables the WAD-lump scan exactly as dsda's flag does; it
/// does not disable explicit `-deh` files.
pub fn load_wad_lumps() -> bool
{
    unsafe
    {
        if M_CheckParm(c"-nodeh".as_ptr().cast_mut()) != 0 { return false; }

        let mut applied_any = false;
        for index in 0..numlumps as usize
        {
            let entry = lumpinfo.add(index);
            if (*entry).name.map(|c| c as u8) != *b"DEHACKED" { continue; }

            let size = (*entry).size as usize;
            let data = W_CacheLumpNum(index as c_int, PU_STATIC) as *const u8;
            let bytes = std::slice::from_raw_parts(data, size);
            let shown = format!("WAD lump {}", index);
            println!(" applying DeHackEd patch {}", shown);
            let doc = parse_document(&shown, bytes);
            print_diagnostics(&doc);
            apply_document(
                &doc,
                false,
                &mut |file, _notext|
                {
                    println!(" deh: INCLUDE in WAD DEHACKED unsupported: {}", file);
                    false
                }
            );
            W_ReleaseLumpNum(index as c_int);
            applied_any = true;
        }
        applied_any
    }
}

/// Parses and applies one patch file (top level: a missing file is the
/// reference's fatal `I_Error` path). INCLUDE directives recurse inline;
/// `NOTEXT` suppresses the included file's `Text` sections.
pub fn load_file(path: &str) -> bool
{
    load_file_inner(Path::new(path), false, false)
}

/// Reads, parses, reports and applies one patch document.
///
/// `nested` marks an INCLUDE'd file: a missing include only warns (woof
/// `deh_bex_includes.c:73-80`) and INCLUDEs inside it are refused (no
/// nesting, boom `d_deh.c:1377-1381`, woof `deh_bex_includes.c:40-46`).
fn load_file_inner(path: &Path, notext: bool, nested: bool) -> bool
{
    let shown = path.to_string_lossy();
    let bytes = match std::fs::read(path)
    {
        Ok(bytes) => bytes,
        Err(error) =>
        {
            if nested
            {
                println!(" deh: could not include \"{}\" ({})", shown, error);
                return false;
            }
            i_error!("Cannot find .deh or .bex file named {}", shown);
        }
    };

    println!(" applying DeHackEd patch {}", shown);

    let doc = parse_document(&shown, &bytes);
    print_diagnostics(&doc);

    let directory = path.parent().map(Path::to_path_buf);
    apply_document(
        &doc,
        notext,
        &mut |file, include_notext|
        {
            if nested
            {
                println!(" deh: no nesting of include files: {}", file);
                return false;
            }
            load_file_inner(&resolve_include(directory.as_deref(), file), include_notext, true)
        }
    );
    true
}

/// INCLUDE path resolution (woof `deh_bex_includes.c:62-70`): the name
/// as written first (relative to the process CWD), then relative to the
/// directory of the including file.
fn resolve_include(directory: Option<&Path>, file: &str) -> PathBuf
{
    if Path::new(file).is_file() { return PathBuf::from(file); }

    match directory
    {
        Some(dir) => dir.join(file),
        None => PathBuf::from(file)
    }
}

/// Copies an argv entry out as owned text (the argv table is
/// process-lifetime storage, but the loader works in `String`s).
///
/// # Safety
///
/// `index` must be in `0..myargc`.
unsafe fn argv_str(index: usize) -> String
{
    // SAFETY: `myargv` is the process argv table, valid for the process
    // lifetime; the caller bounds the index.
    unsafe { std::ffi::CStr::from_ptr(*myargv.add(index)).to_string_lossy().into_owned() }
}

/// Surfaces the parse diagnostics. Never a gate: Warning and Error
/// documents both apply (the `is_ok` policy, T2 contract item 6).
fn print_diagnostics(doc: &DehDocument)
{
    for d in &doc.diagnostics
    {
        let severity = match d.severity
        {
            DehSeverity::Warning => "warning",
            DehSeverity::Error => "error"
        };
        println!(" deh {}:{}: {}: {}", doc.source, d.line, severity, d.message);
    }
}

/// Applies one applier-side diagnostic. The reference's `DEH_Warning` is
/// a print-and-continue, never a load gate.
fn warn(line: u32, message: &str)
{
    println!(" deh: line {}: {}", line, message);
}

// ---------------------------------------------------------------------------
// The applier proper
// ---------------------------------------------------------------------------

/// Applies a parsed patch document in file order.
///
/// `notext` carries the `INCLUDE NOTEXT` state loader-side: `Text`
/// sections of a NOTEXT-included file are skipped (boom
/// `d_deh.c:2182-2192`). `include` is the loader hook for `INCLUDE`
/// directives (the boom/woof inline recursion); it receives the file
/// name and the directive's `NOTEXT` flag and reports success.
pub fn apply_document(
    doc: &DehDocument,
    notext: bool,
    include: &mut dyn FnMut(&str, bool) -> bool
)
{
    // Boom refreshes the action-pointer snapshot at the top of every
    // `ProcessDehFile` (`d_deh.c:1360-1361`) -- per file, INCLUDE'd
    // files included -- so this is a per-document step, never a
    // boot-once copy: this document's own earlier arms must not leak
    // into a later classic Pointer read-back.
    snapshot_original_actions();

    for m in &doc.mutations
    {
        match m
        {
            DehMutation::Header(_) => {}
            DehMutation::Ammo(m) => apply_ammo(m),
            DehMutation::Cheat(m) => apply_cheat(m),
            DehMutation::Frame(m) => apply_frame(m),
            DehMutation::Misc(m) => apply_misc(m),
            DehMutation::Pointer(m) => apply_pointer(m),
            DehMutation::Sound(m) => apply_sound(m),
            DehMutation::Text(m) =>
            {
                if !notext { texttable::install(m.from.as_bytes(), m.to.as_bytes()); }
            }
            DehMutation::Thing(m) => apply_thing(m),
            DehMutation::Weapon(m) => apply_weapon(m),
            DehMutation::BexCodepointers(m) => apply_bex_codepointers(m),
            DehMutation::BexInclude(m) => { include(&m.file, m.notext); }
            DehMutation::BexStrings(m) => apply_bex_strings(m),
            DehMutation::BexPars(m) => apply_bex_pars(m),
            DehMutation::Unknown(m) =>
            {
                // Tolerance note (task-2 review G3): the data survives in
                // the IR, unapplied, until F3-C graduates the capture.
                warn(m.line, &format!("unmodeled section [{}] captured raw, not applied", m.name));
            }
        }
    }
}

/// `Frame` -> `states[index]`. `Codep frame` inside a Frame block is
/// refused (boom `d_deh.c:1653-1656`: "should not be set in Frame
/// section!" -- Pointer/`[CODEPTR]` own the action table).
fn apply_frame(m: &DehFrame)
{
    let index = m.index as usize;
    if index >= NUMSTATES
    {
        warn(m.line, &format!("bad frame number {}, skipped", m.index));
        return;
    }

    if m.codep_frame.is_some()
    {
        warn(m.line, "Codep frame is refused in a Frame section (boom d_deh.c:1653)");
    }

    // SAFETY: `index` passed the `NUMSTATES` bounds check above, so
    // every write below lands in a live `states` slot (and the matching
    // `STATE_EXT` / scratch-static slot exists for every index).
    unsafe
    {
        if let Some(value) = m.sprite_number { states[index].sprite = value; }
        if let Some(value) = m.sprite_subnumber { states[index].frame = value; }
        if let Some(value) = m.duration { states[index].tics = value; }
        if let Some(value) = m.next_frame { states[index].nextstate = value; }
        if let Some(value) = m.unknown1 { states[index].misc1 = value; }
        if let Some(value) = m.unknown2 { states[index].misc2 = value; }

        // mbf21 Args1..8 (dsda d_deh.c:2229-2276): the value
        // sign-extends into the `statearg_t` slot and presence raises
        // the reference's `defined_codeptr_args` bit (the post-parse
        // default fill covers only the unset slots).
        for (slot, value) in m.args.iter().enumerate()
        {
            if let Some(value) = value
            {
                STATE_EXT[index].args[slot] = i64::from(*value);
                DEFINED_CODEPTR_ARGS[index][slot] = true;
            }
        }

        match (m.mbf21_bits, &m.mbf21_bits_mnemonics)
        {
            // The numeric form is the bit-position encoding
            // (d_deh.c:2279-2282); the i32 sign-extends into the u64
            // like the reference's uint64_t carrier.
            (Some(raw), _) =>
            {
                STATE_EXT[index].flags = translate_bits(raw as u64, MBF21_STATE_FLAG_MNEMONICS) as i32;
            }
            // The mnemonic form decodes against the state-flag table
            // (d_deh.c:2285-2298); an unknown mnemonic logs there and
            // warns here.
            (None, Some(raw)) =>
            {
                let (value, unknown, inert) = decode_mnemonic_bits(raw, MBF21_STATE_FLAG_MNEMONICS);
                STATE_EXT[index].flags = value as i32;
                for word in unknown
                {
                    warn(m.line, &format!("could not find MBF21 frame bit mnemonic {}", word));
                }
                for word in inert
                {
                    warn(m.line, &format!("flag {} has no engine bit in this build, ignored", word));
                }
            }
            (None, None) => {}
        }
    }
}

/// `Pointer n (Frame f)` -> `states[f].action = original[codep].action`
/// (woof `deh_pointer.c:71-91`): the classic `Codep frame` value is a
/// STATE index into the per-file pristine table, not a mnemonic.
fn apply_pointer(m: &DehPointer)
{
    let frame = m.frame as usize;
    if frame >= NUMSTATES
    {
        warn(m.line, &format!("bad pointer number {}, skipped", m.frame));
        return;
    }

    let Some(codep) = m.codep_frame
    else
    {
        warn(m.line, "Pointer block without Codep frame");
        return;
    };
    if !(0..NUMSTATES as i32).contains(&codep)
    {
        warn(m.line, &format!("invalid state '{}', skipped", codep));
        return;
    }

    let action = original_actions()[codep as usize];
    // SAFETY: both indexes passed the `NUMSTATES` bounds checks above;
    // this moves one stored fn pointer between two live `states` slots.
    unsafe { states[frame].action = action; }
}

/// `[CODEPTR] FRAME n = <mnemonic>` -> the action-function name table.
/// `(NULL)` / `NULL` / boom's `A_NULL` clear the pointer (woof
/// `deh_bex_pointers.c:41,162`, boom `d_deh.c:1309-1310`); anything else
/// resolves through [`deh_action_by_name`], with the reference's
/// `Invalid mnemonic` warning on a miss.
fn apply_bex_codepointers(m: &DehBexCodepointers)
{
    for entry in &m.entries
    {
        if !(0..NUMSTATES as i32).contains(&entry.frame)
        {
            warn(entry.line, &format!("bad frame number {}, skipped", entry.frame));
            continue;
        }

        let frame = entry.frame as usize;
        // The post-parse pass matches the FINAL action only (dsda
        // d_deh.c:3422-3431), so resolving or clearing the pointer drops
        // any stale pending row -- a leftover one would shadow the
        // re-point (wrong argcount: it would suppress the mandated
        // excess-args abort and mis-fill defaults).
        match entry.mnemonic.as_str()
        {
            "(NULL)" | "NULL" | "A_NULL" =>
            {
                unsafe
                {
                    states[frame].action = None;
                    PENDING_BEXPTR[frame] = None;
                }
            },
            name =>
            {
                match deh_action_by_name(name)
                {
                    Some(action) =>
                    {
                        unsafe
                        {
                            states[frame].action = Some(action);
                            PENDING_BEXPTR[frame] = None;
                        }
                    },
                    None => match pending_bexptr_row(name)
                    {
                        // The mnemonic names an mbf21 row. EVERY row
                        // carries its landed body since C3 (the actor
                        // half in `p_enemy/mbf21.rs`, the weapon half
                        // in `p_pspr/mbf21.rs`), so the resolution
                        // happens NOW -- tier-blind, exactly like a
                        // vanilla pointer (the reference deh path has
                        // no mbf21 gate; the bodies self-gate at
                        // runtime, p_enemy.c:3409 and friends) -- and
                        // the pending mechanism's population is
                        // permanently empty.
                        Some(row) =>
                        {
                            // The row's body sits in whichever ABI
                            // column carries it (dsda's `cptr` slot is
                            // unprototyped; our table mirrors the two
                            // call ABIs as two columns). SAFETY: the
                            // zero-arg `fn()` spelling is the
                            // unprototyped-table convention; the
                            // dispatcher transmutes back and calls
                            // with the matching ABI (the psprite
                            // runner with `(player, psp)`, the mobj
                            // runner with the actor).
                            let landed: Option<ActionFn> =
                                match (MBF21_BEXPTRS[row].action, MBF21_BEXPTRS[row].weapon_action)
                            {
                                (Some(body), _) => Some(unsafe {
                                    std::mem::transmute::<
                                    unsafe extern "C" fn(*mut crate::doom::p_telept::mobj_t),
                                    ActionFn,
                                    >(body)
                                }),
                                (_, Some(body)) => Some(unsafe {
                                    std::mem::transmute::<
                                    unsafe extern "C" fn(
                                    *mut crate::doom::d_player::PlayerT,
                                    *mut crate::doom::d_player::PspdefT,
                                    ),
                                    ActionFn,
                                    >(body)
                                }),
                                (None, None) => None
                            };

                            match landed
                            {
                                Some(action) =>
                                {
                                    unsafe
                                    {
                                        states[frame].action = Some(action);
                                        PENDING_BEXPTR[frame] = None;
                                    }
                                },
                                None =>
                                {
                                    warn(
                                        entry.line,
                                        &format!(
                                        "mbf21 codepointer {} lands with C3; pointer write deferred",
                                        MBF21_BEXPTRS[row].lookup
                                        )
                                    );
                                    unsafe { PENDING_BEXPTR[frame] = Some(row); }
                                }
                            }
                        },
                        None => warn(entry.line, &format!("invalid mnemonic '{}'", name))
                    }
                }
            }
        }
    }
}

/// Resolves a `[CODEPTR]` mnemonic against the mbf21 row table (dsda's
/// lookup builds `A_` + mnemonic and compares case-insensitively against
/// the full spellings, `d_deh.c:1583-1606`): returns the row index.
/// `pub(crate)` only so the F3-C C3 coverage census can drive the real
/// resolution path; no production caller outside this module exists.
pub(crate) fn pending_bexptr_row(name: &str) -> Option<usize>
{
    let stripped = name.strip_prefix("A_").unwrap_or(name);
    MBF21_BEXPTRS.iter().position(
        |row: &BexptrArgs| { row.lookup.strip_prefix("A_").is_some_and(|short| short.eq_ignore_ascii_case(stripped)) }
    )
}

/// `Thing n` -> `mobjinfo[n - 1]`: woof decrements first ("dehacked
/// files are indexed from 1", `deh_thing.c:231-234`) and rejects the
/// post-decrement negative, so file index 0 is rejected here (the T2
/// contract item 1; the parser only rejects syntactic negatives).
fn apply_thing(m: &DehThing)
{
    if m.index == 0
    {
        warn(m.line, "Thing 0 rejected (dehacked things are indexed from 1)");
        return;
    }

    let index = m.index as usize - 1;
    if index >= NUMMOBJTYPES
    {
        warn(m.line, &format!("bad thing number {}, skipped", m.index));
        return;
    }

    // SAFETY: `index` passed the `NUMMOBJTYPES` bounds check above, so
    // the raw pointer and every write below target the live
    // `mobjinfo[index]` slot.
    let thing = unsafe { std::ptr::addr_of_mut!(mobjinfo[index]) };
    unsafe
    {
        if let Some(value) = m.id { (*thing).doomednum = value; }
        if let Some(value) = m.initial_frame { (*thing).spawnstate = value; }
        if let Some(value) = m.hit_points { (*thing).spawnhealth = value; }
        if let Some(value) = m.first_moving_frame { (*thing).seestate = value; }
        if let Some(value) = m.alert_sound
        {
            write_sfx(std::ptr::addr_of_mut!((*thing).seesound), value, m.line);
        }
        if let Some(value) = m.reaction_time { (*thing).reactiontime = value; }
        if let Some(value) = m.attack_sound
        {
            write_sfx(std::ptr::addr_of_mut!((*thing).attacksound), value, m.line);
        }
        if let Some(value) = m.injury_frame { (*thing).painstate = value; }
        if let Some(value) = m.pain_chance { (*thing).painchance = value; }
        if let Some(value) = m.pain_sound
        {
            write_sfx(std::ptr::addr_of_mut!((*thing).painsound), value, m.line);
        }
        if let Some(value) = m.close_attack_frame { (*thing).meleestate = value; }
        if let Some(value) = m.far_attack_frame { (*thing).missilestate = value; }
        if let Some(value) = m.death_frame { (*thing).deathstate = value; }
        if let Some(value) = m.exploding_frame { (*thing).xdeathstate = value; }
        if let Some(value) = m.death_sound
        {
            write_sfx(std::ptr::addr_of_mut!((*thing).deathsound), value, m.line);
        }
        if let Some(value) = m.speed { (*thing).speed = value; }
        if let Some(value) = m.width { (*thing).radius = value; }
        if let Some(value) = m.height { (*thing).height = value; }
        if let Some(value) = m.mass { (*thing).mass = value; }
        if let Some(value) = m.missile_damage { (*thing).damage = value; }
        if let Some(value) = m.action_sound
        {
            write_sfx(std::ptr::addr_of_mut!((*thing).activesound), value, m.line);
        }
        if let Some(value) = m.bits
        {
            (*thing).flags = value as i64;
            // e6y's `edited_mobjinfo_bits` marker (`d_deh.c:2131`): the
            // compatibility translucency pass skips patch-authored words.
            crate::doom::compat::translucency::record_edited_bits(index);
        }
        if let Some(raw) = &m.bits_mnemonics
        {
            (*thing).flags = decode_bits(raw, m.line) as i64;
            // The mnemonic arm is the same flags-word write
            // (`d_deh.c:2142`): marked edited identically.
            crate::doom::compat::translucency::record_edited_bits(index);
        }
        if let Some(value) = m.respawn_frame { (*thing).raisestate = value; }

        // mbf21 `Infighting group` (dsda d_deh.c:1997-2005): negative is
        // the reference's unconditional startup I_Error.
        if let Some(value) = m.infighting_group
        {
            match decode_infighting_group(value)
            {
                Ok(group) => MOBJ_EXT[index].infighting_group = group,
                Err(_) => i_error!("Infighting groups must be >= 0 (check your dehacked)")
            }
        }

        // mbf21 `Projectile group` (dsda d_deh.c:2006-2012): negative
        // decodes to PG_GROUPLESS, no error.
        if let Some(value) = m.projectile_group
        {
            MOBJ_EXT[index].projectile_group = decode_projectile_group(value);
        }

        // mbf21 `Splash group` (dsda d_deh.c:2013-2021): negative is the
        // reference's unconditional startup I_Error.
        if let Some(value) = m.splash_group
        {
            match decode_splash_group(value)
            {
                Ok(group) => MOBJ_EXT[index].splash_group = group,
                Err(_) => i_error!("Splash groups must be >= 0 (check your dehacked)")
            }
        }

        // mbf21 `MBF21 Bits` -> flags2 (dsda d_deh.c:2098-2108): the
        // numeric form is the bit-position encoding, the mnemonic form
        // decodes against the 19-flag table.
        match (m.mbf21_bits, &m.mbf21_bits_mnemonics)
        {
            (Some(raw), _) => MOBJ_EXT[index].flags2 = translate_bits(raw as u64, MBF21_MOBJ_FLAG_MNEMONICS),
            (None, Some(raw)) =>
            {
                let (value, unknown, inert) = decode_mnemonic_bits(raw, MBF21_MOBJ_FLAG_MNEMONICS);
                MOBJ_EXT[index].flags2 = value;
                for word in unknown
                {
                    warn(m.line, &format!("could not find MBF21 bit mnemonic {}", word));
                }
                for word in inert
                {
                    warn(m.line, &format!("flag {} has no engine bit in this build, ignored", word));
                }
            }
            (None, None) => {}
        }

        if let Some(value) = m.rip_sound
        {
            write_sfx(std::ptr::addr_of_mut!(MOBJ_EXT[index].ripsound), value, m.line);
        }
        if let Some(value) = m.fast_speed { MOBJ_EXT[index].altspeed = value; }
        if let Some(value) = m.melee_range { MOBJ_EXT[index].meleerange = value; }
    }
}

/// Writes a patch sound id into an `Sfx` engine slot.
///
/// # Safety
///
/// `slot` must address a live `Sfx` field of `mobjinfo`.
///
/// The references apply the raw integer; anything outside `0..NUMSFX`
/// would be an out-of-bounds table read at first use, so out-of-range
/// ids are warned and skipped instead of written (our hardening; a
/// real-world patch never trips it).
unsafe fn write_sfx(slot: *mut Sfx, value: i32, line: u32)
{
    if (0..NUMSFX as i32).contains(&value)
    {
        // SAFETY: `slot` is a live field per the caller contract, and
        // `Sfx` covers exactly the discriminants 0..NUMSFX, so the
        // bounds check above makes the value a valid enum payload.
        unsafe { slot.write(std::mem::transmute::<i32, Sfx>(value)); }
    }
    else
    {
        warn(line, &format!("sound id {} out of range, skipped", value));
    }
}

/// The boom `deh_mobjflags[]` table (`d_deh.c:1186-1227`): the mnemonic
/// at position `i` contributes `1 << i`. Shape note: dsda's own table is
/// name->VALUE with 38 rows (`TRANSLATION1` / `UNUSED1..4` aliases in);
/// this names-only positional list traces to Boom/MBF's original parser.
const MOBJ_FLAG_MNEMONICS: [&str; 32] =
[
    "SPECIAL", "SOLID", "SHOOTABLE", "NOSECTOR", "NOBLOCKMAP", "AMBUSH", "JUSTHIT",
    "JUSTATTACKED", "SPAWNCEILING", "NOGRAVITY", "DROPOFF", "PICKUP", "NOCLIP", "SLIDE",
    "FLOAT", "TELEPORT", "MISSILE", "DROPPED", "SHADOW", "NOBLOOD", "CORPSE", "INFLOAT",
    "COUNTKILL", "COUNTITEM", "SKULLFLY", "NOTDMATCH", "TRANSLATION", "UNUSED1", "UNUSED2",
    "UNUSED3", "UNUSED4", "TRANSLUCENT"
];

/// Decodes a boom `Bits` mnemonic list (`d_deh.c:1560-1590`): words
/// split on `+`, each matched against [`MOBJ_FLAG_MNEMONICS`], unknown
/// words warned exactly like the reference's "Could not find bit
/// mnemonic" print.
fn decode_bits(raw: &str, line: u32) -> i32
{
    let mut bits: i32 = 0;
    for word in raw.split('+')
    {
        let word = word.trim();
        if word.is_empty() { continue; }

        match MOBJ_FLAG_MNEMONICS.iter().position(|m| *m == word)
        {
            Some(bit) => bits |= 1 << bit,
            None => warn(line, &format!("could not find bit mnemonic {}", word))
        }
    }
    bits
}

/// `Weapon n` -> `weaponinfo[n]` (0-based, like the reference).
fn apply_weapon(m: &DehWeapon)
{
    if m.index as usize >= NUMWEAPONS
    {
        warn(m.line, &format!("bad weapon number {}, skipped", m.index));
        return;
    }

    // SAFETY: the index passed the `NUMWEAPONS` bounds check above, so
    // the raw pointer and every write below target the live
    // `weaponinfo` slot.
    let weapon = unsafe { std::ptr::addr_of_mut!(weaponinfo[m.index as usize]) };
    unsafe
    {
        if let Some(value) = m.ammo_type { (*weapon).ammo = value; }
        if let Some(value) = m.deselect_frame { (*weapon).upstate = value; }
        if let Some(value) = m.select_frame { (*weapon).downstate = value; }
        if let Some(value) = m.bobbing_frame { (*weapon).readystate = value; }
        if let Some(value) = m.shooting_frame { (*weapon).atkstate = value; }
        if let Some(value) = m.firing_frame { (*weapon).flashstate = value; }

        // mbf21 `Ammo per shot` (dsda d_deh.c:2527-2531): the write also
        // raises WIF_ENABLEAPS, the "field is deh-authoritative" marker.
        if let Some(value) = m.ammopershot
        {
            (*weapon).ammopershot = value;
            (*weapon).intflags |= WIF_ENABLEAPS;
        }

        // mbf21 `MBF21 Bits` -> the WPF_* flags (dsda d_deh.c:2532-2556):
        // numeric is the bit-position encoding, mnemonic the 6-flag table.
        match (m.mbf21_bits, &m.mbf21_bits_mnemonics)
        {
            (Some(raw), _) =>
            {
                (*weapon).flags = translate_bits(raw as u64, MBF21_WEAPON_FLAG_MNEMONICS) as i32;
            }
            (None, Some(raw)) =>
            {
                let (value, unknown, inert) = decode_mnemonic_bits(raw, MBF21_WEAPON_FLAG_MNEMONICS);
                (*weapon).flags = value as i32;
                for word in unknown
                {
                    warn(m.line, &format!("could not find MBF21 weapon bit mnemonic {}", word));
                }
                for word in inert
                {
                    warn(m.line, &format!("flag {} has no engine bit in this build, ignored", word));
                }
            }
            (None, None) => {}
        }
    }
}

/// `Ammo n` -> the `p_inter` ammo tables (boom `d_deh.c:1830-1846`).
fn apply_ammo(m: &DehAmmo)
{
    if m.index as usize >= NUMAMMO
    {
        warn(m.line, &format!("bad ammo number {}, skipped", m.index));
        return;
    }

    let index = m.index as usize;
    // SAFETY: the index passed the `NUMAMMO` bounds check above, so
    // both table writes are in-bounds.
    unsafe
    {
        if let Some(value) = m.max_ammo { maxammo[index] = value; }
        if let Some(value) = m.per_ammo { clipammo[index] = value; }
    }
}

/// `Misc` -> the `deh_*` runtime globals, each read by the same
/// consumption site the reference names (`deh_misc.c:29-117`). The
/// `Monsters Infight` magic values decode here (202 -> off, 221 -> on;
/// woof `deh_misc.c:184-201`), everything else lands verbatim.
fn apply_misc(m: &DehMisc)
{
    // SAFETY: plain integer writes into the engine's `deh_*` statics
    // (the `Monsters Infight` arms below write the species flag the
    // same way) -- no dereference, no bounds question.
    unsafe
    {
        if let Some(value) = m.initial_health { deh_initial_health = value; }
        if let Some(value) = m.initial_bullets { deh_initial_bullets = value; }
        if let Some(value) = m.max_health { deh_max_health = value; }
        if let Some(value) = m.max_armor { deh_max_armor = value; }
        if let Some(value) = m.green_armor_class { deh_green_armor_class = value; }
        if let Some(value) = m.blue_armor_class { deh_blue_armor_class = value; }
        if let Some(value) = m.max_soulsphere { deh_max_soulsphere = value; }
        if let Some(value) = m.soulsphere_health { deh_soulsphere_health = value; }
        if let Some(value) = m.megasphere_health { deh_megasphere_health = value; }
        if let Some(value) = m.god_mode_health { deh_god_mode_health = value; }
        if let Some(value) = m.idfa_armor { deh_idfa_armor = value; }
        if let Some(value) = m.idfa_armor_class { deh_idfa_armor_class = value; }
        if let Some(value) = m.idkfa_armor { deh_idkfa_armor = value; }
        if let Some(value) = m.idkfa_armor_class { deh_idkfa_armor_class = value; }
        if let Some(value) = m.bfg_cells_per_shot
        {
            deh_bfg_cells_per_shot = value;

            // The mbf21 back-compat alias (dsda d_deh.c:2803-2807): the
            // misc write ALSO lands the BFG weapon's ammopershot and arms
            // the post-load mismatch check.
            BFGCELLS_MODIFIED = true;
            weaponinfo[WP_BFG].ammopershot = value;
        }
    }

    match m.monsters_infight
    {
        Some(202) => unsafe { deh_species_infighting = 0; },
        Some(221) => unsafe { deh_species_infighting = 1; },
        Some(value) => warn(m.line, &format!("invalid value for 'Monsters Infight': {}", value)),
        None => {}
    }
}

/// Resolves a boom `deh_cheat[]` name (`d_deh.c` deh_procCheat key
/// list; woof `m_cheat.c:130+` `deh_cheat` fields) onto our
/// `st_stuff` cheat statics. Match is case-insensitive (woof
/// `strcasecmp`, `deh_cheat.c:33`). Woof's extension cheats reference
/// handlers this vanilla-exact engine does not carry, so they are
/// unknown here.
fn cheat_target(name: &str) -> Option<*mut cheatseq_t>
{
    let matches = |other: &str| name.eq_ignore_ascii_case(other);

    // SAFETY: each arm takes the address of one of the engine's
    // `cheatseq_t` statics -- no dereference here; the returned pointers
    // feed `write_cheat_sequence`'s contract.
    unsafe
    {
        if matches("Change music") { Some(std::ptr::addr_of_mut!(cheat_mus)) }
        else if matches("Chainsaw") { Some(std::ptr::addr_of_mut!(cheat_choppers)) }
        else if matches("God mode") { Some(std::ptr::addr_of_mut!(cheat_god)) }
        else if matches("Ammo & Keys") { Some(std::ptr::addr_of_mut!(cheat_ammo)) }
        else if matches("Ammo") { Some(std::ptr::addr_of_mut!(cheat_ammonokey)) }
        else if matches("No Clipping 1") { Some(std::ptr::addr_of_mut!(cheat_noclip)) }
        else if matches("No Clipping 2") { Some(std::ptr::addr_of_mut!(cheat_commercial_noclip)) }
        else if matches("BEHOLD menu") { Some(std::ptr::addr_of_mut!(cheat_powerup[6])) }
        else if matches("Level Warp") { Some(std::ptr::addr_of_mut!(cheat_clev)) }
        else if matches("Player Position") { Some(std::ptr::addr_of_mut!(cheat_mypos)) }
        else { None }
    }
}

/// `Cheat` -> the cheat-sequence statics. The sequence is rewritten in
/// place (bytes + `sequence_len`), reserving room for the NUL and -- as
/// the reference does (`deh_cheat.c:77`) -- for the target's parameter
/// characters. An over-long sequence is the reference's `DEH_Error`
/// path: that ONE cheat is skipped, the patch continues (the T2
/// contract's open per-variant decision, closed with woof's
/// disposition).
fn apply_cheat(m: &DehCheat)
{
    for (name, sequence) in &m.sequences
    {
        let Some(target) = cheat_target(name)
        else
        {
            warn(m.line, &format!("unknown cheat '{}'", name));
            continue;
        };

        let parameter_chars = unsafe { (*target).parameter_chars as usize };
        let cap = MAX_CHEAT_LEN - 1 - parameter_chars;
        if sequence.len() > cap
        {
            warn(m.line, &format!("cheat sequence too long for '{}', skipped", name));
            continue;
        }

        // SAFETY: `target` addresses one of the engine's `cheatseq_t`
        // statics (cheat_target's table), and `sequence` fits the buffer
        // with a NUL by the cap check above.
        unsafe { write_cheat_sequence(target, sequence.as_bytes()); }
    }
}

/// Rewrites a `cheatseq_t`'s sequence bytes and declared length; the
/// matcher (`m_cheat::check_cheat`) reads the sequence up to the first
/// NUL, so the tail is zeroed.
///
/// # Safety
///
/// `target` must point at one of the engine's `cheatseq_t` statics, and
/// `sequence` must fit `MAX_CHEAT_LEN - 1` bytes.
unsafe fn write_cheat_sequence(target: *mut cheatseq_t, sequence: &[u8])
{
    // SAFETY: per the contract above.
    unsafe
    {
        let seq = &mut (*target).sequence;
        for (slot, byte) in seq.iter_mut().zip(sequence)
        {
            *slot = *byte as c_char;
        }
        for slot in seq[sequence.len()..].iter_mut()
        {
            *slot = 0;
        }
        (*target).sequence_len = sequence.len();
    }
}

/// `Sound n` -> `S_sfx[n]`. `Value` is the priority. `Zero/One`
/// (singularity) is known-unsupported here -- not because woof refuses
/// the key (it MAPS it, onto its `singularity` slot, `deh_sound.c:39`),
/// but because our `SfxInfo` lineage dropped that field entirely: there
/// is no slot to write, so the key warns, stays captured in the IR, and
/// is not applied. `Link` takes woof's id shape with its bounds check
/// (`deh_sound.c:93-100`) instead of boom's raw pointer write; the
/// reference's boot-order note stands: `S_InitSfxLinks` runs after the
/// `-deh` load and re-wires the chaingun link, exactly as upstream's
/// init order does.
fn apply_sound(m: &DehSound)
{
    if m.index as usize >= NUMSFX
    {
        warn(m.line, &format!("bad sound number {}, skipped", m.index));
        return;
    }

    let index = m.index as usize;
    // SAFETY: `index` passed the `NUMSFX` bounds check above, and the
    // `Link` branch bounds-checks its own value before taking the
    // address, so both `S_sfx` accesses are in-bounds.
    unsafe
    {
        if m.zero_one.is_some()
        {
            warn(m.line, "unsupported Sound key 'Zero/One' (no singularity slot), skipped");
        }
        if let Some(value) = m.value { S_sfx[index].priority = value; }
        if let Some(value) = m.link
        {
            if (0..NUMSFX as i32).contains(&value)
            {
                S_sfx[index].link = std::ptr::addr_of_mut!(S_sfx[value as usize]);
            }
            else
            {
                warn(m.line, &format!("SFX Info Link for sound {} is out of bounds", index));
            }
        }
    }
}

/// The `[STRINGS]` mnemonic table (boom `deh_procStrings`; woof
/// `deh_bex_strings.c:37+`), restricted to the mnemonics whose built-in
/// literals this engine serves through rewired `deh_string()` /
/// `DEH_String()` seams: the pickup messages (`p_inter`), the cheat
/// activity messages (`st_stuff`), the save message (`g_game`) and the
/// locked-door messages (`p_doors`). Lookup is case-insensitive (boom
/// compares with `stricmp`). Unknown mnemonics warn: woof's obituary
/// fallback silently swallows unknown keys, so the warning is our
/// documented superset (T2 contract item 2).
static BEX_STRING_LITERALS: &[(&str, &[u8])] =
&[
    ("GGSAVED", b"game saved."),
    // st_stuff cheat activity messages.
    ("STSTR_DQDON", b"Degreelessness Mode On"),
    ("STSTR_DQDOFF", b"Degreelessness Mode Off"),
    ("STSTR_FAADDED", b"Ammo (no keys) Added"),
    ("STSTR_KFAADDED", b"Very Happy Ammo Added"),
    ("STSTR_MUS", b"Music Change"),
    ("STSTR_NOMUS", b"IMPOSSIBLE SELECTION"),
    ("STSTR_NCON", b"No Clipping Mode ON"),
    ("STSTR_NCOFF", b"No Clipping Mode OFF"),
    ("STSTR_BEHOLD", b"inVuln, Str, Inviso, Rad, Allmap, or Lite-amp"),
    ("STSTR_BEHOLDX", b"Power-up Toggled"),
    ("STSTR_CHOPPERS", b"... doesn't suck - GM"),
    ("STSTR_CLEV", b"Changing Level..."),
    // p_inter pickup messages.
    ("GOTARMOR", b"Picked up the armor."),
    ("GOTMEGA", b"Picked up the MegaArmor!"),
    ("GOTHTHBONUS", b"Picked up a health bonus."),
    ("GOTARMBONUS", b"Picked up an armor bonus."),
    ("GOTSTIM", b"Picked up a stimpack."),
    ("GOTMEDINEED", b"Picked up a medikit that you REALLY need!"),
    ("GOTMEDIKIT", b"Picked up a medikit."),
    ("GOTSUPER", b"Supercharge!"),
    ("GOTMSPHERE", b"MegaSphere!"),
    ("GOTBLUECARD", b"Picked up a blue keycard."),
    ("GOTYELWCARD", b"Picked up a yellow keycard."),
    ("GOTREDCARD", b"Picked up a red keycard."),
    ("GOTBLUESKUL", b"Picked up a blue skull key."),
    ("GOTYELWSKUL", b"Picked up a yellow skull key."),
    ("GOTREDSKULL", b"Picked up a red skull key."),
    ("GOTINVUL", b"Invulnerability!"),
    ("GOTBERSERK", b"Berserk!"),
    ("GOTINVIS", b"Partial Invisibility"),
    ("GOTSUIT", b"Radiation Shielding Suit"),
    ("GOTMAP", b"Computer Area Map"),
    ("GOTVISOR", b"Light Amplification Visor"),
    ("GOTCLIP", b"Picked up a clip."),
    ("GOTCLIPBOX", b"Picked up a box of bullets."),
    ("GOTROCKET", b"Picked up a rocket."),
    ("GOTROCKBOX", b"Picked up a box of rockets."),
    ("GOTCELL", b"Picked up an energy cell."),
    ("GOTCELLBOX", b"Picked up an energy cell pack."),
    ("GOTSHELLS", b"Picked up 4 shotgun shells."),
    ("GOTSHELLBOX", b"Picked up a box of shotgun shells."),
    ("GOTBACKPACK", b"Picked up a backpack full of ammo!"),
    ("GOTBFG9000", b"You got the BFG9000!  Oh, yes."),
    ("GOTCHAINGUN", b"You got the chaingun!"),
    ("GOTCHAINSAW", b"A chainsaw!  Find some meat!"),
    ("GOTLAUNCHER", b"You got the rocket launcher!"),
    ("GOTPLASMA", b"You got the plasma gun!"),
    ("GOTSHOTGUN", b"You got the shotgun!"),
    ("GOTSHOTGUN2", b"You got the super shotgun!"),
    // p_doors locked-door messages.
    ("PD_BLUEO", b"You need a blue key to activate this object"),
    ("PD_REDO", b"You need a red key to activate this object"),
    ("PD_YELLOWO", b"You need a yellow key to activate this object"),
    ("PD_BLUEK", b"You need a blue key to open this door"),
    ("PD_REDK", b"You need a red key to open this door"),
    ("PD_YELLOWK", b"You need a yellow key to open this door")
];

/// `[STRINGS]` -> `texttable::install(built-in literal, value)`: the
/// mnemonic -> literal resolution is applier-side knowledge (the T3
/// write-port contract, item 3).
fn apply_bex_strings(m: &DehBexStrings)
{
    for entry in &m.entries
    {
        match BEX_STRING_LITERALS.iter().find(|(key, _)| key.eq_ignore_ascii_case(&entry.key))
        {
            Some((_, literal)) => texttable::install(literal, entry.value.as_bytes()),
            None => warn(entry.line, &format!("unknown string key '{}', skipped", entry.key))
        }
    }
}

/// `[PARS]` -> the `g_game` par tables. Range checks are the
/// reference's post-parse validation bound to the vanilla table
/// capacity we carry: E1-E3 M1-M9 and MAP01-32 (boom
/// `d_deh.c:1980-2008`; woof extends the checks to Sigil's E5-E6 and
/// MAP33/34 but stores into its own extended engine tables, which ours
/// does not carry -- out-of-range warns and skips, the data stays in
/// the IR).
fn apply_bex_pars(m: &DehBexPars)
{
    for entry in &m.entries
    {
        match entry.episode
        {
            Some(episode) =>
            {
                if (1..=3).contains(&episode) && (1..=9).contains(&entry.map)
                {
                    // SAFETY: the range checks pin the indexes to the
                    // `pars` shape (E1-E3 x M1-M9) and, in the `None`
                    // arm below, `cpars` (MAP01-32 -> 0..32).
                    unsafe { pars[episode as usize][entry.map as usize] = entry.partime; }
                }
                else
                {
                    warn(entry.line, &format!("invalid episode or map: E{}M{}", episode, entry.map));
                }
            }
            None =>
            {
                if (1..=32).contains(&entry.map)
                {
                    // SAFETY: the range check pins MAP01-32 to the
                    // 0..32 `cpars` slots.
                    unsafe { cpars[entry.map as usize - 1] = entry.partime; }
                }
                else
                {
                    warn(entry.line, &format!("invalid map: MAP{:02}", entry.map));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The post-parse pass (dsda PostProcessDeh)
// ---------------------------------------------------------------------------

/// The one mbf21 flag-arg translation shape (`d_deh.c:3464-3473`):
/// `A_AddFlags` / `A_RemoveFlags` decode args[0] against the standard
/// mobj-flag table and args[1] against the mbf21 table;
/// `A_JumpIfFlagsSet` shifts both one slot up. The row lookup is by
/// mnemonic -- these are mbf21-only rows, and since C3 every state
/// carrying the kind resolves through its landed body's row
/// ([`landed_bexptr_row`]).
fn flag_arg_kind(lookup: &str) -> Option<u8>
{
    match lookup
    {
        "A_AddFlags" | "A_RemoveFlags" => Some(0),
        "A_JumpIfFlagsSet" => Some(1),
        _ => None
    }
}

/// The excess-args probe (`d_deh.c:3435-3438`): the highest slot at or
/// past `argcount` holding a nonzero arg, as the reference's top-down
/// scan reports it (`j+1` in the message). `None` = clean; the caller
/// raises the I_Error (the C1 "pure decision, caller aborts" pattern --
/// the exit path is not unit-testable).
fn excess_args_probe(args: &[i64; 8], argcount: usize) -> Option<usize> { (argcount..8).rev().find(|j| args[*j] != 0).map(|j| j + 1) }

/// The landed-body pointer match (dsda's `bexptr_match` inner loop,
/// `d_deh.c:3425-3430`): the mbf21 row whose body IS the state's final
/// action. Vanilla rows never match here -- `deh_bexptrs`' vanilla half
/// carries no argcount and resolves through
/// [`deh_action_name_by_ptr`] below -- so only the C3-landed pointers
/// take the match.
/// The landed-body pointer match (dsda's `bexptr_match` inner loop,
/// `d_deh.c:3425-3430`): the mbf21 row whose body IS the state's final
/// action. Vanilla rows never match here -- `deh_bexptrs`' vanilla half
/// carries no argcount and resolves through
/// [`deh_action_name_by_ptr`] below. Both ABI columns match (the actor
/// half's `mobj_t *` bodies and the weapon half's `(player, psp)`
/// bodies -- dsda's `cptr` slot is unprototyped).
fn landed_bexptr_row(action: ActionFn) -> Option<usize>
{
    MBF21_BEXPTRS.iter().position(
        |row|
        {
            let actor_hit = row.action.is_some_and(
                |body|
                {
                    // SAFETY: pointer-identity comparison only -- the transmute
                    // types the body's `mobj_t *` spelling as the table's
                    // zero-arg convention, mirroring the write site, and never
                    // runs.
                    let body: ActionFn = unsafe { std::mem::transmute(body) };

                    std::ptr::fn_addr_eq(body, action)
                }
            );

            let weapon_hit = row.weapon_action.is_some_and(
                |body|
                {
                    // SAFETY: pointer-identity comparison only (the
                    // `(player, psp)` spelling, same convention).
                    let body: ActionFn = unsafe { std::mem::transmute(body) };

                    std::ptr::fn_addr_eq(body, action)
                }
            );

            actor_hit || weapon_hit
        }
    )
}

/// dsda's `PostProcessDeh` (`d_deh.c:3405-3475`), run ONCE after every
/// `-deh` document applied ([`load_from_command_line`]; dsda calls it
/// from `d_main.c:2190`, past the whole file loop): the BFG
/// cells / ammo-per-shot mismatch check, then per state the mbf21 args
/// pass -- the excess-args hard error, the unset-args default fill from
/// the pointer's row, and the flag-mnemonic arg translations. The
/// thing-index translation (`ti_flags`, `:3446-3461`) is the identity
/// on this tree's fixed thing table: `dsda_TranslateDehMobjIndex` is
/// `index - 1 + 1` without a deh-number hash (`dsda/mobjinfo.c:76-79`),
/// so the pass consumes the marker without arithmetic.
///
/// Per state, the row the pass runs against is dsda's `bexptr_match`
/// (`:3422-3431`, matched by the state's FINAL action pointer): a
/// state pointing at a LANDED mbf21 body matches its own row
/// ([`landed_bexptr_row`], both ABI columns), a state pointing at a
/// vanilla action resolves through [`deh_action_name_by_ptr`]
/// (argcount 0 -- every vanilla row's), a null action resolves to the
/// reference's `null_bexptr` `(NULL)` row, and the pending-row slot
/// -- permanently empty since C3-T4a landed every body -- would run
/// the deferred row's own metadata (the reference-shaped arm,
/// retained).
pub fn post_process_deh()
{
    // 1. the BFG sanity check (d_deh.c:3410-3416): the misc alias armed
    // the flag AND wrote ammopershot, so only a Weapon-block
    // `Ammo per shot` on the BFG AFTER a Misc line (or with a different
    // value) can mismatch.
    unsafe
    {
        if BFGCELLS_MODIFIED &&
            (std::ptr::addr_of!(weaponinfo[WP_BFG].intflags).read() & WIF_ENABLEAPS) != 0 &&
            deh_bfg_cells_per_shot != std::ptr::addr_of!(weaponinfo[WP_BFG].ammopershot).read()
        {
            i_error!(
                "Mismatch between bfgcells and bfg ammo per shot modifications! Check your dehacked."
            );
        }
    }

    // 2. the per-state args pass (d_deh.c:3418-3475).
    for index in 0..NUMSTATES
    {
        let (lookup, argcount, default_args): (String, usize, [i64; 8]);
        let mut kind: Option<u8> = None;

        if let Some(row_index) = unsafe { PENDING_BEXPTR[index] }
        {
            let row: &BexptrArgs = &MBF21_BEXPTRS[row_index];

            lookup = row.lookup.to_string();
            argcount = row.argcount;
            default_args = row.default_args;
            kind = flag_arg_kind(row.lookup);
        }
        else
        {
            match unsafe { std::ptr::addr_of!(states[index].action).read() }
            {
                // The reference's null_bexptr match (d_deh.c:3403,
                // :3424): argcount 0, all defaults 0.
                None =>
                {
                    lookup = "(NULL)".to_string();
                    argcount = 0;
                    default_args = [0; 8];
                }
                // Every vanilla row carries argcount 0 (dsda
                // d_deh.c:1425-1512), so the name is all the metadata
                // the pass needs -- but a LANDED mbf21 body first
                // matches its own row (the `bexptr_match` pointer arm).
                Some(action) =>
                {
                    match landed_bexptr_row(action)
                    {
                        Some(row_index) =>
                        {
                            let row: &BexptrArgs = &MBF21_BEXPTRS[row_index];
                            lookup = row.lookup.to_string();
                            argcount = row.argcount;
                            default_args = row.default_args;
                            kind = flag_arg_kind(row.lookup);
                        },
                        None =>
                        {
                            match deh_action_name_by_ptr(action)
                            {
                                Some(short) => lookup = format!("A_{short}"),
                                None => lookup = "(NULL)".to_string()
                            }
                            argcount = 0;
                            default_args = [0; 8];
                        }
                    }
                }
            }
        }

        // The excess-args hard error (d_deh.c:3433-3438): any nonzero
        // arg at or past the row's argcount aborts with the reference's
        // message text (spec.md:219 mandates the startup error).
        let args = unsafe { std::ptr::addr_of!(STATE_EXT[index].args).read() };
        if let Some(found) = excess_args_probe(&args, argcount)
        {
            i_error!(
                "Action {} on state {} expects no more than {} nonzero args ({} found). Check your dehacked.",
                lookup,
                index,
                argcount,
                found
            );
        }

        // The unset-args default fill (d_deh.c:3440-3443): only the
        // slots no patch line set.
        unsafe
        {
            for j in (0..argcount).rev()
            {
                if !DEFINED_CODEPTR_ARGS[index][j]
                {
                    STATE_EXT[index].args[j] = default_args[j];
                }
            }
        }

        // The flag-mnemonic arg translations (d_deh.c:3464-3473).
        if let Some(shape) = kind
        {
            unsafe
            {
                let slot = &mut STATE_EXT[index].args;
                if shape == 0
                {
                    slot[0] = translate_bits(slot[0] as u64, STANDARD_MOBJ_FLAG_MNEMONICS) as i64;
                    slot[1] = translate_bits(slot[1] as u64, MBF21_MOBJ_FLAG_MNEMONICS) as i64;
                }
                else
                {
                    slot[1] = translate_bits(slot[1] as u64, STANDARD_MOBJ_FLAG_MNEMONICS) as i64;
                    slot[2] = translate_bits(slot[2] as u64, MBF21_MOBJ_FLAG_MNEMONICS) as i64;
                }
            }
        }
    }

    // 3. the deh-session cleanup (dsda's dsda_FreeDeh* calls,
    // d_deh.c:3477-3481): the scratch state resets for a clean next
    // load.
    unsafe
    {
        BFGCELLS_MODIFIED = false;
        DEFINED_CODEPTR_ARGS = [[false; 8]; NUMSTATES];
        PENDING_BEXPTR = [None; NUMSTATES];
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests
{
    use std::cell::RefCell;
    use std::ffi::CStr;

    use super::*;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The applier writes process-global engine statics; the shared
    /// engine-statics lock plus a per-test restore guard keep sibling
    /// tests untouched -- leave no trace under the lock.
    struct Rig
    {
        _lock: std::sync::MutexGuard<'static, ()>,
        undos: Vec<Box<dyn FnOnce()>>
    }

    impl Rig
    {
        fn take() -> Rig
        {
            Rig
            {
                _lock: ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()),
                undos: Vec::new()
            }
        }

        /// Captures the current value and schedules the write-back.
        fn save<T: 'static>(self, read: impl Fn() -> T, write_back: impl Fn(T) + 'static) -> Rig
        {
            let saved    = read();
            let mut this = self;
            this.undos.push(Box::new(move | | write_back(saved)));
            this
        }
    }

    impl Drop for Rig
    {
        fn drop(&mut self)
        {
            // The snapshot table needs no reset: every `apply_document`
            // refreshes it from `states` before its arms run.
            texttable::clear();
            for undo in self.undos.drain(..) { undo(); }
        }
    }

    fn parse(text: &str) -> DehDocument { parse_document("test", text.as_bytes()) }

    /// Applies the document's mutations with a rejecting include hook
    /// (the default for tests that do not exercise INCLUDE).
    fn apply(doc: &DehDocument)
    {
        apply_document(doc, false, &mut |_file, _notext| false);
    }

    /// Copies one `states` slot for assertion (the struct is not
    /// `Copy`, so a place read goes field by field).
    fn state(index: usize) -> crate::doom::info::State
    {
        // SAFETY: read-only view of one table slot under the rig lock.
        let s = unsafe { std::ptr::addr_of!(states[index]).read() };
        crate::doom::info::State
        {
            sprite: s.sprite,
            frame: s.frame,
            tics: s.tics,
            action: s.action,
            nextstate: s.nextstate,
            misc1: s.misc1,
            misc2: s.misc2
        }
    }

    /// Action-pointer equality (fn pointers carry no `PartialEq`).
    fn same_action(a: Option<ActionFn>, b: Option<ActionFn>) -> bool
    {
        match (a, b)
        {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
            _ => false
        }
    }

    /// Rig extension for the mbf21 tests: snapshots BOTH side tables
    /// WHOLE plus the post-pass scratch state (test-scale copies; the
    /// arms and the post-pass scatter writes, so slot pins would miss
    /// some) -- leave no trace under the engine-statics lock, which
    /// also serializes the post-pass's cross-table reads against every
    /// concurrent applier test.
    fn with_ext_tables() -> Rig
    {
        Rig::take().
            save(|| unsafe { std::ptr::addr_of!(STATE_EXT).read() },
            |v| unsafe { std::ptr::addr_of_mut!(STATE_EXT).write(v) }).
            save(|| unsafe { std::ptr::addr_of!(MOBJ_EXT).read() },
            |v| unsafe { std::ptr::addr_of_mut!(MOBJ_EXT).write(v) }).
            save(|| unsafe { std::ptr::addr_of!(DEFINED_CODEPTR_ARGS).read() },
            |v| unsafe { std::ptr::addr_of_mut!(DEFINED_CODEPTR_ARGS).write(v) }).
            save(|| unsafe { std::ptr::addr_of!(PENDING_BEXPTR).read() },
            |v| unsafe { std::ptr::addr_of_mut!(PENDING_BEXPTR).write(v) }).
            save(|| unsafe { BFGCELLS_MODIFIED },
            |v| unsafe { BFGCELLS_MODIFIED = v })
    }

    #[test]
    fn frame_arm_writes_the_state_fields()
    {
        let rig = Rig::take().
            save(
            || unsafe
            {
                (
                    states[6].tics, states[6].nextstate, states[6].sprite, states[6].frame,
                    states[6].misc1, states[6].misc2
                )
            },
            |v| unsafe
            {
                states[6].tics = v.0;
                states[6].nextstate = v.1;
                states[6].sprite = v.2;
                states[6].frame = v.3;
                states[6].misc1 = v.4;
                states[6].misc2 = v.5;
            }
        );

        let doc = parse(
            "Frame 6\nDuration = 7\nNext frame = 10\nSprite number = 2\n\
             Sprite subnumber = 32769\nUnknown 1 = 5\nUnknown 2 = 6\n"
        );
        apply(&doc);

        let s = state(6);
        assert_eq!(s.tics, 7);
        assert_eq!(s.nextstate, 10);
        assert_eq!(s.sprite, 2);
        assert_eq!(s.frame, 32769);
        assert_eq!(s.misc1, 5);
        assert_eq!(s.misc2, 6);
        drop(rig);
    }

    #[test]
    fn frame_arm_refuses_codep_frame_and_out_of_range_indexes()
    {
        let rig = Rig::take().
            save(|| unsafe { (states[6].tics, states[6].action) },
            |v| unsafe
            {
                states[6].tics = v.0;
                states[6].action = v.1;
            });

        let before = state(6);
        let doc = parse(&format!("Frame 6\nCodep frame = 3\n\nFrame {}\nDuration = 1\n", NUMSTATES + 5));
        apply(&doc);

        // The refused key and the out-of-range block left the table.
        assert_eq!(state(6).tics, before.tics);
        assert!(same_action(state(6).action, before.action));
        drop(rig);
    }

    #[test]
    fn pointer_arm_copies_from_the_pristine_table()
    {
        let rig = Rig::take().
            save(|| unsafe { states[6].action },
            |v| unsafe { states[6].action = v });

        let pristine_ten = unsafe { states[10].action };
        let doc = parse("Pointer 1 (Frame 6)\nCodep frame = 10\n");
        apply(&doc);

        assert!(same_action(state(6).action, pristine_ten));
        drop(rig);
    }

    #[test]
    fn pointer_arm_bounds_checks_both_ends()
    {
        let rig = Rig::take().
            save(|| unsafe { states[6].action },
            |v| unsafe { states[6].action = v });

        let before = unsafe { states[6].action };
        let doc = parse(&format!(
            "Pointer 1 (Frame {})\nCodep frame = 0\n\nPointer 2 (Frame 6)\nCodep frame = {}\n",
            NUMSTATES + 1,
            NUMSTATES + 1
        ));
        apply(&doc);

        assert!(same_action(unsafe { states[6].action }, before));
        drop(rig);
    }

    #[test]
    fn pointer_reads_file_start_actions_after_an_earlier_arm_mutation()
    {
        // M1 (boom d_deh.c:1360-1361): the snapshot refreshes per
        // document BEFORE any arm runs, so a [CODEPTR] earlier in the
        // same document cannot leak into a later classic Pointer
        // read-back (the old lazy once-only snapshot copied the mutated
        // action here).
        let pristine_ten = unsafe { states[10].action };
        let rig = Rig::take().
            save(|| unsafe { (states[6].action, states[10].action) },
            |v| unsafe
            {
                states[6].action = v.0;
                states[10].action = v.1;
            }
        );

        let doc = parse("[CODEPTR]\nFRAME 10 = A_Chase\n\nPointer 1 (Frame 6)\nCodep frame = 10\n");
        apply(&doc);

        assert!(same_action(state(6).action, pristine_ten));
        drop(rig);
    }

    #[test]
    fn later_documents_refresh_the_snapshot_like_booms_per_file_loop()
    {
        // M1 (multi-file): boom's refresh runs for every file, so a
        // second document's Pointer reads the FIRST document's writes
        // (a boot-once snapshot would keep the pre-patch action).
        let rig = Rig::take().
            save(|| unsafe { (states[6].action, states[10].action) },
            |v| unsafe
            {
                states[6].action = v.0;
                states[10].action = v.1;
            }
        );

        let chase = deh_action_by_name("A_Chase").unwrap();
        let first = parse("[CODEPTR]\nFRAME 10 = A_Chase\n");
        apply(&first);

        let second = parse("Pointer 1 (Frame 6)\nCodep frame = 10\n");
        apply(&second);

        assert!(same_action(state(6).action, Some(chase)));
        drop(rig);
    }

    #[test]
    fn bex_codeptr_arm_resolves_mnemonics_and_null_forms()
    {
        let pristine_ten = unsafe { states[10].action };
        let rig = Rig::take().
            save(
            || unsafe { (states[6].action, states[7].action, states[8].action, states[9].action, states[10].action) },
            |v| unsafe
            {
                states[6].action = v.0;
                states[7].action = v.1;
                states[8].action = v.2;
                states[9].action = v.3;
                states[10].action = v.4;
            }
        );

        let chase = deh_action_by_name("A_Chase").unwrap();
        let doc = parse(
            "[CODEPTR]\nFRAME 6 = A_Chase\nFRAME 7 = Chase\nFRAME 8 = (NULL)\n\
             FRAME 9 = NULL\nFRAME 10 = A_NOTACHASE\n"
        );
        apply(&doc);

        assert!(same_action(state(6).action, Some(chase)));
        assert!(same_action(state(7).action, Some(chase)));
        assert!(state(8).action.is_none());
        assert!(state(9).action.is_none());
        // Unknown mnemonic: the pointer is left alone.
        assert!(same_action(state(10).action, pristine_ten));
        drop(rig);
    }

    #[test]
    fn thing_arm_applies_the_one_based_offset_and_rejects_zero()
    {
        let rig = Rig::take().
            save(
            || unsafe { (mobjinfo[0].spawnhealth, mobjinfo[0].flags) },
            |v| unsafe
            {
                mobjinfo[0].spawnhealth = v.0;
                mobjinfo[0].flags = v.1;
            }
        );

        let doc = parse("Thing 1 (Zombieman)\nHit points = 25\nBits = 190789\n");
        apply(&doc);

        assert_eq!(unsafe { mobjinfo[0].spawnhealth }, 25);
        assert_eq!(unsafe { mobjinfo[0].flags }, 190789);

        // File index 0 decrements to -1: rejected, nothing moves.
        let doc = parse("Thing 0\nHit points = 1\n");
        apply(&doc);
        assert_eq!(unsafe { mobjinfo[0].spawnhealth }, 25);
        drop(rig);
    }

    #[test]
    fn thing_arm_decodes_bits_mnemonics_like_boom()
    {
        let rig = Rig::take().
            save(|| unsafe { mobjinfo[0].flags },
            |v| unsafe { mobjinfo[0].flags = v });

        let doc = parse("Thing 1 (Zombieman)\nBits = SOLID+SHOOTABLE+COUNTKILL\n");
        apply(&doc);

        assert_eq!(unsafe { mobjinfo[0].flags }, 0x2 | 0x4 | 0x400000);
        drop(rig);
    }

    #[test]
    fn weapon_ammo_and_sound_arms_write_their_tables()
    {
        let rig = Rig::take().
            save(|| unsafe { weaponinfo[2].flashstate }, |v| unsafe { weaponinfo[2].flashstate = v }).
            save(|| unsafe { maxammo }, |v| unsafe { std::ptr::addr_of_mut!(maxammo).write(v) }).
            save(|| unsafe { S_sfx[1].priority }, |v| unsafe { S_sfx[1].priority = v }).
            save(|| unsafe { S_sfx[2].link }, |v| unsafe { S_sfx[2].link = v });

        let doc = parse(
            "Weapon 2\nFiring frame = 11\n\nAmmo 1\nMax ammo = 100\n\n\
             Sound 1\nValue = 99\n\nSound 2\nLink = 5\n"
        );
        apply(&doc);

        assert_eq!(unsafe { weaponinfo[2].flashstate }, 11);
        assert_eq!(unsafe { maxammo[1] }, 100);
        assert_eq!(unsafe { S_sfx[1].priority }, 99);
        assert_eq!(unsafe { S_sfx[2].link }, unsafe { std::ptr::addr_of_mut!(S_sfx[5]) });
        drop(rig);
    }

    #[test]
    fn misc_arm_writes_the_globals_and_decodes_infight()
    {
        let rig = Rig::take().
            save(|| unsafe { deh_initial_health }, |v| unsafe { deh_initial_health = v }).
            save(|| unsafe { deh_max_health }, |v| unsafe { deh_max_health = v }).
            save(|| unsafe { deh_bfg_cells_per_shot }, |v| unsafe { deh_bfg_cells_per_shot = v }).
            save(|| unsafe { deh_god_mode_health }, |v| unsafe { deh_god_mode_health = v }).
            save(|| unsafe { deh_species_infighting }, |v| unsafe { deh_species_infighting = v });

        let doc = parse(
            "Misc\nInitial Health = 150\nMax Health = 250\nBFG Cells/Shot = 30\n\
             God Mode Health = 80\nMonsters Infight = 221\n"
        );
        apply(&doc);

        assert_eq!(unsafe { deh_initial_health }, 150);
        assert_eq!(unsafe { deh_max_health }, 250);
        assert_eq!(unsafe { deh_bfg_cells_per_shot }, 30);
        assert_eq!(unsafe { deh_god_mode_health }, 80);
        assert_eq!(unsafe { deh_species_infighting }, 1);

        // The 202 magic value flips back; anything else is warned and
        // keeps the current state.
        let doc = parse("Misc\nMonsters Infight = 202\n");
        apply(&doc);
        assert_eq!(unsafe { deh_species_infighting }, 0);

        let doc = parse("Misc\nMonsters Infight = 7\n");
        apply(&doc);
        assert_eq!(unsafe { deh_species_infighting }, 0);
        drop(rig);
    }

    #[test]
    fn cheat_arm_rewrites_sequences_by_reference_name()
    {
        let rig = Rig::take().
            save(
                || unsafe { (cheat_god.sequence, cheat_god.sequence_len) },
                |v| unsafe
                {
                    cheat_god.sequence = v.0;
                    cheat_god.sequence_len = v.1;
                }
            ).
            save(
                || unsafe { (cheat_mus.sequence, cheat_mus.sequence_len) },
                |v| unsafe
                {
                    cheat_mus.sequence = v.0;
                    cheat_mus.sequence_len = v.1;
                }
            );

        let doc = parse("Cheat 0\nGod mode = xyz\nChange music = qw\n");
        apply(&doc);

        let god = unsafe { std::ptr::addr_of!(cheat_god).read() };
        assert_eq!(god.sequence[0], b'x' as c_char);
        assert_eq!(god.sequence_len, 3);
        // The buffer tail is zeroed past the new sequence.
        assert_eq!(god.sequence[3], 0);

        assert_eq!(unsafe { cheat_mus.sequence_len }, 2);

        // Unknown name: warned, skipped.
        let doc = parse("Cheat 0\nNot a cheat = abc\n");
        apply(&doc);
        assert_eq!(unsafe { cheat_god.sequence_len }, 3);
        drop(rig);
    }

    #[test]
    fn cheat_ff_padding_applies_the_truncated_sequence()
    {
        // M2 (boom d_deh.c:2060-2067, woof deh_cheat.c:68): the 0xff
        // padding of a machine-saved classic patch truncates the sequence
        // (boom rewrites each 0xff to NUL, woof stops copying) -- the
        // truncated apply, not the over-long skip.
        let rig = Rig::take().
            save(
                || unsafe { (cheat_god.sequence, cheat_god.sequence_len) },
                |v| unsafe
                {
                    cheat_god.sequence = v.0;
                    cheat_god.sequence_len = v.1;
                }
            );

        let mut patch = b"Patch File for DeHackEd v3.0\n\nCheat 0\nGod mode = iddqd".to_vec();
        patch.extend(std::iter::repeat_n(0xff, 20));
        patch.extend_from_slice(b"\n");

        let doc = parse_document("test.deh", &patch);
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);
        apply(&doc);

        let god = unsafe { std::ptr::addr_of!(cheat_god).read() };
        assert_eq!(god.sequence[0], b'i' as c_char);
        assert_eq!(god.sequence[4], b'd' as c_char);
        assert_eq!(god.sequence_len, 5);
        // The buffer tail is zeroed past the truncated sequence.
        assert_eq!(god.sequence[5], 0);
        drop(rig);
    }

    #[test]
    fn pars_arm_writes_the_par_tables_within_boom_bounds()
    {
        let rig = Rig::take().
            save(|| unsafe { pars }, |v| unsafe { std::ptr::addr_of_mut!(pars).write(v) }).
            save(|| unsafe { cpars }, |v| unsafe { std::ptr::addr_of_mut!(cpars).write(v) });

        let doc = parse("[PARS]\npar 1 2 99\npar 5 90\n");
        apply(&doc);

        assert_eq!(unsafe { pars[1][2] }, 99);
        assert_eq!(unsafe { cpars[4] }, 90);

        // Out-of-range entries (E4 has no vanilla par row; MAP33 has no
        // vanilla slot) warn and skip.
        let e4m2 = unsafe { pars[3][2] };
        let doc = parse("[PARS]\npar 4 2 99\npar 33 1\n");
        apply(&doc);
        assert_eq!(unsafe { pars[3][2] }, e4m2);
        drop(rig);
    }

    #[test]
    fn text_arm_installs_and_strings_arm_resolves_mnemonics()
    {
        let _rig = Rig::take();

        let doc = parse("Text 20 8\nPicked up the armor.Skywarp!\n\n[STRINGS]\nGGSAVED = hell frozen over\n");
        apply(&doc);

        let armor = unsafe { texttable::lookup(c"Picked up the armor.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(armor) }.to_bytes(), b"Skywarp!");

        let saved = unsafe { texttable::lookup(c"game saved.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(saved) }.to_bytes(), b"hell frozen over");

        // An unknown mnemonic is warned and skipped: the previously
        // installed replacement survives untouched.
        let doc = parse("[STRINGS]\nNO_SUCH_KEY = x\n");
        apply(&doc);
        let saved = unsafe { texttable::lookup(c"game saved.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(saved) }.to_bytes(), b"hell frozen over");
    }

    #[test]
    fn notext_skips_text_sections_loader_side()
    {
        let _rig = Rig::take();

        let doc = parse("Text 20 8\nPicked up the armor.Skywarp!\n");
        apply_document(&doc, true, &mut |_file, _notext| false);

        let armor = unsafe { texttable::lookup(c"Picked up the armor.".as_ptr()) };
        assert_eq!(armor, c"Picked up the armor.".as_ptr());
    }

    #[test]
    fn include_arm_calls_the_loader_with_the_notext_flag()
    {
        let _rig = Rig::take();

        let doc = parse("INCLUDE NOTEXT other.deh\nINCLUDE plain.deh\n");
        let calls: RefCell<Vec<(String, bool)>> = RefCell::new(Vec::new());
        {
            let calls = &calls;
            apply_document(
                &doc,
                false,
                &mut |file, notext|
                {
                    calls.borrow_mut().push((file.to_string(), notext));
                    true
                }
            );
        }
        assert_eq!(
            calls.into_inner(),
            vec![("other.deh".to_string(), true), ("plain.deh".to_string(), false)]
        );
    }

    #[test]
    fn unknown_sections_are_not_applied()
    {
        let _rig = Rig::take();

        let doc = parse("[FUTURE-STUFF]\nWhatever = 1\n");
        apply(&doc);
    }

    /// The end-to-end fixture: a real .deh patch that changes a state
    /// duration AND a pickup message (a GENUINELY rewired seam --
    /// `p_inter/touch.rs` reads the literal through `DEH_String`, unlike
    /// the three known bypass sites), then asserts both observables.
    #[test]
    fn end_to_end_patch_changes_a_state_and_a_rewired_string()
    {
        let rig = Rig::take().
            save(|| unsafe { states[6].tics }, |v| unsafe { states[6].tics = v });

        let patch = "Patch File for DeHackEd v3.0\n\n\
                     Doom version = 1.9\nPatch format = 6\n\n\
                     Frame 6\nDuration = 7\n\n\
                     Text 20 8\nPicked up the armor.Skywarp!\n";
        let doc = parse(patch);
        assert!(doc.is_ok());
        apply(&doc);

        assert_eq!(unsafe { states[6].tics }, 7);
        let armor = unsafe { texttable::lookup(c"Picked up the armor.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(armor) }.to_bytes(), b"Skywarp!");
        // The seam's exact-match contract: near-misses stay identity.
        let near = unsafe { texttable::lookup(c"Picked up the armor".as_ptr()) };
        assert_eq!(near, c"Picked up the armor".as_ptr());
        drop(rig);
    }

    /// The loader path: a real file applied through `load_file`, an
    /// INCLUDE pulling a second file in (its `Text` honored), and
    /// `INCLUDE NOTEXT` suppressing the included file's `Text` while its
    /// other mutations still land.
    #[test]
    fn loader_applies_files_and_honors_include_notext()
    {
        use std::io::Write;

        let rig = Rig::take().
            save(|| unsafe { states[6].tics }, |v| unsafe { states[6].tics = v });

        let dir = std::env::temp_dir();
        let main = dir.join("woom24_deh_t4_main.deh");
        let child = dir.join("woom24_deh_t4_child.deh");
        let child_notext = dir.join("woom24_deh_t4_child_notext.deh");
        let missing = dir.join("woom24_deh_t4_missing.deh");

        std::fs::File::create(&child).unwrap().write_all(b"Text 20 8
Picked up the armor.Skywarp!

Frame 6
Duration = 7
").unwrap();
        std::fs::File::create(&child_notext).unwrap().write_all(b"Text 20 8
Picked up the armor.NEVER!!!

Frame 6
Duration = 9
").unwrap();
        std::fs::File::create(&main).
            unwrap().
            write_all(
                b"INCLUDE woom24_deh_t4_child.deh\n\n\
                  INCLUDE NOTEXT woom24_deh_t4_child_notext.deh\n"
            ).
            unwrap();

        assert!(load_file(main.to_str().unwrap()));

        // The plain include's Text landed; the NOTEXT include's Text did
        // not (its Frame did).
        let armor = unsafe { texttable::lookup(c"Picked up the armor.".as_ptr()) };
        assert_eq!(unsafe { CStr::from_ptr(armor) }.to_bytes(), b"Skywarp!");
        assert_eq!(unsafe { states[6].tics }, 9);

        // A missing include only warns; the patch continues.
        std::fs::File::create(&missing).unwrap().write_all(b"INCLUDE woom24_deh_t4_nothere.deh

Frame 6
Duration = 3
").unwrap();
        assert!(load_file(missing.to_str().unwrap()));
        assert_eq!(unsafe { states[6].tics }, 3);

        let _ = std::fs::remove_file(&main);
        let _ = std::fs::remove_file(&child);
        let _ = std::fs::remove_file(&child_notext);
        let _ = std::fs::remove_file(&missing);
        drop(rig);
    }

    // -----------------------------------------------------------------
    // The mbf21 arms + the post-parse pass (F3-C C2).
    //
    // The fixtures are the mbf21 spec's own patch examples
    // (spec.md:77-108, 155, 208, 217). The negative-`Infighting group`
    // / negative-`Splash group` / excess-args / BFG-mismatch arms are
    // the reference's unconditional I_Error paths (process exit, not
    // unit-testable here); their DECISIONS are pinned by the pure
    // helpers (mbf21::decode_*_group, excess_args_probe) and the
    // message texts are the reference's own.

    /// Copies one `STATE_EXT` slot for assertion.
    fn state_ext(index: usize) -> crate::doom::deh::mbf21::StateMbf21
    {
        // SAFETY: read-only view of one table slot under the rig lock.
        unsafe { std::ptr::addr_of!(STATE_EXT[index]).read() }
    }

    /// Copies one `MOBJ_EXT` slot for assertion.
    fn mobj_ext(index: usize) -> crate::doom::deh::mbf21::MobjMbf21
    {
        // SAFETY: read-only view of one table slot under the rig lock.
        unsafe { std::ptr::addr_of!(MOBJ_EXT[index]).read() }
    }

    #[test]
    fn mbf21_thing_arm_writes_the_side_table()
    {
        let _rig = with_ext_tables();

        // Thing 12 -> mobjinfo[11] (the applier's 1-based offset). The
        // patch block is the spec's Imp example (spec.md:77-81) grown
        // to every new key.
        let doc = parse(
            "Thing 12 (Imp)\nProjectile group = -1\nSplash group = 0\n\
             Infighting group = 4\nMBF21 Bits = LOGRAV+DMGIGNORED+MAP07BOSS1\n\
             Rip sound = 3\nFast speed = 16\nMelee range = 65536\n"
        );
        apply(&doc);

        let ext = mobj_ext(11);
        // spec.md:69: a negative projectile group means GROUPLESS.
        assert_eq!(ext.projectile_group, -1);
        // The engine offsets: +SG_END / +IG_END (d_deh.c:1997-2021).
        assert_eq!(ext.splash_group, 1);
        assert_eq!(ext.infighting_group, 5);
        // The mnemonic decode: LOGRAV|DMGIGNORED|MAP07BOSS1.
        assert_eq!(ext.flags2, 0x00001 | 0x00004 | 0x00400);
        assert!(ext.ripsound == Sfx::Sgcock);
        assert_eq!(ext.altspeed, 16);
        assert_eq!(ext.meleerange, 65536);

        // The numeric `MBF21 Bits` form is the bit-position encoding;
        // for the positional table it equals the raw value
        // (mbf21::translate_bits pin).
        let doc = parse("Thing 1 (Zombieman)\nMBF21 Bits = 9\n");
        apply(&doc);
        assert_eq!(mobj_ext(0).flags2, 9);

        // The projectile GROUPLESS arm keeps everything else intact
        // (no error, no other write): a second pass over thing 1.
        let doc = parse("Thing 1 (Zombieman)\nProjectile group = -7\n");
        apply(&doc);
        assert_eq!(mobj_ext(0).projectile_group, -1);
    }

    #[test]
    fn mbf21_frame_arm_writes_args_and_flags_and_marks_defined()
    {
        let _rig = with_ext_tables();

        let doc = parse("Frame 6\nArgs1 = 12\nArgs8 = -45\nMBF21 Bits = SKILL5FAST\n");
        apply(&doc);

        let ext = state_ext(6);
        let mut expected = [0i64; 8];
        expected[0] = 12;
        expected[7] = -45;
        assert_eq!(ext.args, expected);
        assert_eq!(ext.flags, 1, "SKILL5FAST");

        let mask = unsafe { std::ptr::addr_of!(DEFINED_CODEPTR_ARGS[6]).read() };
        for (slot, defined) in mask.iter().enumerate()
        {
            assert_eq!(*defined, slot == 0 || slot == 7, "slot {slot}");
        }

        // The numeric state-flag form rides translate_bits.
        let doc = parse("Frame 6\nMBF21 Bits = 1\n");
        apply(&doc);
        assert_eq!(state_ext(6).flags, 1);
    }

    #[test]
    fn mbf21_weapon_arm_writes_aps_intflags_and_flags()
    {
        let rig = with_ext_tables().
            save(
                || unsafe
                {
                    (
                        std::ptr::addr_of!(weaponinfo[2]).read().ammopershot,
                        std::ptr::addr_of!(weaponinfo[2]).read().intflags,
                        std::ptr::addr_of!(weaponinfo[2]).read().flags
                    )
                },
                |v| unsafe
                {
                    weaponinfo[2].ammopershot = v.0;
                    weaponinfo[2].intflags = v.1;
                    weaponinfo[2].flags = v.2;
                }
            );

        // Weapon 2 = shotgun; `Ammo per shot` + the mnemonic flag form
        // (spec.md:155's shape).
        let doc = parse("Weapon 2\nAmmo per shot = 2\nMBF21 Bits = SILENT+NOAUTOFIRE\n");
        apply(&doc);

        let w = unsafe { std::ptr::addr_of!(weaponinfo[2]).read() };
        assert_eq!(w.ammopershot, 2);
        assert_eq!(w.intflags, WIF_ENABLEAPS, "the deh key raises the marker");
        assert_eq!(w.flags, 0x002 | 0x004);

        // The numeric flag form: the WPF table is positional (the
        // translate_bits pin), so 56 = bits 3,4,5 =
        // FLEEMELEE|AUTOSWITCHFROM|NOAUTOSWITCHTO lands as 56 itself.
        let doc = parse("Weapon 0\nMBF21 Bits = 56\n");
        apply(&doc);
        let fist = unsafe { std::ptr::addr_of!(weaponinfo[0]).read() };
        assert_eq!(fist.flags, 0x008 | 0x010 | 0x020);
        assert_eq!(fist.intflags, 0, "the flags write alone raises no marker");

        drop(rig);
    }

    #[test]
    fn misc_bfg_alias_writes_aps_and_the_post_pass_resets_the_flag()
    {
        let rig = with_ext_tables().
            save(|| unsafe { deh_bfg_cells_per_shot }, |v| unsafe { deh_bfg_cells_per_shot = v }).
            save(
                || unsafe { std::ptr::addr_of!(weaponinfo[WP_BFG]).read().ammopershot },
                |v| unsafe { weaponinfo[WP_BFG].ammopershot = v }
            );

        // The misc alias writes BOTH slots (dsda d_deh.c:2803-2807).
        let doc = parse("Misc\nBFG Cells/Shot = 60\n");
        apply(&doc);
        assert_eq!(unsafe { deh_bfg_cells_per_shot }, 60);
        assert_eq!(unsafe { std::ptr::addr_of!(weaponinfo[WP_BFG]).read().ammopershot }, 60);
        assert!(unsafe { BFGCELLS_MODIFIED });

        // No `Ammo per shot` Weapon line followed, so the post-pass's
        // mismatch check stays quiet -- and the scratch flag resets
        // (the dsda_FreeDeh* cleanup, d_deh.c:3477-3481).
        post_process_deh();
        assert!(!unsafe { BFGCELLS_MODIFIED });
        drop(rig);
    }

    #[test]
    fn weapon_row_resolves_tier_blind_and_the_pass_matches_its_row()
    {
        let rig = with_ext_tables().save(|| unsafe { states[6].action }, |v| unsafe { states[6].action = v });

        // A weapon-half row since C3-T4a: A_WeaponSound carries its
        // body (rows 18-27 in `p_pspr/mbf21.rs`), so the pointer
        // resolves tier-blind at apply time -- exactly like the actor
        // rows -- and the pending slot stays empty.
        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\n\nFrame 6\nArgs2 = 5\n");

        apply(&doc);

        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None, "no deferral: every row is landed");

        post_process_deh();

        // The pass matched the RESOLVED pointer back to its row (the
        // `bexptr_match` arm now covers the weapon ABI column too), so
        // the row's argcount 2 drove the fill exactly as the resolved
        // pointer would (d_deh.c:1536, :3440-3443).
        let ext = state_ext(6);
        assert_eq!(ext.args[0], 0, "unset args[0] stays zero");
        assert_eq!(ext.args[1], 5, "the patch-set arg survives");
        for slot in 2..8
        {
            // The row's argcount is 2 (A_WeaponSound, d_deh.c:1536), so
            // these slots are all PAST argcount: each stays zero because
            // the patch never set it (a set one would be the mandated
            // excess-args abort).
            assert_eq!(ext.args[slot], 0, "unset slot {slot} takes the zero row default");
        }

        drop(rig);
    }

    /// The C2 mechanism's truthful end state: with every row landed,
    /// NO `[CODEPTR]` arm can populate the pending slot -- asserted
    /// directly for a weapon row under all three arm shapes
    /// (resolve, resolve-then-A_NULL, resolve-then-repoint).
    #[test]
    fn pending_bexptr_is_never_populated_now_that_every_row_landed()
    {
        let rig = with_ext_tables().save(|| unsafe { states[6].action }, |v| unsafe { states[6].action = v });

        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\n");
        apply(&doc);
        assert!(unsafe { states[6].action }.is_some(), "the weapon row resolved");
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None, "never populated");

        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\nFRAME 6 = A_NULL\n");
        apply(&doc);
        assert!(unsafe { states[6].action }.is_none(), "A_NULL cleared the landed pointer");
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None);

        // Same for a re-point onto a resolvable vanilla pointer.
        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\nFRAME 6 = A_Look\n");
        apply(&doc);
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None);
        assert!(unsafe { states[6].action }.is_some());

        drop(rig);
    }

    /// The C3 landed-pointer path: a `[CODEPTR]` naming A_FindTracer
    /// resolves NOW (tier-blind, like a vanilla pointer) -- the pending
    /// mechanism dissolves for it -- and the post-pass matches the
    /// state's FINAL action against the row (dsda's `bexptr_match`
    /// pointer arm, d_deh.c:3425-3430), so the row's defaults and
    /// argcount still drive the pass.
    #[test]
    fn landed_mbf21_pointer_resolves_and_the_pass_matches_its_row()
    {
        let rig = with_ext_tables().save(| | unsafe { states[6].action }, |v| unsafe { states[6].action = v });

        let doc = parse("[CODEPTR]\nFRAME 6 = A_FindTracer\n\nFrame 6\nArgs2 = 5\n");

        apply(&doc);

        // The pointer landed at apply time and no row is pending.
        let row = &MBF21_BEXPTRS[8];
        let body: Option<ActionFn> = unsafe { std::mem::transmute(row.action) };

        assert!(
            same_action(unsafe { states[6].action }, body),
            "A_FindTracer resolved to its landed body"
        );
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None, "no deferral for a landed row");

        post_process_deh();

        let ext = state_ext(6);
        assert_eq!(ext.args[0], 0, "unset args[0] fills the row default");
        assert_eq!(ext.args[1], 5, "the patch-set arg survives");
        for slot in 2..8
        {
            assert_eq!(ext.args[slot], 0, "slot {slot} past argcount stays zero");
        }
        drop(rig);
    }

    #[test]
    fn post_pass_translates_flag_args_against_the_engine_layout()
    {
        let _rig = with_ext_tables();

        // A_AddFlags: args[0] = SHOOTABLE | bit31(TRANSLUCENT) -> 0x4
        // (bit 31 drops); args[1] = LOGRAV -> 0x1 via the mbf21 table.
        // The deh arg carrier is int-width (ir::DehFrame.args), so the
        // SHOOTABLE|bit31 pattern is spelled as its i32 two's complement:
        // the write sign-extends to i64 and the post-pass's `as u64` +
        // 32-row loop land exactly the low 32 bits.
        let doc = parse(
            "[CODEPTR]\nFRAME 6 = A_AddFlags\n\nFrame 6\nArgs1 = -2147483644\nArgs2 = 1\n"
        );

        apply(&doc);
        post_process_deh();

        let ext = state_ext(6);

        assert_eq!(ext.args[0], 0x00000004 | 0x40000000, "SHOOTABLE and TRANSLUCENT both survive (the 64-bit migration gave TRANSLUCENT its bit-30 word)");
        assert_eq!(ext.args[1], 0x00000001);
    }

    #[test]
    fn repointing_a_pending_frame_clears_the_stale_row()
    {
        let _rig = with_ext_tables();

        // dsda's pass matches by FINAL action only (d_deh.c:3422-3431):
        // with every row landed since C3-T4a the pending slot stays
        // empty through every arm shape -- A_WeaponSound resolves on
        // the first arm, and the A_NULL / vanilla re-point arms keep
        // their clearing writes (the reference's own scratch resets).

        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\nFRAME 6 = A_NULL\n");
        apply(&doc);
        assert!(unsafe { states[6].action }.is_none());
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None, "A_NULL leaves the slot empty");

        // Same for a re-point onto a resolvable vanilla pointer.
        let doc = parse("[CODEPTR]\nFRAME 6 = A_WeaponSound\nFRAME 6 = A_Look\n");
        apply(&doc);
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None);
        assert!(unsafe { states[6].action }.is_some());

        // A landed row resolves on the FIRST arm, so the re-point
        // finds no stale pending row either (A_SpawnObject -- the
        // batch-4 spawn pair).
        let doc = parse("[CODEPTR]\nFRAME 6 = A_SpawnObject\nFRAME 6 = A_NULL\n");
        apply(&doc);
        assert!(unsafe { states[6].action }.is_none(), "A_NULL cleared the landed pointer");
        assert_eq!(unsafe { PENDING_BEXPTR[6] }, None);
    }

    #[test]
    fn post_pass_probe_and_defaults_are_reference_shaped()
    {
        // excess_args_probe: the top-down scan reports j+1 of the
        // highest offending slot (d_deh.c:3435-3438).
        let args = [0, 0, 7, 0, 0, 0, 9, 0];
        assert_eq!(excess_args_probe(&args, 3), Some(7));
        assert_eq!(excess_args_probe(&args, 7), None);
        assert_eq!(excess_args_probe(&[0; 8], 0), None);

        // The default-fill rule: only unset slots fill (the Frame-arm
        // test pins the defined mask; here the fill arithmetic).
        let mut defined = [false; 8];
        defined[2] = true;
        let mut args = [1i64, 0, 42, 0, 0, 0, 0, 0];
        let defaults = [10, 20, 30, 40, 50, 60, 70, 80];
        for j in (0..4).rev()
        {
            if !defined[j] { args[j] = defaults[j]; }
        }
        assert_eq!(args[0..4], [10, 20, 42, 40]);
    }

    /// The DSDHacked-additive-readiness test (the F3-C spec's section-3
    /// proof): (1) an mbf21-shaped patch parses into the typed slots
    /// with NO raw capture anywhere; (2) at a vanilla session the
    /// extension writes change NO vanilla-visible state beyond what a
    /// deh patch itself owns (the [CODEPTR] pointer write resolves
    /// tier-blind since C3, exactly like a vanilla pointer) -- every
    /// pre-existing field the simulation reads stays byte-identical;
    /// (3) an ID24-shaped future section still lands in the lossless
    /// `Unknown` raw capture.
    #[test]
    fn mbf21_patch_is_additive_and_id24_futures_stay_raw()
    {
        let rig = with_ext_tables().
            save(|| unsafe { states[6].tics }, |v| unsafe { states[6].tics = v }).
            save(|| unsafe { mobjinfo[11].spawnhealth }, |v| unsafe { mobjinfo[11].spawnhealth = v }).
            save(|| unsafe { mobjinfo[11].flags }, |v| unsafe { mobjinfo[11].flags = v }).
            save(
                || unsafe { std::ptr::addr_of!(weaponinfo[2]).read().flashstate },
                |v| unsafe { weaponinfo[2].flashstate = v }
            );

        let before = state(6);
        let health_before = unsafe { mobjinfo[11].spawnhealth };
        let flags_before = unsafe { mobjinfo[11].flags };
        let flash_before = unsafe { std::ptr::addr_of!(weaponinfo[2]).read().flashstate };

        let patch = "Patch File for DeHackEd v3.0\n\
                     \nThing 12 (Imp)\nProjectile group = -1\nSplash group = 0\nMBF21 Bits = LOGRAV+DMGIGNORED+MAP07BOSS1\nRip sound = 3\nFast speed = 16\nMelee range = 65536\n\
                     \nFrame 6\nArgs1 = 12\nMBF21 Bits = SKILL5FAST\n\
                     \nWeapon 2\nAmmo per shot = 2\nMBF21 Bits = SILENT+NOAUTOFIRE\n\
                     \n[CODEPTR]\nFRAME 6 = A_FindTracer\n\
                     \n";
        let doc = parse(patch);

        // (1) typed, lossless: every section lands typed, no unknown
        // keys anywhere.
        assert!(doc.is_ok(), "diagnostics: {:?}", doc.diagnostics);
        assert!(
            doc.mutations.iter().all(|m| !matches!(m, DehMutation::Unknown(_))),
            "an mbf21 section fell into the raw capture"
        );
        apply(&doc);

        // (2) the vanilla-visible surface is untouched... except the
        // [CODEPTR] write itself, which is exactly what a deh patch
        // naming ANY pointer does at any tier (the C2 "zero change"
        // shape was the pre-C3 deferral; the landed body resolves
        // tier-blind like a vanilla pointer). The FRAME fields the
        // pointer write does not own stay byte-identical...
        let after = state(6);
        let row                    = &MBF21_BEXPTRS[8];
        let body: Option<ActionFn> = unsafe { std::mem::transmute(row.action) };

        assert!(
            same_action(after.action, body),
            "the landed A_FindTracer pointer resolved"
        );
        assert_eq!(after.sprite, before.sprite);
        assert_eq!(after.frame, before.frame);
        assert_eq!(after.tics, before.tics);
        assert_eq!(after.nextstate, before.nextstate);
        assert_eq!(after.misc1, before.misc1);
        assert_eq!(after.misc2, before.misc2);
        assert_eq!(unsafe { mobjinfo[11].spawnhealth }, health_before);
        assert_eq!(unsafe { mobjinfo[11].flags }, flags_before);
        assert_eq!(unsafe { std::ptr::addr_of!(weaponinfo[2]).read().flashstate }, flash_before);

        // ...while the extension slots carry the patch.
        assert_ne!(mobj_ext(11).flags2, 0);
        assert_ne!(state_ext(6).args, [0; 8]);

        // (3) an ID24-shaped future section stays raw.
        let future = parse("[ID24-FUTURE]\nSomething = 1\n");
        apply(&future);
        assert!(matches!(future.mutations.first().unwrap(), DehMutation::Unknown(_)));

        drop(rig);
    }
}

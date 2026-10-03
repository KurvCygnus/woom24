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

use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::ir::{
    DehAmmo, DehBexCodepointers, DehBexPars, DehBexStrings, DehCheat, DehDocument, DehFrame,
    DehMisc, DehMutation, DehPointer, DehSeverity, DehSound, DehThing, DehWeapon
};
use super::parser::parse_document;
use super::texttable;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_player::{NUMAMMO, NUMWEAPONS};
use crate::doom::g_game::{cpars, deh_initial_bullets, deh_initial_health, pars};
use crate::doom::info::{deh_action_by_name, mobjinfo, states, NUMMOBJTYPES, NUMSTATES};
use crate::doom::m_argv::{myargc, myargv, M_CheckParm};
use crate::doom::m_cheat::{cheatseq_t, MAX_CHEAT_LEN};
use crate::doom::p_inter::{
    clipammo, deh_blue_armor_class, deh_green_armor_class, deh_max_armor, deh_max_health,
    deh_max_soulsphere, deh_megasphere_health, deh_soulsphere_health, maxammo
};
use crate::doom::p_map::state::deh_species_infighting;
use crate::doom::p_pspr::state::deh_bfg_cells_per_shot;
use crate::doom::sounds::{S_sfx, Sfx, NUMSFX};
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
// The loader: -deh argv, files, INCLUDE
// ---------------------------------------------------------------------------

/// Loads every patch named on the command line, boom's `-deh` loop
/// (`d_main.c:1288-1310`): all consecutive arguments after `-deh` until
/// the next `-`-flag, each probed as `<name>.bex` first and `<name>.deh`
/// second (the extension is only appended when the argument carries
/// none -- `AddDefaultExtension`, boom `m_misc.c`); a name that resolves
/// to neither is fatal, exactly as in the reference. Patches apply in
/// command-line order; later writes win.
pub fn load_from_command_line()
{
    unsafe
    {
        let base = M_CheckParm(c"-deh".as_ptr().cast_mut());
        if base == 0 { return; }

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
            if Path::new(&bex).is_file() { load_file(&bex); }
            else if Path::new(&deh).is_file() { load_file(&deh); }
            else { i_error!("Cannot find .deh or .bex file named {}", arg); }
        }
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
    // every write below lands in a live `states` slot.
    unsafe
    {
        if let Some(value) = m.sprite_number { states[index].sprite = value; }
        if let Some(value) = m.sprite_subnumber { states[index].frame = value; }
        if let Some(value) = m.duration { states[index].tics = value; }
        if let Some(value) = m.next_frame { states[index].nextstate = value; }
        if let Some(value) = m.unknown1 { states[index].misc1 = value; }
        if let Some(value) = m.unknown2 { states[index].misc2 = value; }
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
        match entry.mnemonic.as_str()
        {
            "(NULL)" | "NULL" | "A_NULL" => unsafe { states[frame].action = None; },
            name =>
            {
                match deh_action_by_name(name)
                {
                    Some(action) => unsafe { states[frame].action = Some(action); },
                    None => warn(entry.line, &format!("invalid mnemonic '{}'", name))
                }
            }
        }
    }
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
        if let Some(value) = m.bits { (*thing).flags = value; }
        if let Some(raw) = &m.bits_mnemonics { (*thing).flags = decode_bits(raw, m.line); }
        if let Some(value) = m.respawn_frame { (*thing).raisestate = value; }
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

/// The boom `deh_mobjflags[]` table (`d_deh.c:990-1022`): the mnemonic
/// at position `i` contributes `1 << i`.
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
        if let Some(value) = m.bfg_cells_per_shot { deh_bfg_cells_per_shot = value; }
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
}

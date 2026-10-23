//! F2-M1 Task 4: longtics record -> playback roundtrip golden.
//! F2-M3 Task 6: the Boom-tier roundtrip (`demo_roundtrip_boom*`), the
//! same shape with the 202-format writer/reader.
//! F2-M4 Task 6: the MBF-tier roundtrip (`demo_roundtrip_mbf*`), the
//! 203-format writer/reader with the v203 options extension -- the tier
//! roundtrip golden closing the REQUIRED set, and the first live
//! exercise of the MBF friend/enemy AI walks (the T5 round's F7 fix is
//! the known-fixed hazard the drive exercises).
//! F3-B item 7: the MBF cfg-option roundtrip (`demo_roundtrip_mbf_cfg*`),
//! the M3-T6 boot-order caveat's structural closure -- one knob driven
//! off its default through the cfg/argv path must reach the recorded
//! header AND the replayed session identically.
//! F3-C C1: the MBF21-tier roundtrip (`demo_roundtrip_mbf21*`), the
//! 221-format writer/reader -- the 90-byte header, the forced
//! friction/pushers/insurance trio, the translated comp row, and the
//! always-5-byte tics with the record-side shorttics quantization
//! (`-complevel mbf21 -record`, dsda's own parm value).
//! F3-C C3 (T8b-2): the MBF21 roundtrip's recorded session loads a
//! synthetic `-deh` patch (`rtripn.deh`, same argv in BOTH children) so
//! the replayed hash comparison covers a representative slice of the
//! C3 behavior machinery end to end: `A_SpawnObject` on the zombieman's
//! spawn state (things spawned at map setup), `A_JumpIfHealthBelow` on
//! a chase state (the state-jump arm fires once a zombieman is wounded
//! below its threshold), `A_WeaponBulletAttack` + `A_ConsumeAmmo` on the
//! pistol's fire chain (the pr_mbf21 draws + the ammopershot column in
//! live consumption), an `MBF21 Bits` flag on the fought monster, and
//! one infighting group shared by two species. The patch changes NO
//! demo bytes beyond the tic payloads it causes: deh patches never
//! touch the 221 header (the writer has no deh input), and the file
//! length is tic-count-shaped, so every pre-existing byte pin keeps
//! holding; only the drive's fire windows (new button payloads) extend
//! the per-tic file asserts.
//!
//! Mechanism (the plan's preferred shape, disclosed): **cross-process**, the
//! F9 `scenario_harness` self-exec pattern. One engine per process -- the
//! engine cannot re-boot in one process, and a second process is the only
//! honest way to feed the recorded bytes through the real boot path:
//!
//! 1. The **record child** boots `room -record rtrip -longtics` (the exact
//!    argv shape the real recording path keys on: `G_RecordDemo` keys
//!    exclusively on the `-longtics` parm and `G_BeginRecording` latches the
//!    `longtics` static from it -- `-complevel` is playback-side only),
//!    drives 300 singletics tics -- the first 100 with `key_right` held via
//!    the scripted `DG_GetKey` key queue so the 16-bit turn bytes carry
//!    payload -- then ends the recording through the engine's own
//!    `G_CheckDemoStatus`, which writes `rtrip.lmp` and exits via the
//!    recording arm's `I_Error`.
//! 2. The **playback child** boots `room -playdemo rtrip` with NO
//!    `-complevel` (the honest end-to-end detection: `compat::demo::detect`
//!    sees the 111 header and latches Longtics) and hashes the F9 state
//!    ledger (`harness_hash::state_hash`, which pins `mo_angle`) after every
//!    tic.
//! 3. The **parent** compares the two per-tic hash series, and additionally
//!    pins the recorded file's byte layout: 13-byte header, 5-byte tics, a
//!    16-bit turn payload on exactly the held tics (vanilla's 8-bit turn
//!    encoding would drop the low byte), `DEMOMARKER` at the tail.
//!
//! The Boom roundtrip (F2-M3-T6) mirrors every step on the Boom tier: the
//! record child boots `-complevel boom -record rtripb` (the disclosed
//! arming decision -- the explicit complevel arms BOTH the writer and the
//! session tier, before boot's `G_InitNew`), the playback child boots
//! `-playdemo rtripb` with no complevel (the 202 header alone must route
//! the Boom codec + tier + RNG), and the parent pins the 109-byte header
//! byte-exactly, the 4-byte tics, the single `DEMOMARKER`, and the
//! round-half-up turn bytes (`(angleturn+128)>>8`, boom g_game.c:1762 --
//! a held tic's byte is 3 where the vanilla writer would emit 2). There is
//! no Boom LMP oracle in-tree (annex R3): the roundtrip IS the oracle.
//!
//! Determinism: both children arm `singletics` before `doomgeneric_Create`,
//! read the same shareware IWAD from a compile-time absolute path, and run
//! with the CWD set to a per-run temp directory (the config/defaults writes
//! land there). The parent never boots an engine and never runs two
//! children at once.

#![allow(non_snake_case, non_upper_case_globals)]

use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_uint, CString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Harness constants
// ---------------------------------------------------------------------------

/// Tics driven in both roles (1-based tic numbers; tic 1 is the boot tic
/// each role runs inside `doomgeneric_Create`).
const TOTAL_TICS: usize = 300;

/// `key_right` is held for tics 1..=KEY_HOLD_TICS, neutral afterwards.
/// 100 held tics at vanilla's two-stage turn ramp fill the 16-bit turn
/// field with non-trivial low AND high bytes.
const KEY_HOLD_TICS: usize = 100;

/// File stem of the demo (5 chars: safe under the 8-char lump-name base).
const DEMO_STEM: &str = "rtrip";

/// File stem of the Boom demo (F2-M3-T6; 6 chars, distinct from
/// [`DEMO_STEM`] so the two parents never share a file).
const BOOM_DEMO_STEM: &str = "rtripb";

/// File stem of the MBF demo (F2-M4-T6; 6 chars, distinct from the other
/// stems so the three parents never share a file).
const MBF_DEMO_STEM: &str = "rtripm";

/// File stem of the MBF cfg-option demo (F3-B item 7; distinct from the
/// other stems so the four parents never share a file).
const MBF_CFG_DEMO_STEM: &str = "rtripd";

/// File stem of the MBF21 demo (F3-C C1; distinct from the other stems
/// so the five parents never share a file).
const MBF21_DEMO_STEM: &str = "rtripn";

/// Longtics demo header byte (`DOOM_191_VERSION`).
const DOOM_191_VERSION: u8 = 111;

/// Boom 2.02 demo header byte (`VERSION`, boom version.h:33).
const BOOM_VERSION: u8 = 202;

/// MBF 2.03 demo header byte (`VERSION`, mbf version.h:32).
const MBF_VERSION: u8 = 203;

/// MBF21 demo header byte (demo version 221,
/// `mbf21/docs/developer_spec.md:516-517`).
const MBF21_VERSION: u8 = 221;

/// The MBF21-format header length: 1 version byte + 6 signature + 5
/// gameplay (the compatibility byte is DROPPED at 221) + the 46-byte
/// options block + 4 playeringame + 28 pad (dsda g_game.c:3384-3424).
const MBF21_HEADER_LEN: usize = 90;

/// Name of the synthetic MBF21 exercise patch the T8b-2 session loads
/// (`-deh rtripn.deh`, same argv in both children; the parent writes the
/// file into the shared temp dir before spawning either).
const MBF21_PATCH_NAME: &str = "rtripn.deh";

/// The T8b-2 patch body. Dehacked frame/thing/weapon numbers are the
/// engine-table indexes (things/weapons 1-based, frames 0-based raw
/// `states` indexes -- the C2/C3 applier convention, pinned by its unit
/// tests). The exercised slice, per mechanism:
///
/// - `Thing 2` = mobjinfo[1] = the zombieman (the monster this session
///   fights: the gunfire wakes it and it hunts the player). `MBF21 Bits
///   = LOGRAV` writes flags2 row 0 -- the eighth-gravity fall the
///   `P_ZMovement` arm consults whenever the chaser is airborne on
///   E1M1's steps. `Infighting group = 0` (engine group `IG_END` = 1)
///   is shared with `Thing 12` (mobjinfo[11], the imp) -- one group,
///   two species.
/// - `Weapon 1` = weaponinfo[1] = the pistol: `Ammo per shot = 2`
///   raises `WIF_ENABLEAPS`, and the column is live-consumed by the
///   patched fire chain below.
/// - `Frame 174` (`S_POSS_STND`, action `A_Look` -> `A_SpawnObject`):
///   Args1 = 47 = the armor bonus (mobjinfo[46], `doomednum` 2015,
///   `S_BON2`) in the deh numbering -- every zombieman spawns one inert
///   pickup at its own position at map setup (offset/velocity args
///   stay unset/zero, the dsda defaults). Inert on purpose: a monster
///   type here would re-enter the patched spawn state and recurse.
/// - `Frame 177` (`S_POSS_RUN2`, action `A_Chase` ->
///   `A_JumpIfHealthBelow`): Args1 = 187 = `S_POSS_PAIN` (the jump
///   target, raw state index), Args2 = 10 (jump while health < 10 --
///   strictly below, spec.md:335). At the zombieman's 20 start HP the
///   comparison arm runs on every chase cycle and the jump arm starts
///   firing once the player's bullets wound one low enough.
/// - `Frame 14` (`S_PISTOL2`, action `A_FirePistol` ->
///   `A_WeaponBulletAttack`): args stay UNSET so the post-parse pass
///   fills the dsda default row (1 bullet, 5d3 damage -- the vanilla
///   pistol shot shape) and every shot draws five `pr_mbf21` values.
/// - `Frame 15` (`S_PISTOL3`, action `None` -> `A_ConsumeAmmo`): the
///   zero arg reads the weapon's `ammopershot` (2), so the clip drain
///   is the live aps proof.
///
/// No I_Error paths: no excess args (every block stays inside its
/// row's `argcount`), no `BFG Cells/Shot` line (the post-pass mismatch
/// check stays quiet), both `Infighting group` values >= 0.
const MBF21_PATCH_TEXT: &str = "\
Thing 2 (Former Human)
MBF21 Bits = LOGRAV
Infighting group = 0

Thing 12 (Imp)
Infighting group = 0

Weapon 1
Ammo per shot = 2

Frame 174
Args1 = 47

Frame 177
Args1 = 187
Args2 = 10

[CODEPTR]
FRAME 174 = A_SpawnObject
FRAME 177 = A_JumpIfHealthBelow
FRAME 14 = A_WeaponBulletAttack
FRAME 15 = A_ConsumeAmmo
";

/// The extended drive's fire windows (1-based tic numbers, inclusive):
/// two bursts in the post-turn window. The record child presses
/// `KEY_FIRE` at each window's first tic and releases it at the tic
/// past the window (one queue event per tic, the hold pattern of the
/// `key_right` script), so the recorded tics `start..=end` carry
/// `BT_ATTACK` and nothing else; the file assert checks exactly that.
const MBF21_FIRE_BURSTS: [(usize, usize); 2] = [(130, 160), (200, 240)];

/// `BT_ATTACK` (g_game/consts.rs:109): the ticcmd button bit the fire
/// key builds, and the whole button byte those tics carry.
const BT_ATTACK: u8 = 1;

/// True when `tic` (1-based) sits inside a fire window.
fn in_fire_window(tic: usize) -> bool
{
    MBF21_FIRE_BURSTS.iter().any(|&(start, end)| tic >= start && tic <= end)
}

/// The MBF signature bytes a recording writes after the version byte
/// (`G_BeginRecording`, mbf g_game.c:2256-2261).
const MBF_SIGNATURE: [u8; 6] = [0x1d, b'M', b'B', b'F', 0xe6, 0x00];

/// Boom-format header length (version + signature + compat + gameplay +
/// options + playeringame + pad; boom g_game.c:1886-1924).
const BOOM_HEADER_LEN: usize = 109;

/// The engine seed a fresh Boom-tier session runs with (and the recorded
/// header's rngseed; `boom m_random.c:71`).
const BOOM_RNG_SEED: u32 = 1993;

/// Vanilla demo end marker.
const DEMOMARKER: u8 = 0x80;

/// Wall-clock cap on one child process; a child that outlives it is killed
/// and the test fails (never retry, never raise: the protocol).
const CHILD_TIMEOUT: Duration = Duration::from_secs(120);

/// Stdout line tag the parent parses (the engine also prints boot logs to
/// stdout, so the hashes must be machine-extractable).
const HASH_TAG: &str = "ROUNDTRIP_TIC";

/// Stdout tags marking each role's final step (diagnostics; the parent's
/// real assertions are the hash series and the recorded bytes).
const RECORD_FLUSH_TAG: &str = "ROUNDTRIP_RECORD_FLUSH";
const PLAYBACK_END_TAG: &str = "ROUNDTRIP_PLAYBACK_DEMO_END";

/// Stdout tag the longtics playback child prints right before driving the
/// demo-END marker tic (the parent pairs it with the exit status to prove
/// the drive-through actually happened).
const DEMO_END_DRIVE_TAG: &str = "ROUNDTRIP_PLAYBACK_DEMO_END_DRIVE";

// ---------------------------------------------------------------------------
// Engine statics (extern "C": these resolve to the Rust statics' C symbols,
// the demo_playthrough pattern)
// ---------------------------------------------------------------------------

extern "C" {
    static mut longtics: c_uint;
    static mut demorecording: c_uint;
    static mut demoplayback: c_uint;
}

// ---------------------------------------------------------------------------
// Fake clock + scripted key queue + DG_* stubs (this binary's platform layer)
// ---------------------------------------------------------------------------

/// Monotone fake timeline in ms, advanced +`TICK_MS` by every engine read
/// (`DG_GetTicksMs`) -- the `scenario_harness` advance-by-read pattern. The
/// sim never reads the clock under singletics, so cross-role consumption
/// asymmetry cannot reach the hashes.
static CLOCK_MS: AtomicU32 = AtomicU32::new(0);

/// 1000/35 truncated -- one simulated tic period in ms.
const TICK_MS: u32 = 1000 / 35;

/// Scripted key queue: the record role pushes `(pressed, doom_key)` events
/// at scripted drive positions; the engine's per-tic `I_GetEvent` poll pops
/// them via [`DG_GetKey`] (`scenario_harness::push_key` pattern).
static KEY_QUEUE: Mutex<VecDeque<(bool, u8)>> = Mutex::new(VecDeque::new());

fn push_key(pressed: bool, doom_key: u8)
{
    KEY_QUEUE.
        lock().
        unwrap_or_else(|e| e.into_inner()).
        push_back((pressed, doom_key));
}

fn pop_key() -> Option<(bool, u8)>
{
    KEY_QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

#[no_mangle]
pub extern "C" fn DG_Init() {}

#[no_mangle]
pub extern "C" fn DG_DrawFrame() {}

#[no_mangle]
pub extern "C" fn DG_SleepMs(_ms: u32) {}

#[no_mangle]
pub extern "C" fn DG_GetTicksMs() -> u32 { CLOCK_MS.fetch_add(TICK_MS, Ordering::SeqCst) }

/// # Safety
/// pressed/doom_key must be valid writable pointers (doomgeneric's calling
/// convention). One queued event per call, 0 when empty -- and the engine's
/// pump stops at the first keyup either way.
#[no_mangle]
pub unsafe extern "C" fn DG_GetKey(pressed: *mut i32, doom_key: *mut u8) -> i32
{
    match pop_key()
    {
        Some((is_pressed, key)) =>
        {
            // SAFETY: the caller guarantees valid pointers.
            unsafe
            {
                *pressed = i32::from(is_pressed);
                *doom_key = key;
            }
            1
        }
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn DG_SetWindowTitle(_title: *const c_char) {}

// ---------------------------------------------------------------------------
// Shared child machinery
// ---------------------------------------------------------------------------

/// The child role guard: children only act when re-executed with their own
/// role env (the parent sets it alongside `--exact`); in a plain
/// `cargo test --test demo_roundtrip` pass both children are deliberate
/// no-ops so the harness pass stays green.
fn role_matches(expected: &str) -> bool
{
    std::env::var("ROOM_ROUNDTRIP_ROLE").as_deref() == Ok(expected)
}

/// The shareware IWAD, resolved exactly like `demo_playthrough`'s
/// (`../doom1.wad` next to the room crate; compile-time absolute path, so
/// it is CWD-independent for the temp-dir children).
fn find_wad() -> PathBuf
{
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.
        join("../doom1.wad").
        canonicalize().
        unwrap_or_else(|_| manifest.parent().unwrap_or(&manifest).join("doom1.wad"))
}

/// Build the child argv (leaked for the process lifetime -- the
/// `scenario_harness::boot_engine` ownership contract; the engine keeps
/// `myargv` alive past this call, e.g. I_Error's `-nogui` scan).
fn boot_argv(iwad: &str, extra: &[&str]) -> (c_int, *mut *mut c_char)
{
    let mut tokens: Vec<String> = vec![
        "room".to_string(),
        "-iwad".to_string(),
        iwad.to_string(),
        "-nomusic".to_string(),
        "-nosound".to_string(),
        "-nomouse".to_string(),
        "-nojoy".to_string(),
        "-nograbmouse".to_string(),
        "-nogui".to_string(),
    ];
    tokens.extend(extra.iter().map(|s| s.to_string()));
    let cstrs: Vec<CString> = tokens.
        iter().
        map(|t| CString::new(t.as_str()).expect("argv token contains NUL")).
        collect();
    let cstrs: &'static mut [CString] = Vec::leak(cstrs);
    let mut array: Vec<*mut c_char> = cstrs.iter().map(|s| s.as_ptr() as *mut c_char).collect();
    array.push(std::ptr::null_mut());
    let array: &'static mut [*mut c_char] = Box::leak(array.into_boxed_slice());
    ((array.len() - 1) as c_int, array.as_mut_ptr())
}

/// Arm singletics and boot the engine (once per process -- this binary's
/// child roles are the only boots).
fn boot_engine(iwad: &str, extra: &[&str])
{
    let (argc, argv) = boot_argv(iwad, extra);
    unsafe
    {
        room::doom::d_loop::singletics = 1;
        // SAFETY: argv points at argc NUL-terminated C strings (argv[argc]
        // is NULL) leaked for the process lifetime; called exactly once per
        // child process.
        room::doom::doomgeneric::doomgeneric_Create(argc, argv);
    }
}

/// Drive one `doomgeneric_Tick` (one singletics tic) and print the F9
/// state-ledger hash (`harness_hash::state_hash` -- the field set includes
/// `mo_angle`, so turn precision is observable) for the tic that just ran.
fn tick_and_hash(tic: usize)
{
    room::doom::d_main::doomgeneric_Tick();
    println!("{HASH_TAG} {tic} {:016x}", room::doom::harness_hash::state_hash());
}

// ---------------------------------------------------------------------------
// Child role 1: record
// ---------------------------------------------------------------------------

/// Record `rtrip.lmp` with longtics latched from `-longtics` (the record
/// path's own key), 100 held `key_right` tics then neutral, flush through
/// the engine's own `G_CheckDemoStatus` (writes the file, then the
/// recording arm's `I_Error` exits the process -- so this body never
/// returns on success and carries no exit-status contract for the parent;
/// the file plus the hash stream are the proof).
#[test]
fn demo_roundtrip_record_child()
{
    if !role_matches("demo_roundtrip_record_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "record child: IWAD missing at {}", iwad.display());

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-record", DEMO_STEM, "-longtics"]);

    //* The statics are read by value through `addr_of!`: a direct
    //* `assert_eq!` on an extern `static mut` would create a shared
    //* reference to a mutable static (the ticcmd.rs test precedent).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "record child: -record must latch demorecording");
    assert_eq!(lt, 1, "record child: -longtics must latch the longtics static");

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());

    for tic in 2..=TOTAL_TICS
    {
        if tic == KEY_HOLD_TICS + 1 { push_key(false, key_right); }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("rtrip.lmp") happens inside, then I_Error exits.
    println!("{RECORD_FLUSH_TAG}");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

// ---------------------------------------------------------------------------
// Child role 2: playback
// ---------------------------------------------------------------------------

/// Replay `rtrip.lmp` through `-playdemo` (no `-complevel`): detection must
/// latch Longtics from the 111 header alone. The child hashes every tic,
/// then drives THROUGH the demo end: the marker tic runs the engine's
/// end-of-demo arm, whose `W_ReleaseLumpName(defdemoname)` re-resolves the
/// name the boot latched BY POINTER from `d_main`'s boot-owned
/// `demolumpname` static (the demo-END lifetime fix; before it, that tic
/// read a dead boot frame and `I_Error`ed, which is why this child used to
/// stop one tic short). On success the engine exits the process from
/// inside the final tick (`I_Quit` -> the atexit walk -> `D_Endoom` ->
/// `exit(0)`), so the parent's status-success assert IS the clean demo-END
/// proof.
#[test]
fn demo_roundtrip_playback_child()
{
    if !role_matches("demo_roundtrip_playback_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "playback child: IWAD missing at {}", iwad.display());

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-playdemo", DEMO_STEM]);

    //* By-value reads (see the record child's note).
    let (playing, lt) = unsafe { (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(playing, 1, "playback child: the demo must be playing");
    assert_eq!(lt, 1, "playback child: the 111 header must latch longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "playback child: no -complevel, detection must be header-driven"
    );

    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=TOTAL_TICS
    {
        tick_and_hash(tic);
    }

    // Drive the marker tic: `G_ReadDemoTiccmd` sees DEMOMARKER, dispatches
    // `G_CheckDemoStatus` (the release resolves the latched name), then the
    // singledemo `I_Quit` path exits the process inside the tick. The hash
    // line below must never print -- the post-demo state is outside the
    // equality contract.
    println!("{DEMO_END_DRIVE_TAG}");
    room::doom::d_main::doomgeneric_Tick();
    // The engine exits above. Control reaching here means the demo-END
    // contract changed (no longer the `I_Quit` exit) -- fail loudly instead
    // of falling through green.
    panic!("the demo-end tic must exit the process through the I_Quit path");
}

// ---------------------------------------------------------------------------
// Child role 3: boom record (F2-M3-T6)
// ---------------------------------------------------------------------------

/// Record `rtripb.lmp` in the Boom format: `-complevel boom` arms BOTH the
/// writer and the session tier (the disclosed arming decision -- the tier
/// is latched by `G_RecordDemo` before boot's `G_InitNew`, so map-setup RNG
/// runs the per-class generator the playback side will run), `-record`
/// starts the recording. Same drive script as the longtics child: 100 held
/// `key_right` tics then neutral, flush through the engine's own
/// `G_CheckDemoStatus` (writes the file, then the recording arm's `I_Error`
/// exits -- no exit-status contract; the file plus the hash stream are the
/// proof).
#[test]
fn demo_roundtrip_boom_record_child()
{
    if !role_matches("demo_roundtrip_boom_record_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "boom record child: IWAD missing at {}", iwad.display());

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-complevel", "boom", "-record", BOOM_DEMO_STEM]);

    //* By-value reads (see the longtics record child's note).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "boom record child: -record must latch demorecording");
    assert_eq!(lt, 0, "boom record child: Boom demos never run longtics");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Boom,
        "boom record child: -complevel boom must arm the session tier before the boot tic"
    );
    let options = room::doom::compat::demo::boom_options().expect("boom record child: the session options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "boom record child: the header will carry the engine seed");
    assert_eq!(options.demo_insurance, 0, "boom record child: the session reseeded uninsured");

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());

    for tic in 2..=TOTAL_TICS
    {
        if tic == KEY_HOLD_TICS + 1 { push_key(false, key_right); }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("rtripb.lmp") happens inside, then I_Error exits.
    println!("{RECORD_FLUSH_TAG}");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

// ---------------------------------------------------------------------------
// Child role 4: boom playback (F2-M3-T6)
// ---------------------------------------------------------------------------

/// Replay `rtripb.lmp` through `-playdemo` with NO `-complevel`: detection
/// must route the 202 header to the Boom codec and latch the Boom tier +
/// the recorded options block (the 109-byte header carries rngseed /
/// insurance / bobbing, which the RNG and `P_CalcHeight` consume). The
/// child hashes every tic, then exits cleanly WITHOUT driving the marker
/// tic -- a harness choice keeping this child's contract the 300-tic state
/// equality; the demo-END drive-through lives in the longtics playback
/// child (the engine path itself is tier-shared).
#[test]
fn demo_roundtrip_boom_playback_child()
{
    if !role_matches("demo_roundtrip_boom_playback_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "boom playback child: IWAD missing at {}", iwad.display());

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-playdemo", BOOM_DEMO_STEM]);

    //* By-value reads (see the longtics record child's note).
    let (playing, lt) = unsafe { (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(playing, 1, "boom playback child: the demo must be playing");
    assert_eq!(lt, 0, "boom playback child: the 202 header must not latch longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "boom playback child: no -complevel, detection must be header-driven"
    );
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Boom,
        "boom playback child: the 202 header must route the Boom tier"
    );
    let options = room::doom::compat::demo::boom_options().expect("boom playback child: the header options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "boom playback child: the header's rngseed must reach the RNG");
    assert_eq!(options.demo_insurance, 0, "boom playback child: the header's insurance byte must roundtrip");
    assert_eq!(options.player_bobbing, 1, "boom playback child: the header's bobbing byte must roundtrip");

    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=TOTAL_TICS
    {
        tick_and_hash(tic);
    }

    // Stop before the DEMOMARKER tic (see the longtics playback child).
    println!("{PLAYBACK_END_TAG}");
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Child roles 5 + 6: MBF record / playback (F2-M4-T6)
// ---------------------------------------------------------------------------

/// The MBF session state the writer latches and the roundtrip header must
/// carry (F2-M4-T6): MBF's own fresh-session defaults, verified this wave
/// against the reference config tables -- the eight knobs per the
/// `m_misc.c` defaults rows (`monster_infighting` 1, `player_helpers` 0,
/// `friend_distance` 128, `monster_backing` 0, `monster_avoid_hazards` 1,
/// `monster_friction` 1, `help_friends` 1, `dog_jumping` 1, `monkeys` 0)
/// and the all-zero `default_comp` row (`doomstat.c:50`). The record child
/// asserts the latch before tic 1; the playback child asserts the same
/// state reconstructed from the written header bytes.
fn expected_mbf_state() -> room::doom::compat::demo::MbfDemoState
{
    room::doom::compat::demo::MbfDemoState
    {
        knobs: room::doom::compat::demo::MbfKnobs
        {
            monster_infighting: 1,
            dogs: 0,
            distfriend: 128,
            monster_backing: 0,
            monster_avoid_hazards: 1,
            monster_friction: 1,
            help_friends: 1,
            dog_jumping: 1,
            monkeys: 0,
        },
        comp: [0; 32],
    }
}

/// The cfg-plumbed session state the F3-B item 7 roundtrip expects: the
/// m_misc.c defaults row with ONE knob driven off its default through the
/// cfg/argv path (`-dogs 2`, the G_GetHelpers overlay, mbf g_game.c:1817-
/// 1826). Every other knob stays at its reference default -- the boot-order
/// proof isolates a single delta so the file pin and the hash comparison
/// attribute any divergence to the plumbing alone.
fn expected_mbf_cfg_state() -> room::doom::compat::demo::MbfDemoState
{
    let mut state = expected_mbf_state();
    state.knobs.dogs = 2;
    state
}

/// Record `rtripm.lmp` in the MBF format: `-complevel mbf` arms BOTH the
/// writer and the session tier (the F2-M3 arming shape -- the tier is
/// latched by `G_RecordDemo` before boot's `G_InitNew`, so the recorded
/// session's setup RNG runs the 62-class generator the playback session
/// will run after detecting the 203 header), `-record` starts the
/// recording. Same drive script as the longtics/Boom children: 100 held
/// `key_right` tics then neutral, flush through the engine's own
/// `G_CheckDemoStatus` (writes the file, then the recording arm's
/// `I_Error` exits -- no exit-status contract; the file plus the hash
/// stream are the proof). The drive's 300 tics are the FIRST live
/// exercise of the MBF friend/enemy AI walks (the T5 F7 fix made the
/// class-thread searches actually live): every chasing monster's
/// `A_Chase` runs the MBF arms -- pursuit thresholds, the stay-on-lift /
/// avoid-hazard draws, the `pr_opendoor` coin on door-stuck retries --
/// under the knobs this header will carry.
#[test]
fn demo_roundtrip_mbf_record_child()
{
    if !role_matches("demo_roundtrip_mbf_record_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf record child: IWAD missing at {}", iwad.display());

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-complevel", "mbf", "-record", MBF_DEMO_STEM]);

    //* By-value reads (see the longtics record child's note).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "mbf record child: -record must latch demorecording");
    assert_eq!(lt, 0, "mbf record child: MBF demos never run longtics");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf,
        "mbf record child: -complevel mbf must arm the session tier before the boot tic"
    );
    let options = room::doom::compat::demo::boom_options().expect("mbf record child: the session Boom-prefix options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "mbf record child: the header will carry the engine seed");
    assert_eq!(options.demo_insurance, 0, "mbf record child: the session reseeded uninsured");
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf_state()),
        "mbf record child: the session AI state must be latched with the reference defaults"
    );

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());

    for tic in 2..=TOTAL_TICS
    {
        if tic == KEY_HOLD_TICS + 1 { push_key(false, key_right); }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("rtripm.lmp") happens inside, then I_Error exits.
    println!("{RECORD_FLUSH_TAG}");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

/// Replay `rtripm.lmp` through `-playdemo` with NO `-complevel`:
/// detection must route the 203 + `M`-signature header to the MBF codec
/// and latch the Mbf tier + the recorded options block (the 109-byte
/// header carries the Boom prefix AND the v203 extension, which the RNG
/// and the gate-C queries consume). The child hashes every tic, then
/// exits cleanly WITHOUT driving the marker tic -- a harness choice
/// keeping this child's contract the 300-tic state equality; the demo-END
/// drive-through lives in the longtics playback child (the engine path
/// itself is tier-shared).
#[test]
fn demo_roundtrip_mbf_playback_child()
{
    if !role_matches("demo_roundtrip_mbf_playback_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf playback child: IWAD missing at {}", iwad.display());

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-playdemo", MBF_DEMO_STEM]);

    //* By-value reads (see the longtics record child's note).
    let (playing, lt) = unsafe { (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(playing, 1, "mbf playback child: the demo must be playing");
    assert_eq!(lt, 0, "mbf playback child: the 203 header must not latch longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "mbf playback child: no -complevel, detection must be header-driven"
    );
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf,
        "mbf playback child: the 203 + M-signature header must route the Mbf tier"
    );
    let options = room::doom::compat::demo::boom_options().expect("mbf playback child: the header's Boom-prefix options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "mbf playback child: the header's rngseed must reach the RNG");
    assert_eq!(options.demo_insurance, 0, "mbf playback child: the header's insurance byte must roundtrip");
    assert_eq!(options.player_bobbing, 1, "mbf playback child: the header's bobbing byte must roundtrip");
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf_state()),
        "mbf playback child: the header's v203 extension must reconstruct the session AI state"
    );

    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=TOTAL_TICS
    {
        tick_and_hash(tic);
    }

    // Stop before the DEMOMARKER tic (see the longtics playback child).
    println!("{PLAYBACK_END_TAG}");
    std::process::exit(0);
}

/// Record `rtripd.lmp` in the MBF format with a NON-default cfg option
/// (F3-B item 7, the boot-order proof): `-dogs 2` is the one argv-plumbed
/// option the reference reads (`G_GetHelpers`, mbf g_game.c:1817-1826).
/// The proof: the parm-pass latch (boom d_main.c:1633 shape) must install
/// the cfg/argv option values BEFORE `G_RecordDemo` copies the session
/// state into the demo latch and the recorded header -- a latch that ran
/// only at header-write time with hard-coded defaults would record dogs=0
/// while the cfg-plumbed session ran dogs=2, desyncing the roundtrip at
/// map load (two helper dogs spawn at player starts 3-4 only when the
/// latched knob byte says 2). The child asserts the LATCH carries the cfg
/// value before tic 1 (the boot-order invariant itself), drives the same
/// 300-tic script (the dogs are live friend AI the whole drive), and
/// flushes through the engine's own `G_CheckDemoStatus`.
///
/// `-nodraw` (the boom d_main.c:1513 parm, consumed at `D_Display`) is
/// load-bearing for THIS child only: the shareware IWAD carries no DOGS
/// sprite lump (reference MBF renders dogs only with its companion sprite
/// WAD; on a sprite-less WAD the reference I_Errors inside
/// `R_ProjectSprite` and this port currently null-derefs there -- FINDING,
/// logged in the item report), and the proof's surface is the SIM (the
/// hashes pin simulation state; rendering never feeds back). Skipping the
/// drawer keeps the drive on that surface.
#[test]
fn demo_roundtrip_mbf_cfg_record_child()
{
    if !role_matches("demo_roundtrip_mbf_cfg_record_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf cfg record child: IWAD missing at {}", iwad.display());

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    boot_engine(
        iwad.to_str().expect("IWAD path UTF-8"),
        &["-complevel", "mbf", "-dogs", "2", "-nodraw", "-record", MBF_CFG_DEMO_STEM],
    );

    //* By-value reads (see the longtics record child's note).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "mbf cfg record child: -record must latch demorecording");
    assert_eq!(lt, 0, "mbf cfg record child: MBF demos never run longtics");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf,
        "mbf cfg record child: -complevel mbf must arm the session tier before the boot tic"
    );
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf_cfg_state()),
        "mbf cfg record child: the parm-pass latch must carry the -dogs 2 cfg value \
         into the session AI state BEFORE the header is written"
    );

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());

    for tic in 2..=TOTAL_TICS
    {
        if tic == KEY_HOLD_TICS + 1 { push_key(false, key_right); }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("rtripd.lmp") happens inside, then the recording
    // arm's I_Error exits -- no exit-status contract; the file plus the
    // hash stream are the proof.
    println!("{RECORD_FLUSH_TAG}");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

/// Replay `rtripd.lmp` through `-playdemo` with NO `-complevel` (the
/// honest detection route): the recorded header must carry the cfg-plumbed
/// knobs (dogs=2 at the v203 block offset 15) so the playback session
/// reconstructs the recording session's AI state -- the demo-carried latch
/// OVERRIDE side of the item 7 boot-order closure. The child asserts the
/// reconstructed state, hashes every tic, and exits cleanly WITHOUT
/// driving the marker tic (the same 300-tic equality contract as the
/// stock MBF playback child). `-nodraw` for the same reason as the record
/// child (the shareware IWAD has no DOGS sprite lump; the sim surface is
/// the proof).
#[test]
fn demo_roundtrip_mbf_cfg_playback_child()
{
    if !role_matches("demo_roundtrip_mbf_cfg_playback_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf cfg playback child: IWAD missing at {}", iwad.display());

    boot_engine(iwad.to_str().expect("IWAD path UTF-8"), &["-playdemo", MBF_CFG_DEMO_STEM, "-nodraw"]);

    //* By-value reads (see the longtics record child's note).
    let (playing, lt) = unsafe { (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(playing, 1, "mbf cfg playback child: the demo must be playing");
    assert_eq!(lt, 0, "mbf cfg playback child: the 203 header must not latch longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "mbf cfg playback child: no -complevel, detection must be header-driven"
    );
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf,
        "mbf cfg playback child: the 203 + M-signature header must route the Mbf tier"
    );
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf_cfg_state()),
        "mbf cfg playback child: the header's v203 extension must reconstruct the \
         cfg-plumbed session AI state (dogs=2, every other knob at its m_misc default)"
    );

    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=TOTAL_TICS
    {
        tick_and_hash(tic);
    }

    // Stop before the DEMOMARKER tic (see the longtics playback child).
    println!("{PLAYBACK_END_TAG}");
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Child roles 7 + 8: MBF21 record / playback (F3-C C1)
// ---------------------------------------------------------------------------

/// The MBF21 session state the writer latches and the roundtrip header
/// must carry (F3-C C1): the dsda `default_latest_options` row
/// (`dsda/options.c:105-151`) -- the knob set with `help_friends` 0
/// (mbf21/docs/options.md:44-86 "MBF21 Defaults", the deliberate
/// difference from MBF's m_misc 1) and the comp row with exactly the
/// five flipped flags (comp_pursuit 12, comp_zombie 15, comp_ledgeblock
/// 28, comp_friendlyspawn 29, comp_reservedlineflag 31). The record
/// child asserts the latch before tic 1; the playback child asserts the
/// same state reconstructed from the written header bytes.
fn expected_mbf21_state() -> room::doom::compat::demo::MbfDemoState
{
    room::doom::compat::demo::MbfDemoState
    {
        knobs: room::doom::compat::demo::MbfKnobs
        {
            monster_infighting: 1,
            dogs: 0,
            distfriend: 128,
            monster_backing: 0,
            monster_avoid_hazards: 1,
            monster_friction: 1,
            help_friends: 0,
            dog_jumping: 1,
            monkeys: 0,
        },
        comp:
        {
            let mut comp = [0u8; 32];
            comp[12] = 1;
            comp[15] = 1;
            comp[28] = 1;
            comp[29] = 1;
            comp[31] = 1;
            comp
        }
    }
}

/// The patch-landed behavior tables (T8b-2): the side-table columns the
/// exercised bodies read, verified post-boot in EACH child -- the argv
/// mirror means both sessions must have built identical tables from
/// `rtripn.deh` before tic 1 (a patch that reached only one child would
/// desync here, long before the hash comparison could attribute it).
fn assert_mbf21_patch_tables(role: &str)
{
    use room::doom::deh::mbf21::{IG_END, MF2_LOGRAV, MOBJ_EXT, STATE_EXT};
    use room::doom::d_items::{weaponinfo, WIF_ENABLEAPS};
    use room::doom::info::{MT_POSSESSED, MT_TROOP};
    use room::doom::statenum::{S_POSS_PAIN, S_POSS_RUN2, S_POSS_STND};

    //* The statics are read by value through `addr_of!` (the extern
    //* static discipline used throughout this file).
    let w = unsafe { std::ptr::addr_of!(weaponinfo[1]).read() };
    assert_eq!(w.ammopershot, 2, "{role}: Weapon 1 (pistol) Ammo per shot must land");
    assert_eq!(
        w.intflags & WIF_ENABLEAPS,
        WIF_ENABLEAPS,
        "{role}: the deh key must raise the WIF_ENABLEAPS marker"
    );

    let poss = unsafe { std::ptr::addr_of!(MOBJ_EXT[MT_POSSESSED as usize]).read() };
    assert_eq!(poss.flags2, MF2_LOGRAV, "{role}: the zombieman's MBF21 Bits must land in flags2");
    assert_eq!(
        poss.infighting_group,
        IG_END,
        "{role}: Infighting group 0 must decode to the engine group past the vanilla range"
    );
    let troop = unsafe { std::ptr::addr_of!(MOBJ_EXT[MT_TROOP as usize]).read() };
    assert_eq!(
        troop.infighting_group,
        IG_END,
        "{role}: the imp must share the zombieman's infighting group"
    );

    let stnd = unsafe { std::ptr::addr_of!(STATE_EXT[S_POSS_STND as usize]).read() };
    assert_eq!(
        stnd.args[0], 47,
        "{role}: A_SpawnObject's Args1 must carry the armor bonus deh number (mobjinfo[46] + 1)"
    );
    let run2 = unsafe { std::ptr::addr_of!(STATE_EXT[S_POSS_RUN2 as usize]).read() };
    assert_eq!(
        run2.args[0],
        i64::from(S_POSS_PAIN),
        "{role}: A_JumpIfHealthBelow's jump target must be S_POSS_PAIN"
    );
    assert_eq!(run2.args[1], 10, "{role}: A_JumpIfHealthBelow's health threshold must be 10");
}

/// The T8b-2 pointer resolutions (record child): the four patched states
/// must carry the bodies of the MBF21 rows their `[CODEPTR]` lines
/// named, resolved tier-blind at apply time (the C3 resolution contract,
/// pinned here boot-side in the live session). Function pointers compare
/// by address (`fn_addr_eq` discipline); the row ABI columns transmute
/// to a common signature only for the comparison.
fn assert_mbf21_pointer_resolutions()
{
    use room::doom::deh::mbf21::MBF21_BEXPTRS;
    use room::doom::info::states;
    use room::doom::statenum::{S_PISTOL2, S_PISTOL3, S_POSS_RUN2, S_POSS_STND};

    //* (state, MBF21_BEXPTRS row, weapon-half ABI?)
    for (frame, row, weapon_half, name) in
        [
            (S_POSS_STND, 0usize, false, "A_SpawnObject"),
            (S_POSS_RUN2, 10, false, "A_JumpIfHealthBelow"),
            (S_PISTOL2, 19, true, "A_WeaponBulletAttack"),
            (S_PISTOL3, 24, true, "A_ConsumeAmmo"),
        ]
    {
        let landed = unsafe { std::ptr::addr_of!(states[frame as usize]).read().action };
        let landed = landed.map(|f| f as usize);
        // The two ABI columns are distinct fn-pointer types; the address
        // (usize) is the comparison target, so narrow each branch here.
        let expected: Option<usize> = if weapon_half
        {
            MBF21_BEXPTRS[row].weapon_action.map(|f| f as usize)
        }
        else
        {
            MBF21_BEXPTRS[row].action.map(|f| f as usize)
        };
        assert!(
            landed.is_some() && landed == expected,
            "{name} must be resolved onto state {frame} (landed {landed:?}, row {expected:?})"
        );
    }
}


/// Record `rtripn.lmp` in the MBF21 format: `-complevel mbf21` (dsda's
/// own parm value, `dsda/settings.c:71-73`) arms BOTH the writer and
/// the session tier before boot's `G_InitNew` (the M3/M4 arming shape),
/// `-record` starts the recording. The T8b-2 drive: 100 held
/// `key_right` tics then neutral, plus two `KEY_FIRE` bursts
/// ([`MBF21_FIRE_BURSTS`]) that run the patched pistol chain; flush
/// through the engine's own `G_CheckDemoStatus` (writes the file, then
/// the recording arm's `I_Error` exits -- no exit-status contract; the
/// file plus the hash stream are the proof). The session assertions pin
/// the arming invariants before tic 1: the forced friction/pushers/
/// insurance trio (dsda options.c:415-417), the engine seed, and the
/// `default_latest_options` state -- then the T8b-2 patch tables and
/// pointer resolutions (`-deh` applies at boot, strictly before
/// `-record` arms and `G_InitNew` runs, so the recorded session's map
/// setup already spawns/aims through the patched tables). No
/// `-longtics` parm: the record-side `shorttics` quantization is ON
/// (dsda g_game.c:3387), the byte pin the file assert checks.
#[test]
fn demo_roundtrip_mbf21_record_child()
{
    if !role_matches("demo_roundtrip_mbf21_record_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf21 record child: IWAD missing at {}", iwad.display());

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    boot_engine(
        iwad.to_str().expect("IWAD path UTF-8"),
        &["-deh", MBF21_PATCH_NAME, "-complevel", "mbf21", "-record", MBF21_DEMO_STEM],
    );

    //* By-value reads (see the longtics record child's note).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "mbf21 record child: -record must latch demorecording");
    assert_eq!(lt, 1, "mbf21 record child: 221 recordings always run longtics (dsda g_game.c:3386)");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf21,
        "mbf21 record child: -complevel mbf21 must arm the session tier before the boot tic"
    );
    assert_eq!(
        unsafe { std::ptr::addr_of!(room::doom::g_game::shorttics).read() },
        1,
        "mbf21 record child: no -longtics parm, the record-side shorttics quantization must be on"
    );
    let options = room::doom::compat::demo::boom_options().expect("mbf21 record child: the session options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "mbf21 record child: the header will carry the engine seed");
    assert_eq!(options.variable_friction, 1, "mbf21 record child: friction is forced on at 21");
    assert_eq!(options.allow_pushers, 1, "mbf21 record child: pushers are forced on at 21");
    assert_eq!(options.demo_insurance, 0, "mbf21 record child: insurance is forced off at 21");
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf21_state()),
        "mbf21 record child: the session state must be latched with the default_latest_options row"
    );
    assert_mbf21_patch_tables("mbf21 record child");
    assert_mbf21_pointer_resolutions();

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());

    let key_fire = room::doom::doomkeys::KEY_FIRE;
    for tic in 2..=TOTAL_TICS
    {
        if tic == KEY_HOLD_TICS + 1 { push_key(false, key_right); }
        // The T8b-2 fire windows: press at each burst's first tic,
        // release at the tic past it -- one queue event per tic, the
        // same cadence the hold/release script uses.
        for (start, end) in MBF21_FIRE_BURSTS
        {
            if tic == start { push_key(true, key_fire); }
            if tic == end + 1 { push_key(false, key_fire); }
        }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("rtripn.lmp") happens inside, then I_Error exits.
    println!("{RECORD_FLUSH_TAG}");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

/// Replay `rtripn.lmp` through `-playdemo` with NO `-complevel`: the
/// honest detection route -- the 221 header byte alone must route the
/// MBF21 codec, force `longtics`, latch the Mbf21 tier and reconstruct
/// the recorded state (the forced trio + the translated comp row). The
/// T8b-2 mirror: this child loads the SAME `-deh` patch as the record
/// child (the patch tables are re-asserted here, so a patch that reached
/// only one boot fails before the hashes could be compared), and after
/// the 300 hashed tics it pins the machinery RAN in this process:
/// `A_FirePistol` is gone from the fire state, so the only clip consumer
/// in the patched chain is `A_ConsumeAmmo` reading the weapon's
/// `ammopershot` -- a drained clip proves the fire trigger ran the
/// patched psprite chain end to end. The child then exits cleanly
/// WITHOUT driving the marker tic (the 300-tic equality contract; the
/// demo-END drive-through lives in the longtics playback child).
#[test]
fn demo_roundtrip_mbf21_playback_child()
{
    if !role_matches("demo_roundtrip_mbf21_playback_child") { return; }
    let iwad = find_wad();
    assert!(iwad.exists(), "mbf21 playback child: IWAD missing at {}", iwad.display());

    boot_engine(
        iwad.to_str().expect("IWAD path UTF-8"),
        &["-deh", MBF21_PATCH_NAME, "-playdemo", MBF21_DEMO_STEM],
    );

    //* By-value reads (see the longtics record child's note).
    let (playing, lt) = unsafe { (std::ptr::addr_of!(demoplayback).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(playing, 1, "mbf21 playback child: the demo must be playing");
    assert_eq!(lt, 1, "mbf21 playback child: the 221 header must force longtics");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "mbf21 playback child: no -complevel, detection must be header-driven"
    );
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Mbf21,
        "mbf21 playback child: the 221 header must route the Mbf21 tier"
    );
    let options = room::doom::compat::demo::boom_options().expect("mbf21 playback child: the header options must be latched");
    assert_eq!(options.rngseed, BOOM_RNG_SEED, "mbf21 playback child: the header's rngseed must reach the RNG");
    assert_eq!(options.variable_friction, 1, "mbf21 playback child: the forced friction value must roundtrip");
    assert_eq!(options.allow_pushers, 1, "mbf21 playback child: the forced pushers value must roundtrip");
    assert_eq!(options.demo_insurance, 0, "mbf21 playback child: the forced insurance value must roundtrip");
    assert_eq!(
        room::doom::compat::demo::mbf_demo_state(),
        Some(expected_mbf21_state()),
        "mbf21 playback child: the header's translated comp row must reconstruct the session state"
    );
    assert_mbf21_patch_tables("mbf21 playback child");

    println!("{HASH_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=TOTAL_TICS
    {
        tick_and_hash(tic);
    }

    // The T8b-2 machinery pin (see this child's doc): the clip started
    // at 50 and the ONLY consumer in the patched chain is A_ConsumeAmmo
    // (zero arg -> the weapon's ammopershot = 2), so a lower clip proves
    // the patched fire chain ran in THIS process.
    let clip = unsafe { std::ptr::addr_of!(room::doom::d_player::players[0].ammo).read() };
    assert!(
        clip[0] < 50,
        "mbf21 playback child: the patched pistol chain must have consumed clip ammo \
         (got {clip:?}, am_clip slot 0)"
    );
    eprintln!("[roundtrip] playback clip after the drive: {} (started 50, aps 2/shot)", clip[0]);

    // Stop before the DEMOMARKER tic (see the longtics playback child).
    println!("{PLAYBACK_END_TAG}");
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Parent coordinator
// ---------------------------------------------------------------------------

struct ChildRun
{
    hashes: Vec<(usize, u64)>,
    stdout: String,
    status_success: bool,
}

/// Spawn this same test binary filtered to `test_name` with the role env,
/// wait bounded, and collect the tagged hash lines (all output is forwarded
/// into this run's output so a failing cargo test shows the bisect
/// material).
fn run_child(test_name: &str, dir: &Path) -> ChildRun
{
    let exe = std::env::current_exe().expect("current_exe of this test binary");
    let mut child = Command::new(&exe).
        arg(test_name).
        arg("--exact").
        arg("--nocapture").
        env("ROOM_ROUNDTRIP_ROLE", test_name).
        current_dir(dir).
        stdout(Stdio::piped()).
        stderr(Stdio::piped()).
        spawn().
        unwrap_or_else(|e| panic!("spawn {test_name} child failed: {e}"));
    let mut stdout_pipe = child.stdout.take().expect("child stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("child stderr piped");
    let out_reader = std::thread::spawn(
        move ||
        {
            let mut buf = String::new();
            let _ = stdout_pipe.read_to_string(&mut buf);
            buf
        }
    );
    let err_reader = std::thread::spawn(
        move ||
        {
            let mut buf = String::new();
            let _ = stderr_pipe.read_to_string(&mut buf);
            buf
        }
    );

    let status = wait_bounded(&mut child, test_name);
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    print!("{stdout}");
    eprint!("{stderr}");
    ChildRun { hashes: parse_hashes(&stdout), stdout, status_success: status.success() }
}

/// Poll `try_wait` under the hard timeout; an overrunning child is killed
/// and the test fails (exit 124 discipline: a stall is a failure).
fn wait_bounded(child: &mut Child, what: &str) -> std::process::ExitStatus
{
    let deadline = Instant::now() + CHILD_TIMEOUT;
    loop
    {
        match child.try_wait().expect("try_wait on the child process")
        {
            Some(status) => return status,
            None =>
            {
                if Instant::now() > deadline
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("{what}: exceeded {CHILD_TIMEOUT:?} (engine stalled?) - killed");
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

fn parse_hashes(stdout: &str) -> Vec<(usize, u64)>
{
    stdout.
        lines().
        filter_map(|line|
        {
            let rest = line.strip_prefix(HASH_TAG)?;
            let mut parts = rest.split_whitespace();
            let tic: usize = parts.next()?.parse().ok()?;
            let hash: u64 = u64::from_str_radix(parts.next()?, 16).ok()?;
            Some((tic, hash))
        }).
        collect()
}

/// Structural pins on the recorded file: longtics header, exact
/// 13 + 5*tics + 1 length, `DEMOMARKER` tail, and the 16-bit turn payload
/// (every held tic's LOW turn byte nonzero AND high byte nonzero -- the
/// bytes vanilla's 8-bit turn encoding would have dropped; neutral tics
/// must be all-zero).
fn assert_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded demo {}: {e}", path.display()));
    assert_eq!(bytes[0], DOOM_191_VERSION, "recorded demo must carry the 111 longtics header");
    let expected_len = 13 + 5 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be header + {TOTAL_TICS} five-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with DEMOMARKER");

    let mut turning = 0;
    for t in 0..TOTAL_TICS
    {
        let base = 13 + 5 * t;
        let (forward, side, lo, hi) = (bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3]);
        if t < KEY_HOLD_TICS
        {
            assert!(lo != 0 && hi != 0, "tic {} must carry a 16-bit turn (lo {lo}, hi {hi})", t + 1);
            turning += 1;
        }
        else
        {
            assert!(
                forward == 0 && side == 0 && lo == 0 && hi == 0 && bytes[base + 4] == 0,
                "neutral tic {} must be all-zero",
                t + 1
            );
        }
    }
    assert_eq!(turning, KEY_HOLD_TICS, "exactly the held tics may carry turn payload");
    eprintln!(
        "[roundtrip] {DEMO_STEM}.lmp: {} bytes, {turning} tics carry 16-bit turn payload",
        bytes.len()
    );
}

fn compare_hashes(record: &[(usize, u64)], playback: &[(usize, u64)], what: &str)
{
    assert_eq!(
        record.len(),
        TOTAL_TICS,
        "record child must report {TOTAL_TICS} per-tic hashes (got {})",
        record.len()
    );
    assert_eq!(
        playback.len(),
        TOTAL_TICS,
        "playback child must report {TOTAL_TICS} per-tic hashes (got {})",
        playback.len()
    );

    let mut mismatches = 0;
    for ((rtic, rhash), (ptic, phash)) in record.iter().zip(playback.iter())
    {
        assert_eq!(rtic, ptic, "tic series must align");
        if rhash != phash
        {
            mismatches += 1;
            if mismatches <= 5
            {
                eprintln!("[roundtrip] DIVERGENCE at tic {rtic}: record {rhash:016x} != playback {phash:016x}");
            }
        }
    }
    assert_eq!(mismatches, 0, "state hashes must match at every one of {TOTAL_TICS} tics");
    eprintln!("[roundtrip] all {TOTAL_TICS} per-tic state hashes match ({what} exact)");
}

/// The parent: record in one fresh engine process, replay in another,
/// compare. One engine per process, one child at a time; the parent itself
/// never boots the engine.
#[test]
fn demo_roundtrip_longtics()
{
    let iwad = find_wad();
    if !iwad.exists()
    {
        panic!(
            "doom1.wad not found at {}; the test requires the shareware IWAD",
            iwad.display()
        );
    }

    let dir = std::env::temp_dir().join(format!("woom24-demo-roundtrip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the roundtrip temp dir");

    let record = run_child("demo_roundtrip_record_child", &dir);
    assert!(!record.hashes.is_empty(), "record child produced no hash lines");
    assert_recorded_file(&dir);

    let playback = run_child("demo_roundtrip_playback_child", &dir);
    assert!(
        playback.stdout.contains(DEMO_END_DRIVE_TAG),
        "playback child must reach the demo-END drive (tag missing)"
    );
    assert!(
        playback.status_success,
        "playback child must exit 0 through the engine's demo-END path \
         (the drive-through release; a non-zero exit means the release failed)"
    );

    compare_hashes(&record.hashes, &playback.hashes, "longtics roundtrip");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Structural pins on the Boom-format recorded file (F2-M3-T6): the
/// 109-byte header byte-exactly (202, signature, compat byte, the options
/// block the session ran with, playeringame + pad), the exact
/// 109 + 4*tics + 1 length, the single `DEMOMARKER` tail, and the
/// round-half-up turn bytes: every held tic carries a nonzero turn byte
/// that is NEVER the vanilla writer's truncation byte for the built turns
/// (`key_right` builds -640/tic at full ramp; truncation `(-640)>>8` gives
/// 0xFD -> decodes -768, while Boom's `(angleturn+128)>>8` gives 0xFE ->
/// decodes -512) -- at least one tic must show the biased 0xFE, which is
/// THE file-level proof of the Boom bias (boom g_game.c:1762).
fn assert_boom_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{BOOM_DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded boom demo {}: {e}", path.display()));
    assert_eq!(bytes[0], BOOM_VERSION, "recorded demo must carry the 202 Boom header");
    assert_eq!(&bytes[1..7], &[0x1d, b'B', b'o', b'o', b'm', 0xe6], "the Boom signature must be written");
    assert_eq!(bytes[7], 0, "the compatibility byte must be the cfg default (0 = Boom fixes)");
    let expected_len = BOOM_HEADER_LEN + 4 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be the 109-byte header + {TOTAL_TICS} four-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with a single DEMOMARKER");

    // The options block (offsets 13..77): the engine-effective session
    // values the record child ran with (see `session_boom_options`), the
    // reserved zero at block offset 4, the big-endian rngseed, zero pad.
    let options = &bytes[13..77];
    assert_eq!(options[0], 0, "monsters_remember must carry the engine-effective 0");
    assert_eq!(options[4], 0, "the reserved options byte must be zero");
    assert_eq!(options[5], 1, "player_bobbing must carry the engine-effective 1");
    assert_eq!(options[6], 0, "respawnparm must carry the session latch");
    assert_eq!(options[7], 0, "fastparm must carry the session latch");
    assert_eq!(options[8], 0, "nomonsters must carry the session latch");
    assert_eq!(options[9], 0, "demo_insurance must carry the latched 0 (collapse shape)");
    assert_eq!(&options[10..14], &BOOM_RNG_SEED.to_be_bytes(), "rngseed must be big-endian 1993");
    assert!(options[14..].iter().all(|b| *b == 0), "the options pad must be zero");
    assert_eq!(&bytes[77..81], &[1, 0, 0, 0], "playeringame must be single-player shaped");
    assert!(bytes[81..109].iter().all(|b| *b == 0), "the MIN_MAXPLAYERS pad must be zero");

    let mut turning = 0;
    let mut biased = 0;
    for t in 0..TOTAL_TICS
    {
        let base = BOOM_HEADER_LEN + 4 * t;
        let (forward, side, turn, buttons) = (bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3]);
        if t < KEY_HOLD_TICS
        {
            assert!(turn != 0, "held tic {} must carry a turn byte", t + 1);
            assert_ne!(
                turn, 0xFD,
                "held tic {} must NOT carry the vanilla truncation byte for the built turn",
                t + 1
            );
            assert!(forward == 0 && side == 0 && buttons == 0, "held tic {} must carry turn only", t + 1);
            if turn == 0xFE { biased += 1; }
            turning += 1;
        }
        else
        {
            assert!(
                forward == 0 && side == 0 && turn == 0 && buttons == 0,
                "neutral tic {} must be all-zero",
                t + 1
            );
        }
    }
    assert_eq!(turning, KEY_HOLD_TICS, "exactly the held tics may carry turn payload");
    assert!(biased > 0, "at least one held tic must carry the round-half-up byte 0xFE (the +128 bias)");
    eprintln!(
        "[roundtrip] {BOOM_DEMO_STEM}.lmp: {} bytes, {turning} held tics turn ({biased} with the biased byte 0xFE)",
        bytes.len()
    );
}

/// Structural pins on the MBF-format recorded file (F2-M4-T6): Boom's
/// exact 109-byte header with the 203 version byte, the MBF signature,
/// the obsolete (zero) compatibility byte, and the options block
/// byte-exactly -- the Boom-identical prefix the session ran with, the
/// v203 extension at the reference writer's offsets (`mbf
/// g_game.c:2075-2114`: the knobs at [14..26] with [16]/[17]
/// release-built zero, distfriend big-endian at [18..20], comp[32] as
/// 0/1 at [26..58]), the zero pad behind comp, playeringame + pad --
/// the exact 109 + 4*tics + 1 length, the single `DEMOMARKER` tail, and
/// the round-half-up turn bytes (the Boom pins' mirror: the MBF writer
/// uses the same `(angleturn+128)>>8` bias, mbf g_game.c:754).
fn assert_mbf_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{MBF_DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded mbf demo {}: {e}", path.display()));
    assert_eq!(bytes[0], MBF_VERSION, "recorded demo must carry the 203 MBF header");
    assert_eq!(&bytes[1..7], &MBF_SIGNATURE, "the MBF signature must be written");
    assert_eq!(bytes[7], 0, "the obsolete compatibility byte must be the G_ReloadDefaults false");
    let expected_len = BOOM_HEADER_LEN + 4 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be the 109-byte header + {TOTAL_TICS} four-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with a single DEMOMARKER");

    // The options block (offsets 13..77): the engine-effective session
    // values (`session_boom_options` prefix + `session_mbf_state`
    // extension), the reserved zero at block offset 4, the big-endian
    // rngseed, the all-zero comp row, zero pad behind comp.
    let options = &bytes[13..77];
    assert_eq!(options[0], 0, "monsters_remember must carry the engine-effective 0");
    assert_eq!(options[4], 0, "the reserved options byte must be zero");
    assert_eq!(options[5], 1, "player_bobbing must carry the engine-effective 1");
    assert_eq!(options[6], 0, "respawnparm must carry the session latch");
    assert_eq!(options[7], 0, "fastparm must carry the session latch");
    assert_eq!(options[8], 0, "nomonsters must carry the session latch");
    assert_eq!(options[9], 0, "demo_insurance must carry the latched 0 (collapse shape)");
    assert_eq!(&options[10..14], &BOOM_RNG_SEED.to_be_bytes(), "rngseed must be big-endian 1993");
    // The v203 extension (block offsets [14..58], mbf g_game.c:2075-2114):
    // the session defaults (`session_mbf_state`, the m_misc.c defaults rows).
    assert_eq!(options[14], 1, "monster_infighting must carry the m_misc default 1");
    assert_eq!(options[15], 0, "dogs must carry the single-player default 0");
    assert_eq!(options[16], 0, "classic_bfg must be release-built 0");
    assert_eq!(options[17], 0, "beta_emulation must be release-built 0");
    assert_eq!(
        &options[18..20],
        &128u16.to_be_bytes(),
        "distfriend must be the raw config int 128, big-endian (no FRACBITS shift on the wire)"
    );
    assert_eq!(options[20], 0, "monster_backing must carry the m_misc default 0");
    assert_eq!(options[21], 1, "monster_avoid_hazards must carry the m_misc default 1");
    assert_eq!(options[22], 1, "monster_friction must carry the m_misc default 1");
    assert_eq!(options[23], 1, "help_friends must carry the m_misc default 1");
    assert_eq!(options[24], 1, "dog_jumping must carry the m_misc default 1");
    assert_eq!(options[25], 0, "monkeys must carry the m_misc default 0");
    assert!(
        options[26..58].iter().all(|b| *b == 0),
        "comp[32] must be the all-zero default_comp row, stored as 0/1 bytes"
    );
    assert!(options[58..].iter().all(|b| *b == 0), "the pad behind comp (incl. dsda's forceOldBsp slot) must be zero");
    assert_eq!(&bytes[77..81], &[1, 0, 0, 0], "playeringame must be single-player shaped");
    assert!(bytes[81..109].iter().all(|b| *b == 0), "the MIN_MAXPLAYERS pad must be zero");

    let mut turning = 0;
    let mut biased = 0;
    for t in 0..TOTAL_TICS
    {
        let base = BOOM_HEADER_LEN + 4 * t;
        let (forward, side, turn, buttons) = (bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3]);
        if t < KEY_HOLD_TICS
        {
            assert!(turn != 0, "held tic {} must carry a turn byte", t + 1);
            assert_ne!(
                turn, 0xFD,
                "held tic {} must NOT carry the vanilla truncation byte for the built turn",
                t + 1
            );
            assert!(forward == 0 && side == 0 && buttons == 0, "held tic {} must carry turn only", t + 1);
            if turn == 0xFE { biased += 1; }
            turning += 1;
        }
        else
        {
            assert!(
                forward == 0 && side == 0 && turn == 0 && buttons == 0,
                "neutral tic {} must be all-zero",
                t + 1
            );
        }
    }
    assert_eq!(turning, KEY_HOLD_TICS, "exactly the held tics may carry turn payload");
    assert!(biased > 0, "at least one held tic must carry the round-half-up byte 0xFE (the +128 bias)");
    eprintln!(
        "[roundtrip] {MBF_DEMO_STEM}.lmp: {} bytes, {turning} held tics turn ({biased} with the biased byte 0xFE)",
        bytes.len()
    );
}

/// The cfg-option file pin (F3-B item 7): the MBF layout pins of
/// [`assert_mbf_recorded_file`] with the ONE cfg delta the boot-order
/// proof turns on -- the `dogs` byte at the v203 block offset 15 must
/// carry the parm-pass-latched 2, not the m_misc default 0, while every
/// other knob byte stays at its reference default.
fn assert_mbf_cfg_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{MBF_CFG_DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded mbf cfg demo {}: {e}", path.display()));
    assert_eq!(bytes[0], MBF_VERSION, "recorded demo must carry the 203 MBF header");
    assert_eq!(&bytes[1..7], &MBF_SIGNATURE, "the MBF signature must be written");
    let expected_len = BOOM_HEADER_LEN + 4 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be the 109-byte header + {TOTAL_TICS} four-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with a single DEMOMARKER");

    let options = &bytes[13..77];
    assert_eq!(options[14], 1, "monster_infighting must carry the m_misc default 1");
    assert_eq!(
        options[15], 2,
        "dogs must carry the parm-pass-latched cfg value 2 -- the boot-order proof itself"
    );
    assert_eq!(options[16], 0, "classic_bfg must be release-built 0");
    assert_eq!(options[17], 0, "beta_emulation must be release-built 0");
    assert_eq!(
        &options[18..20],
        &128u16.to_be_bytes(),
        "distfriend must stay at the m_misc default 128, big-endian"
    );
    assert_eq!(options[20], 0, "monster_backing must carry the m_misc default 0");
    assert_eq!(options[21], 1, "monster_avoid_hazards must carry the m_misc default 1");
    assert_eq!(options[22], 1, "monster_friction must carry the m_misc default 1");
    assert_eq!(options[23], 1, "help_friends must carry the m_misc default 1");
    assert_eq!(options[24], 1, "dog_jumping must carry the m_misc default 1");
    assert_eq!(options[25], 0, "monkeys must carry the m_misc default 0");
    assert!(
        options[26..58].iter().all(|b| *b == 0),
        "comp[32] must be the all-zero default_comp row, stored as 0/1 bytes"
    );
    assert_eq!(&bytes[77..81], &[1, 0, 0, 0], "playeringame must be single-player shaped");
    eprintln!("[roundtrip] {MBF_CFG_DEMO_STEM}.lmp: {} bytes, dogs byte = 2", bytes.len());
}

/// The MBF-tier parent (F2-M4-T6, the tier roundtrip golden closing the
/// REQUIRED set): record in one fresh engine process (`-complevel mbf
/// -record`), replay in another (`-playdemo`, header-driven detection
/// through the 203 + `M`-signature route), compare. No MBF LMP oracle
/// exists in-tree (annex R3 -- dsda differential disclosed as the only
/// external cross-check): this self-recorded roundtrip IS the tier's
/// golden, and the AI walks it drives are the first live exercise of
/// the T4/T5 friend/enemy infrastructure. A hash divergence here is a
/// FINDING (bisect it), never something to paper over.
#[test]
fn demo_roundtrip_mbf()
{
    let iwad = find_wad();
    if !iwad.exists()
    {
        panic!(
            "doom1.wad not found at {}; the test requires the shareware IWAD",
            iwad.display()
        );
    }

    let dir = std::env::temp_dir().join(format!("woom24-demo-roundtrip-mbf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the mbf roundtrip temp dir");

    let record = run_child("demo_roundtrip_mbf_record_child", &dir);
    assert!(!record.hashes.is_empty(), "mbf record child produced no hash lines");
    assert_mbf_recorded_file(&dir);

    let playback = run_child("demo_roundtrip_mbf_playback_child", &dir);
    assert!(
        playback.status_success || playback.stdout.contains(PLAYBACK_END_TAG),
        "mbf playback child must exit cleanly (engine end-of-demo path or the tagged fall-through)"
    );

    compare_hashes(&record.hashes, &playback.hashes, "mbf roundtrip");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The MBF cfg-option parent (F3-B item 7, the M3-T6 boot-order caveat's
/// structural closure): the stock MBF roundtrip with ONE knob driven off
/// its default through the cfg/argv path. Record in one fresh engine
/// process (`-complevel mbf -dogs 2 -record`), replay in another
/// (`-playdemo`, header-driven detection), compare. The parent pins the
/// recorded options block (dogs byte = 2, every other knob at its m_misc
/// default) and the 300-tic hash equality -- a cfg value that reached the
/// session but not the header, or the header but not the replayed session,
/// fails here by construction.
#[test]
fn demo_roundtrip_mbf_cfg()
{
    let iwad = find_wad();
    if !iwad.exists()
    {
        panic!(
            "doom1.wad not found at {}; the test requires the shareware IWAD",
            iwad.display()
        );
    }

    let dir = std::env::temp_dir().join(format!("woom24-demo-roundtrip-mbf-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the mbf cfg roundtrip temp dir");

    let record = run_child("demo_roundtrip_mbf_cfg_record_child", &dir);
    assert!(!record.hashes.is_empty(), "mbf cfg record child produced no hash lines");
    assert_mbf_cfg_recorded_file(&dir);

    let playback = run_child("demo_roundtrip_mbf_cfg_playback_child", &dir);
    assert!(
        playback.status_success || playback.stdout.contains(PLAYBACK_END_TAG),
        "mbf cfg playback child must exit cleanly (engine end-of-demo path or the tagged fall-through)"
    );

    compare_hashes(&record.hashes, &playback.hashes, "mbf cfg roundtrip");

    let _ = std::fs::remove_dir_all(&dir);
}

/// Structural pins on the MBF21-format recorded file (F3-C C1): the
/// 90-byte header byte-exactly -- version 221, the MBF signature, NO
/// compatibility byte (dropped at 221, dsda g_game.c:3402-3405), the
/// gameplay bytes at offsets 7..12, the 46-byte options block in the
/// `dsda_WriteOptions21` order (the forced trio is NOT on the wire; the
/// rngseed big-endian at block [6..10]; the count byte 25 at block
/// [20]; the comp bytes at block [21..46] in the TRANSLATED order --
/// wire[12]/[15]/[21]/[22]/[24] carry the five default_latest_options
/// flags, every other wire byte 0), playeringame at 58..62 and the
/// 28-byte pad -- the exact 90 + 5*tics + 1 length, the single
/// `DEMOMARKER` tail, and the tic shape: 5-byte (longtics) tics whose
/// held tics carry a nonzero HIGH turn byte and a ZERO low byte --
/// the record-side shorttics quantization (dsda g_game.c:3387) rounds
/// the built turn to 256-BAM multiples inside the 5-byte envelope, so
/// the low byte is structurally 0 where a `-longtics` 221 recording
/// would carry 16-bit payload. T8b-2: the recorded session loads
/// `rtripn.deh`, which changes NO header byte (the 221 writer has no
/// deh input -- the version/signature/gameplay/options pins below all
/// keep holding verbatim) and no file length (tic-count-shaped); the
/// drive's fire bursts extend only the per-tic button-byte pins.
fn assert_mbf21_recorded_file(dir: &Path)
{
    let path = dir.join(format!("{MBF21_DEMO_STEM}.lmp"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("recorded mbf21 demo {}: {e}", path.display()));
    assert_eq!(bytes[0], MBF21_VERSION, "recorded demo must carry the 221 MBF21 header");
    assert_eq!(&bytes[1..7], &[0x1d, b'M', b'B', b'F', 0xe6, 0x00], "the MBF signature must be written");
    // No compatibility byte at 221: the gameplay bytes start at offset 7
    // (skill 2 = the boot's default skill, episode 1, map 1, no
    // deathmatch, consoleplayer 0 -- one byte earlier than Boom/MBF,
    // whose byte 7 is the compat byte and whose skill sits at 8).
    assert_eq!(&bytes[7..12], &[2, 1, 1, 0, 0], "the gameplay bytes must sit at offsets 7..12");
    let expected_len = MBF21_HEADER_LEN + 5 * TOTAL_TICS + 1;
    assert_eq!(
        bytes.len(),
        expected_len,
        "recorded demo must be the 90-byte header + {TOTAL_TICS} five-byte tics + marker"
    );
    assert_eq!(bytes[bytes.len() - 1], DEMOMARKER, "recorded demo must end with a single DEMOMARKER");

    // The options block (offsets 12..58), block-relative pins.
    let options = &bytes[12..58];
    assert_eq!(options[0], 0, "monsters_remember must carry the engine-effective 0");
    assert_eq!(options[1], 0, "weapon_recoil must carry the engine-effective 0");
    assert_eq!(options[2], 1, "player_bobbing must carry the engine-effective 1");
    assert_eq!(options[3], 0, "respawnparm must carry the session latch");
    assert_eq!(options[4], 0, "fastparm must carry the session latch");
    assert_eq!(options[5], 0, "nomonsters must carry the session latch");
    assert_eq!(&options[6..10], &BOOM_RNG_SEED.to_be_bytes(), "rngseed must be big-endian 1993");
    assert_eq!(options[10], 1, "monster_infighting must carry the default_latest 1");
    assert_eq!(options[11], 0, "dogs must carry the single-player default 0");
    assert_eq!(
        &options[12..14],
        &128u16.to_be_bytes(),
        "distfriend must be the raw config int 128, big-endian"
    );
    assert_eq!(options[14], 0, "monster_backing must carry the default_latest 0");
    assert_eq!(options[15], 1, "monster_avoid_hazards must carry the default_latest 1");
    assert_eq!(options[16], 1, "monster_friction must carry the default_latest 1");
    assert_eq!(options[17], 0, "help_friends must carry the mbf21 default 0 (not MBF's m_misc 1)");
    assert_eq!(options[18], 1, "dog_jumping must carry the default_latest 1");
    assert_eq!(options[19], 0, "monkeys must carry the default_latest 0");
    assert_eq!(options[20], 25, "the comp-list count byte must be 25 (dsda options.c:402)");
    // The translated comp bytes: wire[12] pursuit, wire[15] zombie,
    // wire[21] ledgeblock (comp[28]), wire[22] friendlyspawn (comp[29]),
    // wire[24] reservedlineflag (comp[31]); every other wire byte 0.
    for (wire_i, expected) in
        [(12usize, 1u8), (15, 1), (21, 1), (22, 1), (24, 1)]
    {
        assert_eq!(options[21 + wire_i], expected, "comp wire byte [{wire_i}] must carry the mbf21 default");
    }
    for wire_i in (0..25).filter(|i| !matches!(i, 12 | 15 | 21 | 22 | 24))
    {
        assert_eq!(options[21 + wire_i], 0, "comp wire byte [{wire_i}] must stay 0");
    }
    assert_eq!(&bytes[58..62], &[1, 0, 0, 0], "playeringame must be single-player shaped");
    assert!(bytes[62..90].iter().all(|b| *b == 0), "the FUTURE_MAXPLAYERS pad must be zero");

    let mut turning = 0;
    for t in 0..TOTAL_TICS
    {
        let base = MBF21_HEADER_LEN + 5 * t;
        let (forward, side, lo, hi, buttons) =
            (bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3], bytes[base + 4]);
        if t < KEY_HOLD_TICS
        {
            assert!(hi != 0, "held tic {} must carry a turn payload in the high byte", t + 1);
            assert_eq!(lo, 0, "held tic {}: shorttics quantization must keep the low turn byte zero", t + 1);
            assert!(forward == 0 && side == 0 && buttons == 0, "held tic {} must carry turn only", t + 1);
            turning += 1;
        }
        else
        {
            // T8b-2: the drive's fire bursts are the one sanctioned
            // non-zero payload outside the turn window -- exactly the
            // BT_ATTACK bit, never anything else, and only inside the
            // scripted windows.
            let expected_buttons = if in_fire_window(t + 1) { BT_ATTACK } else { 0 };
            assert_eq!(buttons, expected_buttons, "tic {} button byte", t + 1);
            assert!(
                forward == 0 && side == 0 && lo == 0 && hi == 0,
                "neutral tic {} must carry no movement payload",
                t + 1
            );
        }
    }
    assert_eq!(turning, KEY_HOLD_TICS, "exactly the held tics may carry turn payload");
    eprintln!(
        "[roundtrip] {MBF21_DEMO_STEM}.lmp: {} bytes, {turning} held tics turn (shorttics: low bytes zero)",
        bytes.len()
    );
}

/// The MBF21-tier parent (F3-C C1): record in one fresh engine process
/// (`-deh rtripn.deh -complevel mbf21 -record`), replay in another
/// (`-deh rtripn.deh -playdemo`, header-driven detection through the
/// 221 route), compare. No MBF21 LMP oracle exists in-tree (spec R3):
/// this self-recorded roundtrip IS the tier's golden. A hash divergence
/// here is a FINDING (bisect it), never something to paper over.
/// T8b-2: the parent writes the synthetic exercise patch into the temp
/// dir before either child boots -- the children resolve `-deh
/// rtripn.deh` against their shared CWD, so the SAME file bytes feed
/// both boots (the argv-mirror contract).
#[test]
fn demo_roundtrip_mbf21()
{
    let iwad = find_wad();
    if !iwad.exists()
    {
        panic!(
            "doom1.wad not found at {}; the test requires the shareware IWAD",
            iwad.display()
        );
    }

    let dir = std::env::temp_dir().join(format!("woom24-demo-roundtrip-mbf21-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the mbf21 roundtrip temp dir");
    std::fs::write(dir.join(MBF21_PATCH_NAME), MBF21_PATCH_TEXT).
        expect("write the mbf21 roundtrip exercise patch");

    let record = run_child("demo_roundtrip_mbf21_record_child", &dir);
    assert!(!record.hashes.is_empty(), "mbf21 record child produced no hash lines");
    assert_mbf21_recorded_file(&dir);

    let playback = run_child("demo_roundtrip_mbf21_playback_child", &dir);
    assert!(
        playback.status_success || playback.stdout.contains(PLAYBACK_END_TAG),
        "mbf21 playback child must exit cleanly (engine end-of-demo path or the tagged fall-through)"
    );

    compare_hashes(&record.hashes, &playback.hashes, "mbf21 roundtrip");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The Boom-tier parent (F2-M3-T6, closing annex R3): record in one fresh
/// engine process (`-complevel boom -record`), replay in another
/// (`-playdemo`, header-driven detection), compare. No Boom LMP oracle
/// exists in-tree -- this self-recorded roundtrip IS the tier's golden.
#[test]
fn demo_roundtrip_boom()
{
    let iwad = find_wad();
    if !iwad.exists()
    {
        panic!(
            "doom1.wad not found at {}; the test requires the shareware IWAD",
            iwad.display()
        );
    }

    let dir = std::env::temp_dir().join(format!("woom24-demo-roundtrip-boom-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the boom roundtrip temp dir");

    let record = run_child("demo_roundtrip_boom_record_child", &dir);
    assert!(!record.hashes.is_empty(), "boom record child produced no hash lines");
    assert_boom_recorded_file(&dir);

    let playback = run_child("demo_roundtrip_boom_playback_child", &dir);
    assert!(
        playback.status_success || playback.stdout.contains(PLAYBACK_END_TAG),
        "boom playback child must exit cleanly (engine end-of-demo path or the tagged fall-through)"
    );

    compare_hashes(&record.hashes, &playback.hashes, "boom roundtrip");

    let _ = std::fs::remove_dir_all(&dir);
}

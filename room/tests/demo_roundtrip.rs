//! F2-M1 Task 4: longtics record -> playback roundtrip golden.
//! F2-M3 Task 6: the Boom-tier roundtrip (`demo_roundtrip_boom*`), the
//! same shape with the 202-format writer/reader.
//! F2-M4 Task 6: the MBF-tier roundtrip (`demo_roundtrip_mbf*`), the
//! 203-format writer/reader with the v203 options extension -- the tier
//! roundtrip golden closing the REQUIRED set, and the first live
//! exercise of the MBF friend/enemy AI walks (the T5 round's F7 fix is
//! the known-fixed hazard the drive exercises).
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

/// Longtics demo header byte (`DOOM_191_VERSION`).
const DOOM_191_VERSION: u8 = 111;

/// Boom 2.02 demo header byte (`VERSION`, boom version.h:33).
const BOOM_VERSION: u8 = 202;

/// MBF 2.03 demo header byte (`VERSION`, mbf version.h:32).
const MBF_VERSION: u8 = 203;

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

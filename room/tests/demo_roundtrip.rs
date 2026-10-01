//! F2-M1 Task 4: longtics record -> playback roundtrip golden.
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

/// Longtics demo header byte (`DOOM_191_VERSION`).
const DOOM_191_VERSION: u8 = 111;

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
/// then exits cleanly WITHOUT driving the marker tic: the engine's
/// end-of-demo arm (`G_CheckDemoStatus` -> `W_ReleaseLumpName`) resolves
/// `defdemoname`, which for the deferred `-playdemo` path points into
/// `d_main`'s stack-local `demolumpname` -- a frame that died when
/// `doom_main` returned, so the release lookup reads dead stack and
/// `I_Error`s (upstream-inherited shape; reported, not fixed here). The
/// roundtrip's contract is the 300-tic state equality below, which the
/// extra tic never influenced.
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

    // Stop here: driving one more tic would consume the DEMOMARKER and run
    // the engine's end-of-demo release, whose dangling `defdemoname` lookup
    // I_Errors the process (see this test's doc). The role tag plus the
    // explicit exit keep the child's success contract self-describing.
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

fn compare_hashes(record: &[(usize, u64)], playback: &[(usize, u64)])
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
    eprintln!("[roundtrip] all {TOTAL_TICS} per-tic state hashes match (longtics roundtrip exact)");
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
        playback.status_success || playback.stdout.contains(PLAYBACK_END_TAG),
        "playback child must exit cleanly (engine end-of-demo path or the tagged fall-through)"
    );

    compare_hashes(&record.hashes, &playback.hashes);

    let _ = std::fs::remove_dir_all(&dir);
}

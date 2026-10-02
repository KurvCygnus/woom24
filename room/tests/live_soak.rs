//! Live-corpus soak (F9 M5): replays EXTERNAL Boom/MBF corpus demos through
//! the REAL demo path and asserts what a live corpus can honestly assert --
//! completion without `I_Error`, two-run determinism, and final-state
//! regression pins. The corpus is manifest-driven
//! (`tests/fixtures/soak/manifest.json`); downloads happen OUTSIDE the tests
//! (the CI fetch step / the local curl loop, same command shape) and a
//! missing file means the entry is skipped with a printed notice, never a
//! failure. A file that IS present but fails (hash mismatch, engine
//! `I_Error`, determinism break, bless-pin drift) is a hard failure.
//!
//! One engine per process (the `demo_roundtrip` / `scenario_harness` self-exec
//! pattern): the parent test never boots the engine; each role run is a fresh
//! child of this same test binary selected by `WOOM24_SOAK_ROLE` + a
//! `WOOM24_SOAK_JOB` JSON blob (shared model in `soak_common`). Playback goes
//! through the honest end-to-end route: `-playdemo <file>` boots, the engine
//! adds the demo as a lump, and `G_DoPlayDemo` runs its own detection
//! (`compat::demo::detect`) -- the child asserts `demoplayback`, no explicit
//! `-complevel`, and the tier the manifest's `kind` demands.
//!
//! Per entry and demo the parent drives `min(max_tics, demo length)` tics in
//! TWO fresh children (per-tic `harness_hash::state_hash` series must be
//! identical -- the determinism gate), then compares the final state + the
//! SHA-256 of the whole series against the bless pin
//! `tests/fixtures/soak/<name>.bless.json` when present (`WOOM24_SOAK_BLESS=1`
//! rewrites the pins instead). The selftest entry's demo is not external: the
//! parent records it in-engine (the Boom record child, the exact
//! `demo_roundtrip` drive) into the cache dir when absent, so the whole
//! pipeline -- record, hash-verify, replay, determinism, bless -- runs fully
//! offline against the vendored shareware IWAD.
//!
//! The committed bless pin is produced on one host and compared on every
//! host (CI included): state hashes are the F9 cross-target ledger currency,
//! so a cross-platform divergence here is a FINDING (bisect it), exactly
//! like a wasm-vs-host ledger mismatch.

#![allow(non_snake_case, non_upper_case_globals)]

mod soak_common;

use soak_common::{
    bless_doc_json, bless_mode, bless_path, cache_dir, demo_tic_count, json_string, job_spec_json,
    manifest_path, parse_bless_doc, parse_job_spec, parse_soak_manifest, resolve_soak_file,
    series_text, to_hex32, verify_sha256, BlessDoc, BlessDemo, JobSpec, Resolved, SoakEntry,
    SoakFile, SoakKind, ROLE_PLAY, ROLE_RECORD,
};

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

/// Tics driven by the record child (the `demo_roundtrip` drive shape: the
/// selftest demo is 300 tics long).
const RECORD_TICS: u64 = 300;

/// `key_right` held for tics 1..=RECORD_HOLD_TICS of the recording, neutral
/// afterwards (the turn bytes carry payload).
const RECORD_HOLD_TICS: u64 = 100;

/// Wall-clock cap on one child process; an overrunning child is killed and
/// the test fails (exit-124 discipline: a stall is a failure).
const CHILD_TIMEOUT: Duration = Duration::from_secs(120);

/// Stdout line tag the parent parses for the per-tic state hash series.
const TIC_TAG: &str = "SOAK_TIC";

/// Stdout tag marking the play child's clean completion.
const END_TAG: &str = "SOAK_END";

// ---------------------------------------------------------------------------
// Engine statics (extern "C": these resolve to the Rust statics' C symbols,
// the demo_roundtrip pattern)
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
/// (`DG_GetTicksMs`) -- the advance-by-read pattern. The sim never reads the
/// clock under singletics, so consumption asymmetry cannot reach the hashes.
static CLOCK_MS: AtomicU32 = AtomicU32::new(0);

/// 1000/35 truncated -- one simulated tic period in ms.
const TICK_MS: u32 = 1000 / 35;

/// Scripted key queue: the record role pushes `(pressed, doom_key)` events
/// at scripted drive positions; the engine's per-tic `I_GetEvent` poll pops
/// them via [`DG_GetKey`].
static KEY_QUEUE: Mutex<VecDeque<(bool, u8)>> = Mutex::new(VecDeque::new());

fn push_key(pressed: bool, doom_key: u8)
{
    KEY_QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_back((pressed, doom_key));
}

fn pop_key() -> Option<(bool, u8)> { KEY_QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front() }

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
// Child machinery (roles)
// ---------------------------------------------------------------------------

/// Children only act when re-executed with their own role env (the parent
/// sets it alongside the job blob); in a plain `cargo test --test live_soak`
/// pass both children are deliberate no-ops.
fn role_matches(expected: &str) -> bool { std::env::var("WOOM24_SOAK_ROLE").as_deref() == Ok(expected) }

/// Parse the parent-carried job blob and check it against this child's role.
fn load_job(role: &str) -> JobSpec
{
    let raw = std::env::var("WOOM24_SOAK_JOB").
        unwrap_or_else(|_| panic!("[soak-setup-error] {role}: WOOM24_SOAK_JOB is not set"));
    let job = parse_job_spec(&raw).unwrap_or_else(|e| panic!("[soak-setup-error] {role}: {e}"));
    assert_eq!(job.role, role, "the role env and the job spec's role must agree");
    job
}

/// Build the child argv (leaked for the process lifetime -- the engine keeps
/// `myargv` alive past the boot, e.g. I_Error's `-nogui` scan). The audio and
/// input devices stay off; `-nogui` keeps I_Error's popup path dead.
fn boot_argv(job: &JobSpec, extra: &[&str]) -> (c_int, *mut *mut c_char)
{
    let mut tokens: Vec<String> = vec![
        "room".to_string(),
        "-iwad".to_string(),
        job.iwad.clone(),
        "-nomusic".to_string(),
        "-nosound".to_string(),
        "-nomouse".to_string(),
        "-nojoy".to_string(),
        "-nograbmouse".to_string(),
        "-nogui".to_string(),
    ];
    for pwad in &job.pwads
    {
        tokens.push("-file".to_string());
        tokens.push(pwad.clone());
    }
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

/// Arm singletics and boot the engine (once per child process).
fn boot_engine(job: &JobSpec, extra: &[&str])
{
    let (argc, argv) = boot_argv(job, extra);
    unsafe
    {
        room::doom::d_loop::singletics = 1;
        // SAFETY: argv points at argc NUL-terminated C strings (argv[argc] is
        // NULL) leaked for the process lifetime; called exactly once per
        // child process.
        room::doom::doomgeneric::doomgeneric_Create(argc, argv);
    }
}

/// Drive one `doomgeneric_Tick` (one singletics tic) and print the F9
/// state-ledger hash for the tic that just ran (machine-extractable: the
/// engine also prints boot logs to stdout).
fn tick_and_hash(tic: u64)
{
    room::doom::d_main::doomgeneric_Tick();
    println!("{TIC_TAG} {tic} {:016x}", room::doom::harness_hash::state_hash());
}

/// The record role: `-complevel <kind> -record <stem>` arms BOTH the writer
/// and the session tier before boot's `G_InitNew` (the disclosed F2-M3
/// arming decision), then the `demo_roundtrip` drive: `key_right` held for
/// tics 1..=hold_tics, neutral afterwards, flush through the engine's own
/// `G_CheckDemoStatus` (writes `<stem>.lmp` into the child's CWD, then the
/// recording arm's `I_Error` exits the process -- no exit-status contract;
/// the file plus the parent's hash verification are the proof).
#[test]
fn soak_record_child()
{
    if !role_matches(ROLE_RECORD) { return; }
    let job = load_job(ROLE_RECORD);
    assert_eq!(job.kind, SoakKind::Boom, "v1 selftest recordings are Boom-format (manifest kind gate)");

    let key_right = room::doom::doomkeys::KEY_RIGHTARROW;
    // Held from recorded tic 1: the boot tic's input pump pops this before
    // the first cmd build.
    push_key(true, key_right);

    let stem = job.stem.clone();
    boot_engine(&job, &["-complevel", "boom", "-record", &stem]);

    //* The statics are read by value through `addr_of!`: a direct
    //* `assert_eq!` on an extern `static mut` would create a shared
    //* reference to a mutable static (the demo_roundtrip precedent).
    let (recording, lt) = unsafe { (std::ptr::addr_of!(demorecording).read(), std::ptr::addr_of!(longtics).read()) };
    assert_eq!(recording, 1, "record child: -record must latch demorecording");
    assert_eq!(lt, 0, "record child: Boom demos never run longtics");
    assert_eq!(
        room::doom::compat::live_complevel(),
        room::doom::compat::Complevel::Boom,
        "record child: -complevel boom must arm the session tier before the boot tic"
    );

    // Tic 1 ran inside the boot; `G_DoLoadLevel` cleared the input latches
    // during its action drain, so re-push the hold for tic 2 onward.
    push_key(true, key_right);
    println!("{TIC_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=job.tics
    {
        if tic == job.hold_tics + 1 { push_key(false, key_right); }
        tick_and_hash(tic);
    }

    // Flush: M_WriteFile("<stem>.lmp") happens inside, then I_Error exits.
    println!("SOAK_RECORD_FLUSH");
    unsafe { room::doom::g_game::G_CheckDemoStatus(); }
}

/// The playback role: `-playdemo <abs path>` boots, the engine adds the demo
/// file as a lump and `G_DoPlayDemo` runs its own header detection (NO
/// `-complevel` on the argv: detection must be header-driven). The child
/// asserts the latched playback state, drives `job.tics` tics printing the
/// per-tic state-hash series, and exits cleanly WITHOUT consuming the
/// demo-end marker: the parent caps the drive at the demo's own length (the
/// deferred `-playdemo` end-of-demo release reads dead stack -- the
/// upstream-inherited shape demo_roundtrip documents; never triggered here).
/// The engine derives the added demo lump's name from the full file path (an
/// 8-char truncation with a warning print) -- cosmetic only: the playback
/// lookup runs through `demolumpname`, the last lump actually added.
#[test]
fn soak_playback_child()
{
    if !role_matches(ROLE_PLAY) { return; }
    let job = load_job(ROLE_PLAY);
    let demo = job.demo.clone().expect("play job carries the demo path");

    boot_engine(&job, &["-playdemo", &demo]);

    let playing = unsafe { std::ptr::addr_of!(demoplayback).read() };
    assert_eq!(playing, 1, "playback child: the demo must be playing");
    assert_eq!(
        room::doom::compat::demo::explicit_format(),
        None,
        "playback child: no -complevel, detection must be header-driven"
    );
    match job.kind
    {
        SoakKind::Boom => assert_eq!(
            room::doom::compat::live_complevel(),
            room::doom::compat::Complevel::Boom,
            "playback child: detection must route the Boom tier"
        ),
        SoakKind::Mbf => assert_eq!(
            room::doom::compat::live_complevel(),
            room::doom::compat::Complevel::Mbf,
            "playback child: detection must route the MBF tier"
        ),
    }

    println!("{TIC_TAG} 1 {:016x}", room::doom::harness_hash::state_hash());
    for tic in 2..=job.tics
    {
        tick_and_hash(tic);
    }

    // Clean completion: the marker tic was never driven (the parent caps the
    // drive at the demo's own length), so no end-of-demo path runs.
    println!("{END_TAG} {} {:016x}", job.tics, room::doom::harness_hash::state_hash());
    std::process::exit(0);
}

// ---------------------------------------------------------------------------
// Parent machinery
// ---------------------------------------------------------------------------

struct ChildRun
{
    stdout: String,
    status_success: bool,
}

/// Spawn this same test binary filtered to `test_name` with the role env +
/// job blob, wait bounded, and forward all output into this run's output so
/// a failing cargo test shows the bisect material. Children run strictly one
/// at a time (the no-concurrent-heavy-commands discipline).
fn run_child(test_name: &str, dir: &Path, job: &JobSpec) -> ChildRun
{
    let exe = std::env::current_exe().expect("current_exe of this test binary");
    let mut child = Command::new(&exe).
        arg(test_name).
        arg("--exact").
        arg("--nocapture").
        env("WOOM24_SOAK_ROLE", test_name).
        env("WOOM24_SOAK_JOB", job_spec_json(job)).
        current_dir(dir).
        stdout(Stdio::piped()).
        stderr(Stdio::piped()).
        spawn().
        unwrap_or_else(|e| panic!("spawn {test_name} child failed: {e}"));
    let mut stdout_pipe = child.stdout.take().expect("child stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("child stderr piped");
    let out_reader = std::thread::spawn(
        move | |
        {
            let mut buf = String::new();
            let _ = stdout_pipe.read_to_string(&mut buf);
            buf
        }
    );
    let err_reader = std::thread::spawn(
        move | |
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
    ChildRun { stdout, status_success: status.success() }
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

fn parse_tic_series(stdout: &str) -> Vec<(u64, u64)>
{
    stdout.
        lines().
        filter_map(|line|
        {
            let rest = line.strip_prefix(TIC_TAG)?;
            let mut parts = rest.split_whitespace();
            let tic: u64 = parts.next()?.parse().ok()?;
            let hash: u64 = u64::from_str_radix(parts.next()?, 16).ok()?;
            Some((tic, hash))
        }).
        collect()
}

/// The resolved file set for one entry (all hashes verified).
struct EntryFiles
{
    iwad: PathBuf,
    pwads: Vec<PathBuf>,
    demos: Vec<PathBuf>,
}

/// Why an entry did not run: `Skip` = files absent (downloads live outside
/// the tests -- printed notice, passes); `Fail` = a present file is wrong
/// (hash mismatch, unparseable selftest recording -- hard failure).
enum EntryError
{
    Skip(String),
    Fail(String),
}

/// Resolve + hash-verify the entry's vendored/cache files.
fn resolve_entry_files(entry: &SoakEntry) -> Result<EntryFiles, EntryError>
{
    let iwad = match resolve_soak_file(&entry.iwad)
    {
        Resolved::Found(p) => p,
        Resolved::Missing(reason) => return Err(EntryError::Skip(reason)),
    };
    let mut pwads = Vec::with_capacity(entry.pwads.len());
    for f in &entry.pwads
    {
        match resolve_soak_file(f)
        {
            Resolved::Found(p) => pwads.push(p),
            Resolved::Missing(reason) => return Err(EntryError::Skip(reason)),
        }
    }
    let mut demos = Vec::with_capacity(entry.demos.len());
    for f in &entry.demos
    {
        let path = match resolve_soak_file(f)
        {
            Resolved::Found(p) => p,
            Resolved::Missing(reason) =>
            {
                if f.source == soak_common::SoakSource::Selftest
                {
                    // The selftest producer runs now: an in-engine recording
                    // into the cache dir (fully offline), then re-resolve. A
                    // failed production is present-but-wrong, never a skip.
                    record_selftest_demo(entry, f, &iwad, &pwads).map_err(EntryError::Fail)?;
                    match resolve_soak_file(f)
                    {
                        Resolved::Found(p) => p,
                        Resolved::Missing(reason) => return Err(EntryError::Fail(reason)),
                    }
                }
                else
                {
                    return Err(EntryError::Skip(reason));
                }
            }
        };
        demos.push(path);
    }
    let files = EntryFiles { iwad, pwads, demos };
    verify_entry_hashes(entry, &files)?;
    Ok(files)
}

/// Verify every pinned file of a PRESENT file set; a wrong hash is a hard
/// failure, never a skip.
fn verify_entry_hashes(entry: &SoakEntry, files: &EntryFiles) -> Result<(), EntryError>
{
    for (f, p) in std::iter::once((&entry.iwad, &files.iwad)).
        chain(entry.pwads.iter().zip(files.pwads.iter())).
        chain(entry.demos.iter().zip(files.demos.iter()))
    {
        if let Some(pin) = &f.sha256
        {
            verify_sha256(p, pin, &format!("[soak] {}", entry.name)).
                map_err(|e| EntryError::Fail(format!("[soak-fail] {e}")))?;
            println!("[soak] {}: {} sha256 ok ({pin})", entry.name, f.file);
        }
    }
    Ok(())
}

/// Produce the selftest demo in the cache dir: record child (`-complevel
/// boom -record <stem>`, the `demo_roundtrip` drive) with its CWD in a fresh
/// scratch dir, then move `<stem>.lmp` into the cache under the manifest's
/// file name and verify the pin. The recorded bytes are printed so the pin
/// can be (re-)committed when the engine's behavior legitimately changed.
fn record_selftest_demo(entry: &SoakEntry, demo: &SoakFile, iwad: &Path, pwads: &[PathBuf]) -> Result<(), String>
{
    let cache = cache_dir();
    std::fs::create_dir_all(&cache).map_err(|e| format!("cache dir {}: {e}", cache.display()))?;
    let scratch = std::env::temp_dir().join(format!("woom24-soak-record-{}-{}", entry.name, std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| format!("record scratch {}: {e}", scratch.display()))?;

    let stem = demo.file.trim_end_matches(".lmp").to_string();
    let job = JobSpec {
        role: ROLE_RECORD.to_string(),
        name: entry.name.clone(),
        kind: entry.kind,
        iwad: iwad.to_string_lossy().into_owned(),
        pwads: pwads.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        demo: None,
        stem: stem.clone(),
        tics: RECORD_TICS,
        hold_tics: RECORD_HOLD_TICS,
    };
    let child = run_child(ROLE_RECORD, &scratch, &job);
    let produced = scratch.join(format!("{stem}.lmp"));
    if !produced.exists()
    {
        return Err(format!(
            "record child left no {} (child exited status_success={})",
            produced.display(),
            child.status_success
        ));
    }
    let bytes = std::fs::read(&produced).map_err(|e| format!("read {}: {e}", produced.display()))?;
    let sha = to_hex32(&soak_common::sha256(&bytes));
    println!("[soak] {}: recorded {} ({} bytes) sha256={sha}", entry.name, demo.file, bytes.len());

    if let Some(pin) = &demo.sha256
    {
        if &sha != pin
        {
            return Err(format!(
                "recorded demo hashes {sha} but the manifest pins {pin} - the engine's Boom recording \
                 changed: re-verify by hand (demo_roundtrip golden green?) and re-pin via this entry's \
                 documented re-bless flow"
            ));
        }
    }

    let target = cache.join(&demo.file);
    std::fs::write(&target, &bytes).map_err(|e| format!("cache write {}: {e}", target.display()))?;
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(())
}

/// The per-demo deterministic drive: two fresh playback children, per-tic
/// hash series must be identical.
fn drive_twice(entry: &SoakEntry, demo: &SoakFile, demo_path: &Path, iwad: &Path, pwads: &[PathBuf], tics: u64) -> Vec<(u64, u64)>
{
    let scratch = std::env::temp_dir().join(format!("woom24-soak-play-{}-{}", entry.name, std::process::id()));
    std::fs::create_dir_all(&scratch).
        unwrap_or_else(|e| panic!("[soak-setup-error] {}: play scratch {}: {e}", entry.name, scratch.display()));
    let job = JobSpec {
        role: ROLE_PLAY.to_string(),
        name: entry.name.clone(),
        kind: entry.kind,
        iwad: iwad.to_string_lossy().into_owned(),
        pwads: pwads.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        demo: Some(demo_path.to_string_lossy().into_owned()),
        // The play role never records; carry the demo stem so the job spec's
        // non-empty contract holds uniformly.
        stem: demo.file.trim_end_matches(".lmp").to_string(),
        tics,
        hold_tics: 0,
    };

    let mut runs: Vec<Vec<(u64, u64)>> = Vec::new();
    for run in 1..=2
    {
        let child = run_child(ROLE_PLAY, &scratch, &job);
        assert!(
            child.status_success && child.stdout.contains(END_TAG),
            "[soak-fail] {} demo {}: playback run {run} did not complete cleanly \
             (exit status_success={}, {} tag {}): I_Error or stall -- see the child output above",
            entry.name,
            demo.file,
            child.status_success,
            END_TAG,
            if child.stdout.contains(END_TAG) { "seen" } else { "missing" }
        );
        let series = parse_tic_series(&child.stdout);
        assert_eq!(
            series.len(),
            tics as usize,
            "[soak-fail] {} demo {}: run {run} produced {} per-tic hashes, expected {tics}",
            entry.name,
            demo.file,
            series.len()
        );
        runs.push(series);
    }
    let _ = std::fs::remove_dir_all(&scratch);

    let (a, b) = (&runs[0], &runs[1]);
    for (i, ((ta, ha), (tb, hb))) in a.iter().zip(b.iter()).enumerate()
    {
        assert_eq!(ta, tb, "[soak-fail] {} demo {}: tic series misaligned at index {i}", entry.name, demo.file);
        if ha != hb
        {
            panic!(
                "[soak-fail] {} demo {}: DETERMINISM BREAK at tic {ta} - run1 {ha:016x} != run2 {hb:016x}",
                entry.name,
                demo.file
            );
        }
    }
    println!(
        "[soak] {}: demo {}: {} tics, two runs hash-identical",
        entry.name,
        demo.file,
        tics
    );
    runs.remove(0)
}

/// Compare (or rewrite, in BLESS mode) the entry's final-state pin. The pin
/// is positionally aligned with the manifest demos array and guards each
/// demo's file name, driven tic count, final state hash and whole-series
/// SHA-256.
fn bless_gate(entry: &SoakEntry, pins: &[BlessDemo]) -> Result<(), String>
{
    let path = bless_path(&entry.name);
    let fresh = BlessDoc { version: 1, name: entry.name.clone(), kind: entry.kind, demos: pins.to_vec() };
    if bless_mode()
    {
        std::fs::write(&path, bless_doc_json(&fresh) + "\n").
            map_err(|e| format!("[soak-fail] bless write {}: {e}", path.display()))?;
        println!("SOAK BLESS {}: wrote {} ({} demo pin(s))", entry.name, path.display(), pins.len());
        return Ok(());
    }
    let Ok(text) = std::fs::read_to_string(&path)
    else
    {
        println!(
            "SOAK NOTE {}: no bless pin at {} yet - run with WOOM24_SOAK_BLESS=1 to pin this state",
            entry.name,
            path.display()
        );
        return Ok(());
    };
    let blessed = parse_bless_doc(&text).map_err(|e| format!("[soak-fail] {}: {e}", path.display()))?;
    if blessed.name != entry.name || blessed.kind != entry.kind
    {
        return Err(format!(
            "[soak-fail] {}: bless pin {} carries name {:?}/kind {:?}, manifest says {:?}/{:?}",
            entry.name,
            path.display(),
            blessed.name,
            blessed.kind.as_str(),
            entry.name,
            entry.kind.as_str()
        ));
    }
    if blessed.demos.len() != pins.len()
    {
        return Err(format!(
            "[soak-fail] {}: bless pin has {} demo pin(s), manifest has {} - re-bless after manifest changes",
            entry.name,
            blessed.demos.len(),
            pins.len()
        ));
    }
    for (b, f) in blessed.demos.iter().zip(pins.iter())
    {
        if b.file != f.file || b.tics != f.tics || b.final_state_hash != f.final_state_hash || b.series_sha256 != f.series_sha256
        {
            return Err(format!(
                "[soak-fail] {} demo {}: REGRESSION vs bless pin {}\n  pinned:    file {} tics {} final {} series {}\n  this run: file {} tics {} final {} series {}",
                entry.name,
                f.file,
                path.display(),
                b.file,
                b.tics,
                b.final_state_hash,
                b.series_sha256,
                f.file,
                f.tics,
                f.final_state_hash,
                f.series_sha256
            ));
        }
    }
    Ok(())
}

/// One entry's full pipeline: resolve -> verify -> (record) -> play x2 ->
/// determinism -> bless. `Ok(true)` = ran, `Ok(false)` = skipped (reason
/// already printed), `Err` = hard failure.
fn run_entry(entry: &SoakEntry) -> Result<bool, String>
{
    let files = match resolve_entry_files(entry)
    {
        Ok(f) => f,
        Err(EntryError::Skip(reason)) =>
        {
            println!("SOAK SKIP {}: {reason}", entry.name);
            return Ok(false);
        }
        Err(EntryError::Fail(msg)) => return Err(msg),
    };

    let mut pins: Vec<BlessDemo> = Vec::new();
    for (demo, demo_path) in entry.demos.iter().zip(files.demos.iter())
    {
        let bytes = std::fs::read(demo_path).
            map_err(|e| format!("[soak-fail] {}: cannot read {}: {e}", entry.name, demo_path.display()))?;
        let demo_len = demo_tic_count(entry.kind, &bytes).ok_or_else(|| {
            format!(
                "[soak-fail] {} demo {}: byte layout does not parse as {} (109-byte header + 4-byte tics + DEMOMARKER expected)",
                entry.name,
                demo.file,
                entry.kind.as_str()
            )
        })?;
        let tics = u64::from(entry.max_tics).min(demo_len);
        let series = drive_twice(entry, demo, demo_path, &files.iwad, &files.pwads, tics);
        let final_state_hash = series.
            last().
            map(|(_, h)| format!("0x{h:016x}")).
            ok_or_else(|| format!("[soak-fail] {}: empty series", entry.name))?;
        pins.push(BlessDemo {
            file: demo.file.clone(),
            tics,
            final_state_hash,
            series_sha256: to_hex32(&soak_common::sha256(series_text(&series).as_bytes())),
        });
    }

    bless_gate(entry, &pins)?;
    for pin in &pins
    {
        println!("SOAK PASS {} demo {}: tics={} final={}", entry.name, pin.file, pin.tics, pin.final_state_hash);
    }
    Ok(true)
}

/// The soak parent: parse the manifest (setup errors are hard), then run
/// every entry sequentially -- one engine per child process, never two
/// children at once.
#[test]
fn live_soak()
{
    let path = manifest_path();
    let text = std::fs::read_to_string(&path).
        unwrap_or_else(|e| panic!("[soak-setup-error] manifest {}: {e}", path.display()));
    let manifest = parse_soak_manifest(&text, &path.display().to_string()).
        unwrap_or_else(|e| panic!("[soak-setup-error] {e}"));
    println!(
        "[soak] manifest {}: {} entr{}, cache {}, bless mode {}",
        path.display(),
        manifest.entries.len(),
        if manifest.entries.len() == 1 { "y" } else { "ies" },
        cache_dir().display(),
        if bless_mode() { "ON" } else { "off" }
    );

    let mut ran = 0usize;
    let mut skipped = 0usize;
    for entry in &manifest.entries
    {
        match run_entry(entry)
        {
            Ok(true) => ran += 1,
            Ok(false) => skipped += 1,
            Err(msg) => panic!("{msg}"),
        }
    }
    println!("SOAK DONE: {ran} ran, {skipped} skipped, 0 failed");
    assert_eq!(
        ran + skipped,
        manifest.entries.len(),
        "every manifest entry must end ran or skipped (a failure panics before this line)"
    );
}

// ---------------------------------------------------------------------------
// JSON escaping smoke (the job/bless writers' escaping path; the parsers'
// full corpus lives in soak_common's tests)
// ---------------------------------------------------------------------------

#[test]
fn json_string_escapes_windows_paths()
{
    let mut out = String::new();
    json_string(&mut out, r"D:\temp odd\x.lmp");
    assert_eq!(out, r#""D:\\temp odd\\x.lmp""#);
}

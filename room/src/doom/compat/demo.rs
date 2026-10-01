//! The demo format layer (F2-M1): the playback detection policy.
//!
//! [`detect_outcome`] decides how a demo buffer parses, in strict
//! priority order: explicit selection (`-complevel`) >
//! header version byte > block-structure heuristic probe. The module is
//! pure data + pure decisions -- no engine simulation state, no WAD
//! access, no message formatting: the caller (`g_game/demo.rs`)
//! reproduces its own exact messages from the [`DetectOutcome`]
//! payload. [`init_from_argv`] latches the policy from the process
//! command line once at boot (`d_main`'s bind-variables-adjacent pass,
//! strictly before any playback detection); until that pass runs, the
//! accessors answer the inert defaults.

use std::ffi::{c_char, c_int, CStr};

/// The demo byte format a recording writes / a playback parses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DemoFormat
{
    /// Vanilla: 4 bytes per tic.
    Vanilla,
    /// Longtics ("v1.91", cph's hack): 5 bytes per tic, 16-bit turn.
    Longtics,
}

const DEMOMARKER: u8 = 0x80;
const FINE_FREE_TIC: usize = 4;
const LONGTICS_TIC: usize = 5;

/// The explicit demo-format selection latched from `-complevel` by
/// [`init_from_argv`] (the only writer, at boot). `None` = no explicit
/// selection.
static mut EXPLICIT: Option<DemoFormat> = None;

/// The `-strict-demo` flag latched by [`init_from_argv`] (the only
/// writer, at boot).
static mut STRICT: bool = false;

/// The explicit selection from `-complevel` (latched at boot by
/// [`init_from_argv`]).
pub fn explicit_format() -> Option<DemoFormat> { unsafe { EXPLICIT } }

/// The strict flag from `-strict-demo` (latched at boot by
/// [`init_from_argv`]).
pub fn strict_demo() -> bool { unsafe { STRICT } }

/// Parse one `-complevel` value: case-insensitive `vanilla` / `longtics`
/// (the same `strcasecmp` contract the parm-name scan uses). `None` is
/// an unrecognized value -- [`init_from_argv`] raises it as the
/// `I_Error`; the parse stays a pure, testable decision because the
/// abort itself exits the process.
fn parse_complevel_value(value: *const c_char) -> Option<DemoFormat>
{
    if crate::doom::crt::strcasecmp(value, c"vanilla".as_ptr()) == 0
    {
        return Some(DemoFormat::Vanilla);
    }
    if crate::doom::crt::strcasecmp(value, c"longtics".as_ptr()) == 0
    {
        return Some(DemoFormat::Longtics);
    }
    None
}

/// Read the compat entry points from the process command line, once:
///
/// * `-complevel vanilla|longtics` (case-insensitive) latches the
///   explicit demo-format override. M1 mapping: this selects the demo
///   FORMAT only -- the live tier static stays `Vanilla` (F2-M3 turns
///   the selector into real tiers).
/// * `-strict-demo` latches the strict flag.
///
/// An unrecognized `-complevel` value aborts through `I_Error`, listing
/// the supported set. An absent parm -- including a bare trailing
/// `-complevel`, which the one-follower scan window cannot match --
/// keeps the inert defaults. `-longtics` is deliberately NOT read
/// here: it is the record-side modifier and stays in g_game's settings
/// chain.
///
/// Called once from the boot path (`d_main`'s bind-variables-adjacent
/// pass, strictly before any playback detection); afterwards the
/// accessors answer from these statics and argv is never re-scanned.
pub fn init_from_argv()
{
    unsafe
    {
        // The one-follower window (`num_args = 1`) guarantees the value
        // read below stays inside argv.
        let p = crate::doom::m_argv::lookup::check_parm_with_args(c"-complevel".as_ptr(), 1);
        if p > 0
        {
            // SAFETY: myargv points at myargc NUL-terminated strings (the
            // m_argv contract); `num_args = 1` pins p + 1 < myargc.
            let value = *crate::doom::m_argv::myargv.add((p + 1) as usize);
            match parse_complevel_value(value)
            {
                Some(f) => { EXPLICIT = Some(f); }
                None =>
                {
                    let shown = CStr::from_ptr(value).to_string_lossy();
                    crate::i_error!("Unknown -complevel value \"{}\". Supported values: vanilla, longtics.", shown);
                }
            }
        }
        if crate::doom::m_argv::lookup::check_parm(c"-strict-demo".as_ptr()) > 0 { STRICT = true; }
    }
}

/// The detection outcome handed back to the caller. `Unknown` carries the
/// header byte so g_game can reproduce its exact `c_printf3` context --
/// compat never formats engine messages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DetectOutcome
{
    /// The demo parses under a known tic width.
    Format(DemoFormat),
    /// No policy could decide; `demoversion` is the unrecognized header
    /// byte for the caller's message.
    Unknown { demoversion: c_int },
}

/// The detection policy: the explicit selection (latched from
/// `-complevel` by [`init_from_argv`]) and the strict flag (from
/// `-strict-demo`). Pure data -- the argv parse lives in
/// [`init_from_argv`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DetectionPolicy
{
    /// Explicit `-complevel` format; wins over every detection step.
    pub explicit: Option<DemoFormat>,
    /// `-strict-demo`: unknown headers become fatal instead of warning.
    pub strict: bool,
}

/// Walk a demo's level-block structure under one tic width (dsda
/// g_game.c probe shape): the 13-byte header, then per level: tics until a
/// `0x80` marker at a tic boundary, one marker byte, then the 7-byte level
/// header, repeat. Accepts only if the walk consumes the buffer exactly.
// ! Guard order is load-bearing: the marker byte is inspected whenever any
// ! byte remains, and only non-marker positions require a full tic -- a
// ! demo legitimately ends with the marker at a tic boundary, with no room
// ! for one more tic (the reader checks the marker before each tic read).
fn walk(demo: &[u8], tic: usize) -> bool
{
    let mut pos = 13usize;
    loop
    {
        if pos == demo.len() { return true; }
        if pos > demo.len() { return false; }
        if demo[pos] == DEMOMARKER
        {
            pos += 1;
            if pos == demo.len() { return true; }
            if pos + 7 > demo.len() { return false; }
            pos += 7;
        }
        else
        {
            if pos + tic > demo.len() { return false; }
            pos += tic;
        }
    }
}

/// The unknown-header heuristic: self-consistent under exactly one tic
/// width. Returns `None` for garbage (both/neither walk).
pub fn probe_longtics(demo: &[u8]) -> Option<DemoFormat>
{
    match (walk(demo, FINE_FREE_TIC), walk(demo, LONGTICS_TIC))
    {
        (false, true) => Some(DemoFormat::Longtics),
        (true, false) => Some(DemoFormat::Vanilla),
        _ => None,
    }
}

/// The policy order: explicit > header byte > heuristic. `Unknown` is the
/// caller's continuation instruction (reproduce the exact current
/// `c_printf3` + continue-as-vanilla); `strict` turns it into `I_Error`
/// at the caller -- the I_Error call itself stays in g_game, which owns
/// the message bytes.
pub fn detect_outcome(demo: &[u8], demoversion: c_int, policy: DetectionPolicy, vanilla_version: c_int) -> DetectOutcome
{
    if let Some(f) = policy.explicit { return DetectOutcome::Format(f); }
    if demoversion == vanilla_version { return DetectOutcome::Format(DemoFormat::Vanilla); }
    if demoversion == crate::doom::c_ffi::DOOM_191_VERSION
    {
        return DetectOutcome::Format(DemoFormat::Longtics);
    }
    if policy.strict { return DetectOutcome::Unknown { demoversion }; }
    match probe_longtics(demo)
    {
        Some(f) => DetectOutcome::Format(f),
        None => DetectOutcome::Unknown { demoversion },
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::{c_char, c_int, CString};

    use crate::doom::m_argv::{myargc, myargv};

    use super::{
        detect_outcome, explicit_format, init_from_argv, parse_complevel_value, probe_longtics,
        strict_demo, DetectOutcome, DetectionPolicy, DemoFormat, EXPLICIT, STRICT,
    };

    fn vanilla_header_demo() -> Vec<u8>
    {
        let mut v = vec![109u8]; // 109 = G_VanillaVersionCode for v1.9 (g_game/dtmc.rs)
        v.extend(std::iter::repeat_n(0u8, 12)); // rest of the 13-byte header
        v.extend(std::iter::repeat_n(1u8, 8)); // 2 neutral vanilla tics
        v.push(0x80); // DEMOMARKER
        v
    }

    fn longtics_header_demo() -> Vec<u8>
    {
        let mut v = vec![111u8]; // DOOM_191_VERSION
        v.extend(std::iter::repeat_n(0u8, 12));
        v.extend(std::iter::repeat_n(1u8, 10)); // 2 longtics tics
        v.push(0x80);
        v
    }

    /// A header byte matching the engine's vanilla version code detects
    /// Vanilla under the default (non-strict, no explicit selection) policy.
    #[test]
    fn header_vanilla_detects_vanilla()
    {
        let demo = vanilla_header_demo();
        let outcome = detect_outcome(&demo, 109, DetectionPolicy { explicit: None, strict: false }, 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
    }

    /// The `DOOM_191_VERSION` (111) header byte detects Longtics.
    #[test]
    fn header_111_detects_longtics()
    {
        let demo = longtics_header_demo();
        let outcome = detect_outcome(&demo, 111, DetectionPolicy { explicit: None, strict: false }, 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
    }

    /// An unrecognized header byte falls through to the heuristic: a body
    /// self-consistent only under 5-byte tics detects Longtics.
    #[test]
    fn unknown_header_heuristic_probe_detects_longtics()
    {
        let mut demo = longtics_header_demo();
        demo[0] = 200;
        let outcome = detect_outcome(&demo, 200, DetectionPolicy { explicit: None, strict: false }, 109);
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
    }

    /// When neither tic width walks the buffer, the outcome is Unknown --
    /// the caller's instruction to reproduce today's exact version warning
    /// and continue playback as vanilla (longtics = 0).
    #[test]
    fn unknown_header_heuristic_failure_continues_vanilla()
    {
        let mut demo = vanilla_header_demo();
        demo[0] = 200;
        demo.truncate(16); // 3 body bytes, no marker: neither tic width walks
        let outcome = detect_outcome(&demo, 200, DetectionPolicy { explicit: None, strict: false }, 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 200 });
    }

    /// Strict mode skips the heuristic entirely: even a body the probe
    /// would resolve stays Unknown, which the caller raises as I_Error
    /// instead of the printf-and-continue path.
    #[test]
    fn strict_unknown_header_errors()
    {
        let mut demo = longtics_header_demo();
        demo[0] = 200;
        let outcome = detect_outcome(&demo, 200, DetectionPolicy { explicit: None, strict: true }, 109);
        assert_eq!(outcome, DetectOutcome::Unknown { demoversion: 200 });
    }

    /// An explicit selection wins over the header byte and strict mode,
    /// in both directions.
    #[test]
    fn explicit_beats_header()
    {
        let outcome = detect_outcome(
            &vanilla_header_demo(),
            109,
            DetectionPolicy { explicit: Some(DemoFormat::Longtics), strict: false },
            109,
        );
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
        let outcome = detect_outcome(
            &longtics_header_demo(),
            111,
            DetectionPolicy { explicit: Some(DemoFormat::Vanilla), strict: true },
            109,
        );
        assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
    }

    /// Garbage (neither walk succeeds -- including empty input) probes to
    /// None rather than a guessed format.
    #[test]
    fn probe_rejects_garbage()
    {
        assert_eq!(probe_longtics(&[0xFF, 0x00]), None);
        assert_eq!(probe_longtics(&[]), None);
    }

    /// Task 3's argv pass is the accessors' only writer; in a fresh (or
    /// leave-no-trace-restored) process they answer the inert defaults.
    #[test]
    fn policy_accessors_default_inert()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(explicit_format(), None);
        assert!(!strict_demo());
    }

    //* --- argv-shaped entry-point tests (F2-M1 Task 3). The fixture is
    //* m_argv's own myargv pattern; the argv pair and the EXPLICIT /
    //* STRICT statics are process-global, so every test runs under the
    //* shared engine-statics lock and restores everything it touches.

    //* Installs `args` as the process argv (m_argv's fixture pattern: the
    //* storage leaks for the process lifetime -- test-scale allocations)
    //* and returns the previous argv pair for the leave-no-trace restore.
    unsafe fn install_argv(args: &[&str]) -> (*mut *mut c_char, c_int)
    {
        let old = (myargv, myargc);
        let ptrs: Vec<*mut c_char> = args.
            iter().
            map(|s| CString::new(*s).unwrap().into_raw()).
            collect();
        myargv = Vec::leak(ptrs).as_mut_ptr();
        myargc = args.len() as c_int;
        old
    }

    unsafe fn restore_argv(old: (*mut *mut c_char, c_int))
    {
        myargv = old.0;
        myargc = old.1;
    }

    //* Runs `run` with `args` installed and the policy statics
    //* snapshotted; argv and both statics are restored on return.
    unsafe fn with_argv(args: &[&str], run: impl FnOnce())
    {
        let old_policy = (explicit_format(), strict_demo());
        let old_argv = install_argv(args);
        run();
        restore_argv(old_argv);
        EXPLICIT = old_policy.0;
        STRICT = old_policy.1;
    }

    /// `-complevel longtics` latches the explicit Longtics override (the
    /// parm name itself is matched case-insensitively by m_argv).
    #[test]
    fn init_from_argv_latches_complevel_longtics()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-COMPLEVEL", "longtics"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Longtics));
                    assert!(!strict_demo(), "-strict-demo is a separate flag");
                }
            );
        }
    }

    /// The value parse is case-insensitive: `-complevel VaNiLLa` latches
    /// the explicit Vanilla override.
    #[test]
    fn init_from_argv_latches_complevel_vanilla_case_insensitively()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "VaNiLLa"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Vanilla));
                }
            );
        }
    }

    /// `-strict-demo` alone latches the strict flag, leaving the explicit
    /// selection untouched.
    #[test]
    fn init_from_argv_latches_strict_demo()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-strict-demo"],
                | |
                {
                    init_from_argv();
                    assert!(strict_demo());
                    assert_eq!(explicit_format(), None);
                }
            );
        }
    }

    /// Both flags latch in a single argv pass.
    #[test]
    fn init_from_argv_latches_both_flags()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "Longtics", "-strict-demo"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), Some(DemoFormat::Longtics));
                    assert!(strict_demo());
                }
            );
        }
    }

    /// No compat parms: the inert defaults survive the pass. This is the
    /// demo_playthrough precondition (no argv in the test env): explicit
    /// `None`, strict `false` -- the goldens' byte-identical shape.
    #[test]
    fn init_from_argv_without_parms_keeps_defaults()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), None);
                    assert!(!strict_demo());
                }
            );
        }
    }

    /// A bare trailing `-complevel` (no value follower) scans as absent
    /// under the one-follower window and keeps the defaults -- the value
    /// read can never step past argv.
    #[test]
    fn init_from_argv_without_value_keeps_defaults()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel"],
                | |
                {
                    init_from_argv();
                    assert_eq!(explicit_format(), None);
                    assert!(!strict_demo());
                }
            );
        }
    }

    /// An unrecognized value parses to `None` -- the decision
    /// `init_from_argv` raises as the `I_Error` (exercised end to end by
    /// `unknown_complevel_value_errors_via_i_error` below).
    #[test]
    fn complevel_value_parse_rejects_unknown()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let old_policy = (explicit_format(), strict_demo());
            let old_argv = install_argv(&["woom", "-complevel", "doom1_9"]);
            let value = *myargv.add(2);
            assert_eq!(parse_complevel_value(value), None);
            restore_argv(old_argv);
            EXPLICIT = old_policy.0;
            STRICT = old_policy.1;
        }
    }

    /// The unknown-value abort, end to end. `I_Error` terminates the
    /// process, so the abort runs in a child copy of this same test
    /// binary (the scenario_twin pattern): the env-var branch is the
    /// child (install the argv, run the pass -- it must never return);
    /// the plain branch spawns the child filtered to this test name and
    /// asserts the non-zero exit plus the message naming the value and
    /// listing the supported set.
    #[test]
    fn unknown_complevel_value_errors_via_i_error()
    {
        if std::env::var("WOOM_COMPAT_UNKNOWN_COMPLEVEL_CHILD").is_ok()
        {
            // Child run: the filtered child process executes only this
            // test, so the argv fixture needs neither lock nor restore.
            unsafe
            {
                install_argv(&["woom", "-complevel", "doom1_9"]);
                init_from_argv();
            }
            return; // unreached: the I_Error above exits the process
        }
        let exe = std::env::current_exe().expect("current_exe of this test binary");
        let out = std::process::Command::new(&exe).
            arg("unknown_complevel_value_errors_via_i_error").
            arg("--nocapture").
            env("WOOM_COMPAT_UNKNOWN_COMPLEVEL_CHILD", "1").
            output().
            expect("spawn the self child");
        assert!(!out.status.success(), "an unknown -complevel value must abort the process");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("Unknown -complevel value"), "the abort names the bad value: {stderr}");
        assert!(
            stderr.contains("vanilla") && stderr.contains("longtics"),
            "the abort lists the supported set: {stderr}"
        );
    }

    /// The full argv chain: `-complevel longtics` forces Longtics even on
    /// a vanilla-header buffer -- the latched override reaches
    /// `detect_outcome` as the policy's explicit selection.
    #[test]
    fn argv_complevel_longtics_forces_longtics_on_vanilla_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "longtics"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&vanilla_header_demo(), 109, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Longtics));
                }
            );
        }
    }

    /// The mirror: `-complevel vanilla` forces Vanilla on a 111-header
    /// buffer.
    #[test]
    fn argv_complevel_vanilla_forces_vanilla_on_111_header()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            with_argv(
                &["woom", "-complevel", "vanilla"],
                | |
                {
                    init_from_argv();
                    let policy = DetectionPolicy { explicit: explicit_format(), strict: strict_demo() };
                    let outcome = detect_outcome(&longtics_header_demo(), 111, policy, 109);
                    assert_eq!(outcome, DetectOutcome::Format(DemoFormat::Vanilla));
                }
            );
        }
    }
}

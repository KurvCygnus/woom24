//! The demo format layer (F2-M1): the playback detection policy.
//!
//! [`detect_outcome`] decides how a demo buffer parses, in strict
//! priority order: explicit selection (`-complevel`, F2-M1 Task 3) >
//! header version byte > block-structure heuristic probe. The module is
//! pure data + pure decisions -- no engine simulation state, no WAD
//! access, no message formatting: the caller (`g_game/demo.rs`)
//! reproduces its own exact messages from the [`DetectOutcome`]
//! payload. The argv latching for the policy accessors lands in
//! F2-M1 Task 3; until then they return the inert defaults.

use std::ffi::c_int;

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

/// The explicit demo-format selection latched from `-complevel` (Task 3's
/// argv pass is the only writer). `None` = no explicit selection.
static mut EXPLICIT: Option<DemoFormat> = None;

/// The `-strict-demo` flag latched by Task 3's argv pass.
static mut STRICT: bool = false;

/// The explicit selection from `-complevel`.
pub fn explicit_format() -> Option<DemoFormat> { unsafe { EXPLICIT } }

/// The strict flag from `-strict-demo`.
pub fn strict_demo() -> bool { unsafe { STRICT } }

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

/// The detection policy: the explicit selection (from `-complevel`, Task 3)
/// and the strict flag (from `-strict-demo`). Pure data -- argv parsing
/// lives in Task 3.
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
    use super::{
        detect_outcome, explicit_format, probe_longtics, strict_demo, DetectOutcome,
        DetectionPolicy, DemoFormat,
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

    /// Task 2 lands the policy accessors as inert defaults; Task 3's argv
    /// pass is their only writer.
    #[test]
    fn policy_accessors_default_inert()
    {
        assert_eq!(explicit_format(), None);
        assert!(!strict_demo());
    }
}

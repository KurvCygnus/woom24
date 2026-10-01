//! The compatibility tier. M1 carries exactly one tier (Vanilla); Boom,
//! MBF, MBF21 and ID24 land additively in F2-M3/M4 and F4 -- the profile
//! match in `profiles.rs` is exhaustive, so each new tier is
//! compiler-forced to answer every capability.

/// A compatibility tier: which reference executable's behavior the engine
/// reproduces for this session. Boot-time configuration, never changed
/// mid-session. The M1 `-complevel` argv selector lands as the demo-format
/// override (`demo::init_from_argv`), NOT a tier write: the live tier
/// stays `Vanilla` and nothing reads it yet (M2+ capability queries become
/// its readers; F2-M3 turns the selector into a real tier table).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Complevel
{
    /// Vanilla Doom v1.9 behavior. The only tier in F2-M1; every compat
    /// query's default arm is this tier's behavior.
    Vanilla,
}

static mut LIVE_COMPLEVEL: Complevel = Complevel::Vanilla;

/// The live tier for this session.
pub fn live_complevel() -> Complevel { unsafe { LIVE_COMPLEVEL } }

/// Set the live tier. Boot-time configuration; nothing in M1 reads it.
/// The demo format policy (`demo::detect_outcome`) works on its own
/// argv-latched [`crate::doom::compat::demo::DetectionPolicy`], not the
/// tier; `queries::enabled` -- the tier's intended reader -- gains callers
/// from F2-M2 on.
pub fn set_live_complevel(c: Complevel) { unsafe { LIVE_COMPLEVEL = c; } }

//! The compatibility tier. M1 carries exactly one tier (Vanilla); Boom,
//! MBF, MBF21 and ID24 land additively in F2-M3/M4 and F4 -- the profile
//! match in `profiles.rs` is exhaustive, so each new tier is
//! compiler-forced to answer every capability.

/// A compatibility tier: which reference executable's behavior the engine
/// reproduces for this session. Demo-observable session input (like
/// `gameversion`): set at boot from `-complevel` (F2-M1 Task 3), never
/// changed mid-session.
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

/// Set the live tier. Boot-time configuration; the demo format policy
/// (`demo::detect`) reads it.
pub fn set_live_complevel(c: Complevel) { unsafe { LIVE_COMPLEVEL = c; } }

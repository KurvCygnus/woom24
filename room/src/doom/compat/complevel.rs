//! The compatibility tier. M1 carried exactly one tier (Vanilla); F2-M3
//! adds Boom, with MBF, MBF21 and ID24 landing additively in F4 -- the
//! profile match in `profiles.rs` is exhaustive, so each new tier is
//! compiler-forced to answer every capability.

/// A compatibility tier: which reference executable's behavior the engine
/// reproduces for this session.
///
/// ## Tier scoping (F2-M3)
///
/// The tier is **demo-load-scoped**, exactly like the `longtics` demo
/// flag -- not a boot-frozen setting:
///
/// * the session default is [`Complevel::Vanilla`] (fresh games,
///   non-demo play, title-screen IWAD demos all run Vanilla);
/// * demo load writes the detected or explicitly selected tier
///   (`-complevel boom`, or a 200-202 header byte) via
///   [`set_live_complevel`] -- the same demo-load-time pattern that
///   latches `longtics`;
/// * playback end clears it back to [`Complevel::Vanilla`]
///   (`g_game/demo.rs` `check_demo_status`).
///
/// Everything the tier drives (`queries::enabled`, the M2 limit queries)
/// therefore tracks the demo in play; nothing outside a Boom demo ever
/// observes a non-Vanilla tier.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Complevel
{
    /// Vanilla Doom v1.9 behavior. The session default; every compat
    /// query's default arm is this tier's behavior.
    Vanilla,
    /// Boom 2.02 (`reference/boom`, VERSION 202). ONE tier covers both
    /// flavors the demo header's compatibility byte selects (byte 7:
    /// 0 = Boom fixes, 1 = Boom's vanilla-bug mode); the byte is carried
    /// as the `compat::demo::boom_bug_compat()` query value, not as a
    /// second variant -- Boom itself keeps it as runtime data (report
    /// §4.3; dsda folds it into two complevels, we do not). Enables
    /// `Feature::LimitRemoval` (the `profiles` row); the behavior
    /// capability branches land in F2-M3-T3.
    Boom,
}

static mut LIVE_COMPLEVEL: Complevel = Complevel::Vanilla;

/// The live tier for this session.
pub fn live_complevel() -> Complevel { unsafe { LIVE_COMPLEVEL } }

/// Set the live tier. Demo-load-scoped (see the enum's tier-scoping
/// section): the boot default is [`Complevel::Vanilla`]; demo load
/// writes the detected / explicitly selected tier and playback end
/// clears it back. The readers are the capability queries
/// (`queries::enabled`) and through them every graduated module.
pub fn set_live_complevel(c: Complevel) { unsafe { LIVE_COMPLEVEL = c; } }

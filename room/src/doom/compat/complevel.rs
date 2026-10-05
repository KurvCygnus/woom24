//! The compatibility tier. M1 carried exactly one tier (Vanilla); F2-M3
//! adds Boom, F2-M4 adds MBF and F3-C adds MBF21, with ID24 landing
//! additively in F4 -- the profile match in `profiles.rs` is exhaustive,
//! so each new tier is compiler-forced to answer every capability.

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
///   (`-complevel boom` / `-complevel mbf`, a 200-202 header byte, or a
///   203 header with the `M` signature byte) via [`set_live_complevel`]
///   -- the same demo-load-time pattern that latches `longtics`;
/// * playback end clears it back to [`Complevel::Vanilla`]
///   (`g_game/demo.rs` `check_demo_status`).
///
/// Everything the tier drives (`queries::enabled`, the M2 limit queries)
/// therefore tracks the demo in play; nothing outside a Boom or MBF demo
/// ever observes a non-Vanilla tier.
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
    /// MBF 2.03 (`reference/mbf`, VERSION 203). Demo-load-scoped like
    /// Boom: a 203 header whose signature byte 2 is `M` (dsda
    /// g_game.c:3772-3785) or an explicit `-complevel mbf` writes the
    /// tier at demo load; playback end clears it back to Vanilla. MBF's
    /// demo-carried configuration -- the comp[32] vector, the 8 AI knobs
    /// and distfriend -- is DATA latched alongside the tier
    /// (`compat::demo::MbfDemoState`, the `boom_bug_compat()` pattern
    /// multiplied by 32), never Complevel variants (report §3.1): MBF
    /// demos may flip any flag per demo. The 203-`B` (LxDoom) header
    /// byte stays outside this tier.
    Mbf,
    /// MBF21 (complevel 21, `reference/mbf21` docs/spec.md v1.4; demo
    /// version byte 221, `mbf21/docs/developer_spec.md:516-517`).
    /// Demo-load-scoped like Boom/Mbf: a 221 header byte routes
    /// unconditionally (dsda g_game.c:3807-3810 -- no signature look,
    /// 221 is exclusively MBF21's byte) and an explicit
    /// `-complevel mbf21` forces the tier; playback end clears it.
    /// MBF21 is "full boom & mbf spec, plus the following"
    /// (`mbf21/docs/spec.md:3`), so the profile row carries every MBF
    /// capability; the tier's own additions (comp translation rules,
    /// deh-driven data, the 28 codepointers) land in F3-C's later
    /// dispatches. The demo-carried configuration rides the SAME
    /// `MbfDemoState` latch as MBF -- the 221 codec translates the
    /// 25-byte comp wire set into MBF's comp[32] index space
    /// (`compat::demo` `MBF21_COMP_TRANSLATION`), so every gate-C query
    /// reads one index space at both tiers.
    Mbf21,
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

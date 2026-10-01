//! The semantic access API graduated modules call. Bodies never mention
//! `Complevel` -- they ask whether a [`Feature`] is enabled and the
//! profile table answers.
//!
//! Pattern for M2's first queries (documented contract; no real M1
//! queries exist because M1 has no capabilities):
//!
//! ```ignore
//! /// Whether zero-health monsters still take hit detection.
//! /// Vanilla: no (p_map.c:747) | Boom: yes (boom/p_map.c:761).
//! pub fn zombies_can_be_hit() -> bool
//! {
//!     enabled(Feature::ZombiesCanBeHit)
//! }
//! ```

use super::features::Feature;
use super::profiles::profile;

/// Whether capability `f` is enabled at the live tier.
pub fn enabled(f: Feature) -> bool { profile(crate::doom::compat::complevel::live_complevel()).contains(&f) }

/// Whether simulation random draws come from the killough per-class LCG.
/// Vanilla: the rndtable walk (`m_random`'s `P_Random`, the dtmc-pinned
/// surface) | Boom: the per-class LCG (`boom m_random.c:73-117`), each
/// call site drawing from its Boom RNG class (`m_random::P_Random_class`).
pub fn boom_rng() -> bool { enabled(Feature::BoomRng) }

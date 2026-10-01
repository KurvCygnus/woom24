//! complevel -> capability set. Pure data: one arm per tier, exhaustive
//! (no wildcard). Audit a tier by reading its arm; add a tier by adding an
//! arm -- the compiler forces it.

use super::complevel::Complevel;
use super::features::Feature;

/// The capability set a tier enables. Vanilla enables nothing: every query
/// falls back to vanilla behavior at this tier. Boom is the first tier to
/// answer a capability: `LimitRemoval` flips on (the pool-growth
/// activations are F2-M3-T4) and `BoomRng` switches simulation draws to the
/// killough per-class LCG (F2-M3-T2; the behavior capabilities join this
/// row in F2-M3-T3).
pub fn profile(c: Complevel) -> &'static [Feature]
{
    match c
    {
        Complevel::Vanilla => &[],
        Complevel::Boom => &[Feature::LimitRemoval, Feature::BoomRng],
    }
}

//! complevel -> capability set. Pure data: one arm per tier, exhaustive
//! (no wildcard). Audit a tier by reading its arm; add a tier by adding an
//! arm -- the compiler forces it.

use super::complevel::Complevel;
use super::features::Feature;

/// The capability set a tier enables. Vanilla enables nothing: every query
/// falls back to vanilla behavior at this tier.
pub fn profile(c: Complevel) -> &'static [Feature]
{
    match c
    {
        Complevel::Vanilla => &[],
    }
}

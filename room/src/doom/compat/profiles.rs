//! complevel -> capability set. Pure data: one arm per tier, exhaustive
//! (no wildcard). Audit a tier by reading its arm; add a tier by adding an
//! arm -- the compiler forces it.

use super::complevel::Complevel;
use super::features::Feature;

/// The capability set a tier enables. Vanilla enables nothing: every query
/// falls back to vanilla behavior at this tier. Boom answers the full
/// F2-M3 set: `LimitRemoval` (pool growth is F2-M3-T4), `BoomRng` (the
/// per-class LCG, F2-M3-T2), the `demo_compatibility` engine set, and the
/// compatibility-byte set (`Feature::GeneralizedSpecials` stays
/// reserved -- F2-M3-T5 carries the deferment). Mbf copies the Boom row
/// for now (see the arm comment); the `Mbf*` capabilities extend it in
/// F2-M4-T3/T4.
pub fn profile(c: Complevel) -> &'static [Feature]
{
    match c
    {
        Complevel::Vanilla => &[],
        Complevel::Boom =>
            &[
                Feature::LimitRemoval,
                Feature::BoomRng,
                Feature::BoomSectorCheck,
                Feature::BoomBlockmapSkip,
                Feature::BoomSkyHit,
                Feature::BoomPassUse,
                Feature::BoomTrueTwoSided,
                Feature::BoomHeightInits,
                Feature::BoomVileGhostFix,
                Feature::BoomPainSkulls,
                Feature::BoomSkullWall,
                Feature::BoomDoorLight,
                Feature::BoomGodMode,
                Feature::BoomFloorClamp,
                Feature::BoomDoorStuck,
                Feature::BoomStairs,
                Feature::BoomStairCrush,
                Feature::BoomZeroTags,
                Feature::BoomSectorActive,
                Feature::BoomCheckAmmoNoSwitch,
                Feature::BoomFastParms,
                Feature::BoomFinale,
                // GeneralizedSpecials: ENABLED at Boom (Boom demos carry
                // generalized lines) with the p_genlin port deferred behind
                // the documented desync window (mod.rs F2-M3-T5) -- the
                // BoomSectorCheck/BoomSectorActive deferment pattern.
                Feature::GeneralizedSpecials,
            ],
        Complevel::Mbf =>
            &[
                //* Interim arm (F2-M4-T1): the Boom row copied verbatim.
                //* MBF's default comp row is all zero, which reproduces
                //* exactly the Boom byte-0 arms below (report §3.2 --
                //* "the M3 branch sites serve both tiers"); the
                //* exhaustive match forces the arm NOW so the 203-'M'
                //* codec route has a tier to latch. The Mbf*
                //* capabilities (RNG classes, comp-vector queries,
                //* friends, dogs, AI options, engine fixes, door-stuck)
                //* land in M4-T3/T4 and extend this arm. Const promotion
                //* may dedupe identical row literals into one static --
                //* the content pins in mod.rs carry the per-tier
                //* invariant.
                Feature::LimitRemoval,
                Feature::BoomRng,
                Feature::BoomSectorCheck,
                Feature::BoomBlockmapSkip,
                Feature::BoomSkyHit,
                Feature::BoomPassUse,
                Feature::BoomTrueTwoSided,
                Feature::BoomHeightInits,
                Feature::BoomVileGhostFix,
                Feature::BoomPainSkulls,
                Feature::BoomSkullWall,
                Feature::BoomDoorLight,
                Feature::BoomGodMode,
                Feature::BoomFloorClamp,
                Feature::BoomDoorStuck,
                Feature::BoomStairs,
                Feature::BoomStairCrush,
                Feature::BoomZeroTags,
                Feature::BoomSectorActive,
                Feature::BoomCheckAmmoNoSwitch,
                Feature::BoomFastParms,
                Feature::BoomFinale,
                Feature::GeneralizedSpecials,
            ],
    }
}

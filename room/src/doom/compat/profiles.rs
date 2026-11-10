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
/// and gains the `Mbf*` capabilities as they land (T2: `MbfRngClasses`;
/// T3: `MbfCompVector` + the knob capabilities; the rest in F2-M4-T4/T5).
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
                //* F3-B (task 3): the killough 3/2/98 slide-rounding guard
                //* (`boom p_map.c:1048-1052`) -- the T5-ledgered live delta.
                Feature::BoomSlideRound,
                Feature::BoomTrueTwoSided,
                Feature::BoomHeightInits,
                Feature::BoomVileGhostFix,
                Feature::BoomPainSkulls,
                Feature::BoomSkullWall,
                Feature::BoomDoorLight,
                Feature::BoomGodMode,
                Feature::BoomSoulFix,
                Feature::BoomPrBoomSight,
                Feature::BoomFloorClamp,
                Feature::BoomDoorStuck,
                Feature::BoomStairs,
                Feature::BoomStairCrush,
                Feature::BoomZeroTags,
                Feature::BoomSectorActive,
                Feature::BoomCheckAmmoNoSwitch,
                Feature::BoomFastParms,
                Feature::BoomFinale,
                //* F3-B (item 8): the variable-friction engine -- line 223
                //* friction/movefactor, the T_Friction thinkers and the
                //* thing-friction consumption arms (boom p_spec.c:2823-2899);
                //* runtime-gated by the demo's `variable_friction` option
                //* byte, so a byte-0 demo keeps the frozen vanilla bodies.
                Feature::BoomFriction,
                // GeneralizedSpecials: ENABLED at Boom (Boom demos carry
                // generalized lines) with the p_genlin port deferred behind
                // the documented desync window (mod.rs F2-M3-T5) -- the
                // BoomSectorCheck/BoomSectorActive deferment pattern.
                Feature::GeneralizedSpecials,
                //* Boom's predefined translucent table is live from Boom
                //* up (the comp row leaves comp_translucency at its
                //* initial 0 at every tier at or above Boom).
                Feature::BoomTranslucency,
                //* killough 3/16/98 + 4/11/98: the `PIT_CheckThing`
                //* two-clause tail -- a non-solid mover passes through
                //* solid obstacles at Boom+ (`boom p_map.c:468-469`,
                //* `demo_compatibility` false).
                Feature::BoomNonSolidMoverPassThrough,
            ],
        Complevel::Mbf =>
            &[
                //* Interim arm (F2-M4-T1): the Boom row copied verbatim.
                //* MBF's default comp row is all zero, which reproduces
                //* exactly the Boom byte-0 arms below (report §3.2 --
                //* "the M3 branch sites serve both tiers"); the
                //* exhaustive match forces the arm NOW so the 203-'M'
                //* codec route has a tier to latch. The remaining Mbf*
                //* capabilities (comp-vector queries, friends, dogs, AI
                //* options, engine fixes, door-stuck) land in M4-T3/T4
                //* and extend this arm. Const promotion may dedupe
                //* identical row literals into one static -- the content
                //* pins in mod.rs carry the per-tier invariant.
                Feature::LimitRemoval,
                Feature::BoomRng,
                Feature::BoomSectorCheck,
                Feature::BoomBlockmapSkip,
                Feature::BoomSkyHit,
                Feature::BoomPassUse,
                Feature::BoomSlideRound,
                Feature::BoomTrueTwoSided,
                Feature::BoomHeightInits,
                Feature::BoomVileGhostFix,
                Feature::BoomPainSkulls,
                Feature::BoomSkullWall,
                Feature::BoomDoorLight,
                Feature::BoomGodMode,
                Feature::BoomSoulFix,
                Feature::BoomPrBoomSight,
                Feature::BoomFloorClamp,
                Feature::BoomDoorStuck,
                Feature::BoomStairs,
                Feature::BoomStairCrush,
                Feature::BoomZeroTags,
                Feature::BoomSectorActive,
                Feature::BoomCheckAmmoNoSwitch,
                Feature::BoomFastParms,
                Feature::BoomFinale,
                //* Boom's predefined translucent table is live at every
                //* tier from Boom up (dsda's comp row leaves
                //* comp_translucency at its initial 0 for all of them --
                //* `g_game.c:2875-2893` -- so translucency is active
                //* throughout the Boom..MBF21 span).
                Feature::BoomTranslucency,
                //* killough 3/16/98 + 4/11/98: the `PIT_CheckThing`
                //* two-clause tail (MBF carries `demo_version < 200`
                //* false, `mbf doomstat.h:75`).
                Feature::BoomNonSolidMoverPassThrough,
                //* F3-B (item 8): the friction engine rides the Boom row at
                //* MBF too (boom ships it at 2.02; MBF inherits the engine
                //* and swaps the model to the sector-value form at 203 --
                //* the `MbfEngineFixes` arms below).
                Feature::BoomFriction,
                Feature::GeneralizedSpecials,
                //* F2-M4-T2: the first Mbf* capability -- RNG classes
                //* #51-#62 plus the `basetic` insurance-shuffle anchor
                //* (`mbf m_random.h:110-121`, `mbf m_random.c:112-115`).
                Feature::MbfRngClasses,
                //* F2-M4-T3: the comp[32] demo vector plus the AI knob
                //* capabilities -- the gate-C queries read the demo-load
                //* latch (`compat::demo::mbf_comp` / `mbf_knobs`); the
                //* simulation consumers land in M4-T4/T5.
                Feature::MbfCompVector,
                Feature::MbfDogs,
                Feature::MbfDogJump,
                Feature::MbfAiOptions,
                //* F2-M4-T4: the friend/enemy infrastructure -- MF_FRIEND /
                //* MTF_FRIEND lifecycle, the friend/enemy class threads,
                //* and the MBF target search (`p_enemy/friends.rs` plus
                //* the chase-side consumers).
                Feature::MbfFriends,
                //* F2-M4-T5: the unconditional engine fixes (vile fog-y,
                //* tmunstuck, split P_TryMove, icy-slide threshold --
                //* report §3.6) and the `pr_opendoor` door-stuck coin
                //* (mbf p_enemy.c:416-417, `MbfDoorStuck`).
                Feature::MbfEngineFixes,
                Feature::MbfDoorStuck,
                //* F3-C C3-T7c3: the MBF-era deh codepointer family
                //* (`A_Mushroom` first; dsda's lxdoom_1 gate -- the
                //* enum puts MBF above it, Vanilla/Boom below).
                Feature::MbfDehCodepointers,
            ],
        Complevel::Mbf21 =>
            &[
                //* Interim arm (F3-C C1): the Mbf row copied verbatim -- the
                //* M4-T1 interim-arm precedent. MBF21 is "full boom & mbf
                //* spec, plus the following" (`mbf21/docs/spec.md:3`), so
                //* every MBF capability is live at 21 from the start; the
                //* tier's own additions (`Mbf21*` capabilities: sector/line
                //* features, thing/weapon extensions, codepointers, comp
                //* rules) land in F3-C's C2/C3 dispatches and extend this
                //* arm. The comp-vector gate-C queries read the SAME
                //* `MbfDemoState` latch the MBF codec latches -- the 221
                //* codec translates the wire bytes into MBF's comp[32]
                //* index space at codec time (compat::demo), so no query
                //* is tier-dispatched for the format itself.
                Feature::LimitRemoval,
                Feature::BoomRng,
                Feature::BoomSectorCheck,
                Feature::BoomBlockmapSkip,
                Feature::BoomSkyHit,
                Feature::BoomPassUse,
                Feature::BoomSlideRound,
                Feature::BoomTrueTwoSided,
                Feature::BoomHeightInits,
                Feature::BoomVileGhostFix,
                Feature::BoomPainSkulls,
                Feature::BoomSkullWall,
                Feature::BoomDoorLight,
                Feature::BoomGodMode,
                Feature::BoomSoulFix,
                Feature::BoomPrBoomSight,
                Feature::BoomFloorClamp,
                Feature::BoomDoorStuck,
                Feature::BoomStairs,
                Feature::BoomStairCrush,
                Feature::BoomZeroTags,
                Feature::BoomSectorActive,
                Feature::BoomCheckAmmoNoSwitch,
                Feature::BoomFastParms,
                Feature::BoomFinale,
                Feature::BoomTranslucency,
                Feature::BoomNonSolidMoverPassThrough,
                //* The friction engine rides the Boom row at MBF21 too
                //* (boom ships it at 2.02; the forced `variable_friction = 1`
                //* at 21, `dsda options.c:415-417`, keeps the demo's
                //* runtime gate on).
                Feature::BoomFriction,
                Feature::GeneralizedSpecials,
                Feature::MbfRngClasses,
                Feature::MbfCompVector,
                Feature::MbfDogs,
                Feature::MbfDogJump,
                Feature::MbfAiOptions,
                Feature::MbfFriends,
                Feature::MbfEngineFixes,
                Feature::MbfDoorStuck,
                //* The Mbf row's tail rides here too (the interim-arm
                //* note above) -- the MBF-era deh codepointer family is
                //* live at 21 (T7c3).
                Feature::MbfDehCodepointers,
            ],
    }
}

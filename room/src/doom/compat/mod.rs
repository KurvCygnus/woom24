//! L1 `compat` -- the compatibility backbone (F2). The `Complevel` enum and
//! its capability/profile tables live here; graduated modules ask semantic
//! questions through `queries` and never match on the tier (iron rule 3).
//! The demo format layer (`demo`) owns playback detection and the codec
//! policy boundary.
//!
//! ## Capability/profile matrix
//!
//! `features` defines the vocabulary (one variant per behavior difference),
//! `profiles` maps each tier to its set (exhaustive match), `queries` is the
//! only surface modules touch, and the matrix test in this file pins the
//! whole table. See the module tests.
//!
//! ## Structural deferment windows (F2-M3-T3)
//!
//! Two Boom capabilities are enabled in the profile with their query live
//! but the call-site branch deferred until a structural port lands; both
//! are desync windows on Boom-tier play until then, never silent ones:
//!
//! * `Feature::BoomSectorCheck` — Boom's periphery scan
//!   (`P_CheckSector`, `boom p_map.c:1646-1681`) needs the msecnode
//!   `touching_thinglist` infrastructure (p_map.c:1690-1900 + `mobj_t`
//!   /`sector_t` fields). The `sector_check()` query is the reserved
//!   selection point; until the port, both tiers keep the vanilla
//!   blockmap sweep. The `BoomFloorClamp` arms landed on this shared
//!   oracle (disclosed in the T3 report).
//! * `Feature::BoomSectorActive` — per-class sector busy checks
//!   (`boom p_spec.c:933-953`) need Boom's sector_t
//!   `floordata`/`ceilingdata`/`lightingdata` split (our single
//!   `specialdata` cannot classify independently-running thinkers).
//!   Vanilla busy checks stay at every site at both tiers; the call
//!   sites (stairs first-step, donut s2, plats) ride the window.
//!
//! ## Missing-engine-feature windows (F2-M3-T3 fix round)
//!
//! The `T_Friction` window (variable-friction sector thinkers + the
//! thing/sector friction fields) CLOSED in F3-B item 8: the engine lives
//! in `p_spec/friction.rs` behind `Feature::BoomFriction` (the Boom tier
//! runs the `T_Friction` thinkers; MBF's sector-value model -- killough
//! 8/28/98 `P_GetFriction`/`P_GetMoveFactor` -- replaces the thinker arm
//! at 203, and the `monster_friction` knob's move-factor consumption is
//! live through it). Still open from that round:
//!
//! * The ice bob sub-clamp's MBF replacement (killough 10/98's bobbing
//!   rewrite: `P_Bob`, the `player->momx/momy` bob-momentum fields, the
//!   `bobfactor` split in `P_MovePlayer`, bob from the player momentum
//!   in `P_CalcHeight`) stays a render-side window -- `player_t` has no
//!   momentum fields here and the rewrite's outputs are presentation
//!   state the simulation never reads. The BOOM sub-clamp (`boom
//!   p_user.c:97-104`, bob at `MAXBOB>>2` on ice) IS wired
//!   (`p_user/view.rs`).
//! * The `heightsec` swimmable-water arm of `P_GetFriction` (`mbf
//!   p_map.c:157-159`) is carried statically false -- Boom's water
//!   engine does not exist in this tree.
//!
//! ## Generalized-specials deferment (F2-M3-T5) -- CLOSED (F3-B item 1b)
//!
//! `Feature::GeneralizedSpecials` is enabled at the Boom tier (Boom demos
//! carry generalized lines). The F2-M3-T5 window documented the desync:
//! without the `p_genlin` port, a Boom demo recorded on a map using
//! generalized lines (e.g. some 1996+ PWADs) DESYNCED at the first such
//! line. Item 1a landed the pure decode (`genlin`); item 1b landed the
//! integration -- the walk/use/shoot dispatch ladders
//! (`doom/p_genlin/dispatch.rs`) behind the `generalized_specials()`
//! query, the seven mover spawners (`doom/p_genlin/events.rs`) driving
//! the graduated mover thinkers, the Boom-only finder sweeps
//! (`p_spec/geometry.rs`), the generalized thinker completion arms in
//! p_floor/p_ceilng/p_plats/p_doors, and the stair-chain lock side-car
//! (`p_floor/stairlock.rs`). The window is closed at the line-special
//! surface.
//!
//! Residual windows the 1b ride disclosed (each cited in the module):
//! the generalized spawners keep the single-`specialdata` busy check
//! (the `BoomSectorActive` class-split window above covers the delta),
//! the generalized SECTOR types (boomref §6) were never in this
//! window's scope, and the F2-M4 roundtrip goldens verified no drive
//! demo exercises generalized lines (the vanilla goldens carry none by
//! construction).
//!
//! Wave-closeout ledger (F3-B 1b review MINOR-2): the ACTIVE-CEILING
//! table stays vanilla-fixed at `MAXCEILINGS` (30) slots with
//! drop-on-full / remove-only-if-listed semantics
//! (`p_ceilng/state.rs`), while Boom's generalized ceilings ride a
//! limit-free linked list (`boom p_ceilng.c` `ceilinglist_t`). Item
//! 1b's gen ceilings are the first realistic way to exceed 30
//! simultaneous movers at the Boom tier: ceiling #31 still runs as a
//! thinker but is invisible to `P_ActivateInStasisCeiling`, is never
//! removed by `P_RemoveActiveCeiling` (an immortal thinker), and its
//! `specialdata` stays set (the busy gate blocks the sector forever).
//! A Boom demo on a >30-active-ceiling map desyncs. The plat side
//! already grew past this exact shape (F2-M3-T4: `activeplats` grows
//! on the heap behind `Feature::LimitRemoval`,
//! `p_plats/state.rs::activeplats_pool_push`, vs Boom's
//! `p_plats.c:393-399` linked list) -- that pool-growth precedent is
//! the candidate fix for the ceiling table; carry until a task takes
//! it.
//!
//! ## MBF structural windows (F2-M4-T4)
//!
//! The MBF AI structures that still need Boom-era engine state this tree
//! does not model (the same families as the Boom windows above); the T4
//! branches landed with these sub-arms deferred, and each desyncs only
//! an MBF demo whose knob/comp bits activate the missing arm (the
//! fourth, `monster_friction`'s move-factor, closed in F3-B item 8):
//!
//! * `P_IsUnderDamage` (crusher-press sensing, `mbf p_enemy.c:287-297`)
//!   walks the msecnode `touching_sectorlist` -- the same missing
//!   infrastructure as `Feature::BoomSectorCheck`'s window. The stub
//!   answers "not under damage" (`0`), so `monster_avoid_hazards`'
//!   escape arm and the `pr_avoidcrush` draw stay unreached until the
//!   msecnode port lands; the branch site + RNG consumer are wired.
//! * `P_IsOnLift`'s active-lift short-circuit (`sec->floordata &&
//!   T_PlatRaise`, `mbf p_enemy.c:256-258`) needs Boom's sector thinker
//!   split -- the `BoomSectorActive` window. The ported half (the
//!   lift-special tag scan, `:260-272`) carries the arm in practice:
//!   an activating lift line always carries the sector's tag.
//! * `monster_friction`'s move-factor (`P_GetMoveFactor`/`P_GetFriction`,
//!   `mbf p_map.c:173-200`) is LIVE since F3-B item 8: the sector
//!   friction engine (`p_spec/friction.rs`) answers the real values and
//!   the chase-side sludge/ice arms consume them through
//!   `monsters_obey_friction()`.
//! * `P_SetTarget`'s reference counts (`mbf p_tick.c:181-187`) delay an
//!   mobj's free while thinkers still point at it (the zombie-lifetime
//!   machinery). The pointer writes are ported, the refcounts are not:
//!   a removed mobj's target pointers are NULLED at removal instead
//!   (`mbf p_mobj.c:763-768`), which closes the dangling read this
//!   tree's eager free would otherwise open.

pub mod complevel;
pub mod demo;
pub mod features;
pub mod genlin;
pub mod limits;
pub mod options;
pub mod pool;
pub mod profiles;
pub mod queries;
pub mod translucency;

pub use complevel::{live_complevel, set_live_complevel, Complevel};
pub use demo::DemoFormat;
pub use queries::enabled;

#[cfg(test)]
mod census;

#[cfg(test)]
mod tests
{
    use super::complevel::Complevel;
    use super::features::{Feature, ALL};
    use super::profiles::profile;
    use super::{live_complevel, set_live_complevel};

    /// The Feature x Complevel matrix is the compat layer's golden: `profile`
    /// is an exhaustive match (no wildcard), so M3/M4 tiers are compiler-forced
    /// to answer every capability, and this test pins the whole table per tier.
    /// M2 added `Feature::LimitRemoval`; Vanilla's profile stays empty (the
    /// capability is defined but not enabled at this tier), F2-M3's Boom
    /// row is the first to answer it, and F2-M4's Mbf row copied the Boom
    /// set at T1 and gains the `Mbf*` capabilities as they land (T2:
    /// `MbfRngClasses`; T3: `MbfCompVector` + the knob capabilities
    /// `MbfDogs`/`MbfDogJump`/`MbfAiOptions`; T4/T5: the rest) -- the
    /// tier lands with
    /// its profile arm in the same change, so the matrix pin and the arm
    /// move together.
    #[test]
    fn capability_profile_matrix_is_complete()
    {
        let tiers = [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf, Complevel::Mbf21];
        for tier in tiers
        {
            let row = profile(tier);
            for cap in row
            {
                assert!(ALL.contains(cap), "profile({:?}) enables {:?} which is absent from features::ALL", tier, cap);
            }
        }
        // ! The old "two tiers must not share a profile row by reference"
        // ! pin died with M4: const promotion dedupes IDENTICAL row
        // ! literals into one static, and Mbf's interim T1 arm was
        // ! exactly a Boom-row copy. The per-tier content pins below
        // ! carried the invariant then; T2's MbfRngClasses diverged the
        // ! literals again, so the rows are distinct statics once more.
        assert_eq!(profile(Complevel::Vanilla), &[] as &[Feature]);
        assert_eq!(
            profile(Complevel::Boom),
            &[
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
                Feature::BoomFriction,
                Feature::GeneralizedSpecials,
                Feature::BoomTranslucency,
                Feature::BoomNonSolidMoverPassThrough,
            ] as &[Feature]
        );
        //* Mbf's arm: the Boom set copied at T1, plus the Mbf*
        //* capabilities as they land (T2: MbfRngClasses; T3/T4: the
        //* rest -- content pinned below, the literals diverged at T2 so
        //* the rows are distinct statics again).
        assert_eq!(
            profile(Complevel::Mbf),
            &[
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
                // T7c3: the MBF-era deh codepointer family (dsda's
                // lxdoom gate -- the enum puts the MBF family above it).
                Feature::MbfDehCodepointers,
            ] as &[Feature]
        );
        //* Mbf21's arm (F3-C C1): "full boom & mbf spec, plus the
        //* following" (`mbf21/docs/spec.md:3`) -- the Mbf row copied
        //* verbatim at C1; the tier's own `Mbf21*` capabilities land in
        //* the C2/C3 dispatches and extend this row.
        assert_eq!(
            profile(Complevel::Mbf21),
            &[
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
                // T7c3: the MBF-era deh codepointer family (dsda's
                // lxdoom gate -- the enum puts the MBF family above it).
                Feature::MbfDehCodepointers,
            ] as &[Feature]
        );
        // Every capability is answered by AT LEAST ONE tier: a capability
        // defined but enabled by NO profile arm is a dead query. Rows
        // legitimately share capabilities (each mbf-family tier carries
        // the whole previous row's set), so the assertion is any-tier,
        // not one-tier (the C1 review's stale-comment finding).
        for cap in ALL
        {
            assert!(
                tiers.iter().any(|t| profile(*t).contains(cap)),
                "capability {cap:?} is in features::ALL but no tier's profile enables it"
            );
        }
    }

    /// The live tier round-trips through the setter. The assert-first form
    /// is deliberately order-robust: parallel g_game tests legitimately
    /// latch Boom at demo load (demo-load-scoped tier), so the pristine
    /// default is pinned by the static initializer, not by run order.
    #[test]
    fn live_complevel_roundtrips_through_setter()
    {
        let _g = crate::doom::violations::ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_live_complevel(Complevel::Vanilla);
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }
}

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
//! Two more Boom behaviors have no branch because the engine feature
//! they gate does not exist in this tree yet; both desync only Boom
//! demos recorded with the option byte off / played on friction maps:
//!
//! * `T_Friction` (variable-friction sector thinkers, `boom
//!   p_spec.c:2779-2845` + the `variable_friction` option byte the
//!   demo codec already parses): our doomgeneric baseline has no
//!   friction thinker and no `mobj_t.friction`/`movefactor` fields --
//!   the whole thinker is a port, not a branch. Boom demos on icy/muddy
//!   sectors keep vanilla stopping until it lands.
//! * The ice bob sub-clamp (`boom p_user.c:97-104`: bob clamped at
//!   `MAXBOB>>2` when `mo->friction > ORIG_FRICTION`) reads the same
//!   missing `mobj_t.friction`; the `player_bobbing` option-byte arm
//!   around it IS wired (`p_user/view.rs`).
//!
//! ## Generalized-specials deferment (F2-M3-T5)
//!
//! `Feature::GeneralizedSpecials` is enabled at the Boom tier (Boom demos
//! carry generalized lines) with the p_genlin port deferred -- same shape
//! as the two structural windows above: Boom's generalized line specials
//! (`P_GenLine`/`genlin` family) have no port in this tree, so a Boom demo
//! recorded on a map using generalized lines (e.g. some 1996+ PWADs)
//! DESYNCES at the first such line. The window is documented here, in
//! `docs/DESIGN.md`'s F2 row, and in the F2-M3 spec. The p_genlin port is
//! an explicit follow-up (rides F3 planning); when it lands, the
//! capability activates behind the existing query seam.
//!   around it IS wired (`p_user/view.rs`).
//!
//! ## MBF structural windows (F2-M4-T4)
//!
//! Four MBF AI structures need Boom-era engine state this tree does not
//! model (the same families as the Boom windows above); the T4 branches
//! land with these sub-arms deferred, and each desyncs only an MBF demo
//! whose knob/comp bits activate the missing arm:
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
//!   `mbf p_map.c:173-200`) reads Boom's sector `friction`/`movefactor`
//!   state -- the `T_Friction` window above. The stub answers the
//!   originals, making the MBF ice/sludge branches provably no-ops
//!   until the friction subsystem lands.
//! * `P_SetTarget`'s reference counts (`mbf p_tick.c:181-187`) delay an
//!   mobj's free while thinkers still point at it (the zombie-lifetime
//!   machinery). The pointer writes are ported, the refcounts are not:
//!   a removed mobj's target pointers are NULLED at removal instead
//!   (`mbf p_mobj.c:763-768`), which closes the dangling read this
//!   tree's eager free would otherwise open.

pub mod complevel;
pub mod demo;
pub mod features;
pub mod limits;
pub mod options;
pub mod pool;
pub mod profiles;
pub mod queries;

pub use complevel::{live_complevel, set_live_complevel, Complevel};
pub use demo::DemoFormat;
pub use queries::enabled;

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
        let tiers = [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf];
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
                Feature::MbfRngClasses,
                Feature::MbfCompVector,
                Feature::MbfDogs,
                Feature::MbfDogJump,
                Feature::MbfAiOptions,
                Feature::MbfFriends,
                Feature::MbfEngineFixes,
                Feature::MbfDoorStuck,
            ] as &[Feature]
        );
        // Every capability is answered by exactly one tier: a capability
        // defined but enabled by NO profile arm is a dead query.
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

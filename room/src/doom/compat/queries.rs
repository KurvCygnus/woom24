//! The semantic access API graduated modules call. Bodies never mention
//! `Complevel` -- they ask whether a [`Feature`] is enabled and the
//! profile table answers.
//!
//! ## Query families (F2-M3-T3)
//!
//! * Plain queries ask `enabled(Feature::X)`: the Boom-engine set whose
//!   upstream gate is Boom's `demo_compatibility` flag (always false at
//!   the Boom tier, `boom g_game.c:1993`).
//! * Gate-B queries ask `enabled(Feature::X) && !boom_bug_compat()`:
//!   the `compatibility`-byte set whose upstream gate is the demo
//!   header's byte 7 -- byte 1 (Boom's vanilla-bug mode) restores the
//!   vanilla arm (annex §4.3; dsda folds the same bit into its
//!   complevel-7-vs-9 split, we keep it as data).
//!
//! ```ignore
//! /// Whether zero-health monsters still take hit detection.
//! /// Vanilla: no (p_map.c:747) | Boom: yes (boom/p_map.c:761).
//! pub fn zombies_can_be_hit() -> bool
//! {
//!     enabled(Feature::ZombiesCanBeHit)
//! }
//! ```

use super::demo::boom_bug_compat;
use super::features::Feature;
use super::profiles::profile;

/// Whether capability `f` is enabled at the live tier.
pub fn enabled(f: Feature) -> bool { profile(crate::doom::compat::complevel::live_complevel()).contains(&f) }

/// Whether simulation random draws come from the killough per-class LCG.
/// Vanilla: the rndtable walk (`m_random`'s `P_Random`, the dtmc-pinned
/// surface) | Boom: the per-class LCG (`boom m_random.c:73-117`), each
/// call site drawing from its Boom RNG class (`m_random::P_Random_class`).
pub fn boom_rng() -> bool { enabled(Feature::BoomRng) }

/// Whether the MBF RNG extension is live (F2-M4-T2): the 12 appended
/// classes `pr_opendoor`..`pr_defect` (consumers land M4-T4) and the
/// insured shuffle's `basetic` anchor (`mbf m_random.h:110-121`, `mbf
/// m_random.c:112-115`). Vanilla/Boom: false -- Boom keeps the
/// `levelstarttic` anchor (`boom m_random.c:113-114`) and the 50-class
/// chain prefix, byte-identically.
pub fn mbf_rng_classes() -> bool { enabled(Feature::MbfRngClasses) }

/// Gate-B arm: the capability is enabled at the tier AND the demo's
/// compatibility byte selects Boom's fixes (byte 0). Byte 1 (Boom's
/// vanilla-bug mode) restores the vanilla arm of the gated site.
fn gate_b(f: Feature) -> bool { enabled(f) && !boom_bug_compat() }

/// Whether sector-height changes use Boom's periphery scan
/// (`P_CheckSector`). Vanilla: the blockmap sweep (`P_ChangeSector`).
/// Boom: `boom p_map.c:1644-1681`. The faithful periphery arm is the
/// msecnode deferment window (see [`Feature::BoomSectorCheck`]); until
/// that port lands the branch site keeps the vanilla scan at both tiers
/// and this query is the reserved selection point.
pub fn sector_check() -> bool { enabled(Feature::BoomSectorCheck) }

/// Whether blockmap linedef scans skip the leading 0 delimiter.
/// Vanilla: the delimiter is read as linedef 0 (`p_maputl.c` vanilla).
/// Boom: skipped (`boom p_maputl.c:385-390`).
pub fn blockmap_skip() -> bool { enabled(Feature::BoomBlockmapSkip) }

/// Whether sky-wall hits need the z-above-back-ceiling condition.
/// Vanilla: any sky-backed wall eats the shot/puff. Boom: hitscan
/// `boom p_map.c:1229-1230`, missile `boom p_mobj.c:213-221`.
pub fn sky_hack() -> bool { enabled(Feature::BoomSkyHit) }

/// Whether `ML_PASSUSE` lines keep a Use traversal alive.
/// Vanilla: traversal always stops on the first special. Boom:
/// `boom p_map.c:1384-1388`.
pub fn pass_use() -> bool { enabled(Feature::BoomPassUse) }

/// Whether two-sidedness is answered from real sidedefs/backsectors.
/// Vanilla: the `ML_TWOSIDED` flag. Boom, compat=0: true two-sidedness
/// (`boom p_spec.c:226-263`).
pub fn true_two_sided() -> bool { gate_b(Feature::BoomTrueTwoSided) }

/// Whether the surrounding-height finders use the overflow-safe
/// initial values/targets. Vanilla: the vanilla sentinels. Boom,
/// compat=0: `boom p_spec.c:313-316, 470-474, 505-509` +
/// `boom p_floor.c:555-604`.
pub fn height_inits() -> bool { gate_b(Feature::BoomHeightInits) }

/// Whether archvile resurrections restore `info` height/radius (the
/// Ghost-monster fix). Vanilla: the `height <<= 2` probe
/// (`boom p_enemy.c:980-992`) and leave-behind (`:1054-1062`).
/// Boom, compat=0: the restored info dimensions.
pub fn vile_ghost_fix() -> bool { gate_b(Feature::BoomVileGhostFix) }

/// Whether the Pain Elemental's 20-skull census applies. Vanilla: count
/// and refuse past 20 (`boom p_enemy.c:1290-1308`). Boom, compat=0: no
/// census, spawn unconditionally.
pub fn pain_skulls() -> bool { gate_b(Feature::BoomPainSkulls) }

/// Whether Lost Soul spawns check the shooter->spawn line and sector
/// bounds. Vanilla: spawn then `P_TryMove` fallback. Boom, compat=0:
/// `Check_Sides` + the z-bounds kill (`boom p_enemy.c:1323-1345`).
pub fn skull_wall() -> bool { gate_b(Feature::BoomSkullWall) }

/// Whether doors drop the second closing sound and drive tagged-sector
/// lighting. Vanilla: the double `sfx_bdcls`, no light changes. Boom,
/// compat=0: `boom p_doors.c:143, 172-191, 251-273`.
pub fn door_light() -> bool { gate_b(Feature::BoomDoorLight) }

/// Whether the `CF_GODMODE` cheat blocks all damage. Vanilla: only
/// damage < 1000 is blocked, and the death-exit sector strips the
/// cheat. Boom, compat=0: 100% god mode (`boom p_inter.c:754-759`) and
/// the special-11 strip is skipped (`boom p_spec.c:2196-2200` -- the
/// strip runs only when Boom's `compatibility` switch is set).
pub fn god_mode() -> bool { gate_b(Feature::BoomGodMode) }

/// Whether moving planes clamp against the opposite plane, a lowering
/// floor ignores things, and a raising floor always restores before
/// reporting `crushed`. Vanilla: none of these. Boom: `boom
/// p_floor.c:85-142, 150-157` (tier-keyed: `comp_floors` fix level 7,
/// byte-INDEPENDENT per both references -- annex §3.2).
pub fn floor_clamp() -> bool { enabled(Feature::BoomFloorClamp) }

/// Whether a monster blocked by a usable door special may open it and
/// retry (the 3-of-4 `pr_trywalk` draw). Vanilla: the bare `good` flag,
/// no draw. Boom, compat=0: `boom p_enemy.c:271`.
pub fn door_stuck() -> bool { gate_b(Feature::BoomDoorStuck) }

/// Whether stair builders increment the step height only for started
/// steps. Vanilla: increment before the busy check (a skipped step
/// double-steps the rest of the stair). Boom, compat=0: the increment
/// moved after the check (`boom p_floor.c:782-790`). The stair `crush`
/// initialization is a separate, byte-independent gate -- see
/// [`stair_crush_init`].
pub fn stairs() -> bool { gate_b(Feature::BoomStairs) }

/// Whether stair builders initialize the thinker's `crush` field from
/// the stair type (`build8` -> false, `turbo16` -> true). Vanilla:
/// `crush` left uninitialized. Boom: `boom p_floor.c:739-745, 807`,
/// gated on upstream's `demo_compatibility` -- byte-INDEPENDENT (false
/// for every Boom-format demo regardless of the header byte, `boom
/// g_game.c:1993`), unlike the stepsize order in [`stairs`].
pub fn stair_crush_init() -> bool { enabled(Feature::BoomStairCrush) }

/// Whether zero-tag lines are refused by walkover/use/shoot dispatch.
/// Vanilla: tag-0 lines dispatch onto sector 0. Boom, compat=0:
/// `boom p_spec.c:964-1023` (call sites `:1232`, `:2091`,
/// `p_switch.c:359`).
pub fn zero_tags() -> bool { gate_b(Feature::BoomZeroTags) }

/// Whether sector busy checks classify by thinker class. Vanilla: the
/// single `specialdata` any-thinker pointer. Boom: per-class
/// `floordata`/`ceilingdata`/`lightingdata` (`boom p_spec.c:933-953`).
/// The faithful arm is the sector-pointer-split deferment window (see
/// [`Feature::BoomSectorActive`]); this query is the reserved selection
/// point.
pub fn sector_active() -> bool { enabled(Feature::BoomSectorActive) }

/// Whether `P_CheckAmmo` switches weapons when out of ammo. Vanilla:
/// switch here and now. Boom: leave `pendingweapon` untouched
/// (`boom p_pspr.c:250-262`).
pub fn check_ammo_no_switch() -> bool { enabled(Feature::BoomCheckAmmoNoSwitch) }

/// Whether fast-parm state halving skips `tics == 1` states. Vanilla:
/// halve blindly. Boom: the 1->0 guard (`boom g_game.c:1636-1646`).
pub fn fast_parms() -> bool { enabled(Feature::BoomFastParms) }

/// Whether the finale accelerates on attack/use and scrolls at
/// `Get_TextSpeed()`. Vanilla: the constant `TEXTSPEED` rate and the
/// 50-tic button skip. Boom: `boom f_finale.c:229-234, 245-287`.
pub fn finale() -> bool { enabled(Feature::BoomFinale) }

#[cfg(test)]
mod tests
{
    use super::*;
    use super::super::complevel::{live_complevel, set_live_complevel, Complevel};
    use super::super::features::{Feature, ALL};
    use super::super::demo::{clear_boom_demo_state, latch_boom_demo_state};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// The T3 branch arm-selection matrix: every semantic query under
    /// (Vanilla), (Boom, compat byte 0) and (Boom, compat byte 1).
    /// Vanilla: every Boom-engine and gate-B query is false -- the whole
    /// golden suite depends on the vanilla arm being the only arm at this
    /// tier. Boom byte 0: every query is true. Boom byte 1: the ten
    /// gate-B queries restore their vanilla arm (`enabled &&
    /// !boom_bug_compat`), everything else stays true. `floor_clamp` and
    /// `stair_crush_init` are deliberately byte-INDEPENDENT (dsda
    /// comp_floors fix level 7; the stair crush inits ride upstream's
    /// `demo_compatibility`, always false at this tier -- both
    /// references agree; see the query docs).
    #[test]
    fn boom_behavior_query_arm_selection_matrix()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        type QueryFn = fn() -> bool;
        // The plain (Boom-engine) queries: enabled at Boom whatever the
        // compatibility byte says.
        let plain: &[(&str, QueryFn)] =
            &[
                ("boom_rng", boom_rng as fn() -> bool),
                ("sector_check", sector_check),
                ("blockmap_skip", blockmap_skip),
                ("sky_hack", sky_hack),
                ("pass_use", pass_use),
                ("floor_clamp", floor_clamp),
                ("stair_crush_init", stair_crush_init),
                ("sector_active", sector_active),
                ("check_ammo_no_switch", check_ammo_no_switch),
                ("fast_parms", fast_parms),
                ("finale", finale),
            ];
        // The gate-B queries: additionally keyed to the demo header's
        // compatibility byte.
        let gate_b: &[(&str, QueryFn)] =
            &[
                ("true_two_sided", true_two_sided),
                ("height_inits", height_inits),
                ("vile_ghost_fix", vile_ghost_fix),
                ("pain_skulls", pain_skulls),
                ("skull_wall", skull_wall),
                ("door_light", door_light),
                ("god_mode", god_mode),
                ("door_stuck", door_stuck),
                ("stairs", stairs),
                ("zero_tags", zero_tags),
            ];

        // Vanilla: every query answers false.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        for (name, q) in plain.iter().chain(gate_b.iter())
        {
            assert!(!q(), "{name} must be false at Vanilla");
        }

        // Boom, byte 0 (the default Boom-fixes demo flavor): everything
        // answers true.
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        for (name, q) in plain.iter().chain(gate_b.iter())
        {
            assert!(q(), "{name} must be true at Boom/byte-0");
        }

        // Boom, byte 1 (Boom's vanilla-bug mode): the gate-B set restores
        // its vanilla arm; the Boom-engine set stays live.
        latch_boom_demo_state(true, Default::default());
        for (name, q) in plain.iter()
        {
            assert!(q(), "{name} must stay true at Boom/byte-1");
        }
        for (name, q) in gate_b.iter()
        {
            assert!(!q(), "{name} must be false at Boom/byte-1");
        }

        // Every T3 capability is represented by exactly one query above.
        assert_eq!(plain.len() + gate_b.len(), 21);
        for cap in ALL
        {
            assert!(
                matches!(
                    cap,
                    Feature::LimitRemoval
                        | Feature::BoomRng
                        | Feature::BoomSectorCheck
                        | Feature::BoomBlockmapSkip
                        | Feature::BoomSkyHit
                        | Feature::BoomPassUse
                        | Feature::BoomTrueTwoSided
                        | Feature::BoomHeightInits
                        | Feature::BoomVileGhostFix
                        | Feature::BoomPainSkulls
                        | Feature::BoomSkullWall
                        | Feature::BoomDoorLight
                        | Feature::BoomGodMode
                        | Feature::BoomFloorClamp
                    | Feature::BoomDoorStuck
                    | Feature::BoomStairs
                    | Feature::BoomStairCrush
                    | Feature::BoomZeroTags
                        | Feature::BoomSectorActive
                        | Feature::BoomCheckAmmoNoSwitch
                        | Feature::BoomFastParms
                        | Feature::BoomFinale
                        // GeneralizedSpecials: enabled at Boom, deferred at
                        // the call sites until the p_genlin port (mod.rs
                        // F2-M3-T5) -- no query exists for it yet.
                        | Feature::GeneralizedSpecials
                        // MbfRngClasses: enabled at Mbf (F2-M4-T2); its
                        // query is `mbf_rng_classes`, exercised by the
                        // m_random prefix/switch pins rather than this
                        // Vanilla/Boom matrix.
                        | Feature::MbfRngClasses
                ),
                "unhandled capability {cap:?}"
            );
        }

        // Restore the session defaults.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }
}

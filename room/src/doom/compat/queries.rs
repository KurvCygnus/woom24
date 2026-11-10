//! The semantic access API graduated modules call. Bodies never mention
//! `Complevel` -- they ask whether a [`Feature`] is enabled and the
//! profile table answers.
//!
//! ## Query families (F2-M3-T3, extended F2-M4-T3)
//!
//! * Plain queries ask `enabled(Feature::X)`: the Boom-engine set whose
//!   upstream gate is Boom's `demo_compatibility` flag (always false at
//!   the Boom tier, `boom g_game.c:1993`).
//! * Gate-B queries ask `enabled(Feature::X) && !boom_bug_compat()`:
//!   the `compatibility`-byte set whose upstream gate is the demo
//!   header's byte 7 -- byte 1 (Boom's vanilla-bug mode) restores the
//!   vanilla arm (annex §4.3; dsda folds the same bit into its
//!   complevel-7-vs-9 split, we keep it as data).
//! * Gate-C queries (F2-M4-T3) key the MBF comp[32] vector and the AI
//!   knob bytes latched at MBF demo load. The Boom-two-boolean layering
//!   verdict, verified against the references (report §3.1): Boom's
//!   `demo_compatibility` is 1:1 -- MBF macro-izes it to
//!   `demo_version < 200` (`mbf doomstat.h:75`), false for every MBF
//!   demo, which the Mbf profile row carries by construction (the plain
//!   queries need no MBF data). Boom's `compatibility` byte is NOT 1:1:
//!   MBF reads the byte and ignores it (`mbf g_game.c:1019`), replacing
//!   its role with one comp flag per site -- the single byte 1 restored
//!   ALL vanilla arms at once, while an MBF demo flips each site
//!   independently through its own comp[i]. Gate-B therefore stays
//!   keyed to the Boom byte at the Boom tier (unchanged below), gate-C
//!   keys comp[32] / the knobs at the Mbf tier, and the MBF all-zero
//!   default comp row reproduces exactly the Boom byte-0 arms (report
//!   §3.2).
//!
//! ```ignore
//! /// Whether zero-health monsters still take hit detection.
//! /// Vanilla: no (p_map.c:747) | Boom: yes (boom/p_map.c:761).
//! pub fn zombies_can_be_hit() -> bool
//! {
//!     enabled(Feature::ZombiesCanBeHit)
//! }
//! ```

use std::os::raw::c_int;

use super::demo::{boom_bug_compat, mbf_comp, mbf_knobs};
use super::features::Feature;
use super::profiles::profile;

use crate::doom::g_game::{basetic, levelstarttic};

//* The Boom gate-B set's comp-bit mapping at MBF -- the T4/T5 rewiring
//* handoff table, every gate verified in `reference/mbf/src`. The
//* gate-B queries above stay byte-keyed until their consumer sites gain
//* the MBF arm; the MBF-side value each site must additionally read is:
//*
//*   true_two_sided -> comp_model     (7)  mbf p_spec.c:223, 246
//*   height_inits   -> comp_model     (7)  mbf p_spec.c:293, 442, 474, 504, 540;
//*                                          p_floor.c:559, 580, 858
//*   vile_ghost_fix -> comp_vile      (2)  mbf p_enemy.c:1543, 1617
//*   pain_skulls    -> comp_pain      (3)  mbf p_enemy.c:1901
//*   skull_wall     -> comp_skull     (4)  mbf p_enemy.c:1925
//*   door_light     -> comp_blazing   (5)  mbf p_doors.c:139
//*                 + comp_doorlight   (6)  mbf p_doors.c:510
//*   god_mode       -> comp_god       (8)  mbf p_inter.c:803, p_spec.c:2106
//*   floor_clamp    -> comp_floors   (10)  mbf p_floor.c:109, 132, 152, 851;
//*                                          p_plats.c:138, p_map.c:1792
//*   door_stuck     -> comp_doorstuck(13)  mbf p_enemy.c:416   [T5-rewired]
//*   stairs         -> comp_stairs   (16)  mbf p_floor.c:810
//*   zero_tags      -> comp_zerotags (18)  mbf p_spec.c:863
//*
//* comp_zombie (15) has no query here -- no M3 site exists (zero-health
//* players activating specials, mbf p_spec.c:1274, p_switch.c:397);
//* comp_skymap (11) is render-only non-sync (skipped, report §3.2) and
//* comp_infcheat (17) is cheat-only (deferred, report §3.2).
//*
//* T4 rewired the three rows whose consumer sites the friend/enemy
//* work touches: `vile_ghost_fix` -> comp_vile, `pain_skulls` ->
//* comp_pain, `skull_wall` -> comp_skull. The shape is a TIER DISPATCH
//* inside the query (T4 review F1): at a tier carrying the comp
//* vector (`MbfCompVector`) the comp bit alone decides -- the earlier
//* `gate_b(..) || (comp && ..)` OR shape was dead-armed at Mbf
//* (gate_b is unconditionally true there: the profile carries the Boom
//* feature and the MBF codec latches bug-compat false, so the
//* comp arm could never decide). Any future row wired through this
//* table (the eight byte-keyed ones: the p_spec/p_floor/p_doors set)
//* must use the same dispatch shape.
//*
//* T5 rewired `door_stuck` with the same dispatch (the `MbfDoorStuck`
//* capability): at Mbf the comp_doorstuck bit selects between the
//* `pr_opendoor` coin (bit 0 -- `mbf p_enemy.c:416-417`) and the
//* bare-`good` vanilla answer (bit 1); the consumer additionally reads
//* `mbf_door_stuck` to pick the coin.

/// Whether capability `f` is enabled at the live tier.
pub fn enabled(f: Feature) -> bool { profile(crate::doom::compat::complevel::live_complevel()).contains(&f) }

/// Whether the MBF friend/enemy infrastructure is live (F2-M4-T4): the
/// `MF_FRIEND` mobj flag lifecycle (`mbf p_mobj.h:203`, `mbf p_mobj.c:676-680`),
/// the `MTF_FRIEND` mapthing option (`mbf doomdef.h:143`) and the
/// friend/enemy class threads of the thinker traversal (`mbf p_tick.h:48-53`,
/// `mbf p_tick.c:77-98`), plus the MBF target search that walks them
/// (`P_LookForMonsters` / `P_LookForTargets` / `P_HelpFriend`, mbf
/// p_enemy.c:855-981). The layout note: Boom/MBF thread the class lists
/// through `thinker_t` extension fields (`cnext`/`cprev`/`references`);
/// this tree's `thinker_t` is the LP64-pinned 24-byte vanilla layout
/// (`p_tick/thinkers.rs` struct guard), so the threads and the MBF per-mobj
/// state (`dropoffz`/`strafecount`/`pursuecount`/`lastenemy`) live in a
/// pointer-keyed side-car maintained at the spawn/removal/reclassification
/// hooks (`p_enemy/friends.rs`) -- membership order and re-threading match
/// the reference exactly.
pub fn mbf_friends() -> bool { enabled(Feature::MbfFriends) }

/// `flags & MF_FRIEND` reads, tier-gated for the i32 flag layout. dsda
/// holds the MBF flag block at bits 32-34 of a 64-bit `flags` field
/// (`dsda p_mobj.h:217-219`) and gives bit 30 to prboom's
/// `MF_TRANSLUCENT`; this port's i32 `flags` preserves the MBF 2.03
/// 32-bit layout (`mbf p_mobj.h:203`), where `MF_FRIEND` shares bit 30
/// with `MF_TRANSLUCENT` -- a thing that is merely translucent
/// (MT_PLASMA's info row carries the bit; WAD dehacked can set it too)
/// aliases "friendly" here. Below the Mbf tier no spawn path sets
/// FRIEND, so the reference's friend reads all evaluate false there and
/// the aliased bit must be ignored; the luall-1917 tic-28946 desync (an
/// exploded plasma ball, flags 0x40000010, passing an
/// ML_BLOCKMONSTERS|TWOSIDED line because the alias made the
/// monster-blocker gate read it as a friend) is exactly this aliasing.
/// At the Mbf+ tiers the bit is read as-is; the MBF campaign retires
/// this gate together with the 64-bit flag layout.
#[inline]
pub fn is_friend(flags: c_int) -> bool
{
    mbf_friends() && flags & crate::doom::info::MF_FRIEND != 0
}

/// Whether monsters wander after losing sight of a target (the Boom
/// options block's `monsters_remember` byte, block offset 0, `boom
/// g_game.c:1871`; MBF demos carry the same byte in the same position
/// and MBF's own config default is 0, `mbf m_misc.c` defaults table).
/// The consumer is MBF's monster-vs-monster target memory
/// (`P_LookForMonsters`' `lastenemy` fast path, mbf p_enemy.c:862) and
/// the `< 203` stop-chase shape (`mbf p_enemy.c:816` -- dead at every
/// tier this port ships). Outside a Boom/MBF demo the byte defaults to
/// 0 (`false`).
pub fn monsters_remember() -> bool
{
    super::demo::boom_options().map(|o| o.monsters_remember != 0).unwrap_or(false)
}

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

/// The `A_Tracer` homing gate's tic anchor: the quarter-tic smoke/steer
/// cadence tests `(gametic - anchor) & 3`, and the anchor moves with the
/// tier. Vanilla gates on raw `gametic` (chocolate p_enemy.c:1030,
/// linuxdoom-1.10 exact -- killough 1/18/98 notes old demos were recorded
/// against the raw counter). Boom subtracts the level start
/// (`boom p_enemy.c:858`, killough 3/6/98, the internal-demo desync fix).
/// MBF and later subtract the session `basetic` (`mbf p_enemy.c:1420`,
/// killough 9/29/98, the pause-robust anchor). dsda's single body drives
/// all tiers through `boom_logictic == gametic - boom_basetic`
/// (`doomstat.h:269`), which reproduces both reference shapes: at the
/// Boom tier `boom_basetic` is reset beside `levelstarttic` at every
/// level load (`g_game.c:1214-1215`), while at the MBF tiers
/// `mbf_features` suppresses that reset so the demo-header anchor
/// (`g_game.c:3597`) persists across levels -- exactly MBF's `basetic`
/// lifecycle. Returns the anchor the live tier subtracts.
pub fn tracer_gate_anchor() -> c_int
{
    if enabled(Feature::MbfRngClasses) { unsafe { basetic } }
    else if enabled(Feature::BoomRng) { unsafe { levelstarttic } }
    else { 0 }
}

/// Whether the lost-soul floor bounce in `P_ZMovement` sits BEFORE the
/// `momz < 0` zero arm (the placement where it can actually fire). Vanilla
/// replays the gameversion-dependent placement: the v1.9 shape bounced
/// after the zero -- unreachable there, the desync bug cph documents --
/// while 1.10/Ultimate moved it up. Boom 2.02 carries the fixed placement
/// unconditionally (`boom p_mobj.c:346-347`) and MBF inherits it; dsda
/// selects the same answer through `comp[comp_soul]` (`p_mobj.c:941-951`,
/// comp_soul 0 at the Boom tier), so the fixed arm always fires on this
/// tier. The vanilla consumer keeps its own `gameversion` gate.
pub fn soul_bounce_fixed() -> bool { enabled(Feature::BoomSoulFix) }

/// Whether the sight runs through the prboom reentrant walk (`P_CheckSight`
/// with the `los_t` state, `P_CrossBSPNode_PrBoom`, the `sslines`
/// per-subsector line table) instead of the vanilla BSP walk
/// (`P_CrossBSPNode` with per-line slope tests, linuxdoom-1.10 exact).
/// Vanilla replays the BSP walk; Boom 2.02 also walks the BSP
/// (`boom p_sight.c:187-270`), but the matured oracle runs the prboom walk
/// at every complevel with no tier gate, and the reference demo recordings
/// were made through it -- on corner-grazing rays the algorithm is
/// demo-visible and the Boom family takes the prboom walk.
pub fn prboom_sight() -> bool { enabled(Feature::BoomPrBoomSight) }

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

/// Whether the diagonal-wall slide projection applies killough 3/2/98's
/// `moveangle += 10` rounding guard (`boom p_map.c:1048-1052`, `mbf
/// p_map.c:1083-1086`). Vanilla: the raw angle (the frozen vanilla
/// indexing). Boom: the guarded angle -- the upstream gate is
/// `!demo_compatibility`, live for every Boom-format demo (F2-M4-T5's
/// ledgered delta, landed F3-B).
pub fn slide_round_guard() -> bool { enabled(Feature::BoomSlideRound) }

/// Whether two-sidedness is answered from real sidedefs/backsectors.
/// Vanilla: the `ML_TWOSIDED` flag. Boom, compat=0: true two-sidedness
/// (`boom p_spec.c:226-263`).
pub fn true_two_sided() -> bool { gate_b(Feature::BoomTrueTwoSided) }

/// Whether the surrounding-height finders use the overflow-safe
/// initial values/targets. Vanilla: the vanilla sentinels. Boom,
/// compat=0: `boom p_spec.c:313-316, 470-474, 505-509, 543-544,
/// 582-586` + `boom p_floor.c:555-604`. The two shortest-texture
/// sites are Boom-ONLY finders (`P_FindShortestTextureAround`/
/// `P_FindShortestUpperAround`, the generalized movers' FbyST/CbyST
/// targets) whose sentinels the reference keys on the same
/// `compatibility` byte (`p_spec.c:543-544`/`:582-586`, latched from
/// the demo header at `g_game.c:1993-1994`) -- they gate here with the
/// shared vanilla finders (F3-B 1b review MAJOR-1).
pub fn height_inits() -> bool { gate_b(Feature::BoomHeightInits) }

/// Whether archvile resurrections restore `info` height/radius (the
/// Ghost-monster fix). Vanilla: the `height <<= 2` probe
/// (`boom p_enemy.c:980-992`) and leave-behind (`:1054-1062`).
/// Boom, compat=0: the restored info dimensions. MBF: the same
/// selection by comp flag -- `comp[comp_vile]` picks the vanilla probe
/// (`mbf p_enemy.c:1617`; handoff row `vile_ghost_fix -> comp_vile (2)`),
/// so comp=0 keeps the restore. The tier dispatch is the T4 review F1
/// shape: the comp vector's presence selects the MBF arm exclusively
/// (gate_b is unconditionally true at Mbf -- an OR would dead-arm it).
pub fn vile_ghost_fix() -> bool
{
    if enabled(Feature::MbfCompVector) { !mbf_comp(COMP_VILE) } else { gate_b(Feature::BoomVileGhostFix) }
}

/// Whether the Pain Elemental's 20-skull census applies. Vanilla: count
/// and refuse past 20 (`boom p_enemy.c:1290-1308`). Boom, compat=0: no
/// census, spawn unconditionally. MBF: the census runs when
/// `comp[comp_pain]` is set (`mbf p_enemy.c:1901`; handoff row
/// `pain_skulls -> comp_pain (3)`), so comp=0 skips it. Same F1 tier
/// dispatch as [`vile_ghost_fix`].
pub fn pain_skulls() -> bool
{
    if enabled(Feature::MbfCompVector) { !mbf_comp(COMP_PAIN) } else { gate_b(Feature::BoomPainSkulls) }
}

/// Whether Lost Soul spawns check the shooter->spawn line and sector
/// bounds. Vanilla: spawn then `P_TryMove` fallback. Boom, compat=0:
/// `Check_Sides` + the z-bounds kill (`boom p_enemy.c:1323-1345`). MBF:
/// the same selection by `comp[comp_skull]` (`mbf p_enemy.c:1925`;
/// handoff row `skull_wall -> comp_skull (4)`), so comp=0 keeps the
/// checks. Same F1 tier dispatch as [`vile_ghost_fix`].
pub fn skull_wall() -> bool
{
    if enabled(Feature::MbfCompVector) { !mbf_comp(COMP_SKULL) } else { gate_b(Feature::BoomSkullWall) }
}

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

/// Whether the mover impact sweep uses Boom's periphery `P_CheckSector`
/// (`boom p_map.c` jff 3/19/98) instead of the vanilla blockmap
/// `P_ChangeSector`. Reference gate: `demo_compatibility` selects the
/// old routine (`boom p_map.c:1646-1647`); every later tier runs the
/// msecnode scan because dsda's Boom/MBF defaults leave
/// `comp[comp_floors] = 0` (`dsda options.c`, the zero-initialized comp
/// vector). Vanilla never reaches the scan (`Feature::BoomSectorCheck`
/// window): the stateless membership stand-in lives in
/// `p_map::sector::check_sector`.
pub fn floor_periphery_check() -> bool
{
    !matches!(
        crate::doom::compat::complevel::live_complevel(),
        crate::doom::compat::complevel::Complevel::Vanilla
    )
}

/// Whether a monster blocked by a usable door special may open it and
/// retry -- the DRAW arm of `P_Move`'s spechit tail. Vanilla: the bare
/// `good` flag, no draw. Boom, compat=0: the 3-of-4 `pr_trywalk` draw
/// (`boom p_enemy.c:271`). MBF (F2-M4-T5, the F1 dispatch shape):
/// `comp[comp_doorstuck]` selects -- bit set restores the bare-`good`
/// vanilla answer, the MBF default (0) runs the `pr_opendoor` coin
/// (`mbf p_enemy.c:416-417`; handoff row
/// `door_stuck -> comp_doorstuck (13)`). The consumer reads
/// [`mbf_door_stuck`] to know WHICH coin to draw.
pub fn door_stuck() -> bool
{
    if enabled(Feature::MbfDoorStuck) { !mbf_comp(COMP_DOORSTUCK) } else { gate_b(Feature::BoomDoorStuck) }
}

/// Whether the live door-stuck tail draws MBF's `pr_opendoor` coin
/// instead of Boom's `pr_trywalk` (`mbf p_enemy.c:408-417` vs `boom
/// p_enemy.c:271`): the tier gate behind `door_stuck`'s MBF arm. Only
/// true at a tier carrying [`Feature::MbfDoorStuck`]; the caller
/// reaches it only after [`door_stuck`] answered true, so the
/// comp_doorstuck bit is 0 and the coin always draws there.
pub fn mbf_door_stuck() -> bool { enabled(Feature::MbfDoorStuck) }

/// Whether the unconditional MBF-tier engine fixes are live
/// (F2-M4-T5): the archvile fog y-coordinate fix (`mbf
/// p_enemy.c:1713-1716`), the player unstick (`tmunstuck`, `mbf
/// p_map.c:647-650` plus its three escape arms), the split large-move
/// `P_TryMove` (`mbf p_mobj.c:181`) and the icy-slide proximity
/// threshold (`mbf p_map.c:1000-1010`). Vanilla/Boom: false -- every
/// site keeps the vanilla/Boom arm byte-identically (the goldens are
/// the proof).
pub fn mbf_engine_fixes() -> bool { enabled(Feature::MbfEngineFixes) }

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
/// 50-tic button skip. Boom: `boom f_finale.c:229-234, 245-287` -- the
/// gate arms F_Ticker's poll of the shared wi_stuff surface
/// (`boom f_finale.c:250`); wi_stuff's own ticker caller
/// (`boom wi_stuff.c:1697`) is the vanilla call site and runs at every
/// tier.
pub fn finale() -> bool { enabled(Feature::BoomFinale) }

/// Whether the variable-friction engine is live (F3-B item 8): the line
/// type 223 friction/movefactor computation (`boom p_spec.c:2873-2899`),
/// the `T_Friction` thinker lifecycle (`:2823-2845`) and the thing-
/// friction consumption arms (the XY deceleration probe, the player
/// thrust multiplier, the ice bob sub-clamp, the icy-slide bounce).
/// Vanilla: false -- no friction engine exists there. The RUNTIME gates
/// stay data-keyed at every enabled tier (`variable_friction` option
/// byte + `boom_bug_compat`), exactly as the reference gates them
/// (`compatibility || !variable_friction` bails, boom p_spec.c:2830).
pub fn boom_friction() -> bool { enabled(Feature::BoomFriction) }

/// Whether friction reaches things through the per-sector `T_Friction`
/// thinkers writing the thing friction cache (the Boom model, `boom
/// p_spec.c:2823-2845`). MBF's killough 8/28/98 redesign removed the
/// thinkers -- friction became a sector property consumed on demand via
/// `P_GetFriction` (`mbf p_spec.c:2739-2796`, `mbf p_map.c:134-166`) --
/// so the thinker arm is dead at demo version 203 exactly as dsda's
/// matured spawn gates it (`use_thinker = !demo_compatibility &&
/// !mbf_features`, dsda p_spec.c:4245-4247). The sector VALUES are set
/// at both tiers regardless (`P_ApplySectorFriction` always writes
/// `sectors[].friction/movefactor`, dsda p_spec.c:4264-4265).
pub fn friction_thinkers() -> bool { enabled(Feature::BoomFriction) && !enabled(Feature::MbfEngineFixes) }

/// Whether Boom's generalized line specials are live (F3-B item 1b): a
/// linedef type in one of the seven generalized base ranges dispatches
/// through the `p_genlin` family at the special-line sites (walk/use/
/// shoot, `boom p_spec.c:1114-1198`, `:1978-2074`, `p_switch.c:230-331`)
/// instead of falling through to the regular/extended switch. Vanilla:
/// false -- a generalized number is an ordinary unmatched special (the
/// F2-M3 desync window; it closed exactly here). The upstream gate is
/// Boom's `demo_compatibility` (`boom p_spec.c:1115`), so the query is a
/// plain capability and the decode itself (`compat::genlin`) stays
/// ungated pure code.
pub fn generalized_specials() -> bool { enabled(Feature::GeneralizedSpecials) }

/// Whether the predefined translucent-sprite table is patched into
/// `mobjinfo` at map load (the PrBoom/dsda
/// `deh_changeCompTranslucency` pass, `d_deh.c:1587-1638`): the 17
/// predefined types carry dsda's `MF_TRANSLUCENT` (0x40000000,
/// `p_mobj.h:211`) from Boom up -- the comp row's initial 0 leaves the
/// `!comp[comp_translucency]` arm active for the whole Boom..MBF21 span
/// (`g_game.c:2875-2893`) -- unless the patch authored that thing's
/// `Bits`. Vanilla keeps the standard tables clean (Chocolate-faithful;
/// the KDiKDiZD oracle round pins this).
pub fn boom_translucency() -> bool { enabled(Feature::BoomTranslucency) }

/// Whether `PIT_CheckThing`'s tail uses killough's two-clause form
/// (killough 3/16/98 + 4/11/98): at Boom+ the answer is
/// `!((thing solid && !noclip) && (mover solid || demo_compatibility))`
/// (`boom p_map.c:468-469`, dsda `p_map.c:1182-1183`), so a NON-solid
/// mover (a corpse) passes through solid obstacles and keeps momentum.
/// Vanilla's `demo_compatibility` short-circuit reduces it to the
/// Chocolate form (`p_map.c:384` `return !(thing->flags & MF_SOLID)`),
/// where a solid thing always blocks.
pub fn boom_nonsolid_mover_pass_through() -> bool { enabled(Feature::BoomNonSolidMoverPassThrough) }

//* --- Gate-C: the MBF comp[32] + AI knob queries (F2-M4-T3) --------------
//* The comp vector is DATA latched at demo load (`compat::demo::mbf_comp`,
//* `mbf_demo_state`), never 32 Complevel variants (report §3.8): these
//* queries read it bit-by-bit through [`gate_c`]. Outside an MBF demo
//* `mbf_comp` answers false and `mbf_knobs` answers dsda's
//* `!mbf_features` forcing (`dsda g_game.c:2730-2741` -- infighting 1,
//* everything else 0), so every query here answers the neutral arm
//* unless an MBF demo is in play.

/// The comp[32] indexes the gate-C queries read (`mbf doomstat.h:92-113`
/// enum order; the full 19-name mapping to the Boom gate-B set is in the
/// module-level handoff table above).
const COMP_TELEFRAG: usize = 0;
const COMP_DROPOFF: usize = 1;
const COMP_VILE: usize = 2;
const COMP_PAIN: usize = 3;
const COMP_SKULL: usize = 4;
const COMP_FALLOFF: usize = 9;
const COMP_PURSUIT: usize = 12;
const COMP_DOORSTUCK: usize = 13;
const COMP_STAYLIFT: usize = 14;
/// comp_stairs (16) -- the stair walk's outer-cursor byte. The Boom
/// gate-B query [`stairs`] models the STEP-ORDER byte at the Boom tier
/// (gate_b/`BoomStairs`); the mbf21 outer-cursor consumer below reads
/// the comp vector directly (`mbf21_stair_outer_restore`).
const COMP_STAIRS: usize = 16;

/// Gate-C arm: the capability is enabled at the tier AND the MBF demo's
/// comp flag `bit` is zero -- comp=1 restores the vanilla arm of the
/// gated site (the reference shape `comp[comp_telefrag] || demo_version
/// < 203 ? gamemap==30 : boss`, `mbf p_map.c:214`). False outside an
/// MBF demo.
fn gate_c(f: Feature, bit: usize) -> bool { enabled(f) && !mbf_comp(bit) }

/// The monster-infighting policy the live tier's AI follows: which arm
/// the retarget sites take (`mbf p_enemy.c:187` -- the friend defect
/// roll `pr_defect > 128`; `:1150-1153` -- the A_Chase target-switch
/// gate). Vanilla/Boom have no knob -- dsda forces `monster_infighting`
/// to 1 for every `!mbf_features` tier (`dsda g_game.c:2730-2741`), so
/// those tiers always answer [`InfightStyle::Vanilla`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InfightStyle
{
    /// The `monster_infighting = 0` arm: monsters do not freely retarget
    /// other monsters (`mbf p_enemy.c:1152` -- a plain monster fails the
    /// target-switch gate; `:187` -- a friend rolls `pr_defect`).
    Suppressed,
    /// Vanilla-style infighting: monsters may switch to their attacker
    /// (`monster_infighting` nonzero -- also every pre-MBF tier, where
    /// the knob does not exist).
    Vanilla,
}

/// The live infighting policy -- see [`InfightStyle`] for the two arms.
pub fn infighting_style() -> InfightStyle
{
    if enabled(Feature::MbfAiOptions) && mbf_knobs().monster_infighting == 0 { InfightStyle::Suppressed } else { InfightStyle::Vanilla }
}

/// Whether helper dogs spawn at player starts 2..dogs+1 (`mbf
/// p_mobj.c:982-989`, `players[].secretcount` as the one-per-player
/// marker; `G_GetHelpers` `mbf g_game.c:1817-1826`). The knob byte is
/// the demo's `dogs` options value; netgame forces it 0 at record time
/// (`mbf g_game.c:1847`), so the byte alone decides. The spawn site is
/// F2-M4-T4.
pub fn dogs_allowed() -> bool { enabled(Feature::MbfDogs) && mbf_knobs().dogs != 0 }

/// Whether dogs jump down ledges onto a close target: `dropoff = 2`
/// within 144 units on `pr_dropoff < 235` (`mbf p_enemy.c:447-457`).
/// The chase site is F2-M4-T4.
pub fn dog_jumping() -> bool { enabled(Feature::MbfDogJump) && mbf_knobs().dog_jumping != 0 }

/// Whether monsters back away from armed targets (`strafecount =
/// P_Random(pr_enemystrafe) & 15`, `mbf p_enemy.c:676-686`). The chase
/// site is F2-M4-T4.
pub fn monsters_back_out() -> bool { enabled(Feature::MbfAiOptions) && mbf_knobs().monster_backing != 0 }

/// Whether chase directions avoid damaging floors and crushing ceilings
/// (`under_damage = monster_avoid_hazards && P_IsUnderDamage`, the
/// `pr_avoidcrush < 200` escape draw, `mbf p_enemy.c:445, 465-472`).
/// The chase site is F2-M4-T4.
pub fn avoid_hazards() -> bool { enabled(Feature::MbfAiOptions) && mbf_knobs().monster_avoid_hazards != 0 }

/// Whether monsters respect sector friction (`mbf p_enemy.c:330`).
/// Distinct from Boom's `variable_friction` option byte (player-side);
/// this is the monster-movement knob. The site is F2-M4-T4.
pub fn monsters_obey_friction() -> bool { enabled(Feature::MbfAiOptions) && mbf_knobs().monster_friction != 0 }

/// Whether friends call `P_HelpFriend` on a hurt owner (`pr_helpfriend
/// < 180`, `mbf p_enemy.c:966, 1138`). The chase site is F2-M4-T4.
pub fn help_friends() -> bool { enabled(Feature::MbfAiOptions) && mbf_knobs().help_friends != 0 }

/// Whether the dropoff symmetry uses the thing's own
/// `floorz`/`dropoffz` (killough's climb symmetry, `mbf p_map.c:745-750`).
/// The P_Move dropoff site is F2-M4-T4.
pub fn monkeys() -> bool { enabled(Feature::MbfAiOptions) && mbf_knobs().monkeys != 0 }

/// The friend keep-distance as MBF's reader reconstructs it (`mbf
/// g_game.c:2189-2190`) -- the low 16 bits of the writer's raw int
/// (`:2091-2092`), consumed shifted per the T4 friend sites
/// (`p_enemy.c:672`). 0 outside an MBF demo. MBF's recording-side
/// default (the plain config int 128, `doomstat.c:96` -- NOT
/// pre-shifted; the `<< FRACBITS` happens at the consumer) writes the
/// wire pair `00 80`, so a recorded MBF demo latches 128 here.
pub fn friend_distance() -> u16
{
    if enabled(Feature::MbfAiOptions) { mbf_knobs().distfriend } else { 0 }
}

/// Whether monsters telefrag whatever blocks a teleport destination
/// when the mover carries the boss flag, instead of vanilla's
/// MAP30-only telefrag (`mbf p_map.c:207-218`: comp_telefrag, whose 0
/// unlocks the `boss` arm at demo_version 203). The P_TeleportMove site
/// landed in F3-B (`p_map/move.rs`'s `telefrag_latch` + `teleport_move`
/// latch write).
pub fn telefrag_bosses() -> bool { gate_c(Feature::MbfCompVector, COMP_TELEFRAG) }

/// Whether monsters take controlled dropoffs: `P_AvoidDropoff` steers
/// them away from ledges (`mbf p_enemy.c:654`) and the fall symmetry is
/// clipped (`mbf p_map.c:735-757`) instead of vanilla's unconditional
/// ledge walk. The P_Move/p_map sites are F2-M4-T4.
pub fn controlled_dropoffs() -> bool { gate_c(Feature::MbfCompVector, COMP_DROPOFF) }

/// The `!dropoff` permit half of dsda's comp_dropoff clip
/// (F3-C C3-T7c3; `p_map.c:1622-1628`): at mbf21, with the comp byte
/// set and no ledgeblock, the `> 24` clip blocks a move only when the
/// caller forbade dropping (`dropoff == 0`) -- at that tier the clip's
/// third disjunct (`!PC_NO_DROPOFF && mbf_features &&
/// compatibility_level <= prboom_2_compatibility`) is dead
/// (`mbf21_compatibility` sorts above `prboom_3` in the reference enum,
/// `doomtype.h:120-135`), so the permit is the whole live guard. Below
/// mbf21 this answers false and the plain test stays the reference
/// answer: the parameter is always 0 at Vanilla/Boom (the MBF callers
/// do not exist there), and at Mbf the disjunct is LIVE
/// (`mbf_compatibility <= prboom_2_compatibility` -- both in range),
/// which is exactly what keeps dsda's clip unconditional there. The
/// consumer is `p_map/move.rs`'s comp_dropoff branch.
pub fn mbf21_comp_dropoff_permit() -> bool { is_mbf21() }

/// Whether gravity-affected things walk off ledges in `P_ZMovement`
/// (`mbf p_mobj.c:626-640`: `!comp[comp_falloff] && demo_version >=
/// 203`). The site landed F3-B item 2's z half: the thinker's at-rest
/// arm (`p_mobj/lifecycle.rs`, the block right after the `P_ZMovement`
/// call -- the hand-off's "P_ZMovement" attribution) arms non-sentient
/// resters and drives the torque engine (`p_map/move.rs`'s
/// `P_ApplyTorque`, `mbf p_map.c:787-930`); the XY slide-through arm
/// (`p_mobj/movement.rs`, `mbf p_mobj.c:283-292`) keeps the faller
/// sliding.
pub fn things_fall_off_ledges() -> bool { gate_c(Feature::MbfCompVector, COMP_FALLOFF) }

/// Whether monsters gain the 60-tick pursuit threshold toward players
/// (`mbf p_enemy.c:838-841` -- `threshold = 60` when the flag is clear;
/// `:1150` -- the A_Chase target-switch gate). The chase sites are
/// F2-M4-T4/T5.
pub fn monster_pursuit() -> bool { gate_c(Feature::MbfCompVector, COMP_PURSUIT) }

/// Whether monsters try to stay on lifts when their target is on one
/// (`on_lift = !comp[comp_staylift] && ...`, the `pr_stayonlift < 230`
/// hold draw, `mbf p_enemy.c:441, 465-466`). The chase site is
/// F2-M4-T4.
pub fn monsters_stay_on_lifts() -> bool { gate_c(Feature::MbfCompVector, COMP_STAYLIFT) }

/// The mbf21 tier test -- dsda's `mbf21` global: a pure complevel
/// comparison (the 221 demo header / `-complevel mbf21`), never
/// demo-latched comp or knob data. The `Mbf21*` semantic queries below
/// wrap this so call sites never mention `Complevel`.
fn is_mbf21() -> bool { crate::doom::compat::complevel::live_complevel() == crate::doom::compat::complevel::Complevel::Mbf21 }

/// Whether the MBF-era DeHacked codepointer family runs (F3-C C3-T7c3):
/// dsda's lxdoom gate in front of every base-table MBF pointer body
/// (`p_enemy.c:3056-3058` -- `compatibility_level <
/// lxdoom_1_compatibility` -> return, `A_Mushroom` and the killough
/// 11/98 batch; `A_Detonate` carries the same guard). The reference
/// enum (`doomtype.h:120-135`) puts Vanilla (doom2_19) and Boom
/// (boom_202) below lxdoom_1 and MBF/MBF21 above it, so at this tree's
/// tier set the gate is exactly the [`Feature::MbfDehCodepointers`]
/// capability (Mbf + Mbf21 profiles). Name RESOLUTION in the deh
/// applier stays tier-blind (the C3 decision); this gates only the
/// bodies, and `PC_APPLY_MBF_CODEPOINTERS_TO_ANY_COMPLEVEL` (dsda's
/// force-apply runtime option) is not modeled, like every
/// `prboom_comp[]` static.
pub fn mbf_deh_codepointers() -> bool { enabled(Feature::MbfDehCodepointers) }

/// Whether the 28 mbf21 codepointer BODIES are live (F3-C C3): the
/// reference's `mbf21` global -- every one of the new pointer bodies
/// opens with `if (!mbf21 ...) return;` (`dsda p_enemy.c:3409, 3426,
/// 3443, 3463, 3480` and the p_pspr batch), while the DeHacked applier
/// writes the pointers at every tier (its path has no gate). Below the
/// tier the bodies no-op, exactly like dsda running an mbf21-flavored
/// patch at a lower complevel.
pub fn mbf21_codepointers() -> bool { is_mbf21() }

/// Whether `P_CheckAmmo` counts the ready weapon's mbf21
/// `ammopershot` column instead of the vanilla 1/2/BFG-cells ladder
/// (F3-C C3 fix round 1; dsda `p_pspr.c:408-410`: `if (mbf21) count =
/// weaponinfo[player->readyweapon].ammopershot;` -- the BFG reads the
/// weapon column there, never `deh_bfg_cells_per_shot`). Lower tiers
/// keep the vanilla ladder byte-frozen.
pub fn mbf21_check_ammo_aps() -> bool { is_mbf21() }

/// Whether the native fire pointers subtract the ready weapon's mbf21
/// `ammopershot` column and floor the pool at zero (F3-C C3 T4b-i, the
/// `P_SubtractAmmo` port; dsda `p_pspr.c:453-470`:
/// `if (mbf21 && (weaponinfo[..].intflags & WIF_ENABLEAPS)) amount =
/// weaponinfo[..].ammopershot; else amount = vanilla_amount;` then the
/// negative-ammo fix `if (mbf21 && ammo < 0) ammo = 0` -- the T8a audit
/// row 13). The `WIF_ENABLEAPS` marker keeps a column that was never
/// deh-authored inert (the pointer's vanilla amount subtracts); below
/// the tier the vanilla decrement is byte-frozen.
pub fn mbf21_subtract_aps() -> bool { is_mbf21() }

/// Whether knockback thrust skips a player-inflicted wound when the ready
/// weapon carries `WPF_NOTHRUST` (F3-C C3 T4b-ii; spec.md:160, dsda
/// `p_inter.c:1484-1493`: the thrust guard's source arm is
/// `(hexen || weaponinfo[source->player->readyweapon].flags &
/// WPF_NOTHRUST)` -- the flag read replaces the vanilla chainsaw check
/// wholesale (the default chainsaw row carries the flag, so the
/// un-patched tables agree, `d_items.c:158`). Below the tier the vanilla
/// chainsaw check is byte-frozen.
pub fn mbf21_damage_nothrust() -> bool { is_mbf21() }

/// Whether `P_FireWeapon` suppresses the `P_NoiseAlert` when the ready
/// weapon carries `WPF_SILENT` (F3-C C3 T4b-ii; spec.md:161, dsda
/// `p_pspr.c:516`: `if (hexen || !(weaponinfo[..].flags & WPF_SILENT))
/// P_NoiseAlert(player->mo, player->mo)`). Note: the flag silences the
/// MONSTER-ALERT side effect, not the fire sound itself -- the sound
/// dispatch stays with the atkstate's own action frames in both trees.
/// Below the tier the unconditional alert is byte-frozen (no default row
/// carries `WPF_SILENT`, so the un-patched tier agrees with vanilla).
pub fn mbf21_fire_silent() -> bool { is_mbf21() }

/// Whether `A_WeaponReady`'s held-attack refire gate reads the ready
/// weapon's `WPF_NOAUTOFIRE` flag instead of the hardcoded
/// rocket-launcher/BFG pair (F3-C C3 T4b-ii; spec.md:162, dsda
/// `p_pspr.c:614-618`: `!player->attackdown || !(weaponinfo[..].flags &
/// WPF_NOAUTOFIRE)` opens the fire arm; a refused refire leaves
/// `attackdown` set, so the weapon fires only on a fresh press). The
/// default rows put the flag on exactly the vanilla pair (`d_items.c:119,
/// :145`), so the un-patched tier agrees with vanilla; below the tier the
/// hardcoded pair is byte-frozen.
pub fn mbf21_weapon_ready_noautofire() -> bool { is_mbf21() }

/// Whether `P_NewChaseDir`'s `monster_backing` arm reads the deh
/// melee-range columns and the ready weapon's `WPF_FLEEMELEE` flag in
/// place of the MBF-hardcoded `MELEERANGE` constants and fist/saw pair
/// (F3-C C3 T4b-ii; spec.md:163, dsda `p_enemy.c:757-772`:
/// `dist < target->info->meleerange*2` / `dist <
/// target->player->mo->info->meleerange*3 && weaponinfo[..].flags &
/// WPF_FLEEMELEE` -- our `MOBJ_EXT` side table is what dsda's
/// `info->meleerange` fields hold, defaults `MELEERANGE`). Below the tier
/// the landed MBF shape (`mbf p_enemy.c:676-686`) is byte-frozen.
pub fn mbf21_chase_flee_melee() -> bool { is_mbf21() }

/// Whether the SHARED player-aim spots aim through the friend-masked
/// cone ladders (F3-C C3 T4b-ii + T8c I2). Both spots gate on this
/// query, through DIFFERENT helpers -- the shapes below are NOT the
/// same ladder:
///
/// - `P_BulletSlope` (`p_pspr.c:1019-1026`) calls
///   `dsda_PlayerAimBad(mo, mo->angle, &aim, mbf_features ? MF_FRIEND :
///   0)` -- ONE shared spot feeding the whole native fire path,
///   `:1060, :1081, :1103, :1142`, and the weapon pointer, `:1295`; the
///   retry is `while (target_mask && (target_mask = 0, !linetarget))`,
///   the `dsda_PlayerAimBad` do-while, `dsda/aim.c:102-121` -- a helper
///   with NO reset arm, which is why dsda's own commit `962cf9719`
///   moved `P_BulletSlope` onto it. In this tree the spot routes
///   through `p_pspr::mbf21::attacks::bullet_slope_masked_mbf21`, the
///   reset-arm-free `dsda_PlayerAimBad` shape.
/// - `P_SpawnPlayerMissile` (`p_mobj.c:2945`) calls
///   `dsda_PlayerAim(source, source->angle, &aim, mbf_features ?
///   MF_FRIEND : 0)` -- the masked ladder WITH the reset arm and the
///   killough 8/2/98 mask-free second pass (`dsda/aim.c:85`), which the
///   tree's spawn primitive now runs instead of its inline unmasked
///   3-arg `P_AimLineAttack` ladder -- through the shared
///   [`crate::doom::p_map::player_aim_masked`] (`dsda_PlayerAim`,
///   `dsda/aim.c:52-87`); this is the only spot on that helper.
///
/// Note: dsda gates both masks at `mbf_features` (MBF's own killough
/// arm); this tree adopts them at mbf21 -- the landed lower tiers stay
/// byte-frozen (the MBF-tier adoption is F2-M4's ledger, not this one).
/// With mask 0 the shared helper runs exactly one unmasked pass, so the
/// spawn spot's lower-tier shape is byte-identical to the inline ladder
/// it replaced. No RNG: the ladders draw nothing, so the adoption is
/// byte-neutral wherever no friendly thing stands in the aim cone.
pub fn mbf21_masked_fire_aim() -> bool { is_mbf21() }

/// Whether `A_Punch` / `A_Saw` read the player mobj's deh melee-range
/// column and aim through the friend-masked two-probe pair (F3-C C3
/// T4b-ii; dsda `p_pspr.c:827` / `:868`:
/// `range = (mbf21 ? player->mo->info->meleerange : MELEERANGE)` -- the
/// RANGE read is mbf21-gated in dsda itself (`spec.md:146-147`: "adjusting
/// the player mobj's melee range will adjust the range of A_Punch and
/// A_Saw") -- plus the killough 8/2/98 pair `:829-833` / `:870-874`:
/// `if (!mbf_features || (slope = P_AimLineAttack(.., MF_FRIEND),
/// !linetarget)) slope = P_AimLineAttack(.., 0)`. Note: dsda gates the
/// MASK at `mbf_features` (mbf p_pspr.c A_Punch, `demo_version < 203`);
/// this tree adopts both arms at mbf21 per the [`mbf21_masked_fire_aim`]
/// ruling. Below the tier the vanilla single unmasked probe at the
/// `MELEERANGE` constants is byte-frozen.
pub fn mbf21_player_melee_aim() -> bool { is_mbf21() }

/// Whether an ammo pickup's weapon auto-switch decision rides the mbf21
/// flag/aps ladder instead of the hardcoded vanilla one (F3-C C3 T4b-i;
/// spec.md:181-188, dsda `p_inter.c:191-192`:
/// `if (mbf21) return P_GiveAmmoAutoSwitch(player, ammo, oldammo);` --
/// the loop reads `WPF_AUTOSWITCHFROM` / `WPF_NOAUTOSWITCHTO` and the
/// candidate's `ammopershot` sufficiency, `p_inter.c:134-160`). Below
/// the tier the vanilla zero-then-ladder arm is byte-frozen.
pub fn mbf21_pickup_autoswitch() -> bool { is_mbf21() }

/// Whether `check_position` re-raises the traversal counter between its
/// things sweep and its lines sweep (F3-C C3 T7a, the RIP gate;
/// developer_spec.md:623-625, dsda `p_map.c:1338-1343`:
/// `if (mbf21) { validcount++; }`). The re-raised counter keeps a
/// nested line-stamping traversal reached from the things pass (the
/// ripper impact chains) from making the lines sweep dedup-skip lines
/// it stamped ("Prevents edge cases where lines aren't checked when
/// they should be", dsda's comment). Vanilla/Boom/Mbf keep the single
/// top-of-function bump -- their byte-frozen stamp protocol -- and the
/// gate follows the reference exactly: the spec-pinned 5ebd1c78 form of
/// the increment was UNCONDITIONAL (the "// heretic - this must be
/// incremented before iterating over the lines" comment at p_map.c:915,
/// the `validcount++` at :916, anchor L916-L920) and dsda later gated
/// it on `mbf21`, so ours needs no deviation ruling.
pub fn mbf21_extra_validcount() -> bool { is_mbf21() }

/// Whether `P_CheckMissileRange`'s distance ladder reads the per-thing
/// mbf21 attack-shape flags in place of the hardcoded boss-type arms
/// (F3-C C3-T5; spec.md:112-121, dsda `p_enemy.c:254-271`:
/// `flags2 & MF2_SHORTMRANGE` -> the 14*64 missile cutoff,
/// `MF2_LONGMELEE` -> the 196 melee-preference floor,
/// `MF2_RANGEHALF` -> the halved distance, `MF2_HIGHERMPROB` -> the
/// 160 cap). The dsda consumer is UNGATED (it has only the one flag
/// ladder, and its per-type flag defaults reproduce the vanilla ladder
/// at every complevel); this tree freezes the landed vanilla type
/// ladder below the tier instead, so deh-authored flags lie dormant
/// there -- the recorded T4b-ii gate-drift posture (the F2-M4 ledger).
pub fn mbf21_missile_range_flags() -> bool { is_mbf21() }

/// Whether `P_CheckMeleeRange` takes its range from the attacker's deh
/// melee-range column instead of the `MELEERANGE` constant (F3-C C3-T5;
/// spec.md:144-147, dsda `p_enemy.c:180`: `range =
/// actor->info->meleerange`). Below the tier the constant is
/// byte-frozen (the same gate-drift posture; dsda's read is ungated).
pub fn mbf21_melee_range_column() -> bool { is_mbf21() }

/// Whether `A_Look` / `A_Scream` route their see/death screams through
/// the void (full-volume) speaker when the actor's per-thing `flags2`
/// carries `MF2_BOSS` or `MF2_FULLVOLSOUNDS` in place of the hardcoded
/// Cyberdemon/Mastermind type pair (F3-C C3-T5; spec.md:118/:131, dsda
/// `p_enemy.c:1197-1209` / `:2435-2440`: `if (actor->flags2 &
/// (MF2_BOSS | MF2_FULLVOLSOUNDS)) S_StartVoidSound(sound);` --
/// dsda's `S_StartVoidSound` is `S_StartSound(NULL, sfx_id)`,
/// `s_sound.c:465-468`). Below the tier the type pair is byte-frozen
/// (gate drift as above; the seeded defaults keep the pair's own
/// screams at full volume at the tier).
pub fn mbf21_full_volume_sounds() -> bool { is_mbf21() }

/// Whether `P_DamageMobj`'s retaliation gate reads the per-thing
/// `MF2_DMGIGNORED` (the damager is ignored) and `MF2_NOTHRESHOLD`
/// (no targeting threshold) flags in place of the MBF-hardcoded
/// archvile type arms (F3-C C3-T5; spec.md:113/:119, dsda
/// `p_inter.c:1789-1790`: `!(source->flags2 & MF2_DMGIGNORED) &&
/// (!target->threshold || target->flags2 & MF2_NOTHRESHOLD)`). Below
/// the tier the landed MBF `MT_VILE` arms are byte-frozen (the seeded
/// Vile flags2 reproduces them at the tier).
pub fn mbf21_damage_target_flags() -> bool { is_mbf21() }

/// Whether things sharing a non-default deh infighting-group column
/// refuse to retarget after taking damage (`P_InfightingImmune`, dsda
/// `p_inter.c:1216-1220`; spec.md:64-68). The columns are inert
/// without a patch (every vanilla row is `IG_DEFAULT`); below the tier
/// the refusal arm is gated off entirely (gate drift as above).
pub fn mbf21_infighting_groups() -> bool { is_mbf21() }

/// Whether missiles check the deh projectile-group columns before
/// damaging a blocking thing (`P_ProjectileImmune`, dsda
/// `p_map.c:686-703`; spec.md:69-74), replacing the vanilla
/// same-species/knight-bruiser type ladder (which the seeded
/// `PG_BARON` pair reproduces). Below the tier the type ladder is
/// byte-frozen.
pub fn mbf21_projectile_groups() -> bool { is_mbf21() }

/// Whether the VANILLA radius-attack pit (barrel/rocket explosions)
/// applies the splash-group immunity and the flags2 immunity ladder
/// (`P_SplashImmune` + `MF2_NORADIUSDMG | MF2_BOSS` vs
/// `MF2_FORCERADIUSDMG`, dsda `p_map.c:2833` / `:2849-2862`) -- the
/// T3d mbf21 `A_RadiusDamage` pit already carries both, but dsda runs
/// ONE pit for every splash source, so the vanilla explosion path
/// generalizes at the tier too. Below the tier the vanilla
/// Cyberdemon/Mastermind type check is byte-frozen.
pub fn mbf21_radius_flags() -> bool { is_mbf21() }

/// Whether `A_BossDeath` gates its episode/map special-line dispatch on
/// the seven boss `flags2` rows in place of the hardcoded boss types
/// (F3-C C3-T5, adjudication 7; spec.md:118-129, dsda
/// `p_enemy.c:2636-2744`). Below the tier the landed
/// `check_boss_end` type matrix and the FATSO/BABY commercial gate are
/// byte-frozen.
pub fn mbf21_boss_death_flags() -> bool { is_mbf21() }

/// Whether `P_ZMovement` applies the `MF2_LOGRAV` low-gravity arm --
/// an eighth of normal gravity -- ahead of the vanilla free-fall branch
/// (F3-C C3-T5; spec.md:111, dsda `p_mobj.c:1065-1071`). The dsda arm
/// is UNGATED (no vanilla doom type seeds the bit, so it is inert
/// without a deh author or an `A_AddFlags` body); this tree gates it at
/// the tier like its sibling flag arms (gate drift as above).
pub fn mbf21_low_gravity() -> bool { is_mbf21() }

/// Whether missiles carrying the per-thing `MF2_RIP` flag rip through
/// their victims instead of exploding: the pass-through damage roll,
/// the blood/rip-sound pair and the `numspechit` reset (F3-C C3-T5;
/// spec.md:130/:133-135, dsda `p_map.c:1081-1105`). The draw class is
/// dsda's dedicated `pr_mbf21`. Below the tier the vanilla
/// damage-and-explode path is byte-frozen.
pub fn mbf21_ripper_projectiles() -> bool { is_mbf21() }

/// Whether `G_SetFastMonsters` runs the mbf21 column shape: the
/// `altspeed` swap over every type with a `Fast speed` column (dsda
/// `g_game.c:2911-2919`) and the `STATEF_SKILL5FAST` tics sweep with
/// killough's `tics != 1` guard (`:2920-2929`), in place of the
/// hardcoded S_SARG range and the 20/15/10/10 speed triple (which the
/// seeded columns reproduce). Below the tier the hardcoded shape is
/// byte-frozen.
pub fn mbf21_fast_parms_columns() -> bool { is_mbf21() }

/// Whether `P_DamageMobj`'s entry gate accepts non-shootable
/// `MF_BOUNCES` things (killough 8/31/98, dsda
/// `p_inter.c:1229-1230`: `!(target->flags & (MF_SHOOTABLE |
/// MF_BOUNCES))` refuses only non-shootable non-bouncers). The T3d
/// pits' entry join (`p_map.c:2826-2829`) selects bouncer victims;
/// without this widening the damage entry refused what the pit
/// selected (the divergence ledgered at T3d and routed to T7c,
/// resolved tier-gated by the C3-T5 fix round 1 review directive).
/// Below the tier the vanilla SHOOTABLE-only entry is byte-frozen.
pub fn mbf21_bouncer_damage() -> bool { is_mbf21() }

//* --- F3-C C3-T6: the map-feature queries + the four new gate-C wrappers --

/// Whether the generalized sector types are live: bit 12 (0x1000)
/// `DEATH_MASK` re-means the damage bits 5-6 and bit 13 (0x2000)
/// `KILL_MONSTERS_MASK` kills grounded monsters (F3-C C3-T6;
/// spec.md:5-21, dsda `p_spec.h:93-94` masks, `p_spec.c:2788-2814`
/// the player damage arm, `:3006-3030` `P_MobjInCompatibleSector`).
/// dsda's arms are gated on its `mbf21` global exactly like this.
/// Below the tier the vanilla damage ladder (with its unknown-special
/// `I_Error`) is byte-frozen.
pub fn mbf21_sector_specials() -> bool { is_mbf21() }

/// Whether the mbf21 linedef flags are live: bit 12 (0x1000)
/// `ML_BLOCKLANDMONSTERS` blocks non-float monsters and bit 13
/// (0x2000) `ML_BLOCKPLAYERS` blocks players (F3-C C3-T6;
/// spec.md:23-26, dsda `doomdata.h:177-178`, `p_map.c:611` /
/// `:632`). dsda's checks are gated on its `mbf21` global. Below the
/// tier the vanilla line checks are byte-frozen.
pub fn mbf21_line_flags() -> bool { is_mbf21() }

/// Whether the tagged side scrollers (line specials 1024/1025/1026)
/// spawn at map setup (F3-C C3-T6; spec.md:32-54, dsda
/// `p_spec.c:3809-3827`). dsda's case arm sits inside
/// `P_SpawnCompatibleScroller`, whose caller chain is doom-format
/// ungated; this tree gates the whole arm at the tier because the
/// vanilla/F3-B setup has no scroller surface at all (the specials are
/// unreachable numbers below 21 -- the gate-drift posture is
/// observably identical: a 1024-carrying WAD at a lower tier hits
/// neither tree's spawn path).
pub fn mbf21_tag_scrollers() -> bool { is_mbf21() }

/// comp_ledgeblock (28): ledges block ground enemies --
/// `ledgeblock = comp[comp_ledgeblock] && !(mbf21 && thing->intflags
/// & MIF_SCROLLING)` in dsda's own latch shape (`p_map.c:1607-1608`;
/// `developer_spec.md:493-509` table row, default 1 at mbf21). The
/// comp byte is mbf21-scoped in dsda (`G_Compatibility`'s levels
/// table gives the flag fix=boom/opt=mbf21, `g_game.c:2698-2699`: at
/// every level below mbf21 the level default forces it 0), so the
/// wrapper is tier-gated at mbf21 -- an MBF (203) demo byte at
/// comp[28] cannot arm it, exactly like the reference. The consumer
/// is `p_map/move.rs`'s `try_move_dropoff` ledge clip.
pub fn ledge_blocking() -> bool { is_mbf21() && mbf_comp(28) }

/// comp_stairs (16) CLEAR at the mbf21 tier (F3-C C3-T7c3): dsda's
/// outer stair cursor is left untouched (`p_floor.c:933-958` -- the
/// `if (comp[comp_stairs])` re-positioning block is skipped), so the
/// outer tag search resumes from the stair builder's OWN start sector
/// -- Boom's fixed cursor (`boom p_floor.c:803` `secnum = osecnum`,
/// which MBF 2.03 keeps for the cleared byte too, `mbf p_floor.c:805-808`)
/// -- instead of from the stair tip. With the bit SET (an explicit
/// override of the default-0 byte; the mbf21 default row carries it 0
/// -- dsda `default_latest_options` seeds `.comp_stairs = 0`,
/// `dsda/options.c:134`) dsda re-positions
/// to resume ABOVE the tip -- the vanilla trash this tree's cursor
/// already carries unconditionally (the T7b `secnum = newsecnum`
/// restore) -- so the set side needs no arm and this query is its
/// complement. mbf21-scoped like [`ledge_blocking`]: below the tier the
/// outer shape is byte-frozen (Vanilla trashes forever, `vendor/
/// doomgeneric/p_floor.c:528`; the MBF/Boom restore shapes are the
/// tiers' own ledgered business, recorded in the T8a audit row 3).
/// The consumer is `p_floor/events.rs`'s `EV_BuildStairs` tail.
pub fn mbf21_stair_outer_restore() -> bool { is_mbf21() && !mbf_comp(COMP_STAIRS) }

/// comp_friendlyspawn (29): `A_Spawn`'s new thing inherits the
/// source's friend flag when the comp bit is SET (`mbf_features &&
/// comp[comp_friendlyspawn]`, dsda `p_enemy.c:3103-3108`;
/// `developer_spec.md:493-509` table row, default 1 at mbf21 =
/// vanilla-ish inheritance; PR dsda-doom#34). THE MBF21 SPEC DOC AND
/// THIS TREE'S F3C WORKING SPEC 2.1 INVERT THE POLARITY ("off ->
/// inherits") -- the reference code is unambiguous: ON inherits, OFF
/// keeps the spawnee's default friend flag. The wrapper is
/// mbf21-gated like its siblings (dsda's levels table: fix=
/// prboom_1/opt=mbf21, `g_game.c:2700-2701`). DEFERRED CONSUMER: the
/// `A_Spawn` body does not exist on this tree -- the MBF-era BEX
/// pointer lane was deferred wholesale at F2-M4 (annex 3.7) and the
/// T8a audit's census keeps it outside the C3 work list, so there is
/// no friend-inheritance site to gate yet; the deh name table has no
/// "Spawn" mnemonic either, so no patch can even assign the pointer
/// (the window is provably unreachable-in-effects). The gate lands
/// WITH the A_Spawn body (T8b follow-up); documented window + soak
/// note: an mbf21 demo whose patch assigns A_Spawn already desyncs at
/// the deh layer regardless of this flag.
pub fn friendly_spawn() -> bool { is_mbf21() && mbf_comp(29) }

/// comp_voodooscroller (30): voodoo dolls on slow scrollers stop dead
/// under the friction tail when the comp bit is SET (`comp[comp_
/// voodooscroller] || !(mo->intflags & MIF_SCROLLING)` inside the
/// doll arm, dsda `p_mobj.c:590`; `developer_spec.md:493-509` row,
/// default 0 at mbf21 = the fix). DEFERRED CONSUMER (adjudication 6
/// shape): dsda's site is the voodoo-doll half of the XY friction
/// tail -- `player->mo != mo` -- and this tree has NO voodoo dolls
/// (`players[].mo` is the only player mobj, the F2-M4/F3-B documented
/// shape), so there is no divergence point to gate; inventing one is
/// prohibited. The whole arm is provably unreachable here; when the
/// voodoo-doll surface ever lands, the gate rides this query.
/// Documented desync window + soak-curation note: an mbf21 demo with
/// a voodoo doll resting on a slow scroller (comp byte 30 = 1 after
/// the old-demo backfill, dsda options.c:457-464) would replay the
/// doll stopped here; no such mapset may enter the soak
/// manifest until the doll surface exists.
pub fn voodoo_scroller_bug() -> bool { is_mbf21() && mbf_comp(30) }

/// comp_reservedlineflag (31): a line carrying the 0x0800 reserved
/// bit clears the extended flags at line setup (`flags &= 0x01ff`,
/// dsda `p_setup.c:1907-1916` `P_TranslateCompatibleLineFlags`:
/// `filter = (*flags & ML_RESERVED && comp[comp_reservedlineflag]) ?
/// ML_VANILLA : ML_MBF21`; `developer_spec.md:493-509` row, default 1
/// at mbf21). The comp byte is mbf21-scoped like its siblings (fix=
/// mbf21/opt=mbf21, `g_game.c:2704-2705`). The consumer is
/// `p_setup/loaders.rs`'s line loader. Note the reference's
/// non-mbf21 arm (`flags &= ML_BOOM` unconditionally, 0x0400+ always
/// stripped) has no consumers for those bits below mbf21 on this
/// tree, so keeping the lower-tier loader verbatim is observably
/// identical through the engine; the mbf21 arm is exact. Deviation
/// record: dsda's mbf21 filter masks unconditionally and its else-side
/// is `ML_MBF21 = 0x3fff` (`doomdata.h:182`), so lines without 0x0800
/// carrying bits >= 0x4000 are stripped by dsda but kept verbatim here
/// -- observably identical today (zero consumers), recorded as the
/// deviation.
pub fn reserved_line_flag() -> bool { is_mbf21() && mbf_comp(31) }

//* --- F3-C C3-T7c: the T8a "fixes since mbf" engine-fix arms (audit rows 2, 5, 6) ---

/// Whether `EV_VerticalDoor`'s repeatable-door reversal block gates on the
/// occupying thinker's identity (the T8a audit row 2; developer_spec.md
/// :584-586 -- the row's "T_VerticalDoor mistake" title is a misnomer, the
/// cited fix is the `EV_VerticalDoor` reversal gate; dsda `p_doors.c:699-733`:
/// `compatibility_level < prboom_4_compatibility || door->thinker.function ==
/// T_VerticalDoor` wraps the whole block and the `direction` read itself is
/// `door->thinker.function == T_VerticalDoor && door->direction == -1`). On
/// this tree's single-`specialdata` model the mapping is: `T_VerticalDoor` ->
/// the reversal toggle; a ceiling/crusher-class thinker -> dsda's occupied
/// non-door `ceilingdata` (return 0, no action); a plat/floor-class thinker
/// -> dsda's NULL `ceilingdata` (fall through to the spawner). Below the
/// tier the vanilla aliased read/corrupt shape is byte-frozen.
pub fn mbf21_vertical_door_identity() -> bool { is_mbf21() }

/// Whether `A_CheckReload` drops the weapon to its down state when
/// `P_CheckAmmo` reports insufficient ammo (the T8a audit row 5;
/// developer_spec.md:593-595, dsda `p_pspr.c:666-677`: `if (!P_CheckAmmo(player)
/// && compatibility_level >= prboom_4_compatibility) { boom_weapon_state_injection
/// = true; P_SetPsprite(player, ps_weapon, weaponinfo[..].downstate); }`).
/// The reference gate is exactly mbf21 on this tree's tier set: dsda's
/// complevel enum orders `boom_202` / `mbf` BELOW `prboom_4`
/// (`doomtype.h:123-135`), so `>= prboom_4` is false at Boom and MBF --
/// both anchors there are the bare pre-fix `P_CheckAmmo(player);`
/// (`reference/boom/src/p_pspr.c:375-378`,
/// `reference/mbf/src/p_pspr.c:390-393`) -- and true only at prboom_4+,
/// whose sole member in our tier set is Mbf21. The mbf21-only gate is
/// the reference-exact observable, not a drift posture. The
/// `boom_weapon_state_injection` latch lands with the arm for the future
/// record-side consumer (the `G_BuildTiccmd` autoswitch path, audit row 14).
pub fn mbf21_checkreload_downstate() -> bool { is_mbf21() }

/// Whether the sight side-of-divline classifier's `dy == 0` on-line probe
/// compares the point's `y` coordinate against `node.y` instead of the
/// vanilla source typo `x` (the T8a audit row 6; developer_spec.md:596-598,
/// dsda `p_sight.c:441-451`: `(compatibility_level < prboom_4_compatibility
/// ? x : y) == node->y`). Below the tier the `x == node.y` quirk is
/// byte-frozen -- the classifier sits on the LOS path of every tier.
pub fn mbf21_divline_side_y_test() -> bool { is_mbf21() }

//* --- F3-C C3-T7c-2: the T8a "fixes since mbf" engine-fix arms (audit rows 7, 8, 9) ---

/// Whether `P_InterceptVector` computes the intercept fraction through the
/// prboom_4-era 64-bit intermediate instead of the vanilla 8-bit pre-shift
/// `FixedMul`/`FixedDiv` form (the T8a audit row 7; developer_spec.md
/// :599-601, dsda `p_maputl.c:178-190`:
///
/// ```c
/// int64_t den = (int64_t)v1->dy * v2->dx - (int64_t)v1->dx * v2->dy;
/// den >>= 16;
/// if (!den) return 0;
/// return (fixed_t)(((int64_t)(v1->x - v2->x) * v1->dy
///                   - (int64_t)(v1->y - v2->y) * v1->dx) / den);
/// ```
///
/// -- only the PRODUCTS widen to 64 bits; the coordinate differences
/// subtract in 32-bit first, and the final `/` is C's truncating i64
/// division with no `FixedDiv` saturation). The reference gate is
/// `compatibility_level < prboom_4_compatibility -> P_InterceptVector2`,
/// and that predicate is TRUE at Boom and MBF on the doomtype.h enum
/// ordering (:113-139: boom_202 and mbf both sort below prboom_4) --
/// dsda runs the 8-bit pre-shift form at both landed tiers, so the i64
/// form's observable on this tree's tier set is EXACTLY mbf21-only. No
/// gate drift, and none recordable: arming the i64 form at Boom/Mbf
/// would itself desync. Retraction (fix round 1): this doc previously
/// recorded a "gate-drift posture (the checkreload precedent)" -- the
/// real checkreload precedent is the RETRACTION of that claim form
/// (5a1fbf9): the mbf21-only arm IS the reference-exact observable.
pub fn mbf21_intercept_i64() -> bool { is_mbf21() }

/// Whether the WALK generalized ladder dispatches the `GenCrusher` class
/// (the T8a audit row 8; developer_spec.md:602-604, dsda commit
/// `76776f72` "Fix gen crusher walkover in mbf21", `p_spec.c:1709-1719`:
/// `else if (mbf21 && (unsigned)line->special >= GenCrusherBase)` -- the
/// `StairMonster` monster gate and the tag-0 reject mirror the stairs arm,
/// then `EV_DoGenCrusher`). The gate IS `mbf21 &&` in dsda -- no drift:
/// Boom simply forgot the arm ("This was completely forgotten in BOOM,
/// disabling all generalized walk-over crusher types!", haleyjd), so the
/// landed `return false` fall-through to the classic dispatch IS the tier
/// behavior below and stays byte-frozen.
pub fn mbf21_gen_crusher_walkover() -> bool { is_mbf21() }

/// Whether `P_BlockLinesIterator` consults the load-time
/// `P_VerifyBlockMap` verdict (`skip_blstart`) instead of skipping the
/// leading blocklist `0` unconditionally (the T8a audit row 9;
/// developer_spec.md:605-607, dsda commit `c31040e0` "Fix btsx e2 map 20",
/// `p_maputl.c:520`: `if ((!demo_compatibility && !mbf21) || (mbf21 &&
/// skipblstart)) list++;`). The consult reduces to dsda's predicate at
/// every one of our tiers: Vanilla (`demo_compatibility`) never skips,
/// Boom/Mbf skip unconditionally, and mbf21 skips only when EVERY block
/// list starts with a `0` entry -- on maps like btsx e2 map 20 a list
/// legitimately begins with the real linedef 0's index and the leading 0
/// is a linedef that must be iterated, not a delimiter.
pub fn mbf21_blockmap_skipblstart() -> bool { is_mbf21() }

#[cfg(test)]
mod tests
{
    use super::*;
    use super::super::complevel::{live_complevel, set_live_complevel, Complevel};
    use super::super::features::{Feature, ALL};
    use super::super::demo::{
        clear_boom_demo_state, latch_boom_demo_state, latch_mbf_demo_state, MbfDemoState, MbfKnobs,
    };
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
                ("slide_round_guard", slide_round_guard),
                ("floor_clamp", floor_clamp),
                ("stair_crush_init", stair_crush_init),
                ("sector_active", sector_active),
                ("check_ammo_no_switch", check_ammo_no_switch),
                ("fast_parms", fast_parms),
                ("finale", finale),
                // F3-B item 8: the friction engine (the runtime gates are
                // data-keyed, this is the capability itself).
                ("boom_friction", boom_friction),
                // F3-B item 1b: the generalized line-special dispatch.
                ("generalized_specials", generalized_specials),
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
        // The gate-C queries (F2-M4-T3): keyed to the Mbf tier AND the
        // demo-latched knobs / comp bits. Never live at Vanilla/Boom,
        // whatever the Boom byte says -- the layering split keeps the
        // Boom byte and the MBF state mutually unreachable.
        let gate_c: &[(&str, QueryFn)] =
            &[
                ("dogs_allowed", dogs_allowed),
                ("dog_jumping", dog_jumping),
                ("monsters_back_out", monsters_back_out),
                ("avoid_hazards", avoid_hazards),
                ("monsters_obey_friction", monsters_obey_friction),
                ("help_friends", help_friends),
                ("monkeys", monkeys),
                ("telefrag_bosses", telefrag_bosses),
                ("controlled_dropoffs", controlled_dropoffs),
                ("things_fall_off_ledges", things_fall_off_ledges),
                ("monster_pursuit", monster_pursuit),
                ("monsters_stay_on_lifts", monsters_stay_on_lifts),
                ("mbf_door_stuck", mbf_door_stuck),
                ("mbf_engine_fixes", mbf_engine_fixes),
            ];

        // Vanilla: every query answers false.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        for (name, q) in plain.iter().chain(gate_b.iter())
        {
            assert!(!q(), "{name} must be false at Vanilla");
        }
        for (name, q) in gate_c.iter()
        {
            assert!(!q(), "{name} must be false at Vanilla");
        }
        assert_eq!(friend_distance(), 0, "friend_distance at Vanilla");
        assert_eq!(infighting_style(), InfightStyle::Vanilla, "no knob below MBF");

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

        // Gate-C at Boom (either byte): the MBF capabilities are not in
        // the Boom profile, so every knob/comp query stays false and the
        // infighting policy stays the knob-less vanilla arm.
        for (name, q) in gate_c.iter()
        {
            assert!(!q(), "{name} must be false at Boom");
        }
        assert_eq!(friend_distance(), 0, "friend_distance at Boom");
        assert_eq!(infighting_style(), InfightStyle::Vanilla, "no knob below MBF");

        // Every T3 capability is represented by exactly one query above
        // (F3-B: slide_round_guard joined the plain set, 21 -> 22; item 8:
        // boom_friction joined it, 22 -> 23; item 1b: generalized_specials
        // joined it, 23 -> 24).
        assert_eq!(plain.len() + gate_b.len(), 24);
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
                        // F3-B: `slide_round_guard` is in the plain list
                        // above (the T5-ledgered slide delta landed).
                        | Feature::BoomSlideRound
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
                        // F3-B item 8: the friction engine; `boom_friction`
                        // is in the plain list above (live at Boom+Mbf,
                        // false at Vanilla).
                        | Feature::BoomFriction
                        // F3-B item 1b: `generalized_specials` is in the
                        // plain list above (the p_genlin dispatch is live
                        // at Boom+Mbf, dead at Vanilla).
                        | Feature::GeneralizedSpecials
                        // MbfRngClasses: enabled at Mbf (F2-M4-T2); its
                        // query is `mbf_rng_classes`, exercised by the
                        // m_random prefix/switch pins rather than this
                        // Vanilla/Boom matrix.
                        | Feature::MbfRngClasses
                        // The F2-M4-T3 set: the gate-C families above key
                        // on these four; their Mbf-column behavior is
                        // pinned by `mbf_gate_c_queries_follow_the_latch`
                        // below (this matrix's phases are Vanilla/Boom).
                        | Feature::MbfCompVector
                        | Feature::MbfDogs
                        | Feature::MbfDogJump
                        | Feature::MbfAiOptions
                        // F2-M4-T4: the friend/enemy infrastructure. Its
                        // query `mbf_friends` is live only in the Mbf
                        // column (the capability is in the Mbf profile
                        // row), exercised by the module's own tests plus
                        // the goldens (the friend lifecycle must be a
                        // no-op at Vanilla/Boom).
                        | Feature::MbfFriends
                        // F2-M4-T5: the unconditional engine fixes and
                        // the door-stuck coin. `mbf_engine_fixes` is
                        // live only in the Mbf column; `door_stuck` is
                        // tier-dispatched (in the gate-B list above,
                        // Boom-byte keyed below Mbf, comp-doorstuck
                        // keyed at Mbf -- pinned by
                        // `mbf_gate_c_queries_follow_the_latch`).
                        | Feature::MbfEngineFixes
                        | Feature::MbfDoorStuck
                        // F3-C C3-T7c3: the MBF-era deh codepointer
                        // family. Its query `mbf_deh_codepointers` is
                        // live only in the Mbf/Mbf21 columns (dsda's
                        // lxdoom gate), exercised by the A_Mushroom
                        // body tests rather than this Vanilla/Boom
                        // matrix.
                        | Feature::MbfDehCodepointers
                        // The translucency table capability (dsda's
                        // `deh_changeCompTranslucency` tier) and the
                        // non-solid mover pass-through tail
                        // (`boom p_map.c:468-469`); their queries live in
                        // the translucency module and the pit tail, pinned
                        // there.
                        | Feature::BoomTranslucency
                        | Feature::BoomNonSolidMoverPassThrough
                        // The 11-07 campaign rows: the soul-bounce
                        // placement (`soul_bounce_fixed`) and the
                        // reentrant prboom sight (`prboom_sight`), pinned
                        // by `tracer_anchor_and_boom_capability_rows_
                        // follow_tier` in this module.
                        | Feature::BoomSoulFix
                        | Feature::BoomPrBoomSight
                ),
                "unhandled capability {cap:?}"
            );
        }

        // Restore the session defaults.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }

    /// The gate-C latch roundtrip at the Mbf tier (F2-M4-T3): the
    /// demo-load latch drives every query -- assert-AFTER-set, the
    /// campaign's parallel-order-robust shape -- the comp bits flip
    /// their per-bit queries in the reference direction (comp=1
    /// restores the vanilla arm), and the shared playback-end clear
    /// leaves no trace: a following Boom demo (byte 0) gets every
    /// gate-B query live and every gate-C query dead.
    #[test]
    fn mbf_gate_c_queries_follow_the_latch()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        //* MBF demo load: knobs exercised both directions (infighting
        //* 0 = the suppressed arm, friction 1 = live), comp bits split
        //* between flipped (telefrag/dropoff/falloff) and MBF-default
        //* (pursuit/staylift zero = the new arms).
        set_live_complevel(Complevel::Mbf);
        let mut comp = [0u8; 32];
        comp[COMP_TELEFRAG] = 1;
        comp[COMP_DROPOFF] = 1;
        comp[COMP_FALLOFF] = 1;
        latch_mbf_demo_state(MbfDemoState
        {
            knobs: MbfKnobs
            {
                monster_infighting: 0,
                dogs: 2,
                distfriend: 0x1234,
                monster_backing: 1,
                monster_avoid_hazards: 1,
                monster_friction: 1,
                help_friends: 1,
                dog_jumping: 1,
                monkeys: 1,
            },
            comp,
        });

        assert_eq!(infighting_style(), InfightStyle::Suppressed, "knob 0 at Mbf");
        assert!(dogs_allowed());
        assert!(dog_jumping());
        assert!(monsters_back_out());
        assert!(avoid_hazards());
        assert!(monsters_obey_friction());
        assert!(help_friends());
        assert!(monkeys());
        assert_eq!(friend_distance(), 0x1234);
        assert!(!telefrag_bosses(), "comp_telefrag = 1 restores the vanilla arm");
        assert!(!controlled_dropoffs(), "comp_dropoff = 1 restores the vanilla arm");
        assert!(!things_fall_off_ledges(), "comp_falloff = 1 restores the vanilla arm");
        assert!(monster_pursuit(), "comp_pursuit = 0 is the MBF arm");
        assert!(monsters_stay_on_lifts(), "comp_staylift = 0 is the MBF arm");

        //* The T4 review F1 dispatch: the three rewired gate-B rows are
        //* comp-keyed EXCLUSIVELY at Mbf (gate_b never decides there --
        //* the MBF codec latches bug-compat false). comp set = the
        //* vanilla arm (false), the all-zero default row = the fix arm
        //* (true) -- checked against this latch (bits clear) and the
        //* re-latch below (bits set). The second latch also flips the
        //* gate-C bits back to confirm the per-bit follow.
        assert!(vile_ghost_fix(), "comp_vile = 0 keeps the restore arm");
        assert!(pain_skulls(), "comp_pain = 0 skips the census");
        assert!(skull_wall(), "comp_skull = 0 keeps the spawn checks");
        let mut comp = [0u8; 32];
        comp[COMP_VILE] = 1;
        comp[COMP_PAIN] = 1;
        comp[COMP_SKULL] = 1;
        latch_mbf_demo_state(MbfDemoState
        {
            knobs: MbfKnobs
            {
                monster_infighting: 0,
                dogs: 2,
                distfriend: 0x1234,
                monster_backing: 1,
                monster_avoid_hazards: 1,
                monster_friction: 1,
                help_friends: 1,
                dog_jumping: 1,
                monkeys: 1,
            },
            comp,
        });
        assert!(!vile_ghost_fix(), "comp_vile = 1 restores the vanilla probe");
        assert!(!pain_skulls(), "comp_pain = 1 runs the census");
        assert!(!skull_wall(), "comp_skull = 1 falls back to the vanilla spawn");
        latch_mbf_demo_state(MbfDemoState::default());
        assert!(
            vile_ghost_fix() && pain_skulls() && skull_wall(),
            "the all-zero default row restores the fix arms"
        );
        assert!(door_stuck(), "comp_doorstuck = 0 runs the pr_opendoor coin");
        assert!(mbf_door_stuck(), "the Mbf coin gate follows the tier");
        assert!(mbf_engine_fixes(), "the engine fixes follow the tier");

        //* comp_doorstuck = 1 restores the bare-`good` vanilla answer
        //* (no draw) -- `door_stuck` answers false, which the tail
        //* reads as the short-circuit.
        let mut comp = [0u8; 32];
        comp[COMP_DOORSTUCK] = 1;
        latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp });
        assert!(!door_stuck(), "comp_doorstuck = 1 restores the bare-good answer");
        assert!(mbf_door_stuck(), "the coin gate is tier-keyed, not comp-keyed");

        //* And below the Mbf tier the dispatch falls back to gate_b: a
        //* Boom demo, byte 1, keeps the three queries false (the
        //* vanilla arm) -- `MbfCompVector`'s absence picks the Boom arm
        //* regardless of what `mbf_comp` would answer.
        clear_boom_demo_state();
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(true, Default::default());
        assert!(!vile_ghost_fix() && !pain_skulls() && !skull_wall(), "gate_b decides below Mbf");

        //* Playback end (the shared clear point) + a following Boom
        //* demo, byte 0: the Boom byte reaches only the gate-B queries;
        //* no MBF knob or comp bit survives the clear (report R2).
        clear_boom_demo_state();
        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        assert_eq!(infighting_style(), InfightStyle::Vanilla, "no knob at Boom");
        for (name, q) in [
            ("dogs_allowed", dogs_allowed as fn() -> bool),
            ("dog_jumping", dog_jumping),
            ("monsters_back_out", monsters_back_out),
            ("avoid_hazards", avoid_hazards),
            ("monsters_obey_friction", monsters_obey_friction),
            ("help_friends", help_friends),
            ("monkeys", monkeys),
            ("telefrag_bosses", telefrag_bosses),
            ("controlled_dropoffs", controlled_dropoffs),
            ("things_fall_off_ledges", things_fall_off_ledges),
            ("monster_pursuit", monster_pursuit),
            ("monsters_stay_on_lifts", monsters_stay_on_lifts),
        ]
        {
            assert!(!q(), "{name} must be dead at Boom after an MBF demo");
        }
        assert_eq!(friend_distance(), 0);

        //* Mbf tier with the latch cleared (the recording-side shape,
        //* T6's default row): the neutral knobs answer dsda's
        //* `!mbf_features` forcing and the all-zero comp row answers
        //* every MBF-default arm (report §3.2 -- all comp = 0).
        set_live_complevel(Complevel::Mbf);
        clear_boom_demo_state();
        assert_eq!(infighting_style(), InfightStyle::Vanilla, "neutral forcing = infighting 1");
        assert_eq!(friend_distance(), 0);
        assert!(telefrag_bosses());
        assert!(controlled_dropoffs());
        assert!(things_fall_off_ledges());
        assert!(monster_pursuit());
        assert!(monsters_stay_on_lifts());

        // Restore the session defaults.
        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }

    /// The A_Tracer gate anchor (`boom p_enemy.c:858`, `mbf p_enemy.c:1420`):
    /// Vanilla anchors the `& 3` phase on the raw `gametic`, Boom on the
    /// map-relative `levelstarttic`, MBF on killough's `basetic`. The
    /// luall-1917 tic-9106 desync was our vanilla-only anchor leaking
    /// into the Boom tier. Also pins the two Boom-family RNG-capability
    /// queries the anchor reads (`BoomRng`, `MbfRngClasses`) and the
    /// BoomSoulFix / BoomPrBoomSight capability rows per tier.
    #[test]
    fn tracer_anchor_and_boom_capability_rows_follow_tier()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe
        {
            levelstarttic = 777;
            basetic = 555;
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert_eq!(tracer_gate_anchor(), 0, "vanilla anchors on the raw gametic");
        assert!(!boom_rng(), "vanilla has no Boom RNG");
        assert!(!soul_bounce_fixed(), "vanilla keeps the gameversion-gated bounce");
        assert!(!prboom_sight(), "vanilla keeps the BSP sight walk");

        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        assert_eq!(
            tracer_gate_anchor(),
            777,
            "boom anchors on levelstarttic"
        );
        assert!(boom_rng());
        assert!(soul_bounce_fixed(), "boom carries the pre-zero bounce");
        assert!(prboom_sight(), "boom runs the reentrant prboom sight");

        set_live_complevel(Complevel::Mbf);
        latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp: [0u8; 32] });
        assert_eq!(tracer_gate_anchor(), 555, "mbf anchors on basetic");
        assert!(soul_bounce_fixed(), "mbf inherits the pre-zero bounce");
        assert!(prboom_sight(), "mbf runs the reentrant prboom sight");

        set_live_complevel(Complevel::Mbf21);
        assert!(prboom_sight(), "mbf21 runs the reentrant prboom sight");

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        unsafe
        {
            levelstarttic = 0;
            basetic = 0;
        }
    }

    /// The `is_friend` bit-30 alias gate (the luall-1917 tic-28946 fix):
    /// this port's i32 `flags` shares MF_TRANSLUCENT's bit with MF_FRIEND
    /// (dsda holds the MBF bits at 64-bit positions 32-34). Below the Mbf
    /// tier no spawn path sets FRIEND, so the aliased bit must read as
    /// NOT-friend -- an exploded plasma ball carries exactly
    /// NOBLOCKMAP|TRANSLUCENT (0x40000010) after `P_ExplodeMissile` clears
    /// the missile bit. At the Mbf tier the bit reads as-is, so the same
    /// word flips to friend.
    #[test]
    fn is_friend_alias_gates_translucent_below_mbf()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        const TRANSLUCENT_ALONE: c_int = crate::doom::compat::translucency::MF_TRANSLUCENT;
        const FRIEND: c_int = crate::doom::info::MF_FRIEND;

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
        assert!(!is_friend(FRIEND), "vanilla: even the raw FRIEND bit is dead");
        assert!(
            !is_friend(TRANSLUCENT_ALONE),
            "vanilla: a translucent thing never reads as friend"
        );

        set_live_complevel(Complevel::Boom);
        latch_boom_demo_state(false, Default::default());
        assert!(
            !is_friend(TRANSLUCENT_ALONE),
            "boom: the exploded-plasma word (TRANSLUCENT) reads non-friend"
        );
        assert!(
            !is_friend(FRIEND),
            "boom: the aliased bit must not leak a friend upward either"
        );

        set_live_complevel(Complevel::Mbf);
        latch_mbf_demo_state(MbfDemoState { knobs: MbfKnobs::default(), comp: [0u8; 32] });
        assert!(is_friend(FRIEND), "mbf: the friend bit reads as-is");
        //* At the Mbf tier bit 30 IS MF_FRIEND (the MBF 2.03 layout this
        //* port's i32 words follow); MBF itself has no TRANSLUCENT flag,
        //* so the alias has no second meaning there and the raw read is
        //* the correct one.

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}

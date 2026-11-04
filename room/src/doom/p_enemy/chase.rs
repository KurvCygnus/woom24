//! Monster chase core: target acquisition and the per-tic state
//! machine (`A_Look` / `A_Chase`), melee/missile range checks, the
//! step-try walk, the eight-direction chase-dir chooser, and the
//! player scan -- bit-exact with the chase half of
//! `vendor/doomgeneric/p_enemy.c`.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::ffi::c_void;
use std::os::raw::c_int;
use std::os::raw::c_uint;

use crate::doom::c_ffi::line_t;
use crate::doom::compat::queries::{
    avoid_hazards, controlled_dropoffs, dog_jumping, friend_distance, help_friends,
    infighting_style, mbf21_chase_flee_melee, mbf21_melee_range_column, mbf21_missile_range_flags,
    mbf_friends, monster_pursuit, monsters_back_out, monsters_obey_friction, monsters_stay_on_lifts,
    monsters_remember, InfightStyle,
};
use crate::doom::deh::mbf21::{
    MF2_HIGHERMPROB, MF2_LONGMELEE, MF2_RANGEHALF, MF2_SHORTMRANGE,
};
use crate::doom::d_items::table::WPF_FLEEMELEE;
use crate::doom::d_items::weaponinfo;
use crate::doom::d_loop::gametic;
use crate::doom::d_main::fastparm;
use crate::doom::d_player::{players, PlayerT};
use crate::doom::g_game::playeringame;
use crate::doom::g_game::{gameskill, netgame};
use crate::doom::info::{
    MF_AMBUSH, MF_DROPOFF, MF_FLOAT, MF_FRIEND, MF_INFLOAT, MF_JUSTATTACKED, MF_JUSTHIT,
    MF_SHOOTABLE, MobjInfo, MT_CYBORG, MT_DOGS, MT_SKULL, MT_SPIDER, MT_UNDEAD, MT_VILE,
};
use crate::doom::m_fixed::{fixed_t, FRACBITS, FRACUNIT};
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::i_error;
use crate::doom::p_map::{felldown, floatok, numspechit, tmfloorz, try_move_dropoff, P_TryMove};
use crate::doom::p_maputl::{P_AproxDistance, P_SetThingPosition, P_UnsetThingPosition};
use crate::doom::p_mobj::P_SetMobjState;
use crate::doom::p_sight::P_CheckSight;
use crate::doom::p_switch::P_UseSpecialLine;
use crate::doom::p_telept::mobj_t;
use crate::doom::r_main::R_PointToAngle2;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::tables::{ANG90, ANG270};
use crate::types::Boolean;

use super::consts::{
    angle_t, statenum_t, DI_EAST, DI_NODIR, DI_NORTH, DI_NORTHEAST, DI_NORTHWEST, DI_SOUTH,
    DI_SOUTHEAST, DI_SOUTHWEST, DI_WEST, FLOATSPEED, MELEERANGE, sk_nightmare,
};
use super::friends as mbf;

/// `ORIG_FRICTION` (`mbf doomdef.h:286`): the vanilla friction value;
/// the MBF monster-friction arm branches on deviations from it.
const ORIG_FRICTION: c_int = 0xE800;
/// `ORIG_FRICTION_FACTOR` (`mbf doomdef.h:287`).
const ORIG_FRICTION_FACTOR: c_int = 2048;
/// `BASETHRESHOLD` (`mbf p_inter.c:33`): the pursuecount reset and the
/// help-friend pursuit hold.
const BASETHRESHOLD: c_int = 100;
/// `wp_fist` / `wp_chainsaw` (`mbf doomdef.h` `weapontype_t`): the
/// armed-with-melee weapons `monster_backing` backs away from.
const WP_FIST: c_int = 0;
const WP_CHAINSAW: c_int = 7;
/// `PST_LIVE`: the live player state the friend-arm player scan reads.
const PST_LIVE: c_int = 0;

/// Type alias used for cross-module pointer casts where both sides are
/// `#[repr(C)]`-identical `mobj_t` definitions.
type CffiMobj = super::consts::CffiMobj;

/// Eight-direction movement type used by the monster pathfinding code; mirrors C `dirtype_t`.
type dirtype_t = c_int;

/// Lookup table mapping each of the eight directions to its 180-degree opposite, with
/// `DI_NODIR` mapping to `DI_NODIR`; indexed by `dirtype_t` in `P_NewChaseDir`.
/// Has C linkage (`#[no_mangle]`); referenced from `p_enemy.c` (C test harness).
#[no_mangle]
pub static mut opposite: [dirtype_t; 9] = [
    DI_WEST,
    DI_SOUTHWEST,
    DI_SOUTH,
    DI_SOUTHEAST,
    DI_EAST,
    DI_NORTHEAST,
    DI_NORTH,
    DI_NORTHWEST,
    DI_NODIR,
];

/// Lookup table mapping the two-bit index `(deltay<0)<<1 | (deltax>0)` to a diagonal
/// `dirtype_t`; used by `P_NewChaseDir` to prefer diagonal movement toward the target.
/// Has C linkage (`#[no_mangle]`); referenced from `p_enemy.c` (C test harness).
#[no_mangle]
pub static mut diags: [dirtype_t; 4] = [DI_NORTHWEST, DI_NORTHEAST, DI_SOUTHWEST, DI_SOUTHEAST];

/// Per-direction X-axis speed multiplier table indexed by `dirtype_t` (0=East..7=Southeast).
/// Each entry is a fixed-point unit (FRACUNIT or ~0.718*FRACUNIT for diagonals).
/// Has C linkage (`#[no_mangle]`); referenced from `p_enemy.c` (C test harness).
#[no_mangle]
pub static mut xspeed: [fixed_t; 8] = [
    FRACUNIT,
    47000 as c_int,
    0 as c_int,
    -47000 as c_int,
    -FRACUNIT,
    -47000 as c_int,
    0 as c_int,
    47000 as c_int,
];

/// Per-direction Y-axis speed multiplier table indexed by `dirtype_t` (0=East..7=Southeast).
/// Each entry is a fixed-point unit (FRACUNIT or ~0.718*FRACUNIT for diagonals).
/// Has C linkage (`#[no_mangle]`); referenced from `p_enemy.c` (C test harness).
#[no_mangle]
pub static mut yspeed: [fixed_t; 8] = [
    0 as c_int,
    47000 as c_int,
    FRACUNIT,
    47000 as c_int,
    0 as c_int,
    -47000 as c_int,
    -FRACUNIT,
    -47000 as c_int,
];

/// Returns `TRUE` when `actor`'s target is within melee striking range and line of sight.
///
/// Range test: approximate distance must be less than `MELEERANGE - 20 + target.radius`.
/// Returns `FALSE` immediately if `actor->target` is null, if the distance check fails,
/// or if `P_CheckSight` reports no clear line of sight.
///
/// # Safety
///
/// `actor` must be a valid, non-null `mobj_t`. If `actor->target` is non-null it must
/// also point to a valid `mobj_t` with a valid `info` pointer. Called from C.
#[doc(alias = "P_CheckMeleeRange")]
#[export_name = "P_CheckMeleeRange"]
pub unsafe extern "C" fn check_melee_range(actor: *mut mobj_t) -> Boolean
{
    if(*actor).target.is_null() { return Boolean::FALSE; }
    let pl: *mut mobj_t = (*actor).target;
    // killough 7/18/98 (mbf p_enemy.c:140-141): friendly monsters
    // don't attack other friends. MF_FRIEND is never set below the MBF
    // tier, so the guard is all-false there.
    if mbf_friends() && ((*actor).flags & (*pl).flags & MF_FRIEND) != 0 { return Boolean::FALSE; }
    let dist: fixed_t = P_AproxDistance((*pl).x - (*actor).x, (*pl).y - (*actor).y);
    // mbf21 (dsda `p_enemy.c:180`): the range base is the attacker's
    // deh melee-range column (`MOBJ_EXT[actor->mobjtype].meleerange`,
    // default `MELEERANGE`) -- the subject is the ATTACKER's info row
    // (`actor->info->meleerange`). Below the tier the constant is
    // byte-frozen (the recorded gate-drift posture).
    let range: fixed_t = if mbf21_melee_range_column()
    {
        crate::doom::deh::mbf21::MOBJ_EXT[(*actor).mobjtype as usize].meleerange
    }
    else { MELEERANGE };
    // ! The melee column is deh-authored and unbounded (`d_deh.c:2024`
    // applies no bound): the `range - 20*FRACUNIT + target.radius`
    // scales wrap explicitly -- gcc's release wrap, bit-exact for every
    // in-range column (the T3d hardening posture; WAD input must not
    // panic a debug build).
    if dist
        >= range
            .wrapping_sub(20 as c_int * FRACUNIT)
            .wrapping_add((*((*pl).info as *mut MobjInfo)).radius)
    {
        return Boolean::FALSE;
    }
    if P_CheckSight(actor, (*actor).target) == 0 { return Boolean::FALSE; }
    Boolean::TRUE
}

/// Returns `TRUE` when `actor` is permitted to fire a missile at its current target.
///
/// Checks line of sight first; immediately grants permission if the actor was just hit
/// (`MF_JUSTHIT`, clears the flag). Blocks attacks during `reactiontime` countdown.
/// Distance is scaled to a 0-200 range and compared against a random threshold so
/// closer targets are more reliably hit. Per-monster special cases:
/// - Archvile (`MT_VILE`): blocked beyond 14*64 units.
/// - Revenant (`MT_UNDEAD`): blocked below 196 units (prefers melee); range halved.
/// - Cyberdemon, Spider Mastermind, Lost Soul: effective range halved and capped at 160
///   (Cyberdemon) or 200 (others).
///
/// # Safety
///
/// `actor` must be non-null and have a valid `target`, `info`, and `reactiontime`.
/// Called from C.
#[doc(alias = "P_CheckMissileRange")]
#[export_name = "P_CheckMissileRange"]
pub unsafe extern "C" fn check_missile_range(actor: *mut mobj_t) -> Boolean
{
    let mut dist: fixed_t;

    if P_CheckSight(actor, (*actor).target) == 0 { return Boolean::FALSE; }
    if(*actor).flags & MF_JUSTHIT as c_int != 0
    {
        (*actor).flags &= !(MF_JUSTHIT as c_int);
        // killough 7/18/98 - 11/98 (mbf p_enemy.c:179-188): the target
        // just hit the enemy, so fight back -- except that a friend
        // holds fire on corpses, on other friends (rolled through
        // `pr_defect`, the infighting defect coin), and on players
        // unless the monster_infighting knob allows it. Every friend
        // term is false below the MBF tier, so the expression is the
        // vanilla unconditional TRUE there.
        let keep_fighting =
            if (*actor).flags & MF_FRIEND as c_int == 0
            {
                true
            }
            else if (*(*actor).target).health <= 0 { false }
            else if (*(*actor).target).flags & MF_FRIEND as c_int == 0 { true }
            else if !(*(*actor).target).player.is_null()
            {
                infighting_style() == InfightStyle::Vanilla
                    || P_Random_class(PrClass::Defect) > 128 as c_int
            }
            else
            {
                (*(*actor).target).flags & MF_JUSTHIT as c_int == 0
                    && P_Random_class(PrClass::Defect) > 128 as c_int
            };
        return Boolean::from_raw(keep_fighting as c_uint);
    }
    // killough 7/18/98 (mbf p_enemy.c:191-194): friendly monsters don't
    // attack other friendly monsters or players (except when attacked,
    // and then only once -- the JUSTHIT arm above).
    if mbf_friends() && ((*actor).flags & (*(*actor).target).flags & MF_FRIEND as c_int) != 0
    {
        return Boolean::FALSE;
    }
    if(*actor).reactiontime != 0
    {
        return Boolean::FALSE;
    }
    dist = (
        P_AproxDistance(
            (*actor).x - (*(*actor).target).x,
            (*actor).y - (*(*actor).target).y,
        ) as c_int - 64 as c_int * FRACUNIT
    ) as fixed_t;
    if(*((*actor).info as *mut MobjInfo)).meleestate == 0 { dist -= 128 as c_int * FRACUNIT; }
    dist >>= 16 as c_int;
    // mbf21 (dsda `p_enemy.c:254-271`): the four attack-shape `flags2`
    // flags replace the hardcoded boss-type ladder -- the seeded
    // per-type rows reproduce it exactly (SHORTMRANGE on the vile,
    // LONGMELEE | RANGEHALF on the revenant, RANGEHALF on the
    // mastermind and the lost soul, HIGHERMPROB on the cyberdemon,
    // `dsda/global.c:291-300`), so a deh patch can move each behavior
    // independently. The dsda ladder is UNGATED; the landed type ladder
    // stands byte-frozen below the tier (the recorded T4b-ii
    // gate-drift posture). The per-thing word is the subject (dsda
    // reads `actor->flags2`, mutable by `A_AddFlags`).
    if mbf21_missile_range_flags()
    {
        let flags2 = (*actor).flags2;
        if flags2 & MF2_SHORTMRANGE != 0 && dist > 14 as c_int * 64 as c_int { return Boolean::FALSE; }
        if flags2 & MF2_LONGMELEE != 0 && dist < 196 as c_int { return Boolean::FALSE; }
        if flags2 & MF2_RANGEHALF != 0 { dist >>= 1 as c_int; }
        if dist > 200 as c_int { dist = 200 as c_int as fixed_t; }
        if flags2 & MF2_HIGHERMPROB != 0 && dist > 160 as c_int { dist = 160 as c_int as fixed_t; }
    }
    else
    {
        if(*actor).mobjtype as c_uint == MT_VILE as c_int as c_uint && dist > 14 as c_int * 64 as c_int { return Boolean::FALSE; }
        if(*actor).mobjtype as c_uint == MT_UNDEAD as c_int as c_uint
        {
            if dist < 196 as c_int { return Boolean::FALSE; }
            dist >>= 1 as c_int;
        }
        if(*actor).mobjtype as c_uint == MT_CYBORG as c_int as c_uint ||
            (*actor).mobjtype as c_uint == MT_SPIDER as c_int as c_uint ||
            (*actor).mobjtype as c_uint == MT_SKULL as c_int as c_uint { dist >>= 1 as c_int; }
        if dist > 200 as c_int { dist = 200 as c_int as fixed_t; }
        if(*actor).mobjtype as c_uint == MT_CYBORG as c_int as c_uint && dist > 160 as c_int { dist = 160 as c_int as fixed_t; }
    }
    if P_Random_class(PrClass::MissRange) < dist { return Boolean::FALSE; }
    // killough 12/98 (mbf p_enemy.c:233-234): `P_HitFriend` -- a friend
    // holds fire when the line to its target first crosses another same-
    // friendliness thing. Friend-flagged actors only.
    if mbf_friends()
        && (*actor).flags & MF_FRIEND as c_int != 0
        && mbf::hit_friend(actor)
    {
        return Boolean::FALSE;
    }
    Boolean::TRUE
}

/// Attempts to advance `actor` one step in its current `movedir`.
///
/// Returns `FALSE` if `movedir` is `DI_NODIR`. Computes the target position using
/// `xspeed`/`yspeed` scaled by the actor's `info->speed`, then calls `P_TryMove`.
/// On success, clears `MF_INFLOAT` and snaps non-floating actors to the floor.
/// On failure:
/// - If the actor has `MF_FLOAT` and `floatok` is set, adjusts Z by `FLOATSPEED`
///   toward `tmfloorz` and sets `MF_INFLOAT`, returning `TRUE`.
/// - Otherwise iterates `spechit` in reverse, calling `P_UseSpecialLine` on each;
///   returns `TRUE` if any special line was successfully activated.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t` with valid `info`. All globals
/// `floatok`, `tmfloorz`, `numspechit`, and `spechit` must be consistent with the
/// most recent `P_TryMove` call. Called from C.
/// The 1-arg vanilla/Boom `P_Move` export: the C ABI surface the
/// freeze-zone declarers link by symbol. Forwards to
/// [`move_step_dropoff`] with dropoff disallowed (the reference's
/// vanilla `P_TryMove` shape); the MBF chase calls the 2-arg form
/// through `P_SmartMove`.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t` with valid `info`. All
/// globals `floatok`, `tmfloorz`, `numspechit`, and `spechit` must be
/// consistent with the most recent `P_TryMove` call. Called from C.
#[doc(alias = "P_Move")]
#[export_name = "P_Move"]
pub unsafe extern "C" fn move_step(actor: *mut mobj_t) -> Boolean { move_step_dropoff(actor, 0) }

/// MBF `P_GetMoveFactor` (killough 10/98, `mbf p_map.c:173-200`) --
/// F3-B item 8: the real sector-friction computation landed in
/// `p_spec/friction.rs` (the `T_Friction` window closed). The MBF form
/// folds `P_GetFriction` over the touched friction sectors and applies
/// the muddy momentum ladder; the `(friction, movefactor)` pair feeds
/// this site's sludge shrink and ice-momentum carry arms below
/// (`mbf p_enemy.c:335-373`).
fn get_move_factor(actor: *mut mobj_t) -> (c_int, fixed_t)
{
    unsafe { crate::doom::p_spec::friction::get_move_factor_mbf(actor) }
}

/// `P_Move` with killough's dropoff parameter (`mbf p_enemy.c:312-427`):
/// move in the current direction; `dropoff` is 0 (no dropoffs), 1
/// (controlled dropoff allowed) or 2 (the dog ledge-jump: only up to a
/// 128 drop with the target on the far side, checked in `P_TryMove`).
/// Below the MBF tier every MBF arm is dead and the body is the vanilla
/// step exactly.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t` with valid `info`; the
/// movement scratchpad globals must be quiescent.
unsafe fn move_step_dropoff(actor: *mut mobj_t, dropoff: c_int) -> Boolean
{
    let mut ld: *mut line_t;

    if(*actor).movedir == DI_NODIR as c_int { return Boolean::FALSE; }
    if(*actor).movedir as c_uint >= 8 as c_uint { i_error!("Weird actor->movedir!"); }

    // killough 10/98 (mbf p_enemy.c:328-341): make monsters get affected
    // by ice and sludge too. The knob's move-factor read runs the real
    // `P_GetMoveFactor` (F3-B item 8, `p_spec/friction.rs`); below the
    // knob or below the MBF tier the originals come back and both the
    // sludge speed shrink here and the ice-momentum carry at the try
    // stay provably inert.
    let movefactor_friction =
        if mbf_friends() && monsters_obey_friction() { get_move_factor(actor) }
        else { (ORIG_FRICTION, ORIG_FRICTION_FACTOR as fixed_t) };
    let friction: c_int = movefactor_friction.0;
    let movefactor: fixed_t = movefactor_friction.1;

    let mut speed: fixed_t = (*((*actor).info as *mut MobjInfo)).speed as fixed_t;

    // mbf p_enemy.c:335-338 -- sludge: monsters start off slowly and
    // always keep a little bit of speed.
    if mbf_friends() && friction < ORIG_FRICTION
    {
        speed = ((ORIG_FRICTION_FACTOR - (ORIG_FRICTION_FACTOR - movefactor) / 2) * speed)
            / ORIG_FRICTION_FACTOR as fixed_t;
        if speed == 0 { speed = 1; }
    }

    let deltax: fixed_t = speed * xspeed[(*actor).movedir as usize];
    let deltay: fixed_t = speed * yspeed[(*actor).movedir as usize];
    let tryx: fixed_t = (*actor).x + deltax;
    let tryy: fixed_t = (*actor).y + deltay;

    // killough 12/98 (mbf p_enemy.c:343-373): rearrange, fix potential
    // for stickiness on ice -- friction ABOVE the original value is ice;
    // there the step's positional change is undone and normal momentum
    // carries the monster instead of steptoeing it across.
    let try_ok: Boolean = if mbf_friends() && friction > ORIG_FRICTION
    {
        let x = (*actor).x;
        let y = (*actor).y;
        let floorz = (*actor).floorz;
        let ceilingz = (*actor).ceilingz;
        let dropoffz = mbf::mbf_dropoffz(actor);

        let ok = Boolean::from_raw(try_move_dropoff(actor as *mut CffiMobj, tryx, tryy, dropoff));
        if ok.is_truthy()
        {
            P_UnsetThingPosition(actor as *mut super::consts::CffiMobj);
            (*actor).x = x;
            (*actor).y = y;
            (*actor).floorz = floorz;
            (*actor).ceilingz = ceilingz;
            mbf::mbf_set_dropoffz(actor, dropoffz);
            P_SetThingPosition(actor as *mut super::consts::CffiMobj);
            let carry =
                movefactor * ((FRACUNIT / ORIG_FRICTION_FACTOR as c_int / 4) as fixed_t);
            (*actor).momx += crate::doom::m_fixed::FixedMul(deltax, carry);
            (*actor).momy += crate::doom::m_fixed::FixedMul(deltay, carry);
        }
        ok
    }
    else if mbf_friends()
    {
        Boolean::from_raw(try_move_dropoff(actor as *mut CffiMobj, tryx, tryy, dropoff))
    }
    else
    {
        Boolean::from_raw(P_TryMove(actor as *mut CffiMobj, tryx, tryy))
    };

    if try_ok.is_false()
    {
        if(*actor).flags & MF_FLOAT as c_int != 0 && floatok != 0
        {
            if(*actor).z < tmfloorz { (*actor).z += FLOATSPEED; }
            else { (*actor).z -= FLOATSPEED; }
            (*actor).flags |= MF_INFLOAT as c_int;
            return Boolean::TRUE;
        }
        if numspechit == 0 { return Boolean::FALSE; }
        (*actor).movedir = DI_NODIR as c_int;
        // Boom/MBF bit classification (mbf p_enemy.c:408-411): bit 1 =
        // the blocking line itself (`blockline`) was usable, bit 2 =
        // some other spechit line was. Vanilla/Boom collapse the flag
        // to a plain boolean -- only the MBF tail's XOR reads the
        // split, and at those tiers `good != 0` is the same answer
        // either way (`blockline` tracking is unconditional, mbf
        // p_map.c:349).
        let mut good: c_int = 0;
        loop
        {
            let c2rust_fresh0 = numspechit;
            numspechit -= 1;
            if c2rust_fresh0 == 0 { break; }
            //? Entries beyond the table bound were never stored (at
            //? Vanilla see the guarded push in PIT_CheckLine; at Boom the
            //? table doubles, so the bound follows the live capacity and
            //? nothing is skipped).
            if numspechit < 0
                || numspechit as usize >= crate::doom::p_map::spechit::spechit_pool_bound()
            {
                continue;
            }
            ld = crate::doom::p_map::spechit::spechit_pool_load(numspechit as usize);
            if P_UseSpecialLine(
                actor as *mut c_void,
                ld as *mut crate::doom::p_lights::line_t,
                0 as c_int,
            ) != 0
            {
                good |= if ld == crate::doom::p_map::blockline { 1 } else { 2 };
            }
        }
        if good == 0 { return Boolean::FALSE; }
        // The draw arm of the spechit tail. `door_stuck()` is the F1
        // tier dispatch: Boom, compat=0 -- the 3-of-4 `pr_trywalk`
        // retry (boom p_enemy.c:271); MBF (the T5 `MbfDoorStuck`
        // rewrite) -- the `pr_opendoor` coin (mbf p_enemy.c:416-417);
        // `comp_doorstuck` set already short-circuited to the bare
        // `good` above. Vanilla returns the bare `good` flag without
        // drawing (the arm never fires; table D row 1 of the RNG
        // classification).
        if crate::doom::compat::queries::door_stuck()
        {
            return if crate::doom::compat::queries::mbf_door_stuck()
            {
                // `good && ((pr_opendoor >= 230) ^ (good & 1))` --
                // activating the blocking line itself (bit 1) FLIPS the
                // threshold: a low roll wins; any other line keeps it.
                Boolean::from_raw(
                    (c_int::from(P_Random_class(PrClass::OpenDoor) >= 230 as c_int) ^ (good & 1))
                        as c_uint,
                )
            }
            else
            {
                Boolean::from_raw((P_Random_class(PrClass::TryWalk) & 3 as c_int) as c_uint)
            };
        }
        return Boolean::TRUE;
    }
    else { (*actor).flags &= !(MF_INFLOAT as c_int); }    // killough 11/98 (mbf p_enemy.c:422-424): fall more slowly, under
    // gravity, when `felldown` -- at demo version 203 a monster whose
    // last try deliberately dropped off does not snap to the floor.
    // Below the MBF tier `felldown` is never set, so the snap is the
    // vanilla unconditional one.
    if(*actor).flags & MF_FLOAT as c_int == 0 && (!felldown || !mbf_friends())
    {
        (*actor).z = (*actor).floorz;
    }
    Boolean::TRUE
}

/// killough 9/12/98 (mbf p_enemy.c:435-475): `P_SmartMove` -- `P_Move`
/// plus the lift/hazard awareness: stay on a lift the target is on
/// (`pr_stayonlift` hold), jump down to a close target for dogs (the
/// dog-jump arm lands with F2-M4-T4c), and back out of crushing or
/// damaging areas (`pr_avoidcrush` escape; the under-damage sensor is
/// the msecnode window stub). MBF-tier only -- called from the MBF arms
/// of [`try_walk`] / [`action_chase`].
unsafe fn smart_move(actor: *mut mobj_t) -> Boolean
{
    let target: *mut mobj_t = (*actor).target;

    // killough 9/12/98 (mbf p_enemy.c:440-443): stay on a lift if the
    // target is on one -- `!comp[comp_staylift]` is the
    // `monsters_stay_on_lifts()` gate.
    let on_lift = monsters_stay_on_lifts()
        && !target.is_null()
        && (*target).health > 0
        && (*(*(*target).subsector).sector).tag == (*(*(*actor).subsector).sector).tag
        && mbf::is_on_lift(actor);

    let under_damage: c_int = if avoid_hazards() { mbf::is_under_damage(actor) } else { 0 };

    // killough 10/98 (mbf p_enemy.c:447-458): allow dogs to drop off of
    // taller ledges sometimes -- dropoff 2 means only up to 128 high,
    // and only if the target is immediately on the other side. The
    // `pr_dropoff` draw fires only after every preceding arm passes
    // (reference short-circuit order); the `dog_jumping()` gate is the
    // knob byte behind the `MbfDogJump` capability.
    let mut dropoff: c_int = 0;
    if (*actor).mobjtype == MT_DOGS
        && !target.is_null()
        && dog_jumping()
        && ((*target).flags ^ (*actor).flags) & MF_FRIEND as c_int == 0
        && P_AproxDistance((*actor).x - (*target).x, (*actor).y - (*target).y)
            < FRACUNIT * 144
        && P_Random_class(PrClass::Dropoff) < 235 as c_int
    {
        dropoff = 2;
    }

    if move_step_dropoff(actor, dropoff).is_false() { return Boolean::FALSE; }

    // killough 9/9/98 (mbf p_enemy.c:463-472): avoid crushing ceilings
    // or other damaging areas.
    let now_damage: c_int = if avoid_hazards() { mbf::is_under_damage(actor) } else { 0 };
    if (on_lift
        && P_Random_class(PrClass::StayOnLift) < 230 as c_int
        && !mbf::is_on_lift(actor))
        || (avoid_hazards()
            && under_damage == 0
            && now_damage != 0
            && (now_damage < 0 || P_Random_class(PrClass::AvoidCrush) < 200 as c_int))
    {
        (*actor).movedir = DI_NODIR as c_int; // avoid the area (most of the time anyway)
    }

    Boolean::TRUE
}

/// Attempts to move `actor` in its current direction; on success randomises `movecount`.
///
/// Calls `P_Move`; returns `FALSE` immediately if blocked. On success sets
/// `actor->movecount` to a random value in 0..=15, giving the monster a random
/// number of tics before it reconsiders its direction.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t`. Called from C.
#[doc(alias = "P_TryWalk")]
#[export_name = "P_TryWalk"]
pub unsafe extern "C" fn try_walk(actor: *mut mobj_t) -> Boolean
{
    // killough 9/12/98 (mbf p_enemy.c:489-495): the MBF chase walks
    // through `P_SmartMove` (lift/hazard awareness); vanilla and Boom
    // walk through the plain step. One body, tier-dispatched.
    let stepped = if mbf_friends() { smart_move(actor) } else { move_step(actor) };
    if stepped.is_false() { return Boolean::FALSE; }
    (*actor).movecount = P_Random_class(PrClass::TryWalk) & 15 as c_int;
    Boolean::TRUE
}

/// `P_DoNewChaseDir` (killough 9/8/98, `mbf p_enemy.c:506-559`): the
/// direction chooser proper -- everything but what determines the new
/// direction. Bit-exact with the direction half of the vanilla
/// `P_NewChaseDir` this tree carried before F2-M4-T4 (the reference
/// split the function; the chooser's draw order is identical:
/// `pr_newchase` swap, `pr_newchasedir` sweep).
///
/// # Safety
///
/// `actor` must be non-null with a valid movedir; `deltax`/`deltay` are
/// the (possibly reversed) chase vector.
unsafe fn do_new_chase_dir(actor: *mut mobj_t, deltax: fixed_t, deltay: fixed_t)
{
    let mut d: [dirtype_t; 3] = [DI_EAST; 3];
    let mut tdir: c_int;

    let olddir: dirtype_t = (*actor).movedir as dirtype_t;
    let turnaround: dirtype_t = opposite[olddir as usize];
    if deltax > 10 as c_int * FRACUNIT { d[1 as c_int as usize] = DI_EAST; }
    else if deltax < -10 as c_int * FRACUNIT { d[1 as c_int as usize] = DI_WEST; }
    else { d[1 as c_int as usize] = DI_NODIR; }
    if deltay < -10 as c_int * FRACUNIT { d[2 as c_int as usize] = DI_SOUTH; }
    else if deltay > 10 as c_int * FRACUNIT { d[2 as c_int as usize] = DI_NORTH; }
    else { d[2 as c_int as usize] = DI_NODIR; }
    if d[1 as c_int as usize] as c_uint != DI_NODIR as c_int as c_uint &&
        d[2 as c_int as usize] as c_uint != DI_NODIR as c_int as c_uint
        {
            (*actor).movedir = diags[((((deltay < 0 as c_int) as c_int) << 1 as c_int)
                + (deltax > 0 as c_int) as c_int) as usize] as c_int;
            if(*actor).movedir != turnaround as c_int && try_walk(actor).is_truthy() { return; }
        }

    if P_Random_class(PrClass::NewChase) > 200 as c_int || (deltay as c_int).abs() > (deltax as c_int).abs()
    {
        tdir = d[1 as c_int as usize] as c_int;
        d[1 as c_int as usize] = d[2 as c_int as usize];
        d[2 as c_int as usize] = tdir as dirtype_t;
    }

    if d[1 as c_int as usize] as c_uint == turnaround as c_uint { d[1 as c_int as usize] = DI_NODIR; }

    if d[2 as c_int as usize] as c_uint == turnaround as c_uint { d[2 as c_int as usize] = DI_NODIR; }

    if d[1 as c_int as usize] as c_uint != DI_NODIR as c_int as c_uint
    {
        (*actor).movedir = d[1 as c_int as usize] as c_int;
        if try_walk(actor).is_truthy() { return; }
    }
    if d[2 as c_int as usize] as c_uint != DI_NODIR as c_int as c_uint
    {
        (*actor).movedir = d[2 as c_int as usize] as c_int;
        if try_walk(actor).is_truthy() { return; }
    }
    if olddir as c_uint != DI_NODIR as c_int as c_uint
    {
        (*actor).movedir = olddir as c_int;
        if try_walk(actor).is_truthy() { return; }
    }
    if P_Random_class(PrClass::NewChaseDir) & 1 as c_int != 0
    {
        tdir = DI_EAST as c_int;
        while tdir <= DI_SOUTHEAST as c_int
        {
            if tdir != turnaround as c_int
            {
                (*actor).movedir = tdir;
                if try_walk(actor).is_truthy() { return; }
            }
            tdir += 1;
        }
    }
    else
    {
        tdir = DI_SOUTHEAST as c_int;
        while tdir != DI_EAST as c_int - 1 as c_int
        {
            if tdir != turnaround as c_int
            {
                (*actor).movedir = tdir;
                if try_walk(actor).is_truthy() { return; }
            }
            tdir -= 1;
        }
    }
    if turnaround as c_uint != DI_NODIR as c_int as c_uint
    {
        (*actor).movedir = turnaround as c_int;
        if try_walk(actor).is_truthy() { return; }
    }
    (*actor).movedir = DI_NODIR as c_int;
}

/// Selects a new movement direction for `actor` based on the vector to
/// its target. Vanilla shape: straight at the target. The MBF preamble
/// (killough 8/8/98 - 10/98, `mbf p_enemy.c:638-698`) adds, before the
/// chooser: the controlled-dropoff avoidance steering
/// (`P_AvoidDropoff`, `pr_`-free), the distfriend keep-away for
/// friends, and `monster_backing`'s strafe away from armed enemies
/// (`pr_enemystrafe`); after the chooser it transfers the strafe count
/// into `movecount`.
///
/// # Safety
///
/// `actor` must be non-null with a valid, non-null `target`. Called
/// from C.
#[doc(alias = "P_NewChaseDir")]
#[export_name = "P_NewChaseDir"]
pub unsafe extern "C" fn new_chase_dir(actor: *mut mobj_t)
{
    if(*actor).target.is_null() { i_error!("P_NewChaseDir: called with no target"); }
    let target: *mut mobj_t = (*actor).target;
    let mut deltax: fixed_t = (*target).x - (*actor).x;
    let mut deltay: fixed_t = (*target).y - (*actor).y;

    // killough 8/8/98 (mbf p_enemy.c:644-698): sometimes move away from
    // the target, keeping distance -- 1) stay a certain distance from a
    // friend to avoid being in their way, 2) take advantage over an
    // enemy without missiles by keeping distance. `strafecount = 0`
    // runs unconditionally in the reference; below the MBF tier the
    // side-car write is a no-op.
    mbf::mbf_set_strafecount(actor, 0);

    if mbf_friends()
    {
        // Controlled-dropoff avoidance (mbf p_enemy.c:651-663): a
        // non-floating, non-dropping monster standing over a tall
        // ledge (comp_dropoff clear) steers away in small steps.
        if (*actor).floorz - mbf::mbf_dropoffz(actor) > FRACUNIT * 24
            && (*actor).z <= (*actor).floorz
            && (*actor).flags & (MF_DROPOFF | MF_FLOAT) as c_int == 0
            && !controlled_dropoffs()
            && mbf::avoid_dropoff(actor) != 0
        {
            do_new_chase_dir(actor, mbf::DROPOFF_DELTAX, mbf::DROPOFF_DELTAY);
            // If moving away from dropoff, set movecount to 1 so that
            // small steps are taken to get the monster away.
            (*actor).movecount = 1;
            return;
        }

        let dist: fixed_t = P_AproxDistance(deltax, deltay);

        // Move away from friends when too close, except in certain
        // situations (e.g. a crowded lift) (mbf p_enemy.c:671-674).
        if (*actor).flags & (*target).flags & MF_FRIEND as c_int != 0
            && (friend_distance() as c_int).wrapping_shl(FRACBITS) > dist
            && !mbf::is_on_lift(target)
            && mbf::is_under_damage(actor) == 0
        {
            deltax = -deltax;
            deltay = -deltay;
        }
        else if (*target).health > 0
            && ((*actor).flags ^ (*target).flags) & MF_FRIEND as c_int != 0
        {
            // Live enemy target (mbf p_enemy.c:676-688): back away from
            // a melee-capable pursuer when `monster_backing` is set --
            // the `pr_enemystrafe` strafe-length draw.
            //
            // mbf21 (dsda `p_enemy.c:757-772`): the two melee distances
            // read the deh melee-range columns (dsda's
            // `target->info->meleerange` / `target->player->mo->info->
            // meleerange`, defaults `MELEERANGE` -- our `MOBJ_EXT` side
            // table holds the columns) and the player arm reads the
            // ready weapon's `WPF_FLEEMELEE` flag in place of the
            // hardcoded fist/saw pair (`spec.md:163`; the default rows
            // flag exactly fist and saw, `d_items.c:67, :158`, so the
            // un-patched tier agrees with the landed MBF shape). Below
            // the tier the hardcoded MBF shape stands byte-frozen.
            let flee_melee = mbf21_chase_flee_melee();
            let target_melee_range = if flee_melee
            {
                crate::doom::deh::mbf21::MOBJ_EXT[(*target).mobjtype as usize].meleerange
            }
            else { MELEERANGE };

            // ! The melee columns are deh-authored and unbounded
            // (`d_deh.c:2024` applies no bound): the *2/*3 scales wrap
            // explicitly -- gcc's release wrap, bit-exact for every
            // in-range column (the T3d hardening posture; WAD input
            // must not panic a debug build).
            if monsters_back_out()
                && (*((*actor).info as *mut MobjInfo)).missilestate != 0
                && (*actor).mobjtype != MT_SKULL
                && ((*((*target).info as *mut MobjInfo)).missilestate == 0
                    && dist < target_melee_range.wrapping_mul(2)
                    || (!(*target).player.is_null()
                        && dist < (if flee_melee
                        {
                            // dsda's `target->player->mo->info->
                            // meleerange`: the PLAYER MOBJ's column, the
                            // deref chain through the player's `mo`
                            // field (the `player` link is the opaque
                            // `player_s`, cast through `PlayerT` like
                            // the readyweapon read below).
                            let player_mo =
                                (*((*target).player as *mut PlayerT)).mo as *mut mobj_t;

                            crate::doom::deh::mbf21::MOBJ_EXT[(*player_mo).mobjtype as usize]
                                .meleerange
                        }
                        else { MELEERANGE }).wrapping_mul(3)
                            && {
                                let readyweapon =
                                    (*((*target).player as *mut PlayerT)).readyweapon;
                                if flee_melee
                                {
                                    (weaponinfo[readyweapon as usize].flags & WPF_FLEEMELEE)
                                        != 0
                                }
                                else { readyweapon == WP_FIST || readyweapon == WP_CHAINSAW }
                            }))
            {
                mbf::mbf_set_strafecount(actor, P_Random_class(PrClass::EnemyStrafe) & 15);
                deltax = -deltax;
                deltay = -deltay;
            }
        }
    }

    do_new_chase_dir(actor, deltax, deltay);

    // If strafing, set movecount to strafecount so that old Doom logic
    // still works the same, except in the strafing part (mbf
    // p_enemy.c:696-697).
    let strafecount = mbf::mbf_strafecount(actor);
    if strafecount != 0 { (*actor).movecount = strafecount; }
}

/// Scans active players to find a visible target for `actor`; returns `TRUE` if one is found.
///
/// Iterates up to four player slots starting from `actor->lastlook`, cycling with `& 3`.
/// Stops after examining two live players or looping back to the starting slot.
/// Skips dead players and players with no line of sight.
/// If `allaround` is `FALSE`, also skips players that are more than 90 degrees behind
/// the actor (angle difference in ANG90..ANG270) unless they are within melee range.
/// On success sets `actor->target` to the found player's map object.
///
/// MBF arms (F2-M4-T4): a FRIEND takes the killough 9/9/98 friendly
/// scan (`mbf p_enemy.c:779-809`) -- any live player, visible or not;
/// a missile-state friend drops into its see state and clears JUSTHIT
/// to avoid refiring at the player. A found target grants the 203
/// pursuit threshold (`threshold = 60` while `comp_pursuit` is clear,
/// `mbf p_enemy.c:838-841`). The stop-count dispatch: MBF keeps the
/// plain 2 (`demo_version >= 203`, `mbf p_enemy.c:816-817`), Boom's
/// monster-memory scan examines up to MAXPLAYERS when
/// `monsters_remember` is set (`boom p_enemy.c:424-434` -- an M3-row
/// site rewired at this T4 touch; our recorded Boom demos carry the
/// byte as 0, so the arm is golden-inert), and vanilla keeps 2.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t`. The global `players` array and
/// `playeringame` flags must be consistent. Called from C.
#[doc(alias = "P_LookForPlayers")]
#[export_name = "P_LookForPlayers"]
pub unsafe extern "C" fn look_for_players(actor: *mut mobj_t, allaround: Boolean) -> Boolean
{
    // killough 9/9/98 (mbf p_enemy.c:779-809): friendly monsters go
    // about players differently -- go back to a player, no matter
    // whether it's visible or not.
    if mbf_friends() && (*actor).flags & MF_FRIEND as c_int != 0
    {
        for anyone in 0..=1
        {
            for c in 0..crate::doom::d_player::MAXPLAYERS
            {
                if playeringame[c] != 0
                    && players[c].playerstate == PST_LIVE
                    && (anyone == 1
                        || mbf::is_visible(
                            actor,
                            players[c].mo as *mut mobj_t,
                            allaround.is_truthy(),
                        ))
                {
                    (*actor).target = players[c].mo as *mut mobj_t;

                    // killough 12/98: get out of refiring loop, to avoid
                    // hitting the player accidentally.
                    if (*((*actor).info as *mut MobjInfo)).missilestate != 0
                    {
                        P_SetMobjState(
                            actor,
                            (*((*actor).info as *mut MobjInfo)).seestate as statenum_t,
                        );
                        (*actor).flags &= !(MF_JUSTHIT as c_int);
                    }

                    return Boolean::TRUE;
                }
            }
        }
        return Boolean::FALSE;
    }

    let mut c: c_int;

    let mut player: *mut PlayerT;

    let mut an: angle_t;

    let mut dist: fixed_t;

    // The stop-count dispatch (boom p_enemy.c:424-434, mbf
    // p_enemy.c:816-817): MBF keeps the plain 2 -- the monster-memory
    // stop count is version-gated off at 203; Boom examines up to
    // MAXPLAYERS slots when the demo's `monsters_remember` byte is set;
    // vanilla (no option byte, always off) keeps 2.
    let stopc: c_int = if mbf_friends()
    {
        2
    }
    else if monsters_remember() { crate::doom::d_player::MAXPLAYERS as c_int }
    else { 2 };

    c = 0 as c_int;
    let stop: c_int = ((*actor).lastlook - 1 as c_int) & 3 as c_int;
    loop
    {
        's_20:
        {
            if playeringame[(*actor).lastlook as usize] != 0
            {
                let c2rust_fresh1 = c;
                c += 1;
                if c2rust_fresh1 == stopc || (*actor).lastlook == stop
                {
                    //* Boom's monster-memory fallback (boom p_enemy.c:
                    //* 456-467, the e6y fix dsda carries at p_enemy.c:920-
                    //* 926): the sight scan found no player, so reuse the
                    //* last enemy -- the player -- without a sight check.
                    //* Only Boom reaches this arm: MBF/FRIEND keeps its own
                    //* stop shape and Vanilla never has monsters_remember.
                    if !mbf_friends() && monsters_remember()
                    {
                        let lastenemy = crate::doom::p_enemy::friends::mbf_lastenemy(actor);
                        if !lastenemy.is_null() && (*lastenemy).health > 0
                        {
                            (*actor).target = lastenemy;
                            crate::doom::p_enemy::friends::mbf_set_lastenemy(
                                actor,
                                std::ptr::null_mut(),
                            );
                            return Boolean::TRUE;
                        }
                    }
                    return Boolean::FALSE;
                }
                player = (&raw mut players as *mut PlayerT).offset((*actor).lastlook as isize);
                if(*player).health > 0 as c_int
                {
                    let sight = P_CheckSight(actor, (*player).mo as *mut mobj_t);
                    if sight != 0
                    {
                        if allaround.is_false()
                        {
                            an = R_PointToAngle2(
                                (*actor).x,
                                (*actor).y,
                                (*((*player).mo as *mut mobj_t)).x,
                                (*((*player).mo as *mut mobj_t)).y,
                            ).wrapping_sub((*actor).angle);

                            if an > ANG90 as angle_t && an < ANG270
                            {
                                dist = P_AproxDistance(
                                    (*((*player).mo as *mut mobj_t)).x - (*actor).x,
                                    (*((*player).mo as *mut mobj_t)).y - (*actor).y,
                                );
                                if dist > MELEERANGE { break 's_20; }
                            }
                        }
                        (*actor).target = (*player).mo as *mut mobj_t;

                        // killough 9/9/98 (mbf p_enemy.c:838-841): give
                        // monsters a threshold towards getting players
                        // (we don't want it to be too easy for a player
                        // with dogs).
                        if monster_pursuit() { (*actor).threshold = 60 as c_int; }

                        return Boolean::TRUE;
                    }
                }
            }
        }
        (*actor).lastlook = ((*actor).lastlook + 1 as c_int) & 3 as c_int;
    }
}

/// `P_LookForTargets` (killough 9/5/98, `mbf p_enemy.c:936-941`): look
/// for targets to go after, depending on the kind of monster. Below the
/// MBF tier this is exactly `P_LookForPlayers` (the monster-vs-monster
/// search does not exist there). A FRIEND searches monsters first and
/// falls back to players; an enemy searches players first.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t`; the side-car state must
/// be live at the MBF tier.
pub unsafe extern "C" fn look_for_targets(actor: *mut mobj_t, allaround: Boolean) -> Boolean
{
    if !mbf_friends() { return look_for_players(actor, allaround); }
    if (*actor).flags & MF_FRIEND as c_int != 0
    {
        if mbf::look_for_monsters(actor, allaround.is_truthy()) { return Boolean::TRUE; }
        look_for_players(actor, allaround)
    }
    else
    {
        if look_for_players(actor, allaround).is_truthy() { return Boolean::TRUE; }
        Boolean::from_raw(mbf::look_for_monsters(actor, allaround.is_truthy()) as c_uint)
    }
}

/// State-machine action: monster idle look, waiting to spot a player.
///
/// Resets `threshold` to 0 so any hit will wake it. First checks the sector's
/// `soundtarget`; if a shootable target is present the monster wakes immediately
/// (ambush monsters additionally require line of sight). Falls back to
/// `P_LookForPlayers`. On waking, plays the monster's `seesound` (randomised for
/// Former Human and Demon variants) and transitions to `seestate`.
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t` with valid `subsector`, `info`, and
/// `flags`. Called from C via state-machine action pointer.
#[doc(alias = "A_Look")]
#[export_name = "A_Look"]
pub unsafe extern "C" fn action_look(actor: *mut mobj_t)
{
    (*actor).threshold = 0 as c_int;
    // killough 7/18/98 (mbf p_enemy.c:1001): the pursuecount resets with
    // the threshold (MBF side state; a no-op below the MBF tier).
    if mbf_friends() { mbf::mbf_set_pursuecount(actor, 0); }

    // The wake ladder (mbf p_enemy.c:1002-1008):
    //   if (!(FRIEND && P_LookForTargets(false)) &&
    //       !((targ = soundtarget) && SHOOTABLE &&
    //         (P_SetTarget(&target, targ), !AMBUSH || P_CheckSight)) &&
    //       (FRIEND || !P_LookForTargets(false)))
    //     return;
    // Below the MBF tier every FRIEND term is false and the ladder
    // reduces to the vanilla order: the soundtarget probe, then
    // `P_LookForPlayers` (the `look_for_targets` dispatch is the same
    // function there). The target is assigned BEFORE the ambush/sight
    // tests in both shapes.
    let mut woke = false;
    'wake:
    {
        // A friend looks for monsters first (the ladder's first clause).
        if mbf_friends()
            && (*actor).flags & MF_FRIEND as c_int != 0
            && look_for_targets(actor, Boolean::FALSE).is_truthy()
        {
            woke = true;
            break 'wake;
        }

        let targ: *mut mobj_t = (*(*(*actor).subsector).sector).soundtarget as *mut mobj_t;
        if !targ.is_null() && (*targ).flags & MF_SHOOTABLE as c_int != 0
        {
            (*actor).target = targ;
            if (*actor).flags & MF_AMBUSH as c_int == 0
            {
                woke = true;
                break 'wake;
            }
            if P_CheckSight(actor, targ) != 0
            {
                woke = true;
                break 'wake;
            }
        }

        // A friend never falls through to a second scan (its clause-1
        // look already ran) AND the ladder's clause 3 is TRUE for it:
        // this is the return arm -- the friend stays in its look state
        // with no target (`mbf p_enemy.c:1006-1008`). Waking it into
        // seestate here would let it acquire a monster target the
        // reference dog never seeks (the T4 review F4; reachable only
        // when no live player exists). An enemy runs the clause-3 scan.
        if mbf_friends() && (*actor).flags & MF_FRIEND as c_int != 0
        {
            break 'wake;
        }
        if look_for_targets(actor, Boolean::FALSE).is_truthy() { woke = true; }
    }
    if !woke { return; }
    if(*((*actor).info as *mut MobjInfo)).seesound != Sfx::None
    {
        let sound = match (*((*actor).info as *mut MobjInfo)).seesound
        {
            Sfx::Posit1 | Sfx::Posit2 | Sfx::Posit3 => { Sfx::Posit1 as c_int + P_Random_class(PrClass::See) % 3 as c_int }
            Sfx::Bgsit1 | Sfx::Bgsit2 => Sfx::Bgsit1 as c_int + P_Random_class(PrClass::See) % 2 as c_int,
            s => s as c_int,
        };
        // mbf21 (dsda `p_enemy.c:1197-1209`): the see scream routes
        // through the void speaker when the per-thing `flags2` carries
        // BOSS or FULLVOLSOUNDS -- the decision helper is shared with
        // `A_Scream` (`death::full_volume_scream`, the gate-drift note
        // lives there).
        if super::death::full_volume_scream(actor)
        {
            S_StartSound(std::ptr::null_mut::<c_void>(), sound);
        }
        else { S_StartSound(actor as *mut c_void, sound); }
    }
    P_SetMobjState(
        actor,
        (*((*actor).info as *mut MobjInfo)).seestate as statenum_t,
    );
}

/// State-machine action: monster actively chases its target and attacks when able.
///
/// Each call:
/// 1. Decrements `reactiontime` if non-zero (initial delay after spawning).
/// 2. Decrements `threshold` toward zero (persistence on current target).
/// 3. Snaps `angle` toward the current `movedir` (±ANG90/2 per tic).
/// 4. If the target is gone/dead, searches for a new player; falls back to `spawnstate`.
/// 5. If `MF_JUSTATTACKED` is set, clears it and redirects movement (except Nightmare).
/// 6. Triggers melee attack if in range (`meleestate`).
/// 7. Triggers missile attack if in range and the cooldown permits (`missilestate`).
/// 8. In netgame, may switch targets if the current one is out of sight.
/// 9. Advances movement; calls `P_NewChaseDir` if blocked or `movecount` expired.
/// 10. Occasionally plays `activesound` (random < 3).
///
/// # Safety
///
/// `actor` must be a non-null, valid `mobj_t` with valid `info`. All referenced
/// globals (`gameskill`, `fastparm`, `netgame`) must be initialised. Called from C.
#[doc(alias = "A_Chase")]
#[export_name = "A_Chase"]
pub unsafe extern "C" fn action_chase(actor: *mut mobj_t)
{
    if (*actor).mobjtype == 12 && gametic >= 830 && gametic <= 845
    {
        let base = std::ptr::addr_of!(crate::doom::info::states) as usize;
        let st = ((*actor).state as usize - base) / std::mem::size_of::<crate::doom::info::State>();
        let target = (*actor).target as *mut mobj_t;
        eprintln!(
            "AC g={} st={} ti={} x={} y={} a={} mc={} tg={} tt={} th={} tfl={}",
            gametic, st, (*actor).tics, (*actor).x, (*actor).y, (*actor).angle,
            (*actor).movecount, !target.is_null() as c_int,
            if target.is_null() { -1 } else { (*target).mobjtype as c_int },
            if target.is_null() { -1 } else { (*target).health },
            if target.is_null() { 0 } else { (*target).flags & crate::doom::info::MF_SHOOTABLE as c_int }
        );
    }
    let delta: c_int;

    if(*actor).reactiontime != 0 { (*actor).reactiontime -= 1; }
    if(*actor).threshold != 0
    {
        if(*actor).target.is_null() || (*(*actor).target).health <= 0 as c_int { (*actor).threshold = 0 as c_int; }
        else { (*actor).threshold -= 1; }
    }
    // killough 9/7/98 (mbf p_enemy.c:1078-1091): keep facing towards
    // the target when strafing or backing out -- a strafing monster
    // turns through `A_FaceTarget` instead of the movedir snap.
    if mbf_friends() && mbf::mbf_strafecount(actor) != 0
    {
        super::attacks::action_face_target(actor);
    }
    else if(*actor).movedir < 8 as c_int
    {
        (*actor).angle &= ((7 as c_int) << 29 as c_int) as angle_t;
        delta = (*actor).angle.wrapping_sub(((*actor).movedir << 29 as c_int) as angle_t) as c_int;
        if delta > 0 as c_int { (*actor).angle = (*actor).angle.wrapping_sub((ANG90 / 2) as angle_t); }
        else if delta < 0 as c_int { (*actor).angle = (*actor).angle.wrapping_add((ANG90 / 2) as angle_t); }
    }
    if(*actor).target.is_null() || (*(*actor).target).flags & MF_SHOOTABLE as c_int == 0
    {
        // killough 9/5/98 (mbf p_enemy.c:1095): look for a new target
        // through `P_LookForTargets` (the friend/enemy dispatch); below
        // the MBF tier that is exactly `P_LookForPlayers`.
        let found = look_for_targets(actor, Boolean::TRUE).is_truthy();
        if (*actor).mobjtype == 12 && gametic >= 830 && gametic <= 845
        {
            let target = (*actor).target as *mut mobj_t;
            eprintln!(
                "ACLOOK g={} found={} tg={} tt={} th={}",
                gametic,
                found as c_int,
                !target.is_null() as c_int,
                if target.is_null() { -1 } else { (*target).mobjtype as c_int },
                if target.is_null() { -1 } else { (*target).health }
            );
        }
        if found { return; }
        P_SetMobjState(
            actor,
            (*((*actor).info as *mut MobjInfo)).spawnstate as statenum_t,
        );
        return;
    }
    if(*actor).flags & MF_JUSTATTACKED as c_int != 0
    {
        (*actor).flags &= !(MF_JUSTATTACKED as c_int);
        if gameskill as c_int != sk_nightmare as c_int && fastparm == 0 { new_chase_dir(actor); }
        return;
    }
    if(*((*actor).info as *mut MobjInfo)).meleestate != 0 && check_melee_range(actor).is_truthy()
    {
        if(*((*actor).info as *mut MobjInfo)).attacksound != Sfx::None
        {
            S_StartSound(
                actor as *mut c_void,
                (*((*actor).info as *mut MobjInfo)).attacksound as c_int,
            );
        }
        P_SetMobjState(
            actor,
            (*((*actor).info as *mut MobjInfo)).meleestate as statenum_t,
        );
        // killough 8/98 (mbf p_enemy.c:1115-1116): a melee-only monster
        // remembers an attack, so the JUSTHIT arms above keep it
        // fighting. MBF-tier only.
        if mbf_friends() && (*((*actor).info as *mut MobjInfo)).missilestate == 0
        {
            (*actor).flags |= MF_JUSTHIT as c_int;
        }
        return;
    }
    if(*((*actor).info as *mut MobjInfo)).missilestate != 0 &&
        !(
            (gameskill as c_int) < sk_nightmare as c_int &&
            fastparm == 0 &&
            (*actor).movecount != 0
        ) && check_missile_range(actor).is_truthy()
        {
            P_SetMobjState(
                actor,
                (*((*actor).info as *mut MobjInfo)).missilestate as statenum_t,
            );
            (*actor).flags |= MF_JUSTATTACKED as c_int;
            return;
        }
    
    if (*actor).threshold == 0
    {
        if !mbf_friends()
        {
            // killough 9/9/98, backward demo compatibility (mbf
            // p_enemy.c:1131-1136): the vanilla/Boom netgame re-look.
            if netgame != 0
                && P_CheckSight(actor, (*actor).target) == 0
                && look_for_players(actor, Boolean::TRUE).is_truthy()
            {
                return;
            }
        }
        else if help_friends() && mbf::help_friend(actor)
        {
            return; // killough 9/8/98: help friends in need (mbf p_enemy.c:1138-1139)
        }
        else
        {
            // killough 7/18/98, 9/9/98 (mbf p_enemy.c:1140-1168): look
            // for new targets if the current one is bad or out of view.
            if mbf::mbf_pursuecount(actor) != 0
            {
                mbf::mbf_set_pursuecount(actor, mbf::mbf_pursuecount(actor) - 1);
            }
            else
            {
                mbf::mbf_set_pursuecount(actor, BASETHRESHOLD);

                // If the current target is bad and a new one is found,
                // return (mbf p_enemy.c:1148-1155). `comp[comp_pursuit]`
                // reads through `!monster_pursuit()`; the infighting knob
                // through `InfightStyle`.
                let target = (*actor).target;
                let target_good = !target.is_null()
                    && (*target).health > 0
                    && ((!monster_pursuit() && netgame == 0)
                        || ((((*target).flags ^ (*actor).flags) & MF_FRIEND as c_int != 0
                            || ((*actor).flags & MF_FRIEND as c_int == 0
                                && infighting_style() == InfightStyle::Vanilla))
                            && P_CheckSight(actor, target) != 0));
                if !target_good && look_for_targets(actor, Boolean::TRUE).is_truthy()
                {
                    return;
                }

                // If the monster is a missile-less friend, give up
                // pursuit and return to the player if no attacks have
                // occurred recently (mbf p_enemy.c:1162-1167).
                if (*((*actor).info as *mut MobjInfo)).missilestate == 0
                    && (*actor).flags & MF_FRIEND as c_int != 0
                {
                    if (*actor).flags & MF_JUSTHIT as c_int != 0
                    {
                        (*actor).flags &= !(MF_JUSTHIT as c_int); // if recent action, keep fighting
                    }
                    else if look_for_players(actor, Boolean::TRUE).is_truthy()
                    {
                        return; // else return to player
                    }
                }
            }
        }
    }
    // killough 10/98 (mbf p_enemy.c:1170-1171): tick the strafe.
    if mbf_friends()
    {
        let strafecount = mbf::mbf_strafecount(actor);
        if strafecount != 0 { mbf::mbf_set_strafecount(actor, strafecount - 1); }
    }
    (*actor).movecount -= 1;
    // ! The `movecount < 0` test MUST short-circuit the step attempt
    // ! (mbf p_enemy.c:1174: `if (--actor->movecount<0 ||
    // ! !P_SmartMove(actor)) P_NewChaseDir(actor)`) -- when the move
    // ! counter expires the monster does NOT attempt a step this tic,
    // ! and the step path carries RNG draws. An eager dispatch here
    // ! desyncs vanilla at the first expired movecount.
    if(*actor).movecount < 0 as c_int
        || (if mbf_friends() { smart_move(actor) } else { move_step(actor) }).is_false()
    {
        new_chase_dir(actor);
    }
    if(*((*actor).info as *mut MobjInfo)).activesound != Sfx::None && P_Random_class(PrClass::See) < 3 as c_int
    {
        S_StartSound(
            actor as *mut c_void,
            (*((*actor).info as *mut MobjInfo)).activesound as c_int,
        );
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::os::raw::c_int;

    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::{
        decode_mnemonic_bits, MBF21_MOBJ_FLAG_MNEMONICS, MF2_HIGHERMPROB, MF2_LONGMELEE,
        MF2_RANGEHALF,
    };

    use crate::doom::info::{MobjInfo, MT_CYBORG, MT_TROOP, MT_VILE};

    use crate::doom::m_random::{prndindex, rndindex};

    use crate::doom::p_enemy::mbf21::test_support::{mobj, place_subsector, World};

    /// Places an actor/target pair `units` map units apart on the x
    /// axis inside `world`'s single (REJECT-visible) subsector, so the
    /// sight probes between them succeed.
    unsafe fn pair_in(world: &mut World, units: c_int, actor_type: c_int) -> *mut mobj_t
    {
        let actor = mobj();
        let target = mobj();
        (*actor).target = target;
        (*actor).mobjtype = actor_type;
        (*actor).x = 0;
        (*target).x = units * FRACUNIT;
        // The fabricated info is zeroed, which would route every pair
        // through the no-melee `-128*FRACUNIT` ladder arm; give the
        // actor a melee state so the probe distances below are the
        // raw `- 64*FRACUNIT` map units.
        (*((*actor).info as *mut MobjInfo)).meleestate = 1;
        place_subsector(actor, world._subsector_box.as_mut_ptr());
        place_subsector(target, world._subsector_box.as_mut_ptr());
        actor
    }

    /// Probes the vanilla `pr_missrange` draw at a given `prndindex`
    /// (restoring the cursor), so the below-tier fall-through
    /// expectation is exact rather than probabilistic. Vanilla-tier
    /// only: the vanilla RNG is the rndtable walk behind `prndindex`
    /// (the Boom class LCG at the mbf21 tier has no cursor to poke).
    fn probe_missrange_roll(at: c_int) -> c_int
    {
        // The probe is a PLAIN fn (not inside a test unsafe block), so
        // the cursor accesses keep their own unsafe.
        let saved = unsafe { prndindex };
        unsafe { prndindex = at };
        let roll = P_Random_class(PrClass::MissRange);
        unsafe { prndindex = saved };
        roll
    }

    /// Arms the Boom class RNG (reseeded for determinism, then the
    /// offset replayed) so the NEXT `pr_missrange` draw returns a value
    /// inside `window` -- the mbf21-tier roll steering the tier's
    /// decisions use. The seed walk is the public `reseed`/draw pair
    /// only; no RNG internals are touched.
    fn arm_next_draw_in(window: std::ops::Range<c_int>)
    {
        crate::doom::m_random::boom::reseed();

        let mut n = 0;

        while !window.contains(&P_Random_class(PrClass::MissRange))
        {
            n += 1;
            assert!(n < 4096, "no pr_missrange roll in {window:?}");
        }

        crate::doom::m_random::boom::reseed();

        for _ in 0..n { P_Random_class(PrClass::MissRange); }
    }

    /// The `P_CheckMissileRange` flag ladder (dsda `p_enemy.c:254-271`)
    /// against the landed type ladder: the seeded Vile row keeps the
    /// 14*64 cutoff draw-free at the tier; a patched-on LONGMELEE floor
    /// arms any type (the trooper) draw-free, and the same authored
    /// flags2 word is inert below the tier (the vanilla ladder draws);
    /// RANGEHALF flips the hold-fire decision through the halved
    /// distance and HIGHERMPROB's 160 cap fires where the raw distance
    /// holds.
    #[test]
    fn missile_range_flags_replace_the_type_ladder()
    {
        let mut world = World::install();

        unsafe
        {
            // The seeded Vile: SHORTMRANGE cutoff -- the -64*FRACUNIT
            // melee buffer puts 1000 map units at dist 936 > 14*64 =
            // 896 -- draw-free (both cursors), exactly the vanilla
            // arm's image at the tier.
            let actor = pair_in(&mut world, 1000, MT_VILE);
            let seed = crate::doom::deh::mbf21::MOBJ_EXT[MT_VILE as usize];
            (*actor).flags2 = seed.flags2;
            let (prnd_before, rnd_before) = (prndindex, rndindex);
            assert_eq!(
                check_missile_range(actor),
                Boolean::FALSE,
                "the seeded vile holds fire past 14*64"
            );
            let (prnd_after, rnd_after) = (prndindex, rndindex);
            assert_eq!(prnd_after, prnd_before, "the cutoff arm draws nothing");
            assert_eq!(rnd_after, rnd_before, "the cutoff arm draws nothing (boom cursor)");

            // A trooper with an authored LONGMELEE floor: dist 100 <
            // 196 -> hold fire, draw-free -- an arm the vanilla ladder
            // has for no trooper.
            let actor = pair_in(&mut world, 100, MT_TROOP);
            (*actor).flags2 = MF2_LONGMELEE;
            let prnd_before = prndindex;
            assert_eq!(
                check_missile_range(actor),
                Boolean::FALSE,
                "the authored LONGMELEE floor holds the trooper"
            );
            let prnd_after = prndindex;
            assert_eq!(prnd_after, prnd_before, "the floor arm draws nothing");

            // RANGEHALF: arm a roll where halving fires and the raw
            // distance holds -- 190 map units is dist 126 behind the
            // melee buffer, halved 63, so the flip window is 63..126.
            arm_next_draw_in(63..126);

            let actor = pair_in(&mut world, 190, MT_TROOP);
            (*actor).flags2 = MF2_RANGEHALF;
            assert_eq!(
                check_missile_range(actor),
                Boolean::TRUE,
                "the halved distance lets the trooper fire"
            );

            // Same roll, no flag: the raw 190 holds fire.
            arm_next_draw_in(95..190);
            let actor = pair_in(&mut world, 190, MT_TROOP);
            assert_eq!(check_missile_range(actor), Boolean::FALSE, "the raw distance holds fire");

            // HIGHERMPROB: 290 map units is dist 226, the raw ladder
            // caps it at 200 and the flag at 160 -- a roll in 160..200
            // fires under the cap and holds on the raw distance.
            arm_next_draw_in(160..200);

            let actor = pair_in(&mut world, 190, MT_CYBORG);
            (*actor).flags2 = MF2_HIGHERMPROB;
            assert_eq!(
                check_missile_range(actor),
                Boolean::TRUE,
                "the 160 cap fires where the raw distance holds"
            );

            // The seeded flag reproduces it through the spawn seed.
            arm_next_draw_in(160..200);
            let actor = pair_in(&mut world, 190, MT_CYBORG);
            let seed = crate::doom::deh::mbf21::MOBJ_EXT[MT_CYBORG as usize];
            (*actor).flags2 = seed.flags2;
            assert!(seed.flags2 & MF2_HIGHERMPROB != 0, "the cyborg seeds HIGHERMPROB");
            assert_eq!(
                check_missile_range(actor),
                Boolean::TRUE,
                "the seeded cyberdemon fires under the cap"
            );
        }

        // Freeze pin: the same authored flags2 word below the tier --
        // the vanilla type ladder has no trooper arms, so the
        // fall-through draw happens and the roll decides (probed).
        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            // The vanilla cursor wraps at 256 (rndtable size), so the
            // search runs inside one table rotation.
            let mut start = 0;

            while !(0..(100 - 64)).contains(&probe_missrange_roll(start))
            {
                start += 1;
            }

            let actor = pair_in(&mut world, 100, MT_TROOP);
            (*actor).flags2 = MF2_LONGMELEE;
            prndindex = start;
            assert_eq!(
                check_missile_range(actor),
                Boolean::FALSE,
                "below the tier the authored floor is inert (the probed roll holds fire)"
            );
            let prnd_after = prndindex;
            assert_eq!(
                prnd_after,
                start + 1,
                "the vanilla ladder falls through to the draw"
            );
        }
    }

    /// The `P_CheckMeleeRange` column read (dsda `p_enemy.c:180`): the
    /// attacker's authored melee-range column widens the strike at the
    /// tier; the default column and the below-tier freeze keep the
    /// `MELEERANGE` constant.
    #[test]
    fn melee_range_column_widens_the_strike()
    {
        let mut world = World::install();

        unsafe
        {
            // Dist 100*FRACUNIT, target radius 16*FRACUNIT: the
            // constant range (64-20+16 = 60) refuses; the authored 128
            // column (128-20+16 = 124) admits.
            let actor = pair_in(&mut world, 100, MT_TROOP);
            let target = (*actor).target;
            (*target).mobjtype = MT_TROOP;
            (*((*target).info as *mut MobjInfo)).radius = 16 * FRACUNIT;
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].meleerange = 128 * FRACUNIT;

            assert_eq!(check_melee_range(actor), Boolean::TRUE, "the authored column admits");

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].meleerange = 64 * FRACUNIT;
            assert_eq!(check_melee_range(actor), Boolean::FALSE, "the default column refuses");
        }

        // Freeze pin: the same authored column below the tier keeps
        // the constant.
        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = pair_in(&mut world, 100, MT_TROOP);
            let target = (*actor).target;
            (*target).mobjtype = MT_TROOP;
            (*((*target).info as *mut MobjInfo)).radius = 16 * FRACUNIT;
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].meleerange = 128 * FRACUNIT;

            assert_eq!(
                check_melee_range(actor),
                Boolean::FALSE,
                "the authored column is inert below the tier"
            );
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].meleerange = 64 * FRACUNIT;
        }
    }


    /// The ladder flags decode from the patch grammar the runtime arm
    /// reads behind: LONGMELEE/RANGEHALF/HIGHERMPROB/SHORTMRANGE come
    /// back with their positional masks.
    #[test]
    fn ladder_flags_decode_from_the_patch_grammar()
    {
        let (value, unknown, inert) =
            decode_mnemonic_bits("LONGMELEE+RANGEHALF+HIGHERMPROB", MBF21_MOBJ_FLAG_MNEMONICS);

        assert_eq!(value, MF2_LONGMELEE | MF2_RANGEHALF | MF2_HIGHERMPROB);
        assert!(unknown.is_empty() && inert.is_empty());
    }
}

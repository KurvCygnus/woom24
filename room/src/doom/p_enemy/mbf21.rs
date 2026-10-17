//! MBF21 actor codepointers (F3-C C3): batch 1 (T3a), the tracer/heal/
//! alert five -- `A_HealChase`, `A_SeekTracer`, `A_FindTracer`,
//! `A_ClearTracer`, `A_NoiseAlert` -- batch 2 (T3b), the jump six
//! -- `A_JumpIfHealthBelow`, `A_JumpIfTargetInSight`,
//! `A_JumpIfTargetCloser`, `A_JumpIfTracerInSight`,
//! `A_JumpIfTracerCloser`, `A_JumpIfFlagsSet` -- and batch 3 (T3c),
//! the flag mutators `A_AddFlags` / `A_RemoveFlags` -- fresh ports of
//! the dsda implementations (`reference/dsda-doom/prboom2/src/p_enemy.c:3406-3685`)
//! and the helpers they reach (`P_HealCorpse` `p_enemy.c:1941-2036`,
//! `PIT_VileCheck` `:1815-1873`, `P_SeekerMissile` / `P_FaceMobj`
//! `p_mobj.c:3237-3419`, `P_RoughTargetSearch` / `RoughBlockCheck`
//! `p_maputl.c:966-1122`, `P_CheckFov` `p_sight.c:999-1012`,
//! `FixedToAngle` `tables.h:113-117`).
//!
//! ## Tier-blind resolution, runtime-gated bodies
//!
//! The DeHacked applier resolves these mnemonics at EVERY complevel and
//! writes `states[].action` exactly like a vanilla pointer: the
//! reference's deh path has no tier gate (the `[CODEPTR]` lookup builds
//! `A_` + the mnemonic and matches case-insensitively, dsda
//! `d_deh.c:1583-1606`, with no `mbf21` check anywhere in the applier).
//! What the reference gates is the bodies themselves -- every one of
//! the 28 opens with `if (!mbf21 ...) return;` against the
//! demo-load-scoped `mbf21` global (`p_enemy.c:3409`, `:3426`, `:3443`,
//! `:3463`, `:3480`). This port mirrors that split: resolution is
//! unconditional (the C2 pending-row mechanism dissolves for landed
//! pointers), and the bodies no-op below the tier through
//! `compat::queries::mbf21_codepointers()`.
//!
//! ## Args
//!
//! Each body reads its arguments from the mbf21 side table
//! (`deh::mbf21::STATE_EXT`) through the caller's state index: the
//! action ABI carries only the actor, so the index is recovered from
//! the live `states` table by address arithmetic (the
//! `p_mobj/movement.rs` probe precedent). The post-parse pass has
//! already applied defaults and translations by the time a body runs.
//!
//! ## No RNG
//!
//! None of the eleven draws: the batches add no random source and no
//! `pr_*` class (the F3-C RNG note, spec section 2.8).
use std::ffi::c_void;

use std::os::raw::c_int;

use std::os::raw::c_uint;

use crate::doom::c_ffi::MAPBLOCKSHIFT;

use crate::doom::compat::queries::{mbf21_codepointers, mbf_friends, vile_ghost_fix};

use crate::doom::deh::mbf21::STATE_EXT;

use crate::doom::g_game::deathmatch;

use crate::doom::info::{
    states, MF_CORPSE, MF_FRIEND, MF_JUSTHIT, MF_NOBLOCKMAP, MF_NOSECTOR, MF_SHOOTABLE, MF_SOLID,
    MobjInfo, State, NUMSTATES, S_NULL,
};

use crate::doom::m_fixed::{fixed_t, FixedMul, FRACBITS, FRACUNIT};

use crate::doom::p_map::P_CheckPosition;

use crate::doom::p_maputl::{
    P_AproxDistance, P_BlockThingsIterator, P_SetThingPosition, P_UnsetThingPosition,
};

use crate::doom::p_mobj::P_SetMobjState;

use crate::doom::p_setup::{blocklinks, bmapheight, bmaporgx, bmaporgy, bmapwidth};

use crate::doom::p_sight::P_CheckSight;

use crate::doom::p_telept::mobj_t;

use crate::doom::r_main::R_PointToAngle2;

use crate::doom::s_sound::S_StartSound;

use crate::doom::tables::{finecosine, finesine, ANG45, ANG180, ANGLETOFINESHIFT};

use crate::types::Boolean;

use super::chase::{action_chase, xspeed, yspeed};

use super::consts::{angle_t, CffiMobj, DI_NODIR};

use super::vile::{corpsehit, vileobj, viletryx, viletryy};

/// `ANG1` (dsda `tables.h:66`): `ANG45/45`, the fixed-degrees-to-BAM
/// multiplier behind [`fixed_to_angle`].
const ANG1: angle_t = ANG45 / 45;

/// `ANGLE_MAX` (dsda `tables.h:68`): the full-turn BAM mask.
const ANGLE_MAX: angle_t = 0xFFFF_FFFF;

/// Returns the absolute value of `x`; local substitute for `stdlib.h`
/// `abs` (the `vile.rs` module-local precedent).
#[inline]
fn abs(x: c_int) -> c_int
{
    if x < 0 { -x }
    else { x }
}

/// `FixedToAngle` (dsda `tables.h:113-117`, the Quasar/Eternity helper
/// the mbf21 spec builds its degree args on): a fixed-point degree
/// count into BAM. The multiply wraps like the reference's `uint64_t`
/// arithmetic -- a negative `fixed_t` sign-extends and the low 32 bits
/// land (the mbf21 A_SeekTracer/A_FindTracer args pass raw values).
fn fixed_to_angle(a: c_int) -> angle_t { ((a as i64 as u64).wrapping_mul(ANG1 as u64) >> FRACBITS) as angle_t }

/// The caller's mbf21 args row (`dsda state_t::args[8]`): the action
/// ABI carries only the actor, so the state index is recovered from the
/// live `states` table by address arithmetic -- the
/// `p_mobj/movement.rs:244-247` probe shape -- and the args read
/// through the [`STATE_EXT`] side table, post-pass already applied.
///
/// # Safety
///
/// `actor` must be non-null with a `state` pointing into `info::states`
/// (every dispatcher write keeps that invariant).
unsafe fn state_args(actor: *mut mobj_t) -> [i64; 8]
{
    let state_ptr  = (*actor).state as *mut State;
    let states_ptr = std::ptr::addr_of!(states) as *const State;
    let state_idx  = (state_ptr as usize - states_ptr as usize) / std::mem::size_of::<State>();

    std::ptr::addr_of!(STATE_EXT[state_idx]).read().args
}

/// `P_FaceMobj` (dsda `p_mobj.c:3384-3419`): returns 1 when `source`
/// must turn clockwise, 0 for counter-clockwise; `*delta` receives the
/// turn amount. Pure angle arithmetic, no RNG.
unsafe fn face_mobj(source: *mut mobj_t, target: *mut mobj_t, delta: &mut angle_t) -> c_int
{
    let angle1 = (*source).angle;
    let angle2 = R_PointToAngle2((*source).x, (*source).y, (*target).x, (*target).y);

    if angle2 > angle1
    {
        let diff = angle2.wrapping_sub(angle1);

        if diff > ANG180
        {
            *delta = ANGLE_MAX.wrapping_sub(diff);
            0
        }
        else
        {
            *delta = diff;
            1
        }
    }
    else
    {
        let diff = angle1.wrapping_sub(angle2);

        if diff > ANG180
        {
            *delta = ANGLE_MAX.wrapping_sub(diff);
            1
        }
        else
        {
            *delta = diff;
            0
        }
    }
}

/// `P_CheckFov` (dsda `p_sight.c:999-1012`, the Eternity helper the
/// mbf21 FOV args build on): nonzero when `t2` sits inside `t1`'s
/// `fov`-wide cone (the wrap arm covers the cone crossing 0 BAM).
unsafe fn check_fov(t1: *mut mobj_t, t2: *mut mobj_t, fov: angle_t) -> c_int
{
    let angle = R_PointToAngle2((*t1).x, (*t1).y, (*t2).x, (*t2).y);
    let minang = (*t1).angle.wrapping_sub(fov / 2);
    let maxang = (*t1).angle.wrapping_add(fov / 2);

    if minang > maxang { (angle >= minang || angle <= maxang) as c_int }
    else { (angle >= minang && angle <= maxang) as c_int }
}

/// `P_SeekerMissile` (dsda `p_mobj.c:3237-3306`, the Heretic seeker the
/// mbf21 spec names): turns `actor` toward `*seek_target` by at most
/// `turn_max` (snapping to face at `thresh`), recomputes the xy
/// momentum from the new angle, and when `seekcenter` is set (always
/// for A_SeekTracer) homes `momz` on the target's vertical center
/// rather than its feet (the mbf21 spec's z rule,
/// `developer_spec.md:299-301`). The `hexen` arms of the reference are
/// dead in this tree (no Raven tier); returns false when the seek
/// target is gone (clearing the slot, as the reference does through the
/// `&mobj_t *` out-param).
///
/// # Safety
///
/// `actor`/`seek_target` must be valid; `*seek_target`, when non-null,
/// must be a live `mobj_t`.
unsafe fn seeker_missile(
    actor: *mut mobj_t,
    seek_target: *mut *mut mobj_t,
    thresh: angle_t,
    turn_max: angle_t,
    seekcenter: bool
) -> bool
{
    let target = *seek_target;

    if target.is_null() { return false; }

    if (*target).flags & MF_SHOOTABLE == 0
    {
        // Target died.
        *seek_target = std::ptr::null_mut();
        return false;
    }

    let mut delta: angle_t = 0;
    let dir = face_mobj(actor, target, &mut delta);

    if delta > thresh
    {
        delta >>= 1;

        if delta > turn_max { delta = turn_max; }
    }

    if dir != 0 { (*actor).angle = (*actor).angle.wrapping_add(delta); }
    else { (*actor).angle = (*actor).angle.wrapping_sub(delta); }

    let angle = ((*actor).angle >> ANGLETOFINESHIFT) as usize;

    (*actor).momx = FixedMul(
        (*((*actor).info as *mut MobjInfo)).speed as fixed_t,
        *finecosine.0.add(angle)
    );
    (*actor).momy = FixedMul(
        (*((*actor).info as *mut MobjInfo)).speed as fixed_t,
        finesine[angle]
    );

    // Vertical seek: the reference divides the z gap by the xy tics to
    // arrival (`dist / actor->info->speed`); a zero info speed would be
    // a division by zero there (UB) -- this port skips the z arm
    // instead, keeping every defined-input value bit-exact.
    let speed = (*((*actor).info as *mut MobjInfo)).speed;

    if speed != 0 &&
        ((*actor).z + (*actor).height < (*target).z ||
        (*target).z + (*target).height < (*actor).z ||
        seekcenter)
    {
        let mut dist = P_AproxDistance((*target).x - (*actor).x, (*target).y - (*actor).y);

        dist = (dist as c_int / speed) as fixed_t;

        if dist < 1 { dist = 1; }

        (*actor).momz = ((*target).z +
            (if seekcenter { (*target).height / 2 } else { 0 })
            - (*actor).z) /
            dist;
    }

    true
}

/// `RoughBlockCheck` (dsda `p_maputl.c:968-1014`, the Hexen-derived
/// scan `P_RoughTargetSearch` runs per block): first shootable thing in
/// the cell that passes the candidate ladder -- owner skip, the
/// friend-team skip with the reference's two exceptions (infighting:
/// the candidate IS the owner's target; the deathmatch player
/// exception, `developer_spec.md:315-323` -- MBF marks players
/// MF_FRIEND even in deathmatch, so the DM pair is never team-skipped),
/// the `fov` cone, and line-of-sight. The reference's dormant skip
/// (`link->flags2 & MF2_DORMANT`, `p_maputl.c:986-990`) has no engine
/// surface here: this tree's `mobj_t` carries no per-thing flags2 and
/// the mbf21 deh cannot author the dsda-only bit, so the arm is
/// structurally dead.
///
/// # Safety
///
/// The blockmap globals must be initialised; `mo` must be a live
/// `mobj_t` whose blockmap links are stable for the walk.
unsafe fn rough_block_check(mo: *mut mobj_t, index: c_int, fov: angle_t) -> *mut mobj_t
{
    let mut link = *blocklinks.offset(index as isize) as *mut mobj_t;

    while !link.is_null()
    {
        // Skip non-shootable actors.
        if (*link).flags & MF_SHOOTABLE == 0
        {
            link = (*link).bnext;
            continue;
        }

        // Skip the projectile's owner.
        if std::ptr::eq(link, (*mo).target)
        {
            link = (*link).bnext;
            continue;
        }

        // Skip actors on the same "team", unless infighting or
        // deathmatching.
        let owner = (*mo).target;

        if !owner.is_null() &&
            ((*link).flags ^ (*owner).flags) & MF_FRIEND == 0 &&
            !std::ptr::eq((*owner).target, link) &&
            !(deathmatch != 0 &&
            !(*link).player.is_null() &&
            !(*owner).player.is_null())
        {
            link = (*link).bnext;
            continue;
        }

        // Skip actors outside of specified FOV.
        if fov > 0 && check_fov(mo, link, fov) == 0
        {
            link = (*link).bnext;
            continue;
        }

        // Skip actors not in line of sight.
        if P_CheckSight(mo, link) == 0
        {
            link = (*link).bnext;
            continue;
        }

        return link;
    }

    std::ptr::null_mut()
}

/// `P_RoughTargetSearch` (dsda `p_maputl.c:1031-1122`): the square-ring
/// blockmap spiral of Hexen's `P_RoughMonsterSearch`; `distance` is in
/// map blocks (128 units). The `continue` quirks on a clamped
/// `firstStop`/`secondStop` are the reference's own ring math -- carried
/// verbatim.
///
/// # Safety
///
/// Same contract as [`rough_block_check`].
unsafe fn rough_target_search(mo: *mut mobj_t, fov: angle_t, distance: c_int) -> *mut mobj_t
{
    let start_x = ((*mo).x - bmaporgx) >> MAPBLOCKSHIFT;
    let start_y = ((*mo).y - bmaporgy) >> MAPBLOCKSHIFT;

    if start_x >= 0 && start_x < bmapwidth && start_y >= 0 && start_y < bmapheight
    {
        let target = rough_block_check(mo, start_y * bmapwidth + start_x, fov);

        if !target.is_null() { return target; }
    }

    for count in 1..=distance
    {
        let mut block_x = start_x - count;
        let mut block_y = start_y - count;

        // The reference's clamps verbatim -- a `clamp` call would panic
        // on a zero map dimension where the C computes a -1 index.
        if block_y < 0 { block_y = 0; }
        else if block_y >= bmapheight { block_y = bmapheight - 1; }

        if block_x < 0 { block_x = 0; }
        else if block_x >= bmapwidth { block_x = bmapwidth - 1; }

        let mut block_index = block_y * bmapwidth + block_x;
        let mut first_stop = start_x + count;

        if first_stop < 0 { continue; }

        if first_stop >= bmapwidth { first_stop = bmapwidth - 1; }

        let mut second_stop = start_y + count;

        if second_stop < 0 { continue; }

        if second_stop >= bmapheight { second_stop = bmapheight - 1; }

        let third_stop = second_stop * bmapwidth + block_x;

        second_stop = second_stop * bmapwidth + first_stop;
        first_stop += block_y * bmapwidth;

        let final_stop = block_index;

        // Trace the first block section (along the top).
        while block_index <= first_stop
        {
            let target = rough_block_check(mo, block_index, fov);

            if !target.is_null() { return target; }

            block_index += 1;
        }

        // Trace the second block section (right edge).
        block_index -= 1;

        while block_index <= second_stop
        {
            let target = rough_block_check(mo, block_index, fov);

            if !target.is_null() { return target; }

            block_index += bmapwidth;
        }

        // Trace the third block section (bottom edge).
        block_index -= bmapwidth;

        while block_index >= third_stop
        {
            let target = rough_block_check(mo, block_index, fov);

            if !target.is_null() { return target; }

            block_index -= 1;
        }

        // Trace the final block section (left edge).
        block_index += 1;

        while block_index > final_stop
        {
            let target = rough_block_check(mo, block_index, fov);

            if !target.is_null() { return target; }

            block_index -= bmapwidth;
        }
    }

    std::ptr::null_mut()
}

/// The heal probe's radius (dsda's `viletryradius`, `p_enemy.c:1811`):
/// set per [`heal_corpse`] call, read by [`pit_mbf21_heal_check`]. The
/// freeze-zone `pit_vile_check` hardcodes the MT_VILE radius; the
/// mbf21 pointer takes it from the caller's info, so the parameter
/// rides a module-local static instead of touching that file.
static mut HEAL_RADIUS: c_int = 0;

/// The heal probe's blockmap callback (dsda `PIT_VileCheck`,
/// `p_enemy.c:1815-1873`): the parameterized twin of the freeze-zone
/// `pit_vile_check` (`vile.rs`), whose only semantic difference is the
/// max-distance radius (`thing->info->radius + viletryradius` vs the
/// hardcoded MT_VILE radius). The two-arm fit probe carries the
/// comp_vile polarity through the `vile_ghost_fix` query exactly as
/// `vile.rs:86-113` does.
///
/// # Safety
///
/// `thing` must be a live `mobj_t`; [`viletryx`]/[`viletryy`],
/// [`vileobj`] and [`HEAL_RADIUS`] must have been set by [`heal_corpse`].
unsafe extern "C" fn pit_mbf21_heal_check(thing: *mut mobj_t) -> Boolean
{
    if (*thing).flags & MF_CORPSE as c_int == 0 { return Boolean::TRUE; }

    if (*thing).tics != -1 { return Boolean::TRUE; }

    if (*((*thing).info as *mut MobjInfo)).raisestate == S_NULL { return Boolean::TRUE; }

    let maxdist: c_int = (*((*thing).info as *mut MobjInfo)).radius + HEAL_RADIUS;

    if abs((*thing).x - viletryx) > maxdist || abs((*thing).y - viletryy) > maxdist { return Boolean::TRUE; }

    corpsehit = thing;
    (*corpsehit).momx = 0;
    (*corpsehit).momy = 0;

    // Vanilla: the original `height <<= 2` Ghost probe (the crushed
    // corpse's zeroed dimensions leak through). Boom, compat=0: stand
    // the corpse at its info dimensions behind a temporary MF_SOLID
    // for the fit check (boom p_enemy.c:980-992).
    let check: Boolean = if vile_ghost_fix()
    {
        let height = (*corpsehit).height;
        let radius = (*corpsehit).radius;

        (*corpsehit).height = (*((*corpsehit).info as *mut MobjInfo)).height;
        (*corpsehit).radius = (*((*corpsehit).info as *mut MobjInfo)).radius;
        (*corpsehit).flags |= MF_SOLID as c_int;

        let check = Boolean::from_raw(
            P_CheckPosition(
                corpsehit as *mut CffiMobj,
                (*corpsehit).x,
                (*corpsehit).y
            )
        );

        (*corpsehit).height = height;
        (*corpsehit).radius = radius;
        (*corpsehit).flags &= !MF_SOLID as c_int;
        check
    }
    else
    {
        (*corpsehit).height <<= 2;

        let check = Boolean::from_raw(
            P_CheckPosition(
                corpsehit as *mut CffiMobj,
                (*corpsehit).x,
                (*corpsehit).y
            )
        );

        (*corpsehit).height >>= 2;
        check
    };

    if check.is_false() { return Boolean::TRUE; }

    Boolean::FALSE
}

/// `P_HealCorpse` (dsda `p_enemy.c:1941-2036`, the generalized
/// A_VileChase heal): probes the blockmap around the actor's next
/// chase step for a raiseable corpse and, on a hit, faces it, jumps the
/// actor to `healstate`, plays `healsound` on the corpse and raises it.
/// The raise tail mirrors the freeze-zone `action_vile_chase`
/// (`vile.rs:174-217`) exactly -- friend transfer from the healer,
/// the `vile_ghost_fix` height/radius polarity, and the MBF-tier
/// lastenemy/MF_JUSTHIT/rethread arm; the dsda-only extras
/// (`MF_RESSURECTED`, `totallive`, the mobj `color` field, the
/// translucent-ghost config, `dsda_WatchResurrection`) have no engine
/// surface in this tree.
///
/// # Safety
///
/// `actor` must be non-null with valid `info`; the blockmap globals
/// must be initialised. `healstate` must be a valid state index (the
/// caller guards).
unsafe fn heal_corpse(actor: *mut mobj_t, radius: c_int, healstate: c_int, healsound: c_int) -> bool
{
    if (*actor).movedir != DI_NODIR
    {
        // Check for corpses to raise.
        viletryx = (*actor).x +
            (*((*actor).info as *mut MobjInfo)).speed as fixed_t *
                xspeed[(*actor).movedir as usize];
        viletryy = (*actor).y +
            (*((*actor).info as *mut MobjInfo)).speed as fixed_t *
                yspeed[(*actor).movedir as usize];

        let xl = (viletryx - bmaporgx - 32 * FRACUNIT * 2) >> MAPBLOCKSHIFT;
        let xh = (viletryx - bmaporgx + 32 * FRACUNIT * 2) >> MAPBLOCKSHIFT;
        let yl = (viletryy - bmaporgy - 32 * FRACUNIT * 2) >> MAPBLOCKSHIFT;
        let yh = (viletryy - bmaporgy + 32 * FRACUNIT * 2) >> MAPBLOCKSHIFT;

        vileobj = actor;
        HEAL_RADIUS = radius;

        let mut bx = xl;

        while bx <= xh
        {
            let mut by = yl;

            while by <= yh
            {
                // Call the probe to check whether the cell holds a
                // corpse that can be raised.
                if P_BlockThingsIterator(
                    bx,
                    by,
                    Some(
                    core::mem::transmute::<
                    unsafe extern "C" fn(*mut mobj_t) -> Boolean,
                    unsafe extern "C" fn(*mut CffiMobj) -> c_uint,
                    >(pit_mbf21_heal_check)
                    )
                    ) == 0
                {
                    // Got one: face the corpse, jump to the heal state,
                    // play the arg sound and raise it.
                    let temp = (*actor).target;

                    (*actor).target = corpsehit;
                    super::attacks::action_face_target(actor);
                    (*actor).target = temp;
                    P_SetMobjState(actor, healstate);
                    S_StartSound(corpsehit as *mut c_void, healsound);

                    let info = (*corpsehit).info as *mut MobjInfo;

                    P_SetMobjState(corpsehit, (*info).raisestate);

                    // Vanilla: `height <<= 2` leaves the Ghost monster.
                    // Boom, compat=0: restore info height/radius (boom
                    // p_enemy.c:1054-1062).
                    if vile_ghost_fix()
                    {
                        (*corpsehit).height = (*info).height;
                        (*corpsehit).radius = (*info).radius;
                    }
                    else { (*corpsehit).height <<= 2; }

                    // killough 7/18/98 (mbf p_enemy.c:1627-1628): the
                    // raised corpse's flags come from its info, with
                    // the friendliness transferred from the healer.
                    (*corpsehit).flags = ((*info).flags & !MF_FRIEND) | ((*actor).flags & MF_FRIEND);
                    (*corpsehit).health = (*info).spawnhealth;
                    (*corpsehit).target = std::ptr::null_mut();

                    // killough 9/9/98 - 8/29/98 (mbf p_enemy.c:1633-1640):
                    // at demo version 203+ clear the lastenemy slot and
                    // MF_JUSTHIT, then re-thread the corpse by its new
                    // classification. MBF-gated; old demos leave the
                    // fields alone.
                    if mbf_friends()
                    {
                        super::friends::mbf_set_lastenemy(corpsehit, std::ptr::null_mut());
                        (*corpsehit).flags &= !MF_JUSTHIT;
                        super::friends::mbf_rethread(corpsehit);
                    }

                    return true;
                }

                by += 1;
            }

            bx += 1;
        }
    }

    false
}

/// `A_NoiseAlert` (dsda `p_enemy.c:3406-3415`): alerts monsters within
/// sound-travel distance of the calling actor's target. No args.
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target` and
/// `subsector`.
#[doc(alias = "A_NoiseAlert")]
#[export_name = "A_NoiseAlert"]
pub unsafe extern "C" fn action_noise_alert(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || (*actor).target.is_null() { return; }

    super::noise::noise_alert((*actor).target, actor);
}

/// `A_HealChase` (dsda `p_enemy.c:3418-3436`), the generalized
/// A_VileChase: chases via `A_Chase` and resurrects a bumpable corpse
/// on the way, jumping to `args[0]` and playing `args[1]` on the raise.
///
/// # Safety
///
/// `actor` must be non-null with valid `info` and `state`.
#[doc(alias = "A_HealChase")]
#[export_name = "A_HealChase"]
pub unsafe extern "C" fn action_heal_chase(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let healstate = args[0] as c_int;
    // ! The reference never range-checks args[0] (dsda hands it
    // straight to P_SetMobjState, p_enemy.c:3434; an out-of-table value
    // is UB there). This port refuses the raise and falls through to
    // A_Chase rather than faulting: every in-table value behaves
    // bit-exactly.
    let healable = (0..NUMSTATES as c_int).contains(&healstate);

    if !healable || !heal_corpse(actor, (*((*actor).info as *mut MobjInfo)).radius, healstate, args[1] as c_int) { action_chase(actor); }
}

/// `A_SeekTracer` (dsda `p_enemy.c:3438-3454`), the generic seeker:
/// turns the calling missile toward its `tracer` -- `args[0]` is the
/// direct-homing threshold angle, `args[1]` the max turn angle, both
/// fixed-point degrees.
///
/// # Safety
///
/// `actor` must be non-null with valid `info` and `state`; a non-null
/// `tracer` must be a live `mobj_t`.
#[doc(alias = "A_SeekTracer")]
#[export_name = "A_SeekTracer"]
pub unsafe extern "C" fn action_seek_tracer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let threshold = fixed_to_angle(args[0] as c_int);
    let maxturnangle = fixed_to_angle(args[1] as c_int);

    seeker_missile(actor, &mut (*actor).tracer, threshold, maxturnangle, true);
}

/// `A_FindTracer` (dsda `p_enemy.c:3457-3475`): searches for a valid
/// tracer when the calling actor has none -- `args[0]` is the FOV cone
/// in fixed-point degrees (0 = all directions), `args[1]` the search
/// radius in map blocks (default 10, the row's post-parse fill).
///
/// # Safety
///
/// `actor` must be non-null with valid `state`; the blockmap globals
/// must be initialised.
#[doc(alias = "A_FindTracer")]
#[export_name = "A_FindTracer"]
pub unsafe extern "C" fn action_find_tracer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || !(*actor).tracer.is_null() { return; }

    let args = state_args(actor);
    let fov = fixed_to_angle(args[0] as c_int);
    let dist = args[1] as c_int;

    (*actor).tracer = rough_target_search(actor, fov, dist);
}

/// `A_ClearTracer` (dsda `p_enemy.c:3477-3482`): nulls the calling
/// actor's tracer (seek target). No args.
///
/// # Safety
///
/// `actor` must be non-null.
#[doc(alias = "A_ClearTracer")]
#[export_name = "A_ClearTracer"]
pub unsafe extern "C" fn action_clear_tracer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    (*actor).tracer = std::ptr::null_mut();
}

//* --- Batch 2: the jump six ------------------------------------------------
//* All six share dsda's jump shape: read args, test a condition, and
//* on TRUE hand args[0] to P_SetMobjState (p_enemy.c:3505, :3530,
//* :3551, :3576, :3597, :3621); on FALSE every one simply returns --
//* no A_Chase continuation here (that shape is A_HealChase's alone),
//* the actor falls through when its current state's tics expire. None
//* draws: the jump decision is pure state arithmetic.
/// The jump-state range check (batch-1 guard policy, the A_HealChase
/// precedent): all six references hand `args[0]` straight to
/// `P_SetMobjState` with no range check (p_enemy.c:3505, :3530, :3551,
/// :3576, :3597, :3621 -- an out-of-table index is UB there, while this
/// port's `P_SetMobjState` would panic on the table access). Refusing
/// the jump keeps every in-table value bit-exact; `S_NULL` (state 0)
/// stays in-table, exactly like the reference.
fn jump_state_in_table(state: c_int) -> bool { (0..NUMSTATES as c_int).contains(&state) }

/// The shared in-sight jump arm of `A_JumpIfTargetInSight` /
/// `A_JumpIfTracerInSight` (dsda `p_enemy.c:3526-3530` / `:3572-3576`,
/// the twins differ only in the mark slot): the FOV cone gate first
/// ("Check FOV first since it's faster"), 0 = all directions
/// (spec.md:332/:346), then line of sight, and only then the jump.
/// [`check_fov`] runs `R_PointToAngle2`, the finetangent projection
/// the developer annex mandates for demo-compatible ports
/// (`developer_spec.md:255/:268/:401/:416` name the same approximation
/// for the attack-family args -- never true 3D math).
///
/// # Safety
///
/// `actor` and `mark` must be live `mobj_t`s with valid `subsector`s.
unsafe fn jump_if_in_sight(actor: *mut mobj_t, mark: *mut mobj_t, fov: angle_t, state: c_int)
{
    if fov > 0 && check_fov(actor, mark, fov) == 0 { return; }

    // The guard sits past the sight call so the reference's observable
    // side-effect order (FOV, sight, jump) survives it.
    if P_CheckSight(actor, mark) != 0 && jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfHealthBelow` (dsda `p_enemy.c:3489-3507`): jumps to
/// `args[0]` when the caller's health is STRICTLY below `args[1]`
/// (spec.md:335 -- threshold 69 jumps at 68 or lower, `==` never
/// jumps). No chase continuation on the FALSE arm.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_JumpIfHealthBelow")]
#[export_name = "A_JumpIfHealthBelow"]
pub unsafe extern "C" fn action_jump_if_health_below(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let state  = args[0] as c_int;
    let health = args[1] as c_int;

    if (*actor).health < health && jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfTargetInSight` (dsda `p_enemy.c:3509-3532`): jumps to
/// `args[0]` when the caller's target is in line-of-sight, gated by
/// the `args[1]` FOV cone in fixed-point degrees (0 = all directions).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target` and
/// `state`; a non-null `target` must be a live `mobj_t`.
#[doc(alias = "A_JumpIfTargetInSight")]
#[export_name = "A_JumpIfTargetInSight"]
pub unsafe extern "C" fn action_jump_if_target_in_sight(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let state = args[0] as c_int;
    let fov = fixed_to_angle(args[1] as c_int);

    jump_if_in_sight(actor, (*actor).target, fov, state);
}

/// `A_JumpIfTargetCloser` (dsda `p_enemy.c:3534-3553`): jumps to
/// `args[0]` when the target's `P_AproxDistance` is STRICTLY below
/// `args[1]` (spec.md:350 -- 69.0 jumps at 68.0 or lower, `==` never
/// jumps; the reference compares the threshold against the approximate
/// xy distance, never a 3D measure).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target` and
/// `state`.
#[doc(alias = "A_JumpIfTargetCloser")]
#[export_name = "A_JumpIfTargetCloser"]
pub unsafe extern "C" fn action_jump_if_target_closer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let state    = args[0] as c_int;
    let distance = args[1] as c_int;

    if distance >
        P_AproxDistance((*actor).x - (*(*actor).target).x, (*actor).y - (*(*actor).target).y) &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfTracerInSight` (dsda `p_enemy.c:3555-3578`): the tracer
/// twin of `A_JumpIfTargetInSight` -- same FOV cone and sight gate
/// against the caller's tracer (seek target).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `tracer` and
/// `state`; a non-null `tracer` must be a live `mobj_t`.
#[doc(alias = "A_JumpIfTracerInSight")]
#[export_name = "A_JumpIfTracerInSight"]
pub unsafe extern "C" fn action_jump_if_tracer_in_sight(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).tracer.is_null() { return; }

    let args = state_args(actor);
    let state = args[0] as c_int;
    let fov = fixed_to_angle(args[1] as c_int);

    jump_if_in_sight(actor, (*actor).tracer, fov, state);
}

/// `A_JumpIfTracerCloser` (dsda `p_enemy.c:3580-3599`): the tracer
/// twin of `A_JumpIfTargetCloser` -- STRICTLY below the `args[1]`
/// threshold (spec.md:365), approximate xy distance.
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `tracer` and
/// `state`.
#[doc(alias = "A_JumpIfTracerCloser")]
#[export_name = "A_JumpIfTracerCloser"]
pub unsafe extern "C" fn action_jump_if_tracer_closer(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).tracer.is_null() { return; }

    let args = state_args(actor);
    let state    = args[0] as c_int;
    let distance = args[1] as c_int;

    if distance >
        P_AproxDistance((*actor).x - (*(*actor).tracer).x, (*actor).y - (*(*actor).tracer).y) &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

/// `A_JumpIfFlagsSet` (dsda `p_enemy.c:3601-3622`): jumps to `args[0]`
/// when the caller carries ALL of `args[1]` standard flags and ALL of
/// `args[2]` mbf21 flags (spec.md:363 -- AND, never OR; the reference
/// expression is the `(flags & mask) == flags` mask equality,
/// p_enemy.c:3619-3620). The post-pass already translated the two flag
/// args against the engine layouts (dsda `d_deh.c:3469-3473`:
/// args[1] against `deh_mobjflags_standard`, args[2] against
/// `deh_mobjflags_mbf21`; this tree's landed twin
/// `deh/apply.rs` `flag_arg_kind` shape 1). Zero masks are vacuously
/// set (`x & 0 == 0`), so `(state, 0, 0)` is an unconditional jump --
/// the reference's own arithmetic, carried verbatim.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_JumpIfFlagsSet")]
#[export_name = "A_JumpIfFlagsSet"]
pub unsafe extern "C" fn action_jump_if_flags_set(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let state  = args[0] as c_int;
    let flags  = args[1] as u64;
    let flags2 = args[2] as u64;

    // The standard masks read this tree's 32-bit `flags` store
    // zero-extended: the post-pass translation emits only masks inside
    // it (`STANDARD_MOBJ_FLAG_MNEMONICS` tops out at 0x40000000), so no
    // bit above bit 31 can ever be asked for.  The mbf21 half reads the
    // PER-THING word (the T3c ruling: dsda `actor->flags2`,
    // `p_mobj.h:394`; the runtime `mobj_t` carries its own `flags2: u64`
    // seeded at spawn -- see `p_telept::mobj_t::flags2` for the ruling
    // and the rejected alternatives).
    if ((*actor).flags as c_uint as u64 & flags) == flags &&
        ((*actor).flags2 & flags2) == flags2 &&
        jump_state_in_table(state) { P_SetMobjState(actor, state); }
}

//* --- Batch 3: the flag mutators -------------------------------------------
//* `A_AddFlags` / `A_RemoveFlags` (dsda `p_enemy.c:3624-3686`, spec.md:365 /
//* :371). The T3b note that used to sit here (the per-type
//* `MOBJ_EXT[mobjtype]` read behind `A_JumpIfFlagsSet`) is dissolved by the
//* T3c representation ruling: dsda's `actor->flags2` is PER THING
//* (`p_mobj.h:394`), so the runtime `mobj_t` now carries its own
//* `flags2: u64` word -- appended past the vanilla tail, seeded per thing at
//* spawn from the info-level `MOBJ_EXT` column (`p_mobj/spawn.rs`, mirroring
//* dsda `p_mobj.c:1740`), and mutated per thing by the two bodies below.
//* The full ruling and the rejected alternatives (pointer-keyed shadow
//* table; patch-grammar unreachability) are recorded on
//* `p_telept::mobj_t::flags2`. Both flag words read the per-thing stores
//* directly, exactly like the reference's `actor->flags` / `actor->flags2`
//* field accesses (`p_enemy.c:3649-3650`, `:3681-3682`).
/// `A_AddFlags` (dsda `p_enemy.c:3630-3654`): ORs `args[0]` into the
/// caller's standard `flags` word and `args[1]` into its per-thing
/// mbf21 `flags2` word (spec.md:365). Both args are MASKS by the time
/// the body runs -- the post-pass translated them against the engine
/// tables (`d_deh.c:3464-3468`: args[0] via `deh_mobjflags_standard`,
/// args[1] via `deh_mobjflags_mbf21`; this tree's landed twin
/// `deh/apply.rs` `flag_arg_kind` shape 0) -- so the body is a plain
/// field OR, no shift/ordinal decode (the reference reads
/// `actor->state->args[0]` as a `uint64_t` mask and ORs it verbatim,
/// `p_enemy.c:3638` + `:3649`). Adding `MF_NOBLOCKMAP` or
/// `MF_NOSECTOR` unlinks the thing from the blockmap first and
/// relinks after (`:3646-3647` + `:3652-3653`), because a link pass
/// running with the new flag set would skip it -- the relink re-enters
/// through `P_SetThingPosition`, which honors the now-set flag and
/// leaves the thing out.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_AddFlags")]
#[export_name = "A_AddFlags"]
pub unsafe extern "C" fn action_add_flags(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let flags: u64  = args[0] as u64;
    let flags2: u64 = args[1] as u64;

    // The reference's own update_blockmap expression (p_enemy.c:3643-3644):
    // relink only when a hide-from-spatial-query flag is newly ADDED.
    let update_blockmap =
        (flags & MF_NOBLOCKMAP as u64) != 0 && ((*actor).flags as u64 & MF_NOBLOCKMAP as u64) == 0 ||
        (flags & MF_NOSECTOR as u64) != 0 && ((*actor).flags as u64 & MF_NOSECTOR as u64) == 0;

    if update_blockmap { P_UnsetThingPosition(actor as *mut CffiMobj); }

    // `actor->flags |= flags` computes in `uint64_t` and wraps back
    // into the 32-bit store (p_enemy.c:3649); the post-pass masks top
    // out at bit 30 (`STANDARD_MOBJ_FLAG_MNEMONICS` -> FRIEND
    // 0x40000000), so the truncating cast is exact.
    (*actor).flags |= flags as c_int;
    (*actor).flags2 |= flags2;

    if update_blockmap { P_SetThingPosition(actor as *mut CffiMobj); }
}

/// `A_RemoveFlags` (dsda `p_enemy.c:3662-3686`): the mirror of
/// [`action_add_flags`] -- clears `args[0]` from the standard `flags`
/// word and `args[1]` from the per-thing mbf21 `flags2` word
/// (spec.md:371), relinking through the blockmap when `MF_NOBLOCKMAP`
/// or `MF_NOSECTOR` is newly REMOVED (`p_enemy.c:3675-3676`: the link
/// test flips to `&& (actor->flags & ...)`, so the churn happens only
/// when the thing currently carries the flag being cleared).
///
/// # Safety
///
/// `actor` must be non-null with a valid `state`.
#[doc(alias = "A_RemoveFlags")]
#[export_name = "A_RemoveFlags"]
pub unsafe extern "C" fn action_remove_flags(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);
    let flags: u64  = args[0] as u64;
    let flags2: u64 = args[1] as u64;

    // The reference's own update_blockmap expression (p_enemy.c:3675-3676):
    // relink only when a hide-from-spatial-query flag is newly REMOVED.
    let update_blockmap =
        (flags & MF_NOBLOCKMAP as u64) != 0 && ((*actor).flags as u64 & MF_NOBLOCKMAP as u64) != 0 ||
        (flags & MF_NOSECTOR as u64) != 0 && ((*actor).flags as u64 & MF_NOSECTOR as u64) != 0;

    if update_blockmap { P_UnsetThingPosition(actor as *mut CffiMobj); }

    // `actor->flags &= ~flags` in the reference (p_enemy.c:3681-3682);
    // same truncation reasoning as the add twin.
    (*actor).flags &= !(flags as c_int);
    (*actor).flags2 &= !flags2;

    if update_blockmap { P_SetThingPosition(actor as *mut CffiMobj); }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use super::*;

    use crate::doom::c_ffi as cffi;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::compat::demo::clear_boom_demo_state;

    use crate::doom::deh::mbf21::{MobjMbf21, StateMbf21};

    use crate::doom::info::
    {
        MF_COUNTKILL, MF_NOCLIP, MT_TROOP, S_POSS_RAISE1, S_VILE_HEAL1, S_VILE_HEAL2, NUMMOBJTYPES,
    };

    use crate::doom::p_setup::{
        nodes, numnodes, numsectors, numsubsectors, rejectmatrix, sectors, segs, subsectors,
    };

    use crate::doom::r_main::validcount;

    use crate::doom::tables::ANG90;

    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// A fabricated minimal map world under the shared engine-statics
    /// lock: one sector, one empty subsector (`numnodes = 0` routes both
    /// `R_PointInSubsector` and the sight BSP straight to it, and the
    /// zeroed REJECT row leaves the pair visible), and a 4x4 empty
    /// blockmap at origin 0. Every global it re-points is restored on
    /// drop, along with the complevel, the demo state and the mbf21
    /// side tables -- leave no trace under the lock.
    struct World
    {
        _lock: std::sync::MutexGuard<'static, ()>,
        // Keeps the fabricated buffers alive for the whole test.
        _sector_box: Box<[cffi::sector_t; 1]>,
        _subsector_box: Box<[cffi::subsector_t; 1]>,
        _reject_box: Box<[u8; 64]>,
        _links_box: Box<[*mut c_void; 16]>,
        _nodes_box: Box<[cffi::node_t; 1]>,
        _segs_box: Box<[cffi::seg_t; 1]>,
        old: Snapshot
    }

    struct Snapshot
    {
        sectors: *mut cffi::sector_t,
        numsectors: c_int,
        subsectors: *mut cffi::subsector_t,
        numsubsectors: c_int,
        nodes: *mut cffi::node_t,
        numnodes: c_int,
        segs: *mut cffi::seg_t,
        rejectmatrix: *mut u8,
        validcount: c_int,
        deathmatch: c_int,
        bmaporgx: c_int,
        bmaporgy: c_int,
        bmapwidth: c_int,
        bmapheight: c_int,
        blocklinks: *mut *mut c_void,
        corpsehit: *mut mobj_t,
        vileobj: *mut mobj_t,
        viletryx: fixed_t,
        viletryy: fixed_t,
        state_ext: [StateMbf21; NUMSTATES],
        mobj_ext: [MobjMbf21; NUMMOBJTYPES],
        action6: Option<unsafe extern "C" fn()>,
        action7: Option<unsafe extern "C" fn()>
    }

    impl World
    {
        fn install() -> World
        {
            let lock = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

            // Pin the demo state the mbf21 queries read (the comp
            // vector defaults clear: the heal probes take the
            // ghost-FIX arm, like a 221 demo with no comp set).
            clear_boom_demo_state();
            set_live_complevel(Complevel::Mbf21);

            // SAFETY: read-only views of each global under the lock;
            // the writes below re-point them for this test and Drop
            // puts every value back.
            let old = Snapshot
            {
                sectors: unsafe { std::ptr::addr_of!(sectors).read() },
                numsectors: unsafe { numsectors },
                subsectors: unsafe { std::ptr::addr_of!(subsectors).read() },
                numsubsectors: unsafe { numsubsectors },
                nodes: unsafe { std::ptr::addr_of!(nodes).read() },
                numnodes: unsafe { numnodes },
                segs: unsafe { std::ptr::addr_of!(segs).read() },
                rejectmatrix: unsafe { std::ptr::addr_of!(rejectmatrix).read() },
                validcount: unsafe { validcount },
                deathmatch: unsafe { deathmatch },
                bmaporgx: unsafe { bmaporgx },
                bmaporgy: unsafe { bmaporgy },
                bmapwidth: unsafe { bmapwidth },
                bmapheight: unsafe { bmapheight },
                blocklinks: unsafe { std::ptr::addr_of!(blocklinks).read() },
                corpsehit: unsafe { corpsehit },
                vileobj: unsafe { vileobj },
                viletryx: unsafe { viletryx },
                viletryy: unsafe { viletryy },
                state_ext: unsafe { std::ptr::addr_of!(STATE_EXT).read() },
                mobj_ext: unsafe { std::ptr::addr_of!(crate::doom::deh::mbf21::MOBJ_EXT).read() },
                action6: unsafe { std::ptr::addr_of!(states[6].action).read() },
                // Frame 7: the T3c e2e resolves A_RemoveFlags here.
                action7: unsafe { std::ptr::addr_of!(states[7].action).read() }
            };

            let mut sector_box: Box<[cffi::sector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::sector_t; 1]>()) };
            let mut subsector_box: Box<[cffi::subsector_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::subsector_t; 1]>()) };
            let mut reject_box: Box<[u8; 64]> = unsafe { Box::new(std::mem::zeroed::<[u8; 64]>()) };
            let mut links_box: Box<[*mut c_void; 16]> =
                unsafe { Box::new(std::mem::zeroed::<[*mut c_void; 16]>()) };
            let mut nodes_box: Box<[cffi::node_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::node_t; 1]>()) };
            let mut segs_box: Box<[cffi::seg_t; 1]> =
                unsafe { Box::new(std::mem::zeroed::<[cffi::seg_t; 1]>()) };

            let sector_ptr: *mut cffi::sector_t = sector_box.as_mut_ptr();

            (*subsector_box)[0].sector = sector_ptr as *mut c_void;

            unsafe
            {
                sectors = sector_ptr;
                numsectors = 1;
                subsectors = subsector_box.as_mut_ptr();
                numsubsectors = 1;
                // numnodes = 0: `R_PointInSubsector` returns
                // `subsectors[0]` and `P_CheckSight`'s BSP entry
                // `P_CrossBSPNode(-1)` lands on `P_CrossSubsector(0)`,
                // whose `numlines = 0` leaves the ray visible.
                nodes = nodes_box.as_mut_ptr();
                numnodes = 0;
                segs = segs_box.as_mut_ptr();
                rejectmatrix = reject_box.as_mut_ptr();
                bmaporgx = 0;
                bmaporgy = 0;
                bmapwidth = 4;
                bmapheight = 4;
                blocklinks = links_box.as_mut_ptr();
            }

            World
            {
                _lock: lock,
                _sector_box: sector_box,
                _subsector_box: subsector_box,
                _reject_box: reject_box,
                _links_box: links_box,
                _nodes_box: nodes_box,
                _segs_box: segs_box,
                old
            }
        }

        /// Links `thing` into blockmap cell `(x, y)`.
        fn link_thing(&mut self, x: c_int, y: c_int, thing: *mut mobj_t)
        {
            unsafe
            {
                let index = (y * bmapwidth + x) as isize; *
                self._links_box.as_mut_ptr().offset(index) = thing as *mut c_void;
            }
        }
    }

    impl Drop for World
    {
        fn drop(&mut self)
        {
            unsafe
            {
                sectors = self.old.sectors;
                numsectors = self.old.numsectors;
                subsectors = self.old.subsectors;
                numsubsectors = self.old.numsubsectors;
                nodes = self.old.nodes;
                numnodes = self.old.numnodes;
                segs = self.old.segs;
                rejectmatrix = self.old.rejectmatrix;
                validcount = self.old.validcount;
                deathmatch = self.old.deathmatch;
                bmaporgx = self.old.bmaporgx;
                bmaporgy = self.old.bmaporgy;
                bmapwidth = self.old.bmapwidth;
                bmapheight = self.old.bmapheight;
                blocklinks = self.old.blocklinks;
                corpsehit = self.old.corpsehit;
                vileobj = self.old.vileobj;
                viletryx = self.old.viletryx;
                viletryy = self.old.viletryy;
                std::ptr::addr_of_mut!(STATE_EXT).write(self.old.state_ext);
                std::ptr::addr_of_mut!(crate::doom::deh::mbf21::MOBJ_EXT).write(self.old.mobj_ext);
                std::ptr::addr_of_mut!(states[6].action).write(self.old.action6);
                std::ptr::addr_of_mut!(states[7].action).write(self.old.action7);
            }

            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
        }
    }

    /// A zeroed heap mobj with a zeroed heap info record.
    unsafe fn mobj() -> *mut mobj_t
    {
        let mo = Box::into_raw(Box::new(std::mem::zeroed::<mobj_t>()));

        (*mo).info = Box::into_raw(Box::new(std::mem::zeroed::<MobjInfo>()))
            as *mut crate::doom::p_telept::mobjinfo_t;
        mo
    }

    /// The info record of a fabricated mobj, typed for field writes.
    unsafe fn info_of(mo: *mut mobj_t) -> *mut MobjInfo { (*mo).info as *mut MobjInfo }

    /// Points `mo` at `states[slot]` and writes `args` into the
    /// matching `STATE_EXT` row (what the deh post-pass leaves behind
    /// for a patch-authored frame).
    unsafe fn arm_args(mo: *mut mobj_t, slot: c_int, args: [i64; 8])
    {
        (*mo).state =
            std::ptr::addr_of!(states[slot as usize]) as *mut crate::doom::p_telept::state_t;
        STATE_EXT[slot as usize].args = args;
    }

    /// Points `mo` at a fabricated subsector (the sound flood and
    /// `P_CheckSight`'s sector lookup both go through it).
    unsafe fn place_subsector(mo: *mut mobj_t, sub: *mut cffi::subsector_t)
        { (*mo).subsector = sub as *mut crate::doom::p_telept::subsector_t; }

    /// PINS the FixedToAngle helper against dsda tables.h:113-117:
    /// 65536 fixed degrees = ANG1 BAM (1 degree); the multiply wraps
    /// in u64 exactly like the reference's cast, so a full 360 fixed
    /// degrees lands at the truncated 360*ANG1, not a clean zero.
    #[test]
    fn fixed_to_angle_matches_the_reference_helper()
    {
        assert_eq!(ANG1, 0x2000_0000 / 45);
        assert_eq!(fixed_to_angle(FRACUNIT), ANG1);
        assert_eq!(fixed_to_angle(2 * FRACUNIT), 2 * ANG1);
        assert_eq!(fixed_to_angle(360 * FRACUNIT), 360 * ANG1);
    }

    /// A_SeekTracer (dsda p_enemy.c:3438-3454 + p_mobj.c:3237-3306):
    /// the missile turns toward its tracer by the clamped arg angle,
    /// recomputes xy momentum from the new angle, and homes momz on the
    /// target's vertical CENTER (the seekcenter z rule,
    /// developer_spec.md:299-301).
    #[test]
    fn seek_tracer_turns_and_homes_on_the_center()
    {
        let _world = World::install();

        unsafe
        {
            let missile = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).x = 10 * FRACUNIT;
            (*target).z = 0;
            (*target).height = 56 * FRACUNIT;
            // Missile info speeds are plain ints (MT_TRACER carries 10);
            // FixedMul puts them into fixed-point momentum.
            (*info_of(missile)).speed = 10;
            (*missile).angle = ANG90;
            (*missile).tracer = target;
            // Args: threshold 0 (always seek), max turn 2 fixed degrees.
            arm_args(missile, S_VILE_HEAL1, [FRACUNIT as i64, 2 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            action_seek_tracer(missile);

            // The target sits due east of the north-facing missile:
            // counter-clockwise, delta ANG90 halves then clamps to the
            // 2-degree turn.
            let turn = fixed_to_angle(2 * FRACUNIT);
            assert_eq!((*missile).angle, ANG90 - turn, "one clamped 2-degree step");
            assert_eq!((*missile).tracer, target, "a live target stays");

            // Momentum recomputed from the new angle.
            let idx = ((*missile).angle >> ANGLETOFINESHIFT) as usize;
            assert_eq!(
                (*missile).momx,
                FixedMul(10, *finecosine.0.add(idx)),
                "momx follows the new angle"
            );
            assert_eq!((*missile).momy, FixedMul(10, finesine[idx]));

            // seekcenter: momz = (target.z + target.height/2 - z) / dist,
            // dist = P_AproxDistance / speed, clamped to >= 1.
            let dist = P_AproxDistance((*target).x - (*missile).x, (*target).y - (*missile).y);
            let dist = (dist as c_int / 10).max(1);
            let expected = ((*target).z + (*target).height / 2 - (*missile).z) / dist;
            assert_eq!((*missile).momz, expected, "z homes on the vertical center");
        }
    }

    /// A_SeekTracer's dead-target arm (dsda p_mobj.c:3250-3255): a
    /// tracer that lost MF_SHOOTABLE is dropped and nothing turns.
    #[test]
    fn seek_tracer_drops_a_dead_tracer()
    {
        let _world = World::install();

        unsafe
        {
            let missile = mobj();
            let corpse = mobj();
            (*info_of(missile)).speed = 10;
            (*missile).angle = ANG90;
            (*missile).tracer = corpse;
            arm_args(missile, S_VILE_HEAL1, [0, 0, 0, 0, 0, 0, 0, 0]);

            action_seek_tracer(missile);

            assert!((*missile).tracer.is_null(), "the dead tracer is dropped");
            assert_eq!((*missile).angle, ANG90, "no turn without a live target");
            assert_eq!((*missile).momx, 0, "no momentum rewrite either");
        }
    }

    /// A_ClearTracer (dsda p_enemy.c:3477-3482): nulls the tracer at
    /// the mbf21 tier and is a no-op below it.
    #[test]
    fn clear_tracer_nulls_at_the_tier_and_noops_below()
    {
        let mut world = World::install();

        unsafe
        {
            let mo = mobj();
            (*mo).tracer = mo;
            arm_args(mo, S_VILE_HEAL1, [0; 8]);

            action_clear_tracer(mo);
            assert!((*mo).tracer.is_null(), "the tracer clears at Mbf21");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let mo = mobj();
            (*mo).tracer = mo;
            action_clear_tracer(mo);
            assert!(!(*mo).tracer.is_null(), "below the tier the body no-ops");
        }

        let _ = &mut world;
    }

    /// A_NoiseAlert (dsda p_enemy.c:3406-3415): floods the actor's
    /// sector with the target as the sound target at the mbf21 tier;
    /// no-op below the tier and without a target.
    #[test]
    fn noise_alert_floods_the_sector_at_the_tier_only()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*actor).target = target;
            place_subsector(actor, world._subsector_box.as_mut_ptr());

            let before = validcount;
            action_noise_alert(actor);

            let sector = &world._sector_box[0];
            assert_eq!(sector.soundtarget, target as *mut c_void, "the flood stamps the target");
            assert_eq!(sector.soundtraversed, 1, "one unblocked crossing");
            assert_eq!(sector.validcount, before + 1, "the flood bumps validcount");
            let flooded = validcount;
            assert_eq!(flooded, before + 1);

            // Without a target: no flood.
            (*actor).target = std::ptr::null_mut();
            let before = validcount;
            action_noise_alert(actor);
            let after = validcount;
            assert_eq!(after, before, "no target, no flood");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*actor).target = target;
            place_subsector(actor, world._subsector_box.as_mut_ptr());

            let before = validcount;
            let stamped = world._sector_box[0].soundtarget;
            action_noise_alert(actor);
            let after = validcount;
            assert_eq!(after, before, "below the tier the body no-ops");
            assert_eq!(
                world._sector_box[0].soundtarget,
                stamped,
                "the sector stamp is untouched below the tier"
            );
        }
    }

    /// A_FindTracer's no-op arms: below the tier, and when a tracer is
    /// already held (spec.md:384-385 -- re-acquiring requires
    /// A_ClearTracer first). The validcount snapshot proves the sight
    /// stage never ran.
    #[test]
    fn find_tracer_noops_below_the_tier_and_with_a_tracer()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let owner = mobj();
            let candidate = mobj();
            (*candidate).flags = MF_SHOOTABLE | MF_FRIEND;
            (*actor).target = owner;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            world.link_thing(1, 1, candidate);
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(candidate, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [0, 10, 0, 0, 0, 0, 0, 0]);

            // Already holding a tracer: the search never starts.
            (*actor).tracer = owner;
            let before = validcount;
            action_find_tracer(actor);
            assert_eq!((*actor).tracer, owner, "the held tracer is kept");
            let after = validcount;
            assert_eq!(after, before, "no sight call");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let owner = mobj();
            let candidate = mobj();
            (*candidate).flags = MF_SHOOTABLE;
            (*actor).target = owner;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            world.link_thing(1, 1, candidate);
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(candidate, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [0, 10, 0, 0, 0, 0, 0, 0]);

            let before = validcount;
            action_find_tracer(actor);
            assert!((*actor).tracer.is_null(), "below the tier the body no-ops");
            let after = validcount;
            assert_eq!(after, before, "no sight call");
        }
    }

    /// A_FindTracer's positive acquisition: the in-cell shootable
    /// candidate on the other team passes the ladder and the (visible)
    /// sight check.
    #[test]
    fn find_tracer_acquires_the_visible_candidate()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let owner = mobj();
            let candidate = mobj();
            (*candidate).flags = MF_SHOOTABLE | MF_FRIEND;
            (*actor).target = owner;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            world.link_thing(1, 1, candidate);
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(candidate, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [0, 10, 0, 0, 0, 0, 0, 0]);

            action_find_tracer(actor);
            assert_eq!((*actor).tracer, candidate, "the candidate is acquired");
        }
    }

    /// A_FindTracer's team ladder with BOTH deathmatch-player
    /// exception branches (developer_spec.md:315-323): equal FRIEND
    /// bits on a player pair skip in co-op (the candidate never reaches
    /// the sight stage) and are EXEMPT in deathmatch (the MBF quirk:
    /// players carry MF_FRIEND even in DM); the infighting exception
    /// (candidate IS the owner's target) also skips the skip.
    #[test]
    fn find_tracer_team_skips_honor_the_dm_and_infight_exceptions()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let owner = mobj();
            let candidate = mobj();
            // The MBF quirk pair: both sides carry MF_FRIEND (players do
            // even in deathmatch).
            (*owner).flags = MF_FRIEND;
            (*candidate).flags = MF_SHOOTABLE | MF_FRIEND;
            // A never-dereferenced player marker (only the null test
            // reads it): a dangling NonNull keeps the lint quiet.
            let player_stub = std::ptr::NonNull::<u8>::dangling().
                cast::<crate::doom::p_telept::player_s>().
                as_ptr();
            (*owner).player = player_stub;
            (*candidate).player = player_stub;
            (*actor).target = owner;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            world.link_thing(1, 1, candidate);
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(candidate, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [0, 10, 0, 0, 0, 0, 0, 0]);

            // Co-op: same team, no exception -> skipped before sight.
            deathmatch = 0;
            let before = validcount;
            action_find_tracer(actor);
            assert!((*actor).tracer.is_null(), "the co-op teammate is skipped");
            let after = validcount;
            assert_eq!(after, before, "the skip fires before the sight stage");

            // Deathmatch: the player pair is exempt -> acquired.
            deathmatch = 1;
            action_find_tracer(actor);
            assert_eq!((*actor).tracer, candidate, "the DM player exception exempts the pair");

            // Infighting: the candidate IS the owner's target -> exempt
            // even in co-op.
            (*actor).tracer = std::ptr::null_mut();
            deathmatch = 0;
            (*owner).target = candidate;
            action_find_tracer(actor);
            assert_eq!((*actor).tracer, candidate, "the infighting exception exempts the pair");
        }
    }

    /// A_FindTracer's FOV arg (spec.md:380-381): a candidate outside
    /// the cone is skipped before the sight stage; an in-cone one at
    /// the same spot is acquired.
    #[test]
    fn find_tracer_fov_excludes_out_of_cone_candidates()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let owner = mobj();
            let north = mobj();
            (*north).flags = MF_SHOOTABLE | MF_FRIEND;
            (*actor).target = owner;
            (*actor).angle = 0; // facing east
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*north).x = 192 * FRACUNIT;
            (*north).y = 192 * FRACUNIT + 10 * FRACUNIT; // due north: ANG90 away
            world.link_thing(1, 1, north);
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(north, world._subsector_box.as_mut_ptr());
            // 45 fixed degrees of cone around the facing.
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 10, 0, 0, 0, 0, 0, 0]);

            let before = validcount;
            action_find_tracer(actor);
            assert!((*actor).tracer.is_null(), "the out-of-cone candidate is skipped");
            let after = validcount;
            assert_eq!(after, before, "the FOV skip fires before the sight stage");

            // An in-cone candidate at the same distance is acquired.
            let east = mobj();
            (*east).flags = MF_SHOOTABLE | MF_FRIEND;
            (*east).x = 192 * FRACUNIT + 10 * FRACUNIT;
            (*east).y = 192 * FRACUNIT;
            place_subsector(east, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, east);
            action_find_tracer(actor);
            assert_eq!((*actor).tracer, east, "the in-cone candidate is acquired");
        }
    }

    /// A_HealChase's not-healable branch (dsda p_enemy.c:3434-3435):
    /// with no movement direction the heal probe is skipped and the
    /// body falls through to A_Chase -- pinned by A_Chase's own
    /// first-writes (the reactiontime decrement and the melee-state
    /// landing on the actor).
    #[test]
    fn heal_chase_falls_through_to_a_chase_when_not_healable()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).target = target;
            (*actor).reactiontime = 7;
            (*actor).movedir = DI_NODIR;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            // The melee arm is A_Chase's first safe exit on a fabricated
            // actor: target in melee range + visible -> a state write to
            // this no-action, tic-holding state and a return.
            (*info_of(actor)).meleestate = S_VILE_HEAL2;
            arm_args(actor, S_VILE_HEAL1, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);

            action_heal_chase(actor);

            assert_eq!((*actor).reactiontime, 6, "A_Chase ran (reactiontime decremented)");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "A_Chase's melee arm took the actor's state"
            );
            let hit = corpsehit;
            assert!(hit.is_null(), "no corpse was probed");
        }
    }

    /// A_HealChase's raise (dsda p_enemy.c:1941-2036): the blockmap
    /// probe finds the settleable corpse, the actor jumps to the
    /// args[0] state, and the corpse raises at its info dimensions
    /// (the ghost-FIX arm), with the healer's friend bit transferred.
    #[test]
    fn heal_chase_raises_the_corpse_and_jumps_to_the_arg_state()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let corpse = mobj();
            (*actor).movedir = 0; // DI_EAST
            (*actor).reactiontime = 5;
            // Info speeds are plain ints; radii are fixed-point.
            (*info_of(actor)).speed = 16;
            (*info_of(actor)).radius = 16 * FRACUNIT;
            (*corpse).flags = MF_CORPSE | MF_NOCLIP | MF_COUNTKILL | MF_SHOOTABLE;
            (*corpse).tics = -1;
            (*corpse).x = 2 * FRACUNIT;
            (*info_of(corpse)).raisestate = S_POSS_RAISE1;
            (*info_of(corpse)).radius = 16 * FRACUNIT;
            (*info_of(corpse)).height = 56 * FRACUNIT;
            (*info_of(corpse)).spawnhealth = 20;
            (*info_of(corpse)).flags = MF_COUNTKILL;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(corpse, world._subsector_box.as_mut_ptr());
            world.link_thing(0, 0, corpse);
            // args: heal state + sound 0 (bogus ids are dropped before
            // any origin deref, so the sound leg stays inert in-test).
            arm_args(actor, S_VILE_HEAL1, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);

            action_heal_chase(actor);

            let hit = corpsehit;
            assert_eq!(hit, corpse, "the probe selected the corpse");
            assert_eq!((*corpse).momx, 0, "the corpse settles");
            assert_eq!((*corpse).momy, 0);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the actor jumped to the args[0] heal state"
            );
            assert_eq!(
                (*corpse).state,
                (std::ptr::addr_of!(states[S_POSS_RAISE1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the corpse entered its raisestate"
            );
            // The ghost-FIX arm (comp_vile clear at the mbf21 default):
            // info dimensions, not the vanilla `height <<= 2`.
            assert_eq!((*corpse).height, 56 * FRACUNIT, "raised at info height");
            assert_eq!((*corpse).radius, 16 * FRACUNIT, "raised at info radius");
            assert_eq!((*corpse).flags, MF_COUNTKILL, "info flags, no FRIEND transfered");
            assert_eq!((*corpse).health, 20, "raised at spawn health");
            assert!((*corpse).target.is_null(), "the raised corpse has no target");
            assert_eq!((*actor).reactiontime, 5, "the heal replaced A_Chase");
        }
    }

    /// A_HealChase's heal-state guard: an out-of-table args[0] is
    /// reference UB (dsda p_enemy.c:3434 hands it straight to
    /// P_SetMobjState); this port refuses the raise and falls through
    /// to A_Chase instead of faulting.
    #[test]
    fn heal_chase_refuses_an_out_of_table_heal_state()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let corpse = mobj();
            (*actor).movedir = 0;
            (*actor).reactiontime = 7;
            (*info_of(actor)).speed = 16;
            (*info_of(actor)).radius = 16 * FRACUNIT;
            (*info_of(actor)).meleestate = S_VILE_HEAL2;
            (*actor).target = corpse;
            (*corpse).flags = MF_CORPSE | MF_NOCLIP | MF_COUNTKILL | MF_SHOOTABLE;
            (*corpse).tics = -1;
            (*corpse).x = 2 * FRACUNIT;
            (*info_of(corpse)).raisestate = S_POSS_RAISE1;
            (*info_of(corpse)).radius = 16 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(corpse, world._subsector_box.as_mut_ptr());
            world.link_thing(0, 0, corpse);
            arm_args(actor, S_VILE_HEAL1, [999_999, 0, 0, 0, 0, 0, 0, 0]);

            action_heal_chase(actor);

            let hit = corpsehit;
            assert!(hit.is_null(), "the raise was refused");
            assert_eq!((*actor).reactiontime, 6, "the body fell through to A_Chase");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "A_Chase's melee arm took the actor's state"
            );
        }
    }

    /// The end-to-end deh fixture: a real `[CODEPTR]` patch naming
    /// A_FindTracer plus a `Frame` Args line flows parse -> apply ->
    /// post-pass into `STATE_EXT`, and the BODY reads it -- the
    /// patched FOV excludes the out-of-cone candidate while the row
    /// default fills the unset range arg (10 map blocks).
    #[test]
    fn e2e_patch_args_reach_the_behavior()
    {
        let mut world = World::install();

        let patch = b"Frame 6\nArgs1 = 2949120\n\n[CODEPTR]\nFRAME 6 = A_FindTracer\n";
        let doc = crate::doom::deh::parse_document("e2e", patch);

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Resolution landed the pointer at apply time, tier-blind.
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[8];
            let body: Option<unsafe extern "C" fn()> = std::mem::transmute(row.action);
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    body.unwrap()
                ),
                "FRAME 6 resolved to the A_FindTracer body"
            );
            // The post-pass: the patch arg + the row default.
            assert_eq!(STATE_EXT[6].args[0], 2949120, "the patched FOV (45 degrees)");
            assert_eq!(STATE_EXT[6].args[1], 10, "the row default filled the range arg");

            // The behavior reads both: an east-facing missile skips the
            // north candidate (out of the 45-degree cone).
            let actor = mobj();
            let owner = mobj();
            let north = mobj();
            (*north).flags = MF_SHOOTABLE | MF_FRIEND;
            (*actor).target = owner;
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*north).x = 192 * FRACUNIT;
            (*north).y = 192 * FRACUNIT + 10 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(north, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, north);

            action_find_tracer(actor);
            assert!((*actor).tracer.is_null(), "the patched FOV excluded the candidate");
        }
    }

    //* --- Batch 2: the jump six ------------------------------------------------
    /// A_JumpIfHealthBelow's STRICTLY-below boundary (spec.md:335 --
    /// threshold 69 jumps at 68 or lower): `health == threshold` does
    /// NOT jump and the FALSE arm leaves the armed state untouched
    /// (the reference just returns, p_enemy.c:3504-3505 -- the
    /// fall-through happens when the state's tics expire, caller-side).
    #[test]
    fn jump_if_health_below_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            // At the threshold: no jump, the actor untouched.
            (*mo).health = 69;
            (*mo).tics = 77;
            arm_args(mo, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 69, 0, 0, 0, 0, 0, 0]);
            let armed = (*mo).state;

            action_jump_if_health_below(mo);

            assert_eq!((*mo).state, armed, "health == threshold does not jump");
            assert_eq!((*mo).tics, 77, "the FALSE arm touches no state field");

            // Strictly below: the jump fires.
            (*mo).health = 68;
            action_jump_if_health_below(mo);
            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "health 68 < 69 jumps"
            );

            // Re-armed, a negative health crosses the same strict test.
            (*mo).state = armed;
            (*mo).health = -5;
            action_jump_if_health_below(mo);
            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "negative health jumps too"
            );
        }
    }

    /// The shared jump guards: an out-of-table args[0] is reference UB
    /// (every jump hands it straight to P_SetMobjState, p_enemy.c:3505
    /// and friends) and is refused here instead of faulting; below the
    /// tier the body no-ops even on a TRUE condition.
    #[test]
    fn jump_bodies_guard_the_jump_state_and_the_tier()
    {
        let _world = World::install();

        unsafe
        {
            let mo = mobj();
            (*mo).health = 0;
            arm_args(mo, S_VILE_HEAL2, [999_999, 69, 0, 0, 0, 0, 0, 0]);
            let armed = (*mo).state;

            action_jump_if_health_below(mo);

            assert_eq!((*mo).state, armed, "the out-of-table jump state is refused");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let mo = mobj();
            (*mo).health = 0;
            arm_args(mo, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 69, 0, 0, 0, 0, 0, 0]);

            action_jump_if_health_below(mo);

            assert_eq!(
                (*mo).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "below the tier the TRUE condition still does not jump"
            );
        }
    }

    /// A_JumpIfTargetInSight's FOV boundary (spec.md:332): a target
    /// inside the 45-degree cone jumps, one outside it is refused
    /// BEFORE the sight stage (the validcount probe), and FOV 0 lifts
    /// the cone entirely (0 = all directions, so a due-north target
    /// past an east-facing actor still jumps on plain line-of-sight).
    /// The null-target arm no-ops (the reference's own guard,
    /// p_enemy.c:3519).
    #[test]
    fn jump_if_target_in_sight_honors_the_fov_cone_boundaries()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let east = mobj();
            (*actor).angle = 0; // facing east
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*east).flags = MF_SHOOTABLE;
            (*east).x = 192 * FRACUNIT + 10 * FRACUNIT; // dead ahead
            (*east).y = 192 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(east, world._subsector_box.as_mut_ptr());
            (*actor).target = east;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            action_jump_if_target_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the in-cone target jumps"
            );

            // Out of the cone: refused before the sight call runs.
            let north = mobj();
            (*north).flags = MF_SHOOTABLE;
            (*north).x = 192 * FRACUNIT;
            (*north).y = 192 * FRACUNIT + 10 * FRACUNIT; // due north: ANG90 away
            place_subsector(north, world._subsector_box.as_mut_ptr());
            (*actor).target = north;
            (*actor).state = std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;
            let before = validcount;

            action_jump_if_target_in_sight(actor);

            let after = validcount;
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the out-of-cone target does not jump"
            );
            assert_eq!(after, before, "the FOV gate fires before the sight stage");

            // FOV 0: no cone at all, the due-north target jumps on
            // sight alone.
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_target_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "FOV 0 checks all directions"
            );

            // Null target: the reference's own early return.
            (*actor).target = std::ptr::null_mut();
            (*actor).state = std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;
            let before = validcount;

            action_jump_if_target_in_sight(actor);

            let after = validcount;
            assert_eq!(after, before, "a null target never reaches the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the null-target arm leaves the state"
            );
        }
    }

    /// A_JumpIfTracerInSight (dsda p_enemy.c:3555-3578): the FOV cone
    /// gates the TRACER mark the same way, FOV 0 lifts it, and a null
    /// tracer no-ops before any sight work.
    #[test]
    fn jump_if_tracer_in_sight_honors_the_fov_cone_and_null_guard()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let east = mobj();
            (*actor).angle = 0;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*east).flags = MF_SHOOTABLE;
            (*east).x = 192 * FRACUNIT + 10 * FRACUNIT;
            (*east).y = 192 * FRACUNIT;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(east, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);

            // Null tracer: refused before the sight stage.
            let before = validcount;
            action_jump_if_tracer_in_sight(actor);
            let after = validcount;
            assert_eq!(after, before, "a null tracer never reaches the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the null-tracer arm leaves the state"
            );

            // In-cone tracer: jumps.
            (*actor).tracer = east;
            action_jump_if_tracer_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the in-cone tracer jumps"
            );

            // Out of the cone: refused before the sight stage.
            let north = mobj();
            (*north).flags = MF_SHOOTABLE;
            (*north).x = 192 * FRACUNIT;
            (*north).y = 192 * FRACUNIT + 10 * FRACUNIT;
            place_subsector(north, world._subsector_box.as_mut_ptr());
            (*actor).tracer = north;
            (*actor).state = std::ptr::addr_of!(states[S_VILE_HEAL2 as usize]) as *mut crate::doom::p_telept::state_t;
            let before = validcount;

            action_jump_if_tracer_in_sight(actor);

            let after = validcount;
            assert_eq!(after, before, "the FOV gate fires before the sight stage");
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL2 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the out-of-cone tracer does not jump"
            );

            // FOV 0: all directions.
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_tracer_in_sight(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "FOV 0 checks all directions"
            );
        }
    }

    /// A_JumpIfTargetCloser's STRICT threshold (spec.md:350 -- 69.0
    /// jumps at 68.0 or lower): the fabricated target sits 128 map
    /// units east, so `P_AproxDistance` reads exactly 128 * FRACUNIT
    /// and the `==` case must NOT jump; the null-target arm no-ops
    /// (p_enemy.c:3543).
    #[test]
    fn jump_if_target_closer_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).x = 128 * FRACUNIT;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 128 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);
            let armed = (*actor).state;

            // Exactly at the threshold: strictly-below means NO jump.
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "distance == threshold does not jump");

            // One unit past: no jump either.
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 127 * FRACUNIT as i64;
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "distance > threshold does not jump");

            // One unit inside: the jump fires.
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 129 * FRACUNIT as i64;
            action_jump_if_target_closer(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "distance < threshold jumps"
            );

            // Null target: the reference's own early return.
            (*actor).target = std::ptr::null_mut();
            (*actor).state = armed;
            action_jump_if_target_closer(actor);
            assert_eq!((*actor).state, armed, "the null-target arm leaves the state");
        }
    }

    /// A_JumpIfTracerCloser (dsda p_enemy.c:3580-3599): the STRICT
    /// threshold against the TRACER's approximate distance, plus the
    /// null-tracer early return.
    #[test]
    fn jump_if_tracer_closer_jumps_strictly_below_the_threshold()
    {
        let _world = World::install();

        unsafe
        {
            let actor = mobj();
            let tracer = mobj();
            (*tracer).x = 128 * FRACUNIT;
            (*actor).tracer = tracer;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 129 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]);
            let armed = (*actor).state;

            action_jump_if_tracer_closer(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "distance < threshold jumps"
            );

            // Back to the boundary: `==` must NOT jump.
            (*actor).state = armed;
            STATE_EXT[S_VILE_HEAL2 as usize].args[1] = 128 * FRACUNIT as i64;
            action_jump_if_tracer_closer(actor);
            assert_eq!((*actor).state, armed, "distance == threshold does not jump");

            // Null tracer: the reference's own early return.
            (*actor).tracer = std::ptr::null_mut();
            action_jump_if_tracer_closer(actor);
            assert_eq!((*actor).state, armed, "the null-tracer arm leaves the state");
        }
    }

    /// A_JumpIfFlagsSet end to end: a real `[CODEPTR]` patch naming it
    /// with NUMERIC flag args flows parse -> apply -> post-pass
    /// translation into `STATE_EXT` (args[1] against the standard
    /// table -> MF_SHOOTABLE, args[2] against the mbf21 table -> the
    /// positional LOGRAV bit, dsda d_deh.c:3469-3473), and the body
    /// reads the actor's per-thing `flags` and `flags2` words (the T3c
    /// ruling: dsda `actor->flags2`, `p_mobj.h:394` -- the test arms
    /// the word the way the `A_AddFlags` twin would mutate it):
    /// both masks satisfied jumps, each mask missing alone does not
    /// (the AND rule, spec.md:363).
    #[test]
    fn jump_if_flags_set_after_the_full_patch_path()
    {
        // The World binding keeps the engine-statics lock and the
        // snapshot restore alive to the end of the test.
        let _world = World::install();

        let patch = format!(
            "Frame 6\nArgs1 = {}\nArgs2 = 4\nArgs3 = 1\n\n[CODEPTR]\nFRAME 6 = A_JumpIfFlagsSet\n",
            S_VILE_HEAL1
        );
        let doc = crate::doom::deh::parse_document("flags-e2e", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // The translations: numeric bit 2 -> the standard table's
            // SHOOTABLE mask, numeric bit 0 -> the mbf21 table's LOGRAV.
            assert_eq!(STATE_EXT[6].args[0], S_VILE_HEAL1 as i64, "the jump state");
            assert_eq!(STATE_EXT[6].args[1], MF_SHOOTABLE as i64, "standard arg translated");
            assert_eq!(STATE_EXT[6].args[2], 0x1, "mbf21 arg translated");

            // Resolution landed the pointer at apply time, tier-blind.
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[15];
            let body: Option<unsafe extern "C" fn()> = std::mem::transmute(row.action);
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    body.unwrap()
                ),
                "FRAME 6 resolved to the A_JumpIfFlagsSet body"
            );

            let actor = mobj();
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            let armed = (*actor).state;

            // Both masks set: the jump fires.
            (*actor).flags = MF_SHOOTABLE;
            (*actor).flags2 = 0x1;
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "both masks satisfied jumps"
            );

            // The mbf21 mask missing: no jump.
            (*actor).state = armed;
            (*actor).flags2 = 0;
            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "the mbf21 mask missing does not jump");

            // The standard mask missing: no jump.
            (*actor).flags = 0;
            (*actor).flags2 = 0x1;
            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "the standard mask missing does not jump");
        }
    }

    /// A_JumpIfFlagsSet's mask equality is per-mask ALL-bits
    /// (`(flags & mask) == flags`, p_enemy.c:3619-3620): a PARTIAL
    /// standard mask does not jump; a zero-mask pair is vacuously
    /// satisfied, making `(state, 0, 0)` an unconditional jump -- the
    /// reference's own arithmetic.
    #[test]
    fn jump_if_flags_set_is_all_bits_per_mask()
    {
        use crate::doom::info::MF_TOUCHY;

        let _world = World::install();

        unsafe
        {
            let actor = mobj();
            (*actor).flags = MF_SHOOTABLE;
            (*actor).flags2 = 0x1;
            // Standard mask = SHOOTABLE | TOUCHY (0x10000004), actor
            // carries only SHOOTABLE: the AND falls short.
            arm_args(
                actor,
                S_VILE_HEAL2,
                [S_VILE_HEAL1 as i64, (MF_SHOOTABLE | MF_TOUCHY) as i64, 0x1, 0, 0, 0, 0, 0]
            );
            let armed = (*actor).state;

            action_jump_if_flags_set(actor);
            assert_eq!((*actor).state, armed, "a partial standard mask does not jump");

            // Both bits: the jump fires.
            (*actor).flags |= MF_TOUCHY;
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "the full standard mask jumps"
            );

            // Zero masks: vacuously satisfied -> unconditional jump.
            (*actor).state = armed;
            arm_args(actor, S_VILE_HEAL2, [S_VILE_HEAL1 as i64, 0, 0, 0, 0, 0, 0, 0]);
            action_jump_if_flags_set(actor);
            assert_eq!(
                (*actor).state,
                (std::ptr::addr_of!(states[S_VILE_HEAL1 as usize])
                    as *mut crate::doom::p_telept::state_t),
                "zero masks jump unconditionally"
            );
        }
    }

    //* --- Batch 3: A_AddFlags / A_RemoveFlags --------------------------------
    /// One-time zone/thinker boot for the spawn-defaults probe (the
    /// `p_genlin` conformance boot shape): the real `spawn_mobj`
    /// `Z_Malloc`s from `PU_LEVEL` and registers the thinker, both of
    /// which need the zone heap and the thinkercap.  Runs under the
    /// World's engine-statics lock like every sibling.
    fn boot_spawn_engine_once()
    {
        static BOOT: std::sync::Once = std::sync::Once::new();

        BOOT.call_once(
            | | unsafe
        {
            crate::doom::z_zone::Z_Init();
            crate::doom::p_tick::P_InitThinkers();
        }
        );
    }

    /// THE design-duty proof (the T3c representation ruling): two
    /// same-type things, one takes `A_AddFlags`, the other's mbf21
    /// word stays put.  dsda's `actor->flags2` is per thing
    /// (`p_mobj.h:394`), which the per-type `MOBJ_EXT` column could
    /// never express -- this test pins the per-thing semantics the
    /// landed `mobj_t::flags2` word provides.
    #[test]
    fn flag_mutators_two_things_of_one_type_diverge()
    {
        let _world = World::install();

        unsafe
        {
            let a = mobj();
            let b = mobj();
            // Same type on both -- the old per-type read would have
            // leaked the mutation into `b` through the shared row.
            (*a).mobjtype = MT_TROOP;
            (*b).mobjtype = MT_TROOP;
            arm_args(a, S_VILE_HEAL1, [0, 0x1, 0, 0, 0, 0, 0, 0]);

            action_add_flags(a);

            assert_eq!((*a).flags2, 0x1, "the mutated thing carries the bit");
            assert_eq!((*b).flags2, 0, "its sibling of the same type does not");
        }
    }

    /// A_AddFlags port fidelity (dsda p_enemy.c:3630-3654): both words
    /// OR the post-pass masks in, and adding MF_NOBLOCKMAP unlinks the
    /// thing from the blockmap and leaves it unlinked (the relink pass
    /// honors the now-set flag, `p_enemy.c:3646-3647` + `:3652-3653`).
    #[test]
    fn add_flags_sets_both_words_and_unlinks_the_blockmap()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            world.link_thing(0, 0, actor);
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x1, 0, 0, 0, 0, 0, 0]
            );
            let flags_before = (*actor).flags;

            action_add_flags(actor);

            assert_eq!(
                (*actor).flags,
                flags_before | MF_NOBLOCKMAP,
                "the standard mask ORs into the flags word"
            );
            assert_eq!((*actor).flags2, 0x1, "the mbf21 mask ORs into flags2");
            // The unlink emptied the cell (the thing was the head, so
            // blocklinks[0] took its bnext = null) and the relink pass
            // honored the newly set NOBLOCKMAP by skipping the arm.
            assert!(
                std::ptr::addr_of!(*blocklinks).read().is_null(),
                "the NOBLOCKMAP add leaves the thing out of the blockmap"
            );
            assert!((*actor).bnext.is_null() && (*actor).bprev.is_null());
        }
    }

    /// The add relink arm is conditional (p_enemy.c:3643-3644): flags
    /// ALREADY set add no bit, so no unlink/relink churn happens -- a
    /// linked thing stays linked and an unlinked one stays untouched.
    #[test]
    fn add_flags_without_a_new_hide_bit_keeps_the_links()
    {
        let _world = World::install();

        unsafe
        {
            // A hidden thing (NOSECTOR pre-set, unlinked) gaining only
            // a visibility flag: with no hide-from-query flag in the
            // mask, the update_blockmap arm cannot fire -- no unlink
            // (which would legitimately rewrite the cell head, dsda's
            // Unset-before-mutate order), no relink, no reposition.
            let actor = mobj();
            (*actor).flags = MF_NOSECTOR | MF_SHOOTABLE;
            std::ptr::addr_of_mut!(*blocklinks).write(0xdead as *mut c_void);
            arm_args(actor, S_VILE_HEAL1, [MF_SHOOTABLE as i64, 0x1, 0, 0, 0, 0, 0, 0]);

            action_add_flags(actor);

            assert_eq!(
                (*actor).flags,
                MF_NOSECTOR | MF_SHOOTABLE,
                "the present bits add nothing new"
            );
            assert_eq!((*actor).flags2, 0x1, "the mbf21 half still lands");
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                0xdead as *mut c_void,
                "no unlink/relink churn without a hide flag in the mask"
            );
            assert!((*actor).subsector.is_null(), "no reposition either");
        }
    }

    /// A_RemoveFlags port fidelity (dsda p_enemy.c:3662-3686): both
    /// words clear, and removing MF_NOBLOCKMAP from a hidden thing
    /// relinks it into the blockmap (`p_enemy.c:3675-3676`).
    #[test]
    fn remove_flags_clears_both_words_and_relinks_the_blockmap()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            (*actor).flags = MF_NOBLOCKMAP;
            (*actor).flags2 = 0x1;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x1, 0, 0, 0, 0, 0, 0]
            );

            action_remove_flags(actor);

            assert_eq!((*actor).flags, 0, "the standard mask clears");
            assert_eq!((*actor).flags2, 0, "the mbf21 mask clears");
            // The relink ran with NOBLOCKMAP cleared: the thing is the
            // new head of its cell.
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                actor as *mut c_void,
                "the revealed thing rejoins the blockmap"
            );
            assert_eq!((*actor).bnext, std::ptr::null_mut());
        }
    }

    /// The remove relink arm is conditional (p_enemy.c:3675-3676):
    /// clearing flags the thing does not carry is inert -- no
    /// unlink/relink churn, no state change at all.
    #[test]
    fn remove_flags_of_absent_flags_is_inert()
    {
        let _world = World::install();

        unsafe
        {
            let actor = mobj();
            std::ptr::addr_of_mut!(*blocklinks).write(0xbeef as *mut c_void);
            arm_args(actor, S_VILE_HEAL1, [MF_NOBLOCKMAP as i64, 0, 0, 0, 0, 0, 0, 0]);
            let links_before = (*actor).flags;

            action_remove_flags(actor);

            assert_eq!((*actor).flags, links_before, "nothing to clear");
            assert_eq!(
                std::ptr::addr_of!(*blocklinks).read(),
                0xbeef as *mut c_void,
                "no blockmap churn for an absent flag"
            );
        }
    }

    /// Add-then-remove round trip on the same masks: the add MOVES
    /// both words (the masks start absent, so `|=` is not identity and
    /// the NOBLOCKMAP relink actually runs), and the remove restores
    /// BOTH words byte-for-byte (the pair is `|=` / `&= ~` on the same
    /// stores, p_enemy.c:3649-3650 / :3681-3682).
    #[test]
    fn add_then_remove_round_trips_both_words()
    {
        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            (*actor).flags = MF_SHOOTABLE;
            (*actor).flags2 = 0x2;
            let flags_orig = (*actor).flags;
            let flags2_orig = (*actor).flags2;

            arm_args(
                actor,
                S_VILE_HEAL1,
                [MF_NOBLOCKMAP as i64, 0x5, 0, 0, 0, 0, 0, 0]
            );
            action_add_flags(actor);
            assert_eq!(
                (*actor).flags,
                flags_orig | MF_NOBLOCKMAP,
                "the add moves the standard word"
            );
            assert_eq!((*actor).flags2, 0x7, "the mbf21 mask ORs into the per-thing word");

            action_remove_flags(actor);
            assert_eq!((*actor).flags, flags_orig, "the remove returns the standard word exactly");
            assert_eq!(
                (*actor).flags2,
                flags2_orig,
                "the remove returns the mbf21 word exactly"
            );
        }

        let _ = &mut world;
    }

    /// The tier self-gate (the reference opens both bodies with
    /// `if (!mbf21 ...) return;`, p_enemy.c:3635-3636 / :3667-3668):
    /// below the mbf21 tier neither body touches either word.
    #[test]
    fn flag_mutators_noop_below_the_tier()
    {
        let _world = World::install();

        unsafe
        {
            let add = mobj();
            (*add).flags = MF_SHOOTABLE;
            arm_args(add, S_VILE_HEAL1, [MF_SHOOTABLE as i64, 0x1, 0, 0, 0, 0, 0, 0]);

            set_live_complevel(Complevel::Vanilla);
            action_add_flags(add);
            action_remove_flags(add);

            assert_eq!((*add).flags, MF_SHOOTABLE, "no flag moved below the tier");
            assert_eq!((*add).flags2, 0, "the mbf21 word stayed put");

            // The reference's own null-actor arm (`|| !actor`): the
            // call must be a safe no-op at the tier.
            action_add_flags(std::ptr::null_mut());
            action_remove_flags(std::ptr::null_mut());
        }
    }

    /// The spawn-defaults half of the design-duty proof: a freshly
    /// spawned thing of a patched type carries the `MOBJ_EXT` flags2
    /// default (dsda `p_mobj.c:1740 mobj->flags2 = info->flags2`,
    /// landed in `p_mobj/spawn.rs`), and per-thing mutation on one
    /// spawn leaves its sibling spawn at the default -- the real
    /// spawner, not a fabricated record.
    #[test]
    fn spawn_seeds_the_per_thing_flags2_default()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        // The LastLook draw inside spawn_mobj must not shift the
        // cursors for the sibling tests -- snapshot and restore (the
        // Boom seed chain re-derives from the demo state, which the
        // World restore resets).
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // `ONFLOORZ` (`p_mobj/consts.rs:28`, `i32::MIN`) snaps z to
            // the sector floor of the World's fabricated sector.
            let onfloorz: c_int = i32::MIN;
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0x21;

            let a = crate::doom::p_mobj::P_SpawnMobj(0, 0, onfloorz, MT_TROOP);
            let b = crate::doom::p_mobj::P_SpawnMobj(0, 0, onfloorz, MT_TROOP);
            assert_eq!((*a).flags2, 0x21, "spawn copies the patched type default");
            assert_eq!((*b).flags2, 0x21, "every fresh spawn re-seeds");

            // Per-thing mutation after spawn: only the mutated thing.
            arm_args(a, S_VILE_HEAL1, [0, 0x40, 0, 0, 0, 0, 0, 0]);
            action_add_flags(a);
            assert_eq!((*a).flags2, 0x21 | 0x40, "the mutation lands on its thing");
            assert_eq!((*b).flags2, 0x21, "the sibling spawn stays at the default");

            // The default tracks the applier column: clear it and the
            // next spawn of the same type comes out unpatched.
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0;
            let after = crate::doom::p_mobj::P_SpawnMobj(0, 0, onfloorz, MT_TROOP);
            assert_eq!((*after).flags2, 0, "the default tracks the applier column");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }
    }

    /// Both mutators end to end: a real `[CODEPTR]` patch naming them
    /// with NUMERIC flag args flows parse -> apply -> post-pass
    /// translation into `STATE_EXT` (args[1] bit 4 -> the standard
    /// table's NOBLOCKMAP 0x10, args[2] bit 9 -> the mbf21 table's
    /// BOSS 0x200, dsda d_deh.c:3464-3468 / this tree's `flag_arg_kind`
    /// shape 0), and the resolved bodies mutate the per-thing words
    /// with exactly those translated masks.
    #[test]
    fn flags_mutators_after_the_full_patch_path()
    {
        let mut world = World::install();

        let patch = "\
Frame 6\n\
Args1 = 16\n\
Args2 = 512\n\
\n\
Frame 7\n\
Args1 = 16\n\
Args2 = 512\n\
\n\
[CODEPTR]\n\
FRAME 6 = A_AddFlags\n\
FRAME 7 = A_RemoveFlags\n";
        let doc = crate::doom::deh::parse_document("flags-e2e", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // The translations, both frames: numeric bit 4 -> the
            // standard NOBLOCKMAP mask, numeric bit 9 -> the mbf21 BOSS bit.
            for slot in [6, 7]
            {
                assert_eq!(STATE_EXT[slot].args[0], MF_NOBLOCKMAP as i64, "standard translated");
                assert_eq!(STATE_EXT[slot].args[1], 0x200, "mbf21 translated");
            }

            // Resolution landed the pointers at apply time, tier-blind.
            for (row, body) in
                [
                    (16usize, action_add_flags as unsafe extern "C" fn(*mut mobj_t)),
                    (17, action_remove_flags as unsafe extern "C" fn(*mut mobj_t))
                ]
            {
                let resolved = crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action;
                assert!(
                    std::ptr::fn_addr_eq(resolved.unwrap(), body),
                    "row {row} resolved to the landed body"
                );
            }

            // A_AddFlags on the actor in states[6] (the new NOBLOCKMAP
            // arms the blockmap dance, so the thing needs a position).
            let adder = mobj();
            place_subsector(adder, world._subsector_box.as_mut_ptr());
            (*adder).state =
                std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            action_add_flags(adder);
            assert_eq!((*adder).flags, MF_NOBLOCKMAP, "the translated mask landed");
            assert_eq!((*adder).flags2, 0x200);

            // A_RemoveFlags on the actor in states[7] (the newly
            // removed NOBLOCKMAP arms the relink).
            let remover = mobj();
            place_subsector(remover, world._subsector_box.as_mut_ptr());
            (*remover).flags = MF_NOBLOCKMAP | MF_SHOOTABLE;
            (*remover).flags2 = 0x200;
            (*remover).state =
                std::ptr::addr_of!(states[7]) as *mut crate::doom::p_telept::state_t;
            action_remove_flags(remover);
            assert_eq!((*remover).flags, MF_SHOOTABLE, "the translated mask cleared");
            assert_eq!((*remover).flags2, 0);
        }

        let _ = &mut world;
    }
}

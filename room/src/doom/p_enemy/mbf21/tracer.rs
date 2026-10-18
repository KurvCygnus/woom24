//! The tracer family: `A_SeekTracer` / `A_FindTracer` /
//! `A_ClearTracer` / `A_NoiseAlert` and the helpers they reach --
//! `P_FaceMobj`, `P_CheckFov`, `P_SeekerMissile`, the
//! `P_RoughTargetSearch` blockmap spiral with its per-cell
//! `RoughBlockCheck` ladder (the reference's dormant-skip arm noted
//! structurally dead) -- the dsda ports split out of the mbf21
//! campaign module (F10 per-mechanism anatomy).


use std::os::raw::c_int;

use crate::doom::c_ffi::MAPBLOCKSHIFT;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::g_game::deathmatch;

use crate::doom::info::{MF_FRIEND, MF_SHOOTABLE, MobjInfo};

use crate::doom::m_fixed::{fixed_t, FixedMul};

use crate::doom::p_maputl::P_AproxDistance;

use crate::doom::p_setup::{bmapheight, bmaporgx, bmaporgy, bmapwidth, blocklinks};

use crate::doom::p_sight::P_CheckSight;

use crate::doom::p_telept::mobj_t;

use crate::doom::r_main::R_PointToAngle2;

use crate::doom::tables::{finecosine, finesine, ANG180, ANGLETOFINESHIFT};


use super::super::consts::angle_t;

use super::{fixed_to_angle, state_args};

/// `ANGLE_MAX` (dsda `tables.h:68`): the full-turn BAM mask.
const ANGLE_MAX: angle_t = 0xFFFF_FFFF;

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
pub(super) unsafe fn check_fov(t1: *mut mobj_t, t2: *mut mobj_t, fov: angle_t) -> c_int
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

    super::super::noise::noise_alert((*actor).target, actor);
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

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use std::os::raw::c_int;

    use super::*;

    use super::super::test_support::{arm_args, info_of, mobj, place_subsector, World};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{S_VILE_HEAL1, states};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::r_main::validcount;

    use crate::doom::tables::ANG90;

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
}

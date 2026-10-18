//! MBF21 actor codepointers (F3-C C3): batch 1 (T3a), the tracer/heal/
//! alert five -- `A_HealChase`, `A_SeekTracer`, `A_FindTracer`,
//! `A_ClearTracer`, `A_NoiseAlert` -- batch 2 (T3b), the jump six
//! -- `A_JumpIfHealthBelow`, `A_JumpIfTargetInSight`,
//! `A_JumpIfTargetCloser`, `A_JumpIfTracerInSight`,
//! `A_JumpIfTracerCloser`, `A_JumpIfFlagsSet` -- batch 3 (T3c),
//! the flag mutators `A_AddFlags` / `A_RemoveFlags` -- and batch 4
//! (T3d), the spawn half of the spawn/attack five -- `A_SpawnObject`,
//! `A_MonsterProjectile` -- fresh ports of
//! the dsda implementations (`reference/dsda-doom/prboom2/src/p_enemy.c:3197-3685`)
//! and the helpers they reach (`P_HealCorpse` `p_enemy.c:1941-2036`,
//! `PIT_VileCheck` `:1815-1873`, `P_SeekerMissile` / `P_FaceMobj`
//! `p_mobj.c:3237-3419`, `P_RoughTargetSearch` / `RoughBlockCheck`
//! `p_maputl.c:966-1122`, `P_CheckFov` `p_sight.c:999-1012`,
//! `FixedToAngle` / `AngleToSlope` / `DegToSlope`
//! `tables.h:113-140`).
//!
//! ## Batch 4 complete: the attack triple (rows 2-4)
//!
//! `A_MonsterBulletAttack` / `A_MonsterMeleeAttack` draw their damage
//! and spread through dsda's dedicated `pr_mbf21` class
//! (`p_enemy.c:3345-3347`, `:3383`; the `P_RandomHitscanAngle` /
//! `P_RandomHitscanSlope` helpers draw twice more through the same
//! class, `m_random.c:170-200`). dsda's frozen tail landed additively
//! (F3-C C3-T3d-A) -- `m_random/boom.rs` carries `PrClass::Mbf21`
//! (ordinal 63, after `pr_heretic` 62, before `pr_hexen` 64,
//! `dsda m_random.h:126-129`) with the M4-T2-shape prefix-stability
//! proof, and the formula-exact helpers live in `m_random/random.rs`;
//! the bodies below are their only engine consumers, at dsda's exact
//! draw sites.
//!
//! `A_RadiusDamage` needed dsda's 5-parameter
//! `P_RadiusAttack(spot, source, damage, distance, flags)`
//! (`p_map.c:2942`, with `P_SplashDamage` `:2805-2817`,
//! `P_SplashImmune` `:2798-2803` and the `MF2_NORADIUSDMG` /
//! `MF2_BOSS` / `MF2_FORCERADIUSDMG` immunity arm `:2856-2862`), whose
//! vanilla-type flags2 defaults dsda seeds at boot
//! (`dsda/global.c:291-300`: Cybie/Spidey carry `MF2_NORADIUSDMG`).
//! That substrate landed (C3-T3d-B): the `deh/mbf21.rs` defaults carry
//! the per-type init end state, so the verbatim flags2 immunity arm
//! reads dsda's true defaults through the spawn seed. The freeze-zone
//! `p_map/radius.rs` is untouched -- the doom-format core of dsda's
//! radius attack is ported BELOW ([`radius_attack_mbf21`] and its pit),
//! reusing the leaf primitives (`P_BlockThingsIterator`,
//! `P_CheckSight`, `P_DamageMobj`) and module-local bomb statics (the
//! [`HEAL_RADIUS`] precedent).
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
//! ## RNG: batch 4's attack pair owns `pr_mbf21`
//!
//! Batches 1-3 and the batch-4 spawn pair draw no NEW class: whatever
//! randomness they reach comes through shared primitives (`P_SpawnMobj`'s
//! `pr_lastlook`, `P_SpawnMissile`'s shadow pair and tic jitter,
//! `A_FaceTarget`'s shadow pair) -- the exact classes the reference's
//! own shared paths use (`spec.md:221-269`). The attack pair is the
//! exception and the OWNER: `A_MonsterBulletAttack` draws
//! `P_Random(pr_mbf21)` once per bullet for damage, then the spread
//! pair through `P_RandomHitscanAngle` / `P_RandomHitscanSlope`
//! (`p_enemy.c:3345-3347`; 1 + 2 + 2 draws per bullet -- the slope
//! helper re-calls the angle helper, `m_random.c:189-191`);
//! `A_MonsterMeleeAttack` draws `P_Random(pr_mbf21)` once for damage
//! (`:3383`). All route `PrClass::Mbf21` through the landed
//! `m_random` helpers at dsda's exact call sites; nothing else in the
//! tree draws that class.
use std::ffi::c_void;

use std::os::raw::c_int;

use std::os::raw::c_uint;

use crate::doom::c_ffi::MAPBLOCKSHIFT;

use crate::doom::compat::queries::{mbf21_codepointers, mbf_friends, vile_ghost_fix};

use crate::doom::deh::mbf21::{MOBJ_EXT, STATE_EXT, MF2_BOSS, MF2_FORCERADIUSDMG, MF2_NORADIUSDMG};

use crate::doom::g_game::deathmatch;

use crate::doom::info::{
    states, MF_BOUNCES, MF_CORPSE, MF_FRIEND, MF_JUSTHIT, MF_MISSILE, MF_NOBLOCKMAP, MF_NOSECTOR,
    MF_SHOOTABLE, MF_SOLID, MobjInfo, State, NUMMOBJTYPES, NUMSTATES, S_NULL,
};

use crate::doom::m_fixed::{fixed_t, FixedMul, FRACBITS, FRACUNIT};

use crate::doom::m_random::{P_Random_class, P_RandomHitscanAngle, P_RandomHitscanSlope, PrClass};

use crate::doom::p_inter::P_DamageMobj;

use crate::doom::p_map::{P_AimLineAttack, P_CheckPosition, P_LineAttack};

use crate::doom::p_maputl::{
    P_AproxDistance, P_BlockThingsIterator, P_SetThingPosition, P_UnsetThingPosition,
};

use crate::doom::p_mobj::{P_SetMobjState, P_SpawnMissile, P_SpawnMobj};

use crate::doom::p_setup::{blocklinks, bmapheight, bmaporgx, bmaporgy, bmapwidth};

use crate::doom::p_sight::P_CheckSight;

use crate::doom::p_telept::mobj_t;

use crate::doom::r_main::R_PointToAngle2;

use crate::doom::s_sound::S_StartSound;

use crate::doom::tables::{
    finecosine, finetangent, finesine, ANG45, ANG180, ANG90, ANGLETOFINESHIFT,
};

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

/// The degree arg -> BAM conversion dsda's spawn/projectile bodies use
/// INLINE (`(unsigned int)(((int64_t)angle << 16) / 360)`,
/// `p_enemy.c:3244` / `:3300`): exact integer division by 360, with the
/// i64 shift absorbing negative args and the truncation matching C99.
/// This is deliberately NOT [`fixed_to_angle`] -- the two disagree by
/// the ANG1 rounding remainder (e.g. 45 fixed degrees: this form lands
/// at ANG45 exactly, the LUT multiply at `ANG45 - 32`), and the spawn
/// pair's observable angle is the division form.
pub(crate) fn deg_to_bam(deg: c_int) -> angle_t { (((deg as i64) << 16) / 360) as angle_t }

/// `AngleToSlope` (dsda `tables.h:118-134`, the clamped finetangent
/// projection the developer annex mandates for the pitch/spread args --
/// "the same approximated slope calculation that Doom's monster aim /
/// autoaim uses (finetangent table) ... rather than calculate true 3D
/// pitch", `developer_spec.md:255/:268/:401/:416`). The `int` spelling
/// is the reference's: `FixedToAngle`'s unsigned BAM wraps through the
/// signed parameter, so a >360-degree arg compares negative.
fn angle_to_slope(a: c_int) -> fixed_t
{
    if a > ANG90 as c_int { finetangent[0] }
    // ! The reference's `-a` on `INT_MIN` is C UB; the wrapping negation
    // keeps every defined input bit-exact without the debug panic.
    else if a.wrapping_neg() > ANG90 as c_int { finetangent[4095] }
    else
    {
        // ! The formula index reaches FINEANGLES/2 exactly at the
        // `-a == ANG90` boundary (and at degree counts whose BAM wraps
        // there) -- C then reads one past the 4096-slot table
        // (`finetangent[FINEANGLES/2]`, `tables.h:100`; adjacent-static
        // UB). The port saturates to the last slot -- the
        // continuity-preserving choice, since the indexes just below
        // the boundary are the huge-positive tan slopes -- leaving
        // every in-range index untouched. The subtraction wraps exactly
        // at that boundary (2*ANG90 overflows int); the reference's own
        // arithmetic is C UB there.
        let index = ((ANG90 as c_int).wrapping_sub(a) >> ANGLETOFINESHIFT) as usize;

        finetangent[index.min(4095)]
    }
}

/// `DegToSlope` (dsda `tables.h:135-140`): fixed-point degrees in,
/// clamped finetangent slope out. The negative arm negates the BAM
/// ANGLE, not the slope (`AngleToSlope(-(int)FixedToAngle(-a))`).
/// `pub(crate)` for the weapon-projectile sibling (`p_pspr/mbf21.rs`),
/// whose `A_WeaponProjectile` pitch arg mandates the identical helper
/// (dsda `p_pspr.c:1256`; the monster twin `p_enemy.c:3306`).
pub(crate) fn deg_to_slope(a: fixed_t) -> fixed_t
{
    // ! `-a` on `INT_MIN` is the reference's own UB; wrapping keeps the
    // defined range exact.
    if a >= 0 { angle_to_slope(fixed_to_angle(a) as c_int) }
    else { angle_to_slope((fixed_to_angle(a.wrapping_neg()) as c_int).wrapping_neg()) }
}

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

//* --- Batch 4: the spawn/attack five (landed half: rows 0-1) ---------------
//* `A_SpawnObject` / `A_MonsterProjectile` (dsda `p_enemy.c:3197-3316`,
//* spec.md:225-269). The attack triple stays pending -- see the module
//* doc's batch-4 note for the RNG-class and radius-attack blockers.
/// `A_SpawnObject` (dsda `p_enemy.c:3208-3265`), the generic spawner:
/// spawns the `args[0]` thing at the caller's position plus the
/// angle-rotated `args[2]/args[3]` xy offset and the plain `args[4]` z
/// offset, faces it along the caller's angle plus `args[1]` degrees
/// ([`deg_to_bam`]), sets the rotated `args[5]/args[6]` and the plain
/// `args[7]` velocity, and wires `target`/`tracer` when the spawnee is
/// a missile or bouncer (spec.md:236-241: copied from a missile/bouncer
/// spawner, monster-fired wiring otherwise). The reference's
/// dont-inherit-friendliness hack of A_Spawn is deliberately absent
/// (`p_enemy.c:3263-3265`).
///
/// # Safety
///
/// `actor` must be non-null with valid `info` and `state`; the zone
/// heap must be initialised (the shared spawn path runs inside it).
#[doc(alias = "A_SpawnObject")]
#[export_name = "A_SpawnObject"]
pub unsafe extern "C" fn action_spawn_object(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);

    // The reference's own inert arm (p_enemy.c:3213): an UNSET (zero)
    // type arg never spawns -- the row default leaves every state whose
    // patch never authored a type inert, exactly like the reference.
    if args[0] == 0 { return; }

    // ! The type arg is the deh numbering (1-based; the TI translation
    // is the identity on this tree's fixed table, `deh/apply.rs`
    // post-pass) and the reference subtracts the marker off with no
    // range check (p_enemy.c:3218 `type = args[0] - 1` -- an
    // out-of-table value is straight `mobjinfo[]` indexing UB there).
    // This port refuses the spawn for anything outside the table;
    // every in-table value is bit-exact.
    let type_ = (args[0] - 1) as c_int;

    if !(0..NUMMOBJTYPES as c_int).contains(&type_) { return; }

    let angle = args[1] as c_int;
    let ofs_x = args[2] as c_int;
    let ofs_y = args[3] as c_int;
    let ofs_z = args[4] as c_int;
    let vel_x = args[5] as c_int;
    let vel_y = args[6] as c_int;
    let vel_z = args[7] as c_int;

    // Calculate position offsets (p_enemy.c:3244-3247).
    let an = (*actor).angle.wrapping_add(deg_to_bam(angle));
    let fan = (an >> ANGLETOFINESHIFT) as usize;
    let cos = *finecosine.0.add(fan);
    let sin = finesine[fan];
    let dx  = FixedMul(ofs_x, cos) - FixedMul(ofs_y, sin);
    let dy  = FixedMul(ofs_x, sin) + FixedMul(ofs_y, cos);

    // Spawn it, yo (p_enemy.c:3250). The reference's null arm
    // (`if (!mo) return`) is structurally dead here: this tree's
    // `P_SpawnMobj` never returns null (PU_LEVEL `Z_Malloc`), so the
    // guard would be unreachable.
    let mo = P_SpawnMobj((*actor).x + dx, (*actor).y + dy, (*actor).z + ofs_z, type_);

    // Angle dangle (p_enemy.c:3253).
    (*mo).angle = an;

    // Set velocity (p_enemy.c:3256-3259).
    (*mo).momx = FixedMul(vel_x, cos) - FixedMul(vel_y, sin);
    (*mo).momy = FixedMul(vel_x, sin) + FixedMul(vel_y, cos);
    (*mo).momz = vel_z;

    // If spawned object is a missile, set target+tracer
    // (p_enemy.c:3261-3275). The reference routes both stores through
    // `P_SetTarget` (`p_tick.c:220-226`) -- a refcount bookkeeping
    // wrapper (`thinker.references`) this tree does not carry; on a
    // FRESH spawn both slots start null, so the store IS the whole
    // observable (the batch-1 field-write precedent).
    let missile = MF_MISSILE | MF_BOUNCES;

    if ((*((*mo).info as *mut MobjInfo)).flags & missile) != 0
    {
        // If spawner is also a missile, copy 'em...
        if ((*((*actor).info as *mut MobjInfo)).flags & missile) != 0
        {
            (*mo).target = (*actor).target;
            (*mo).tracer = (*actor).tracer;
        }
        // ...otherwise, set 'em as if a monster fired 'em.
        else
        {
            (*mo).target = actor;
            (*mo).tracer = (*actor).target;
        }
    }
}

/// `A_MonsterProjectile` (dsda `p_enemy.c:3276-3316`), the generic
/// monster projectile attack: faces the target, spawns the `args[0]`
/// missile via the shared [`P_SpawnMissile`], re-aims it by
/// `args[1]` degrees, tilts `momz` by the `args[2]` finetangent pitch
/// ([`deg_to_slope`], the developer annex's approximation mandate,
/// `developer_spec.md:255`), offsets the spawn position by `args[3]`
/// side-steps and `args[4]` z steps, and ALWAYS sets the spawnee's
/// `tracer` to the caller's target (spec.md:267 -- generic seeker
/// support).
///
/// # Safety
///
/// `actor` must be non-null with a non-null live `target`, valid `info`
/// and `state`; the zone heap must be initialised.
#[doc(alias = "A_MonsterProjectile")]
#[export_name = "A_MonsterProjectile"]
pub unsafe extern "C" fn action_monster_projectile(actor: *mut mobj_t)
{
    // The reference's guard order (p_enemy.c:3285): tier, target, then
    // the unset-type inert arm.
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);

    if args[0] == 0 { return; }

    // ! Same deh-numbered type arg as [`action_spawn_object`]
    // (p_enemy.c:3294 `type = args[0] - 1`, no range check in the
    // reference) -- refuse the out-of-table spawn instead of indexing.
    let type_ = (args[0] - 1) as c_int;

    if !(0..NUMMOBJTYPES as c_int).contains(&type_) { return; }

    let angle = args[1] as c_int;
    let pitch       = args[2] as c_int;
    let spawnofs_xy = args[3] as c_int;
    let spawnofs_z  = args[4] as c_int;

    super::attacks::action_face_target(actor);

    let mo = P_SpawnMissile(actor, (*actor).target, type_);

    // The reference's null arm (p_enemy.c:3298) -- structurally dead on
    // this tree's spawn path (it never returns null).
    if mo.is_null() { return; }

    // Adjust angle (p_enemy.c:3300-3303): re-aim, then recompute xy
    // momentum from the missile's own speed at the NEW angle.
    (*mo).angle = (*mo).angle.wrapping_add(deg_to_bam(angle));

    let an = ((*mo).angle >> ANGLETOFINESHIFT) as usize;

    (*mo).momx = FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, *finecosine.0.add(an));
    (*mo).momy = FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, finesine[an]);

    // Adjust pitch (p_enemy.c:3305-3306), approximated via the
    // finetangent table -- the annex mandate quoted on [`deg_to_slope`].
    (*mo).momz += FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, deg_to_slope(pitch));

    // Adjust position (p_enemy.c:3308-3312): the xy offset steps
    // SIDEWAYS relative to the CALLER's facing (angle - ANG90), the z
    // offset is plain units.
    let an = (((*actor).angle.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT) as usize;

    (*mo).x += FixedMul(spawnofs_xy, *finecosine.0.add(an));
    (*mo).y += FixedMul(spawnofs_xy, finesine[an]);
    (*mo).z += spawnofs_z;

    // Always set the 'tracer' field, so this pointer can be used to
    // fire seeker missiles at will (p_enemy.c:3314-3315; the
    // P_SetTarget note on the spawner twin applies).
    (*mo).tracer = (*actor).target;
}

//* --- Batch 4, rows 2-4: the attack triple ----------------------------------
//* `A_MonsterBulletAttack` / `A_MonsterMeleeAttack` / `A_RadiusDamage`
//* (dsda `p_enemy.c:3326-3403`, spec.md:271-320), plus the two leaf
//* helpers the reference reaches that this tree lacks: `P_CheckRange`
//* (`p_enemy.c:150-172`), and the doom-format core of dsda's
//* 5-parameter radius attack (`p_map.c:2798-2977`) ported
//* module-locally -- the freeze-zone `p_map/radius.rs` stays untouched.
/// `MISSILERANGE` (dsda `p_map.h:42`): the fixed hitscan reach both
/// attack bodies pass.
const MISSILERANGE: fixed_t = 32 * 64 * FRACUNIT;

/// `MAXRADIUS` (dsda `p_local.h:38` / doom `p_local.h`): the largest
/// thing radius, the block-sweep expansion of the radius attack
/// (`p_map.c:2948`). `p_map/consts.rs` keeps its copy `pub(super)`, so
/// the module-local port carries its own (the `MISSILERANGE`
/// precedent).
const MAXRADIUS: c_int = 32 * FRACUNIT;

/// `MELEERANGE` (dsda `p_map.h:41`): the melee default behind the
/// zero range arg (the same value the `MOBJ_EXT` meleerange column
/// seeds, `deh/mbf21.rs`).
const MELEERANGE: fixed_t = 64 * FRACUNIT;

/// `BF_DAMAGESOURCE` (dsda `p_map.h:55`): the only radius-attack flag
/// bit the reference's `A_RadiusDamage` passes (`p_enemy.c:3401`).
/// The doom-format pit consumes NO flag bits (the flag word is read
/// only in the hexen source-exemption and zdoom thrust arms, both
/// structurally dead here), so the port carries the constant at the
/// call and stores nothing.
const BF_DAMAGESOURCE: c_int = 0x01;

/// The explosion state of the in-flight mbf21 radius attack (dsda's
/// `static bomb_t bomb`, `p_map.c:2792` + `:2878-2884`): module-local
/// so the freeze-zone `bombspot` / `bombsource` / `bombdamage` words
/// keep serving the vanilla pit alone (the [`HEAL_RADIUS`] precedent
/// for parameterized module-local state).
static mut BOMB_SPOT: *mut mobj_t = std::ptr::null_mut();

/// The creature credited with the kill (may be null -- `A_RadiusDamage`
/// passes `actor->target`, `p_enemy.c:3401`).
static mut BOMB_SOURCE: *mut mobj_t = std::ptr::null_mut();

/// `bomb.damage`: the authored max damage (independent of the sweep
/// radius).
static mut BOMB_DAMAGE: c_int = 0;

/// `bomb.distance`: the authored blast radius in map units -- the
/// block-sweep extent (`:2880`) and the range cutoff (`:2902`), both
/// decoupled from the damage for the first time in mbf21.
static mut BOMB_DISTANCE: c_int = 0;

/// `P_SplashImmune` (dsda `p_map.c:2798-2803`): same non-default
/// splash group between the victim and the bomb spot -- the mbf21
/// deh-authored group columns (`MOBJ_EXT.splash_group`, engine slot
/// `SG_DEFAULT` = 0 when untouched).
///
/// # Safety
///
/// Both arguments must be live `mobj_t`s.
unsafe fn splash_immune(target: *mut mobj_t, spot: *mut mobj_t) -> bool
{
    let target_group = MOBJ_EXT[(*target).mobjtype as usize].splash_group;
    let spot_group = MOBJ_EXT[(*spot).mobjtype as usize].splash_group;

    target_group != 0 && target_group == spot_group
}

/// `P_SplashDamage` (dsda `p_map.c:2805-2817`, the "[XA] independent
/// damage/distance calculation", Eternity's formula): the vanilla
/// linear falloff exactly when damage equals distance (every
/// vanilla-shaped explosion, where the two args were one), else the
/// proportional form with the +1 floor-lift. Callers only reach the
/// proportional arm with `dist < bomb.distance` (the range cutoff,
/// `:2902`), so the divisor is never zero there -- the reference's
/// division is total on every reachable input.
///
/// # Safety
///
/// [`BOMB_DAMAGE`] / [`BOMB_DISTANCE`] must be set by
/// [`radius_attack_mbf21`].
unsafe fn splash_damage(dist: c_int) -> c_int
{
    if BOMB_DAMAGE == BOMB_DISTANCE
    {
        BOMB_DAMAGE - dist
    }
    else
    {
        BOMB_DAMAGE.wrapping_mul(BOMB_DISTANCE - dist) / BOMB_DISTANCE + 1
    }
}

/// The mbf21 radius-attack victim probe (dsda `PIT_RadiusAttack`,
/// `p_map.c:2819-2905`), doom-format core: the heretic/hexen/zdoom
/// arms (the raven source exemption, the 2*distance z gate, the
/// splash-thrust) are dead in this tree -- no Raven tier, no zdoom map
/// format (the batch-1 dead-arm posture). The mbf21 arms port
/// verbatim: the `MF_BOUNCES` join on the shootable test (`:2829`),
/// the splash-group immunity, the flags2 immunity arm with its
/// bouncer-cyborg special case (`:2849-2861`), the independent
/// distance cutoff, and the two-form splash damage.
///
/// # Safety
///
/// `thing` must be a live `mobj_t`; the [`BOMB_SPOT`] family of
/// statics must be set by [`radius_attack_mbf21`]; the blockmap
/// globals must be initialised.
unsafe extern "C" fn pit_mbf21_radius_attack(thing: *mut c_void) -> c_uint
{
    let thing = thing as *mut mobj_t;

    // killough 8/20/98 (`:2826-2829`): bouncers take splash damage
    // even though they are not shootable.
    if ((*thing).flags & (MF_SHOOTABLE | MF_BOUNCES)) == 0 { return 1; }

    if splash_immune(thing, BOMB_SPOT) { return 1; }

    // The immunity arm (`:2849-2861`). A BOUNCING bomb spot swaps the
    // whole ladder for the cyborg-vs-cyborg rule (killough 8/10/98:
    // grenades hurt everyone unless fired BY a cyborg); otherwise the
    // mbf21 flags2 gate -- a NORADIUSDMG or BOSS victim is immune
    // unless the SPOT carries FORCERADIUSDMG.
    // ! The reference derefs `bomb.source->type` unchecked in the
    // bouncer arm (`:2853`) -- `A_RadiusDamage` passes `actor->target`
    // as the source, and a target-less actor makes that null there
    // (C UB). The port reads the null as "not both cyborgs": the
    // immunity does not apply, every non-null source behaves
    // bit-exactly.
    let immune =
        if (*BOMB_SPOT).flags & MF_BOUNCES != 0
        {
            !BOMB_SOURCE.is_null() &&
                (*thing).mobjtype == crate::doom::info::MT_CYBORG &&
                (*BOMB_SOURCE).mobjtype == crate::doom::info::MT_CYBORG
        }
        else
        {
            ((*thing).flags2 & (MF2_NORADIUSDMG | MF2_BOSS)) != 0 &&
                ((*BOMB_SPOT).flags2 & MF2_FORCERADIUSDMG) == 0
        };

    if immune { return 1; }

    // Chebyshev xy distance, minus the victim radius, in map units
    // (`:2869-2882` -- the zdoom 3D arm is dead here).
    let dx = ((*thing).x - (*BOMB_SPOT).x).wrapping_abs();
    let dy = ((*thing).y - (*BOMB_SPOT).y).wrapping_abs();
    let mut dist = if dx > dy { dx } else { dy };
    dist -= (*thing).radius;
    if dist < 0 { dist = 0; }
    dist >>= FRACBITS;

    if dist >= BOMB_DISTANCE { return 1; }

    if P_CheckSight(thing, BOMB_SPOT) != 0
    {
        // must be in direct path (`:2908`)
        let damage = splash_damage(dist);

        P_DamageMobj(thing, BOMB_SPOT, BOMB_SOURCE, damage);
    }

    1
}

/// dsda's 5-parameter `P_RadiusAttack` (`p_map.c:2942-2976`), doom-
/// format core: the sweep extent comes from `distance` (decoupled from
/// the damage for the first time in mbf21), the per-victim ladder is
/// [`pit_mbf21_radius_attack`]. The `flags` parameter is consumed by no
/// doom-format arm (see [`BF_DAMAGESOURCE`]); `P_GetSafeBlockX/Y`
/// (`p_maputl.c:1136-1148`) reduce to the plain shift -- their
/// `comperr(comperr_blockmap)` wrap arm has no engine surface here.
/// The zdoom destructible sweep after the loop is dead (no zdoom map
/// format).
///
/// # Safety
///
/// `spot` must be a live `mobj_t` (`source` may be null); the blockmap
/// globals must be initialised; single-threaded sim only (the
/// [`BOMB_SPOT`] static family).
unsafe fn radius_attack_mbf21(spot: *mut mobj_t, source: *mut mobj_t, damage: c_int, distance: c_int)
{
    // dsda's `dist = (distance+MAXRADIUS)<<FRACBITS` (`:2948`): the
    // DISTANCE arg drives the sweep extent where the vanilla 3-param
    // attack used the damage.
    // ! Deh-authored ints are unbounded, so every arithmetic touched by
    // them wraps explicitly (`wrapping_*`, matching gcc's release-wrap
    // bit-for-bit at the extremes where debug builds would panic) --
    // the policy for the whole attack triple: the sweep extent, the
    // splash product, the damage ladders and the melee range below.
    let dist = distance.wrapping_add(MAXRADIUS) << FRACBITS;
    let yh = (*spot).y.wrapping_add(dist).wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;
    let yl = (*spot).y.wrapping_sub(dist).wrapping_sub(bmaporgy) >> MAPBLOCKSHIFT;
    let xh = (*spot).x.wrapping_add(dist).wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;
    let xl = (*spot).x.wrapping_sub(dist).wrapping_sub(bmaporgx) >> MAPBLOCKSHIFT;

    BOMB_SPOT = spot;
    // The heretic pod arm (`:2887-2892`) is dead: no Raven tier.
    BOMB_SOURCE = source;
    BOMB_DAMAGE = damage;
    BOMB_DISTANCE = distance;

    for y in yl..=yh
    {
        for x in xl..=xh
        {
            if P_BlockThingsIterator(
                x,
                y,
                Some(
                core::mem::transmute::<
                unsafe extern "C" fn(*mut c_void) -> c_uint,
                unsafe extern "C" fn(*mut CffiMobj) -> c_uint,
                >(pit_mbf21_radius_attack)
                )
                ) == 0
            {
                return;
            }
        }
    }
}

/// `P_CheckRange` (dsda `p_enemy.c:150-172`, MBF's melee gate): the
/// caller's target exists, is not a same-team friend (the killough
/// 7/18/98 friendly-monster rule), is within `range` by the approximate
/// xy distance, and is visible. The `raven` disjunct (`:166-171`) is
/// dead here -- no Raven tier, so the z-overlap check never runs (the
/// batch-1 dead-arm posture), exactly like the reference at
/// `raven == false`.
///
/// # Safety
///
/// `actor` must be a live `mobj_t` with a valid (or null) `target`;
/// both things' `subsector`s must be valid for the sight call.
unsafe fn check_range(actor: *mut mobj_t, range: fixed_t) -> bool
{
    let pl = (*actor).target;

    if pl.is_null() { return false; }

    if ((*actor).flags & (*pl).flags) & MF_FRIEND != 0 { return false; }

    if P_AproxDistance((*pl).x - (*actor).x, (*pl).y - (*actor).y) >= range { return false; }

    P_CheckSight(actor, pl) != 0
}

/// `A_MonsterBulletAttack` (dsda `p_enemy.c:3326-3353`), the
/// parameterized monster bullet attack: faces the target, plays the
/// actor's attack sound, aims once down the view line, then fires
/// `args[2]` hitscans, each with its own damage roll and spread pair.
/// Args: `args[0]`/`args[1]` = h/v spread (fixed degrees),
/// `args[2]` = bullet count (default 1), `args[3]`/`args[4]` = the
/// damage NdM ladder (defaults 3d5, `d_deh.c:1517` -- Doom's own
/// monster damage, spec.md:296-298).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target`, `info`
/// and `state`; the map data must be initialised (the hitscan runs the
/// full traversal).
#[doc(alias = "A_MonsterBulletAttack")]
#[export_name = "A_MonsterBulletAttack"]
pub unsafe extern "C" fn action_monster_bullet_attack(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let hspread    = args[0] as c_int;
    let vspread    = args[1] as c_int;
    let numbullets = args[2] as c_int;
    let damagebase = args[3] as c_int;
    let damagemod  = args[4] as c_int;

    super::attacks::action_face_target(actor);
    // The reference's S_StartMobjSound wrapper lands on our single
    // sound entry; a `Sfx::None` id (0) drops before any origin deref
    // (the heal-test precedent).
    S_StartSound(actor as *mut c_void, (*((*actor).info as *mut MobjInfo)).attacksound as c_int);

    let aimslope = P_AimLineAttack(actor as *mut CffiMobj, (*actor).angle, MISSILERANGE);

    // ! The reference's `% damagemod` is a division by zero for a
    // patch-authored 0 (`p_enemy.c:3345` -- SIGFPE there, no defined
    // behavior to preserve). The port refuses the attack after the
    // reference's observable prefix (face, sound, aim) and documents:
    // every in-range modulus behaves bit-exactly.
    if damagemod == 0 { return; }

    for _ in 0..numbullets
    {
        // The per-bullet draw ladder, dsda's exact order and classes
        // (`:3345-3347`): one `P_Random(pr_mbf21)` for the damage roll,
        // then TWO draws through `P_RandomHitscanAngle` and TWO more
        // through `P_RandomHitscanSlope` (which re-calls the angle
        // helper, `m_random.c:189-191`) -- five `PrClass::Mbf21` draws
        // per bullet.
        let damage =
            (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);
        // `(int)actor->angle + int` in the reference (`:3346`): gcc's
        // wrapping int add, converted back to `angle_t` at the
        // `P_LineAttack` call -- the same bits through the i32
        // round trip.
        let angle = ((*actor).angle as c_int)
            .wrapping_add(P_RandomHitscanAngle(PrClass::Mbf21, hspread)) as u32;
        let slope = aimslope + P_RandomHitscanSlope(PrClass::Mbf21, vspread);

        P_LineAttack(actor as *mut CffiMobj, angle, MISSILERANGE, slope, damage);
    }
}

/// `A_MonsterMeleeAttack` (dsda `p_enemy.c:3363-3389`), the
/// parameterized monster melee: the NdM damage ladder (defaults 3d8,
/// `d_deh.c:1518`), a hit sound, and the MBF-style melee gate with the
/// target-radius range adjustment. Args: `args[0]`/`args[1]` =
/// damage base/modulus (defaults 3/8), `args[2]` = hit sound,
/// `args[3]` = range (fixed; 0 = the actor's `meleerange` property --
/// the mbf21 deh-authored column, `MOBJ_EXT.meleerange`).
///
/// # Safety
///
/// `actor` must be non-null with a valid (or null) `target`, `info`,
/// `state` and `mobjtype`; the target's `info` must be valid when
/// non-null.
#[doc(alias = "A_MonsterMeleeAttack")]
#[export_name = "A_MonsterMeleeAttack"]
pub unsafe extern "C" fn action_monster_melee_attack(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);
    let damagebase = args[0] as c_int;
    let damagemod  = args[1] as c_int;
    let hitsound   = args[2] as c_int;
    let mut range  = args[3] as c_int;

    // The zero range arg means the actor's meleerange property
    // (`:3374-3376`) -- the mbf21 deh column, what dsda's
    // `actor->info->meleerange` reads.
    if range == 0 { range = MOBJ_EXT[(*actor).mobjtype as usize].meleerange; }

    // The target-radius adjustment (`:3378`) -- wrapping like every
    // deh-authored arithmetic here (the `// !` policy on the sweep).
    range = range.wrapping_add(
        (*((*(*actor).target).info as *mut MobjInfo)).radius.wrapping_sub(20 * FRACUNIT),
    );

    super::attacks::action_face_target(actor);

    if !check_range(actor, range as fixed_t) { return; }

    S_StartSound(actor as *mut c_void, hitsound);

    // ! Same `% damagemod == 0` refusal as the bullet twin
    // (`p_enemy.c:3383`): the reference SIGFPEs; the port stops after
    // the observable prefix (face, range gate, sound).
    if damagemod == 0 { return; }

    let damage = (P_Random_class(PrClass::Mbf21) % damagemod + 1).wrapping_mul(damagebase);

    P_DamageMobj((*actor).target, actor, actor, damage);
}

/// `A_RadiusDamage` (dsda `p_enemy.c:3397-3403`), the parameterized
/// A_Explode: hands the actor and its target to the mbf21 radius
/// attack with `args[0]` damage, `args[1]` radius (map units) and the
/// `BF_DAMAGESOURCE` flag (whose bits no doom-format arm reads -- see
/// [`BF_DAMAGESOURCE`]). The reference's `!actor->state` guard carries
/// over verbatim.
///
/// # Safety
///
/// `actor` must be non-null with a valid `state` (the target may be
/// null); the blockmap globals must be initialised.
#[doc(alias = "A_RadiusDamage")]
#[export_name = "A_RadiusDamage"]
pub unsafe extern "C" fn action_radius_damage(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() || (*actor).state.is_null() { return; }

    let args = state_args(actor);

    radius_attack_mbf21(actor, (*actor).target, args[0] as c_int, args[1] as c_int);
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
        MF_COUNTKILL, MF_NOCLIP, MT_BFG, MT_CYBORG, MT_POSSESSED, MT_SPIDER, MT_TROOP,
        S_POSS_RAISE1, S_VILE_HEAL1, S_VILE_HEAL2, NUMMOBJTYPES,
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
        _bmap_box: Box<[std::os::raw::c_short; 32]>,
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
        blockmap: *mut std::os::raw::c_short,
        blockmaplump: *mut std::os::raw::c_short,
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
                blockmap: unsafe { crate::doom::p_setup::blockmap },
                blockmaplump: unsafe { crate::doom::p_setup::blockmaplump },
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
            // The blockmap lump: the 16 cells all point at offset 18,
            // where a run of -1 terminators sits (the +1 skip arm of the
            // Boom blockmap_skip reads one further, still inside the
            // terminator run). `blockmap` is the lump past the 2-short
            // header. Every lines sweep in the fabricated world then
            // walks an empty line list.
            let mut bmap_box: Box<[std::os::raw::c_short; 32]> =
                unsafe { Box::new(std::mem::zeroed::<[std::os::raw::c_short; 32]>()) };

            for slot in bmap_box[2..18].iter_mut() { *slot = 18; }

            for slot in bmap_box[18..].iter_mut() { *slot = -1; }

            let bmap_base: *mut std::os::raw::c_short = bmap_box.as_mut_ptr();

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
                crate::doom::p_setup::blockmaplump = bmap_base;
                crate::doom::p_setup::blockmap = bmap_base.add(2);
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
                _bmap_box: bmap_box,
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
                crate::doom::p_setup::blockmap = self.old.blockmap;
                crate::doom::p_setup::blockmaplump = self.old.blockmaplump;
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
            // The level-init companion (the friend-thread caps self-point
            // here; spawn registration at the mbf tier appends through
            // them).
            crate::doom::p_enemy::friends::mbf_init_thinkers();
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
    /// landed in `p_mobj/spawn.rs`), per-thing mutation on one
    /// spawn leaves its sibling spawn at the default -- the real
    /// spawner, not a fabricated record -- and an OVERRIDDEN type
    /// carries its dsda init end state (C3-T3d-B) with no column
    /// write at all.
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

            // The corrected dsda end state flows for an OVERRIDDEN type
            // untouched: Spider Mastermind's boot default is dsda's
            // global.c:294 row -- NORADIUSDMG|RANGEHALF|FULLVOLSOUNDS|
            // E3M8BOSS|E4M8BOSS = our positional 0x54048.
            let spider = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_SPIDER);
            assert_eq!(
                (*spider).flags2,
                0x54048,
                "dsda's per-type init override seeds the spawn"
            );

            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0x21;

            let a = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);
            let b = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);
            assert_eq!((*a).flags2, 0x21, "spawn copies the patched type default");
            assert_eq!((*b).flags2, 0x21, "every fresh spawn re-seeds");

            // Per-thing mutation after spawn: only the mutated thing.
            arm_args(a, S_VILE_HEAL1, [0, 0x40, 0, 0, 0, 0, 0, 0]);
            action_add_flags(a);
            assert_eq!((*a).flags2, 0x21 | 0x40, "the mutation lands on its thing");
            assert_eq!((*b).flags2, 0x21, "the sibling spawn stays at the default");

            // The default tracks the applier column: clear it and the
            // next spawn of the same type comes out unpatched (0 IS the
            // corrected trooper default -- no overridden type here).
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].flags2 = 0;
            let after = crate::doom::p_mobj::P_SpawnMobj(0, 0, i32::MIN, MT_TROOP);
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

    //* --- Batch 4: the spawn/attack five (landed half) -----------------------
    /// The degree->BAM pin for the spawn pair's INLINE conversion
    /// (`(unsigned int)(((int64_t)angle << 16) / 360)`, dsda
    /// p_enemy.c:3244/:3300): exact at 45/90 degrees and wrapping for
    /// negatives exactly like the C's unsigned cast -- and deliberately
    /// NOT [`fixed_to_angle`], whose ANG1 LUT rounding lands 45 degrees
    /// at ANG45-32.
    #[test]
    fn deg_to_bam_is_the_reference_division_form_not_the_lut()
    {
        assert_eq!(deg_to_bam(45 * FRACUNIT), ANG45);
        assert_eq!(deg_to_bam(90 * FRACUNIT), ANG90);
        assert_ne!(fixed_to_angle(45 * FRACUNIT), ANG45, "the LUT form differs");
        assert_eq!(fixed_to_angle(45 * FRACUNIT), ANG45 - 32);
        // Negative degrees: the i64 shift sign-extends, the division
        // truncates toward zero, the u32 cast wraps.
        assert_eq!(deg_to_bam(-FRACUNIT), (-11930464i32) as u32);
    }

    /// DegToSlope/AngleToSlope (dsda tables.h:118-140): zero pitch
    /// routes to the table's zero-crossing slot, 1 fixed degree routes
    /// through FixedToAngle into the finetangent index, >90 degrees
    /// clamps to finetangent[0], and the negative arm negates the BAM
    /// ANGLE (not the slope). The -a == ANG90 boundary -- where the C
    /// index arithmetic overflows the signed int (UB; gcc's wrap reads
    /// ~4096 slots before the table) -- saturates to the last slot (the
    /// guard documented at `angle_to_slope`).
    #[test]
    fn deg_to_slope_matches_the_finetangent_approximation()
    {
        // Zero: the table's zero-crossing slot -- the vendor data holds
        // +25 there, not 0 (the approximation's half-step bias: no
        // exact-tan(0) sample exists in 4096 entries).
        assert_eq!(
            deg_to_slope(0),
            finetangent[((ANG90 as c_int) >> ANGLETOFINESHIFT) as usize]
        );

        // +/-1 fixed degree: the mandated approximation's index
        // arithmetic, `(ANG90 -/+ FixedToAngle(deg)) >> ANGLETOFINESHIFT`.
        let one_deg_bam = fixed_to_angle(FRACUNIT);
        let plus = ((ANG90 as c_int - one_deg_bam as c_int) >> ANGLETOFINESHIFT) as usize;

        assert_eq!(deg_to_slope(FRACUNIT), finetangent[plus]);

        let minus = ((ANG90 as c_int + one_deg_bam as c_int) >> ANGLETOFINESHIFT) as usize;

        assert_eq!(deg_to_slope(-FRACUNIT), finetangent[minus]);
        assert_ne!(plus, minus, "the two signs index opposite table halves");

        // +100 degrees: past ANG90 -> the high clamp arm.
        assert_eq!(deg_to_slope(100 * FRACUNIT), finetangent[0]);

        // The -a == ANG90 boundary: reference OOB, port saturates.
        assert_eq!(angle_to_slope(-(ANG90 as c_int)), finetangent[4095]);
    }

    /// A_SpawnObject's geometry (dsda p_enemy.c:3244-3259): a
    /// north-facing offset places the spawnee one forward-step along
    /// the actor's angle + args[1] degrees (90 here, exact via the
    /// division form), aims it, and sets the rotated xy velocity plus
    /// the plain z velocity.
    #[test]
    fn spawn_object_places_aims_and_propels_the_spawnee()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        // The spawn path draws lastlook -- snapshot the cursors so the
        // sibling tests keep their chains.
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let actor = mobj();
            (*actor).angle = 0; // facing east
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [
                    MT_TROOP as i64 + 1,   // deh number of the imp
                    90 * FRACUNIT as i64,  // 90 degrees left of the facing
                    16 * FRACUNIT as i64,  // forward offset
                    0,                     // side offset
                    8 * FRACUNIT as i64,   // z offset
                    2 * FRACUNIT as i64,   // forward velocity
                    0,                     // side velocity
                    -FRACUNIT as i64,      // z velocity
                ]
            );

            action_spawn_object(actor);

            // The spawnee joined cell (1,1) -- the actor sits mid-cell
            // with margin, because the vendor cos sample at the exact
            // quadrant is -25 (not 0), and a cell-edge actor would push
            // the spawn a block over.
            let mo = *blocklinks.offset(5) as *mut mobj_t;

            assert!(!mo.is_null(), "the spawnee exists");
            assert!(!std::ptr::eq(mo, actor), "it is a fresh thing, not the actor");
            assert_eq!((*mo).mobjtype, MT_TROOP, "the deh number decoded to the imp");
            // angle + 90 degrees; forward offsets rotate with it: the
            // 16-unit forward step lands due NORTH of the actor.
            assert_eq!((*mo).angle, ANG90);
            let fan = (ANG90 >> ANGLETOFINESHIFT) as usize;
            assert_eq!((*mo).x, 192 * FRACUNIT + FixedMul(16 * FRACUNIT, *finecosine.0.add(fan)));
            assert_eq!((*mo).y, 192 * FRACUNIT + FixedMul(16 * FRACUNIT, finesine[fan]));
            assert_eq!((*mo).z, 8 * FRACUNIT, "the z offset is plain units");
            // Velocity rotates the same way.
            assert_eq!((*mo).momx, FixedMul(2 * FRACUNIT, *finecosine.0.add(fan)));
            assert_eq!((*mo).momy, FixedMul(2 * FRACUNIT, finesine[fan]));
            assert_eq!((*mo).momz, -FRACUNIT);
            // The imp is not a missile: no target/tracer wiring.
            assert!((*mo).target.is_null() && (*mo).tracer.is_null());
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }
    }

    /// A_SpawnObject's missile wiring (dsda p_enemy.c:3261-3275): a
    /// missile spawnee of a NON-missile actor gets the monster-fired
    /// pointers (target = the actor, tracer = the actor's target); a
    /// missile SPOWNER copies its own pair. The zero type arg stays
    /// inert (the reference's own guard, p_enemy.c:3213).
    #[test]
    fn spawn_object_wires_missile_target_tracer_both_arms()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let actor = mobj();
            let mark = mobj();
            let rides = mobj();
            (*actor).target = mark;
            (*actor).tracer = rides;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 0, 0, 0, 0, 0, 0, 0] // the BFG ball is a missile
            );

            // Monster-fired wiring. The BFG ball is MF_NOBLOCKMAP, so
            // the spawnee is read as the freshest thinker.
            action_spawn_object(actor);

            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null() && !std::ptr::eq(mo, actor));
            assert_eq!((*mo).target, actor, "the spawner becomes the target");
            assert_eq!((*mo).tracer, mark, "the spawner's target becomes the tracer");

            // Missile-spawner copy wiring: the fabricated actor's info
            // record carries MF_MISSILE this round (the info pointer is
            // the rich MobjInfo allocation behind the mirror alias).
            (*((*actor).info as *mut MobjInfo)).flags = MF_MISSILE;
            action_spawn_object(actor);

            let mo2 = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo2.is_null() && !std::ptr::eq(mo2, mo), "the second spawnee exists");
            assert_eq!((*mo2).target, mark, "the missile spawner's target copies");
            assert_eq!((*mo2).tracer, rides, "the missile spawner's tracer copies");

            // Zero type arg: inert, no spawn (no lastlook draw).
            arm_args(actor, S_VILE_HEAL1, [0, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_spawn_object(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "the zero-type arm never spawns");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// A_SpawnObject's guards: an out-of-table type arg is reference UB
    /// (p_enemy.c:3218 indexes mobjinfo unchecked) and is refused here;
    /// below the tier the body no-ops even with a valid type; a null
    /// actor is the safe no-op.
    #[test]
    fn spawn_object_guards_the_type_arg_and_the_tier()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // Past the table (deh number NUMMOBJTYPES+1 -> index
            // NUMMOBJTYPES) and negative (the patch wrote -1).
            for bad in [NUMMOBJTYPES as i64 + 1, -1]
            {
                let actor = mobj();
                arm_args(actor, S_VILE_HEAL1, [bad, 0, 0, 0, 0, 0, 0, 0]);
                let before = crate::doom::m_random::rndindex;
                action_spawn_object(actor);
                let after = crate::doom::m_random::rndindex;
                assert_eq!(
                    after,
                    before,
                    "the out-of-table type {bad} never spawns"
                );
            }
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            arm_args(actor, S_VILE_HEAL1, [MT_TROOP as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_spawn_object(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "below the tier: no spawn");
            action_spawn_object(std::ptr::null_mut());
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }
    }

    /// A_MonsterProjectile end to end (dsda p_enemy.c:3285-3315): the
    /// shared P_SpawnMissile launch, the finetangent pitch tilt
    /// (developer_spec.md:255 -- the approximation, not true 3D), the
    /// sideways offset measured from the CALLER's facing (angle -
    /// ANG90), and the always-set tracer.
    #[test]
    fn monster_projectile_flies_with_the_finetangent_pitch()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // A real room height: the launch probe (check_missile_spawn)
            // height-checks against the fabricated sector, whose zeroed
            // ceiling would explode the missile on the spot.
            world._sector_box[0].ceilingheight = 128 * FRACUNIT;
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT; // due east of the actor
            (*actor).target = target;
            // args: BFG ball, no re-aim, 1 fixed degree of pitch,
            // 8 units of side offset, 5 units of z offset.
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 0, FRACUNIT as i64, 8 * FRACUNIT as i64, 5 * FRACUNIT as i64, 0, 0, 0]
            );

            action_monster_projectile(actor);

            // The missile is the FRESHEST thinker (P_AddThinker appends
            // at the cap's tail; the BFG ball is MF_NOBLOCKMAP, so it
            // never joins the blockmap cells).
            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null() && !std::ptr::eq(mo, actor));
            assert_eq!((*actor).angle, 0, "A_FaceTarget squared up");
            assert_eq!((*mo).mobjtype, MT_BFG);
            assert_eq!((*mo).target, actor, "the shared spawner credits the actor");
            assert_eq!((*mo).tracer, target, "the tracer is ALWAYS the caller's target");

            // No re-aim: the launch angle stands (R_PointToAngle2 at a
            // due-east target is 0), and the body recomputed xy momentum
            // from the missile's OWN info speed at that angle. The
            // vendor fine-table samples ride along (sin[0] = 25,
            // cos[0] = 65535 -- the tables carry no exact-0/peak
            // sample).
            let speed = (*((*mo).info as *mut MobjInfo)).speed as fixed_t;
            assert_eq!((*mo).angle, 0);
            assert_eq!((*mo).momx, FixedMul(speed, *finecosine.0.add(0)));
            assert_eq!((*mo).momy, FixedMul(speed, finesine[0]));

            // The pitch: momz = launch momz (0, level shot) plus
            // speed * finetangent[(ANG90 - 1 degree BAM) >> shift] --
            // the annex approximation.
            let pitch_idx =
                ((ANG90 as c_int - fixed_to_angle(FRACUNIT) as c_int) >> ANGLETOFINESHIFT) as usize;
            assert_eq!((*mo).momz, FixedMul(speed, finetangent[pitch_idx]));

            // The xy offset steps SIDEWAYS from the caller's facing
            // (angle - ANG90), after check_missile_spawn's half-momentum
            // probe advance.
            let side = ((0u32.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT) as usize;
            assert_eq!(
                (*mo).x,
                (FixedMul(speed, *finecosine.0.add(0)) >> 1) +
                    FixedMul(8 * FRACUNIT, *finecosine.0.add(side)),
                "the sideways offset runs along the caller's angle - ANG90"
            );
            assert_eq!(
                (*mo).y,
                (FixedMul(speed, finesine[0]) >> 1) + FixedMul(8 * FRACUNIT, finesine[side])
            );
            assert_eq!((*mo).z, 32 * FRACUNIT + 5 * FRACUNIT, "the z offset is plain units");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// A_MonsterProjectile's re-aim and guards: args[1] degrees rotate
    /// the missile's angle AND recompute its xy momentum at the new
    /// angle (p_enemy.c:3300-3303); the null-target arm, the zero-type
    /// inert arm and the out-of-table type all refuse before any spawn;
    /// below the tier the body no-ops.
    #[test]
    fn monster_projectile_reaims_and_guards()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // The launch probe needs a room (see the flight test).
            world._sector_box[0].ceilingheight = 128 * FRACUNIT;
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT;
            (*actor).target = target;

            // Null target: the reference's own guard (p_enemy.c:3285).
            (*actor).target = std::ptr::null_mut();
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]
            );
            let before = crate::doom::m_random::rndindex;
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "null target: no launch");

            // Zero type: the inert arm.
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [0, 0, 0, 0, 0, 0, 0, 0]);
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "zero type: no launch");

            // Out-of-table type: the UB pocket refused.
            arm_args(actor, S_VILE_HEAL1, [NUMMOBJTYPES as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "bad type: no launch");

            // The re-aim: face east, fire 45 degrees left, momentum
            // recomputed from the MISSILE's speed at the new angle.
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]
            );
            action_monster_projectile(actor);

            // The freshest thinker is this launch (the cap's tail;
            // NOBLOCKMAP: no blockmap head to read).
            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null());
            assert_eq!((*mo).angle, ANG45, "45 degrees via the exact division form");
            let an = (ANG45 >> ANGLETOFINESHIFT) as usize;
            let speed = (*((*mo).info as *mut MobjInfo)).speed as fixed_t;
            assert_eq!((*mo).momx, FixedMul(speed, *finecosine.0.add(an)));
            assert_eq!((*mo).momy, FixedMul(speed, finesine[an]));
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [MT_BFG as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "below the tier: no launch");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// THE TI-arg translation pin, end to end: a real patch writes the
    /// deh NUMBER (imp = 12, 1-based) through `Args1`, the post-pass
    /// leaves it verbatim (the identity translation on this tree's
    /// fixed table, `deh/apply.rs`), resolution lands the row-0 body,
    /// and the body's `args[0] - 1` spawns exactly the imp -- patch
    /// deh-num to spawned type with no intermediate renumbering.
    #[test]
    fn ti_arg_translation_end_to_end_spawn_the_patched_type()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        let patch = b"Frame 6\nArgs1 = 12\n\n[CODEPTR]\nFRAME 6 = A_SpawnObject\n";
        let doc = crate::doom::deh::parse_document("ti-e2e", patch);

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Resolution landed the row-0 body at apply time, tier-blind.
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[0];
            let body: Option<unsafe extern "C" fn()> = std::mem::transmute(row.action);
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    body.unwrap()
                ),
                "FRAME 6 resolved to the A_SpawnObject body"
            );
            // The identity translation: the deh number rides verbatim.
            assert_eq!(STATE_EXT[6].args[0], 12, "the deh number is untranslated");

            let actor = mobj();
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            action_spawn_object(actor);

            let mo = std::ptr::addr_of!(*blocklinks).read() as *mut mobj_t;

            assert_eq!((*mo).mobjtype, MT_TROOP, "deh 12 - 1 = the imp index");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// The attack pair's DEFAULTS, pinned from the post-pass INTO the
    /// behavior (d_deh.c:3440-3443 against the d_deh.c:1517-1518 rows):
    /// a bullet patch that sets only the spreads carries {0,0,1,3,5}
    /// into STATE_EXT (the vanilla monster 3d5 damage ladder), a bare
    /// melee frame takes the full {3,8} pair -- and the default bullet
    /// count of ONE is observable in the body's draw count. Rows 2-3
    /// resolve tier-blind at apply time now (the last actor rows).
    #[test]
    fn attack_row_defaults_flow_through_the_pass_into_behavior()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        // Model fresh frames: the process-global states may carry a
        // sibling test's leftover action.
        unsafe
        {
            std::ptr::addr_of_mut!(states[6].action).write(None);
            std::ptr::addr_of_mut!(states[7].action).write(None);
        }

        let patch = "\
Frame 6\n\
Args1 = 45\n\
Args2 = 45\n\
\n\
Frame 7\n\
\n\
[CODEPTR]\n\
FRAME 6 = A_MonsterBulletAttack\n\
FRAME 7 = A_MonsterMeleeAttack\n";
        let doc = crate::doom::deh::parse_document("defaults-landed", patch.as_bytes());

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Both rows resolved at apply time (tier-blind, like a
            // vanilla pointer).
            for (slot, row, body) in [
                (6usize, 2usize, action_monster_bullet_attack as unsafe extern "C" fn(*mut mobj_t)),
                (7, 3, action_monster_melee_attack as unsafe extern "C" fn(*mut mobj_t))
            ]
            {
                let resolved = crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action;
                assert!(
                    std::ptr::fn_addr_eq(crate::doom::deh::mbf21::MBF21_BEXPTRS[row].action.unwrap(), body),
                    "row {row} carries the landed body"
                );
                assert!(
                    std::ptr::fn_addr_eq(
                        std::ptr::addr_of!(states[slot].action).read().unwrap(),
                        resolved.unwrap()
                    ),
                    "FRAME {slot} resolved to its landed body"
                );
            }

            // The bullet row: patch spreads + the {1, 3, 5} defaults.
            assert_eq!(STATE_EXT[6].args[0], 45, "the patched hspread");
            assert_eq!(STATE_EXT[6].args[1], 45, "the patched vspread");
            assert_eq!(STATE_EXT[6].args[2], 1, "numbullets default");
            assert_eq!(STATE_EXT[6].args[3], 3, "damagebase default (3d5)");
            assert_eq!(STATE_EXT[6].args[4], 5, "damagedice default");

            // The melee row: the bare frame takes the whole {3, 8} pair.
            assert_eq!(STATE_EXT[7].args[0], 3, "melee damagebase default");
            assert_eq!(STATE_EXT[7].args[1], 8, "melee damagedice default");
            assert_eq!(STATE_EXT[7].args[2], 0, "no hit sound by default");
            assert_eq!(STATE_EXT[7].args[3], 0, "range 0 -> the actor's meleerange");

            // The default numbullets = 1 is observable in the void:
            // exactly FIVE pr_mbf21 draws for the single bullet (the
            // damage roll + two spread pairs, `p_enemy.c:3345-3347`).
            // The target only has to be non-null (the reference's own
            // guard); it stays unlinked, so the shots vanish into the
            // void with no side draws.
            let actor = mobj();
            let void_target = mobj();
            (*void_target).flags = MF_SHOOTABLE;
            (*actor).target = void_target;
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            crate::doom::m_random::boom::reseed();
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 5, "one default bullet, five draws");
        }

        let _ = &mut world;
    }

    //* --- Batch 4, rows 2-4: the attack triple -------------------------------
    /// The deterministic `pr_mbf21` draw replica behind the attack pins.
    /// `reseed()` seeds every class from Boom's compiled-in default
    /// rngseed (`boom m_random.c:71` = 1993) via `s = rngseed*2+1`, one
    /// `*= 69069` step per class in frozen order; slot 49 is
    /// `pr_all_in_one`, the collapse bucket every non-`pr_misc` class
    /// shares at `demo_insurance == 0` (the World latches no demo), and
    /// each draw returns `(seed >> 20) & 255` then advances
    /// `seed = seed*1664525 + 221297 + slot*2` (`boom m_random.c:95-102`).
    struct Mbf21Replica
    {
        cursor: u32
    }

    impl Mbf21Replica
    {
        /// The class cursor after a fresh `reseed()`.
        fn after_reseed() -> Mbf21Replica
        {
            let mut cursor: u32 = 1993u32.wrapping_mul(2).wrapping_add(1);

            for _ in 0..=49 { cursor = cursor.wrapping_mul(69069); }

            Mbf21Replica { cursor }
        }

        /// One draw, exactly the landed `draw()` arithmetic.
        fn draw(&mut self) -> c_int
        {
            let v = ((self.cursor >> 20) & 255) as c_int;

            self.cursor = self.cursor.wrapping_mul(1664525).wrapping_add(221297).wrapping_add(49 * 2);

            v
        }
    }

    /// The bullet attack's draw ladder (dsda `p_enemy.c:3345-3347`),
    /// pinned by count in the void: exactly FIVE `PrClass::Mbf21` draws
    /// per bullet (one damage roll, two in the hspread pair, two in the
    /// vspread pair), zero below the tier, zero without a target, zero
    /// for a zero count, and the `% damagemod == 0` refusal stops after
    /// the RNG-free prefix (face, sound, aim).
    #[test]
    fn monster_bullet_attack_draw_ladder_and_guards()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).target = target;
            // 2 bullets, wide spreads: ten draws total.
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 10, "two bullets, five draws each");

            // Zero count: no draws at all.
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 0, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "a zero bullet count never draws");

            // Null target: the reference's own guard, before any draw.
            (*actor).target = std::ptr::null_mut();
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "null target: no draws");

            // The damagemod-0 refusal: the face/sound/aim prefix is
            // RNG-free, so the stop is total.
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "damagemod 0: no draws");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [45 * FRACUNIT as i64, 30 * FRACUNIT as i64, 2, 3, 5, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_bullet_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "below the tier: no draws");
        }

        let _ = &mut world;
    }

    /// The bullet attack's damage ladder, EXACT: with zero spreads one
    /// hitscan lands on the linked fat target, and the health drop is
    /// `(v1 % 5 + 1) * 3` -- the replica's first draw, through the
    /// dsda defaults {1, 3, 5} (d_deh.c:1517).
    #[test]
    fn monster_bullet_attack_damage_is_the_replica_ladder()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).x = 320 * FRACUNIT; // two cells east of the actor
            (*target).y = 192 * FRACUNIT; // dead east: the aim is level
            (*target).health = 1000;
            (*target).radius = 32 * FRACUNIT;
            (*target).height = 56 * FRACUNIT;
            (*((*target).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            world.link_thing(2, 1, target);
            (*actor).target = target;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            // Zero spreads: the ray stands on the aim slope and hits.
            arm_args(actor, S_VILE_HEAL1, [0, 0, 1, 3, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 5 + 1) * 3;

            action_monster_bullet_attack(actor);

            assert_eq!(
                (*target).health,
                1000 - expected,
                "the health drop is the replica's 3d5 roll"
            );
        }

        let _ = &mut world;
    }

    /// The melee attack (dsda `p_enemy.c:3363-3389`): the {3,8} ladder
    /// lands `(v % 8 + 1) * 3` on the in-range target (`P_CheckRange`
    /// with the target-radius adjustment and the MBF friend gate), the
    /// out-of-range and same-team arms refuse before any draw, and the
    /// zero range arg reads the actor's `MOBJ_EXT` meleerange column.
    #[test]
    fn monster_melee_attack_ladder_gates_and_range()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*target).x = 224 * FRACUNIT; // 32 map units east: inside 64
            (*target).y = 192 * FRACUNIT;
            (*target).health = 100;
            (*((*target).info as *mut MobjInfo)).radius = 20 * FRACUNIT;
            (*((*target).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            (*actor).target = target;
            // The {3,8} ladder; zero sound, zero range -> the actor's
            // meleerange column (MELEERANGE 64, adjusted +20 -20).
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 8 + 1) * 3;

            action_monster_melee_attack(actor);

            assert_eq!(
                (*target).health,
                100 - expected,
                "the health drop is the replica's 3d8 roll"
            );

            // Out of range: the P_CheckRange gate refuses before the
            // draw (the face itself is RNG-free without MF_SHADOW).
            (*target).x = 492 * FRACUNIT;
            (*actor).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*target).health, 100 - expected, "the far target is untouched");
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "the range gate stops before the roll");

            // Back in range, but the same-team friend gate (MBF's
            // killough 7/18/98 rule, p_enemy.c:157-158) refuses too.
            (*target).x = 224 * FRACUNIT;
            (*actor).flags = MF_FRIEND;
            (*target).flags = MF_SHOOTABLE | MF_FRIEND;
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*target).health, 100 - expected, "the friend target is untouched");
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "the friend gate stops before the roll");
            (*actor).flags = 0;
            (*target).flags = MF_SHOOTABLE;

            // The damagemod-0 refusal: gate passes, sound drops, no roll.
            arm_args(actor, S_VILE_HEAL1, [3, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "damagemod 0: no roll");

            // Null target: the reference's own guard.
            (*actor).target = std::ptr::null_mut();
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after.wrapping_sub(before) & 0xff, 0, "null target: no roll");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*target).health = 100;
            (*actor).target = target;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            arm_args(actor, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);

            action_monster_melee_attack(actor);

            assert_eq!((*target).health, 100, "below the tier: no damage");
        }

        let _ = &mut world;
    }

    /// `A_RadiusDamage`'s arg pass-through and the mbf21 pit arms: the
    /// independent damage/radius pair picks BOTH splash-damage forms
    /// (vanilla linear at damage == distance, proportional +1
    /// otherwise), the flags2 immunity gates on the per-thing word
    /// (NORADIUSDMG / BOSS victims, the spot's FORCERADIUSDMG
    /// override), the splash-group immunity reads the `MOBJ_EXT`
    /// columns, a bouncer victim takes splash without MF_SHOOTABLE,
    /// and a zero radius reaches nothing.
    #[test]
    fn radius_damage_passes_args_and_honors_the_pit_arms()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            // The vanilla linear form at damage == distance == 80: the
            // victim 48 map units east with radius 16 takes 80 - 32.
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 240 * FRACUNIT;
            (*victim).y = 192 * FRACUNIT;
            (*victim).health = 1000;
            (*victim).radius = 16 * FRACUNIT;
            (*((*victim).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(victim, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, victim);
            arm_args(spot, S_VILE_HEAL1, [80, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000 - (80 - 32), "the linear falloff");

            // The proportional form at damage 60, radius 80 (decoupled
            // args): 60 * (80 - 32) / 80 + 1 = 37.
            (*victim).health = 1000;
            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000 - (60 * (80 - 32) / 80 + 1), "the independent form");

            // The flags2 immunity: NORADIUSDMG on the victim -> nothing
            // (its fabricated flags2 starts at 0, so this isolates the
            // word itself); the spot's FORCERADIUSDMG pierces it.
            (*victim).health = 1000;
            (*victim).flags2 = MF2_NORADIUSDMG;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the NORADIUSDMG victim is immune");

            (*spot).flags2 = MF2_FORCERADIUSDMG;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000 - (60 * (80 - 32) / 80 + 1), "FORCE pierces the immunity");
            (*spot).flags2 = 0;
            (*victim).flags2 = 0;

            // The BOSS bit is the same gate's other half.
            (*victim).health = 1000;
            (*victim).flags2 = MF2_BOSS;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the BOSS victim is immune");
            (*victim).flags2 = 0;

            // The splash-group immunity (p_map.c:2798-2803): the spot
            // and the victim share a patched non-default group -> the
            // group-mate is spared while a default-group thing beside
            // it takes the splash.
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 5;
            (*spot).mobjtype = MT_TROOP;
            (*victim).mobjtype = MT_TROOP;
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the same splash group is immune");

            let outsider = mobj();
            (*outsider).flags = MF_SHOOTABLE;
            (*outsider).x = 240 * FRACUNIT;
            (*outsider).y = 192 * FRACUNIT;
            (*outsider).health = 1000;
            (*outsider).radius = 16 * FRACUNIT;
            (*outsider).mobjtype = MT_POSSESSED;
            (*((*outsider).info as *mut MobjInfo)).mass = 100; // the thrust divisor
            place_subsector(outsider, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, outsider);
            action_radius_damage(spot);
            assert_eq!(
                (*outsider).health,
                1000 - (60 * (80 - 32) / 80 + 1),
                "the default-group thing beside it takes the splash"
            );
            crate::doom::deh::mbf21::MOBJ_EXT[MT_TROOP as usize].splash_group = 0;
            (*spot).mobjtype = 0;
            (*victim).mobjtype = 0;

            // A bouncer victim passes the pit's shootable test without
            // MF_SHOOTABLE (killough 8/20/98, p_map.c:2826-2829) -- but
            // the landed `P_DamageMobj` still refuses it: its first-line
            // gate is the vanilla `MF_SHOOTABLE`-only shape, while dsda
            // widened it to `MF_SHOOTABLE | MF_BOUNCES` (killough
            // 8/31/98, p_inter.c:1229-1230). That widening is a
            // p_inter-surface change outside this pointer's scope, so
            // the pin stays truthful to the current tree: the pit
            // selects, the damage entry refuses.
            (*victim).flags = MF_BOUNCES;
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "the pit selects; the landed P_DamageMobj refuses");
            (*victim).flags = MF_SHOOTABLE;

            // Zero radius reaches nothing (the cutoff `dist >= 0`).
            arm_args(spot, S_VILE_HEAL1, [60, 0, 0, 0, 0, 0, 0, 0]);
            (*victim).health = 1000;
            action_radius_damage(spot);
            assert_eq!((*victim).health, 1000, "a zero radius is inert");
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let spot = mobj();
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).health = 1000;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());
            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!((*victim).health, 1000, "below the tier: no splash");
        }

        let _ = &mut world;
    }

    /// The seeded-default proof for the radius pit (the C3-T3d-B
    /// substrate): REAL spawns carry dsda's per-type flags2 end state,
    /// so a spawned Cyberdemon (NORADIUSDMG in its seed, `global.c:292`)
    /// shrugs off the blast while a spawned trooper beside it takes the
    /// proportional splash -- no fabricated flags needed. The
    /// bouncer-cyborg special case rides the same spawn path: a
    /// BOUNCING spot fired by a cyborg spares cyborg victims
    /// (killough 8/10/98, `p_map.c:2849-2853`).
    #[test]
    fn radius_damage_reads_the_seeded_flags2_defaults()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        // The spawns draw lastlook + tic jitter -- snapshot the cursors.
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let onfloorz: c_int = i32::MIN;

            // The damaged victims roll their pain states on real info
            // rows, and a real painsound id would walk the audio
            // listener path (players[0].mo is null in the fabricated
            // world) -- silence the two rows for the test and put them
            // back after (the shared-table save/restore shape).
            let troop_row = std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_TROOP as usize]);
            let cybie_row = std::ptr::addr_of_mut!(crate::doom::info::mobjinfo[MT_CYBORG as usize]);
            let troop_painsound = (*troop_row).painsound;
            let cybie_painsound = (*cybie_row).painsound;
            let troop_painchance = (*troop_row).painchance;
            let cybie_painchance = (*cybie_row).painchance;
            (*troop_row).painsound = crate::doom::sounds::Sfx::None;
            (*cybie_row).painsound = crate::doom::sounds::Sfx::None;
            // No pain states at all: a pain-state dispatch walks the
            // real state actions (the cyberdemon's run state carries
            // A_Hoof), and the audio listener path is not initialized
            // in the fabricated world.
            (*troop_row).painchance = 0;
            (*cybie_row).painchance = 0;

            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());

            // Both victims 48 map units east, on the floor.
            let cybie = crate::doom::p_mobj::P_SpawnMobj(240 * FRACUNIT, 192 * FRACUNIT, onfloorz, MT_CYBORG);
            let troop = crate::doom::p_mobj::P_SpawnMobj(240 * FRACUNIT, 192 * FRACUNIT, onfloorz, MT_TROOP);

            assert_eq!(
                (*cybie).flags2 & MF2_NORADIUSDMG,
                MF2_NORADIUSDMG,
                "the spawn seeded dsda's cyborg flags2"
            );

            // Take both victims out of their spawn states: the damage
            // path wakes a hurt monster that still stands in its
            // spawnstate by switching it to the seestate, and the
            // landed set_mobj_state dispatches the new state's action
            // immediately -- the cyberdemon's run state carries A_Hoof,
            // whose sound walks the uninitialized audio listener. The
            // S_NULL slot is a benign no-action target; the pointer
            // only has to differ from the spawnstate for the wake-up
            // arm to stay off.
            (*cybie).state = std::ptr::addr_of!(crate::doom::info::states[0]) as *mut crate::doom::p_telept::state_t;
            (*troop).state = std::ptr::addr_of!(crate::doom::info::states[0]) as *mut crate::doom::p_telept::state_t;

            arm_args(spot, S_VILE_HEAL1, [60, 80, 0, 0, 0, 0, 0, 0]);

            // The expected splash for each victim, from its own radius:
            // Chebyshev 48 map units minus the radius, in map units.
            let cybie_health = (*cybie).health;
            let troop_health = (*troop).health;
            let troop_dist = 48 - ((*troop).radius >> FRACBITS);
            let troop_damage = 60 * (80 - troop_dist) / 80 + 1;

            action_radius_damage(spot);

            assert_eq!((*cybie).health, cybie_health, "the seeded NORADIUSDMG cyborg is immune");
            assert_eq!(
                (*troop).health,
                troop_health - troop_damage,
                "the trooper beside it takes the proportional splash"
            );

            // The bouncer-cyborg arm: a bouncing spot fired by a cyborg
            // spares cyborg victims even non-NORADIUSDMG ones (clear
            // the per-thing word to prove the arm, not the seed).
            (*spot).flags |= MF_BOUNCES;
            let shooter = mobj();
            (*shooter).mobjtype = MT_CYBORG;
            (*spot).target = shooter;
            (*cybie).flags2 = 0;
            action_radius_damage(spot);
            assert_eq!((*cybie).health, cybie_health, "the bouncer-cyborg rule spares the victim");

            // A non-cyborg source lifts the special case: the victim's
            // flags2 word is still zero, so the splash lands.
            let cybie_dist = 48 - ((*cybie).radius >> FRACBITS);
            let cybie_damage = 60 * (80 - cybie_dist) / 80 + 1;
            (*shooter).mobjtype = MT_TROOP;
            action_radius_damage(spot);
            assert_eq!(
                (*cybie).health,
                cybie_health - cybie_damage,
                "a non-cyborg source pierces the bouncer special case"
            );

            // Put the shared info rows back.
            (*troop_row).painsound = troop_painsound;
            (*cybie_row).painsound = cybie_painsound;
            (*troop_row).painchance = troop_painchance;
            (*cybie_row).painchance = cybie_painchance;
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// The hspread/vspread PAIR ORDER, observed geometrically (fix-round
    /// 1 rider): with the reseeded chain the bullet's pairs are
    /// (v2,v3) = (10,193) for the angle and (v4,v5) = (98,219) for the
    /// slope, so an hspread of 2 degrees deviates the ray laterally by
    /// ~1.4 degrees (inside the 8-unit target radius at 256 map units)
    /// while a vspread of 30 degrees would throw the angle pair's
    /// 30*183/255 = 21.4-degree lateral swing far outside it. A body
    /// that swapped the two pairs would feed 30 degrees to the ANGLE
    /// (a clean miss) and 2 degrees to the SLOPE (level hit) -- the
    /// health outcome flips, so this pin fails under any swap.
    #[test]
    fn monster_bullet_attack_spread_pairs_are_not_swapped()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).flags = MF_SHOOTABLE;
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            (*target).x = 448 * FRACUNIT; // 256 map units due east
            (*target).y = 192 * FRACUNIT;
            (*target).health = 1000;
            (*target).radius = 8 * FRACUNIT; // thin: 1.4 degrees still lands
            (*target).height = 200 * FRACUNIT; // tall: the slope window is wide
            (*((*target).info as *mut MobjInfo)).mass = 100;
            place_subsector(actor, world._subsector_box.as_mut_ptr());
            place_subsector(target, world._subsector_box.as_mut_ptr());
            world.link_thing(3, 1, target);
            (*actor).target = target;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [2 * FRACUNIT as i64, 30 * FRACUNIT as i64, 1, 3, 5, 0, 0, 0]
            );

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let _v1 = replica.draw();
            let v2 = replica.draw();
            let v3 = replica.draw();
            let v4 = replica.draw();
            let v5 = replica.draw();

            // The chain precondition, self-checked: the wide angle pair
            // belongs to hspread, the wide slope pair to vspread.
            assert_eq!(v2 - v3, -183, "the angle pair's spread bytes");
            assert_eq!(v4 - v5, -121, "the slope pair's spread bytes");

            action_monster_bullet_attack(actor);

            assert_eq!(
                (*target).health,
                1000 - (36 % 5 + 1) * 3,
                "the level-slope shot lands; a swapped pair would miss"
            );
        }

        let _ = &mut world;
    }

    /// Hostile deh-authored ints wrap like gcc instead of panicking in
    /// debug builds (fix-round 1): an `A_RadiusDamage` with damage
    /// 2^30 drives the sweep extent and the proportional splash product
    /// through their wrapping ops -- the product of 2^30 and 48 is 0
    /// mod 2^32, so the victim takes exactly the +1 floor; a bullet
    /// with damagebase 2^30 leaves `la_damage` at the wrapped ladder
    /// value (2 * 2^30 truncated to `i32::MIN`); and a melee target
    /// whose info radius is `i32::MAX` wraps the range adjustment
    /// negative, where the `P_CheckRange` gate refuses without a roll.
    #[test]
    fn hostile_int_args_wrap_like_gcc()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        unsafe
        {
            // The radius leg: damage 2^30, radius 80.
            let spot = mobj();
            (*spot).x = 192 * FRACUNIT;
            (*spot).y = 192 * FRACUNIT;
            (*spot).state = std::ptr::addr_of!(states[S_VILE_HEAL1 as usize]) as *mut crate::doom::p_telept::state_t;
            place_subsector(spot, world._subsector_box.as_mut_ptr());
            let victim = mobj();
            (*victim).flags = MF_SHOOTABLE;
            (*victim).x = 240 * FRACUNIT;
            (*victim).y = 192 * FRACUNIT;
            (*victim).health = 1000;
            (*victim).radius = 16 * FRACUNIT;
            (*((*victim).info as *mut MobjInfo)).mass = 100;
            place_subsector(victim, world._subsector_box.as_mut_ptr());
            world.link_thing(1, 1, victim);
            arm_args(spot, S_VILE_HEAL1, [1073741824, 80, 0, 0, 0, 0, 0, 0]);

            action_radius_damage(spot);

            assert_eq!(
                (*victim).health,
                999,
                "2^30 * 48 wraps to 0 mod 2^32: the splash is the +1 floor"
            );

            // The bullet leg: damagebase 2^30 into the void. The
            // replica's first draw is 36, so the ladder is
            // (36 % 5 + 1) * 2^30, truncated to i32::MIN.
            let actor = mobj();
            let void_target = mobj();
            (*void_target).flags = MF_SHOOTABLE;
            (*actor).target = void_target;
            arm_args(actor, S_VILE_HEAL1, [0, 0, 1, 1073741824, 5, 0, 0, 0]);

            crate::doom::m_random::boom::reseed();
            let mut replica = Mbf21Replica::after_reseed();
            let v1 = replica.draw();
            let expected = (v1 % 5 + 1).wrapping_mul(1073741824);

            action_monster_bullet_attack(actor);

            // Copy the scratchpad out of the mutable static before the
            // comparison (the assert_eq! reference is what clippy
            // flags).
            let la_damage = crate::doom::p_map::la_damage;
            assert_eq!(
                la_damage,
                expected,
                "the ladder wrapped at the multiply, dsda's truncation"
            );

            // The melee leg: an i32::MAX target radius wraps the range
            // adjustment negative and the gate refuses before the roll.
            let meleer = mobj();
            let far = mobj();
            (*far).flags = MF_SHOOTABLE;
            (*far).x = 224 * FRACUNIT;
            (*far).y = 192 * FRACUNIT;
            (*far).health = 1000;
            (*((*far).info as *mut MobjInfo)).radius = 2147483647;
            (*((*far).info as *mut MobjInfo)).mass = 100;
            (*meleer).x = 192 * FRACUNIT;
            (*meleer).y = 192 * FRACUNIT;
            (*meleer).target = far;
            place_subsector(meleer, world._subsector_box.as_mut_ptr());
            place_subsector(far, world._subsector_box.as_mut_ptr());
            arm_args(meleer, S_VILE_HEAL1, [3, 8, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_melee_attack(meleer);
            let after = crate::doom::m_random::rndindex;
            assert_eq!((*far).health, 1000, "the wrapped range is refused");
            assert_eq!(
                after.wrapping_sub(before) & 0xff,
                0,
                "the gate stops before the roll"
            );
        }

        let _ = &mut world;
    }
}

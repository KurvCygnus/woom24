//! Momentum integration for map objects: the XY sub-step mover with
//! sliding, missile explosion, and friction, and the Z mover with view
//! smoothing, floating-monster tracking, gravity, and the version-
//! gated Lost Soul floor bounce -- bit-exact with the movement half of
//! `vendor/doomgeneric/p_mobj.c`.

use crate::doom::compat::complevel::{live_complevel, Complevel};
use crate::doom::d_player::{PlayerT, CF_NOMOMENTUM};
use crate::doom::doomstat::gameversion;
use crate::doom::info::{self, *};
use crate::doom::m_fixed::{fixed_t, FixedMul, FRACBITS, FRACUNIT};
use crate::doom::p_map::{ceilingline, P_SlideMove};
use crate::doom::p_maputl::P_AproxDistance;
use crate::doom::p_telept::{line_t, mobj_t};
use crate::doom::r_sky::skyflatnum;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use std::ffi::c_void;
use std::os::raw::c_int;

/// Type alias used for cross-module pointer casts where both sides are
/// `#[repr(C)]`-identical `mobj_t` definitions.
type CffiMobj = crate::doom::c_ffi::mobj_t;

use super::consts::{
    exe_ultimate, FLOATSPEED, FRICTION, GRAVITY, MAXMOVE, MIF_FALLING, STOPSPEED, VIEWHEIGHT
};
use super::lifecycle::remove_mobj;
use super::state::{explode_missile, set_mobj_state};

/// Apply one tic of XY momentum to `mo`, sub-stepping when the move exceeds
/// `MAXMOVE / 2`.  Handles player sliding, missile explosion against walls
/// and the sky, and floor friction / stopping.
///
/// ## Technical Details
///
/// The sub-step loop halves any momentum component above
/// `MAXMOVE / 2` and retries, so collision callbacks see the same
/// half-step sequence vanilla produced. On a blocked move the
/// MBF ice wall-bounce / player slide / missile-sky dispatch order and
/// the ceilingline -> sky check -> remove -> explode ladder are
/// statement-order load-bearing. The deceleration tail is tier
/// dispatched: the stop-snap arm (below `STOPSPEED` with no input)
/// resets the player run state via the state-index probe before zeroing
/// momentum; MBF recomputes friction on demand (`P_GetFriction`, mbf
/// p_mobj.c:320-343); Boom reads the `T_Friction` thinkers' cache with
/// the phares 9/10/98 "did you go anywhere" wall-stuck probe (boom
/// p_mobj.c:275-294); vanilla keeps the constant-FRICTION body the
/// goldens pin. Draw-free throughout, order-pinned by the goldens.
///
/// ## On Calling
///
/// `mo` must be a valid, non-null pointer to an `mobj_t` linked into
/// the active thinker list. The mobj may be removed inside the loop
/// (missile explosion); on return the caller must re-check via the
/// thinker sentinel (`mobj_thinker` does exactly that).
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an `mobj_t` that is part of the
/// active thinker list.
#[doc(alias = "P_XYMovement")]
#[export_name = "P_XYMovement"]
pub unsafe extern "C" fn xy_movement(mo: *mut mobj_t)
{
    let mo     = &mut *mo;
    let mut ptryx: c_int;
    let mut ptryy: c_int;
    let player = mo.player as *mut PlayerT;
    let mut xmove: c_int;
    let mut ymove: c_int;

    if mo.momx == 0 && mo.momy == 0
    {
        if mo.flags & MF_SKULLFLY != 0
        {
            let info = mo.info as *mut MobjInfo;

            mo.flags &= !MF_SKULLFLY;
            mo.momx =   0;
            mo.momy =   0;
            mo.momz =   0;
            set_mobj_state(mo as *mut mobj_t, (*info).spawnstate);
        }

        return;
    }

    mo.momx = mo.momx.clamp(-MAXMOVE, MAXMOVE);
    mo.momy = mo.momy.clamp(-MAXMOVE, MAXMOVE);

    xmove = mo.momx;
    ymove = mo.momy;

    // phares 9/10/98 (boom p_mobj.c:171-173): the pre-move position,
    // probed by the Boom deceleration arm's "did you go anywhere" test
    // below (reduces bobbing/momentum on ice when stuck against a
    // wall). Captured unconditionally, exactly where the reference
    // captures it; only the Boom arm reads it.
    let oldx = mo.x;
    let oldy = mo.y;

    loop
    {
        // killough 8/9/98 (mbf p_mobj.c:178-183): fix bug in original
        // Doom source -- large NEGATIVE displacements were never
        // considered either (the Mancubus fireball through-wall bug).
        // The negative-arm half is version-gated at 203 behind
        // `mbf_engine_fixes()`; the positive half is the frozen
        // vanilla/Boom line.
        if xmove >
            MAXMOVE / 2 ||
            ymove >
            MAXMOVE / 2 ||
            (crate::doom::compat::queries::mbf_engine_fixes()
                && (xmove < -MAXMOVE / 2 || ymove < -MAXMOVE / 2))
            {
                ptryx =   mo.x + xmove / 2;
                ptryy =   mo.y + ymove / 2;
                xmove >>= 1;
                ymove >>= 1;
            }
        else
        {
            // ! The adds wrap like the reference's gcc build: extreme
            // ! momentum overflows the fixed-point coordinate at i32
            // ! extremes and the walk continues with the wrapped value
            // ! (WAD-driven input must not panic).
            ptryx = mo.x.wrapping_add(xmove);
            ptryy = mo.y.wrapping_add(ymove);
            xmove = 0;
            ymove = 0;
        }

        // Boom passes `dropoff = true` from P_XYMovement (`boom p_mobj.c:196`,
        // dsda `p_mobj.c:328`); Vanilla's 3-arg P_TryMove is the dropoff=0
        // arm. Passing 0 here made Boom monsters stop dead at >24-unit drops.
        let dropoff = if live_complevel() == Complevel::Vanilla { 0 }
            else { 1 };

        if crate::doom::p_map::try_move_dropoff(
            mo as *mut _ as *mut CffiMobj,
            ptryx,
            ptryy,
            dropoff
        ) ==
            0
            {
                // killough 10/98 (mbf p_mobj.c:202-247): monsters bounce off
                // walls on ice -- a non-player whose blocking line is
                // recorded, standing on an icy sector, has its momentum
                // reflected away from the wall (and perpendicular-slowed
                // under gravity) instead of stopping dead. Version-gated at
                // 203; `MF_BOUNCES` is the DEH-only disjunct (report §3.7 --
                // no stock thing carries the bit). The friction read is the
                // real `P_GetFriction` (F3-B item 8).
                if crate::doom::p_spec::friction::mbf_ice_wall_bounce(
                    mo as *mut mobj_t,
                    crate::doom::p_map::blockline
                )
                {
                    let bl = crate::doom::p_map::blockline as *mut line_t;

                    if !bl.is_null()
                    {
                        let r: fixed_t =
                            (((*bl).dx >> FRACBITS) * mo.momx
                        + ((*bl).dy >> FRACBITS) * mo.momy) /
                                (((*bl).dx >> FRACBITS) * ((*bl).dx >> FRACBITS)
                            + ((*bl).dy >> FRACBITS) * ((*bl).dy >> FRACBITS));
                        let x          = FixedMul(r, (*bl).dx);
                        let y          = FixedMul(r, (*bl).dy);

                        // reflect momentum away from wall
                        mo.momx = x * 2 - mo.momx;
                        mo.momy = y * 2 - mo.momy;

                        // if under gravity, slow down in direction
                        // perpendicular to wall.
                        if mo.flags & MF_NOGRAVITY == 0
                        {
                            mo.momx = (mo.momx + x) / 2;
                            mo.momy = (mo.momy + y) / 2;
                        }
                    }
                    else
                    {
                        mo.momx = 0;
                        mo.momy = 0;
                    }
                }
                else if !mo.player.is_null() { P_SlideMove(mo as *mut _ as *mut CffiMobj); }
                else if mo.flags & MF_MISSILE != 0
                {
                    let cl = ceilingline;

                    if !cl.is_null()
                    {
                        let line = cl as *mut line_t;

                        if !(*line).backsector.is_null() &&
                            (*(*line).backsector).ceilingpic ==
                            skyflatnum as i16
                            {
                                // killough (boom p_mobj.c:213-221): the sky-backed
                                // missile vanishes outright at vanilla; at the Boom
                                // tier only when it sits above the back sector's
                                // ceiling (otherwise it explodes normally).
                                if !crate::doom::compat::queries::sky_hack()
                                {
                                    remove_mobj(mo as *mut mobj_t);
                                    return;
                                }

                                if mo.z > (*(*line).backsector).ceilingheight
                                {
                                    remove_mobj(mo as *mut mobj_t);
                                    return;
                                }
                            }
                    }

                    explode_missile(mo as *mut mobj_t);
                }
                else
                {
                    mo.momx = 0;
                    mo.momy = 0;
                }
            }

        if xmove == 0 && ymove == 0 { break; }
    }

    if !player.is_null() && (*player).cheats & CF_NOMOMENTUM != 0
    {
        mo.momx = 0;
        mo.momy = 0;
        return;
    }

    if mo.flags & (MF_MISSILE | MF_SKULLFLY) != 0 { return; }

    if mo.z > mo.floorz { return; }

    // killough 9/15/98 (mbf p_mobj.c:283-292): things falling off ledges
    // (the `MIF_FALLING` torque mark) join the corpse slide-through;
    // below the Mbf tier the query is false and the disjunction reduces
    // to the vanilla corpse arm byte-identically. `MF_BOUNCES` (the
    // reference's third disjunct) is the DEH-only window -- no stock
    // info table carries the bit (report §3.7).
    let falling_off_ledge =
        crate::doom::compat::queries::things_fall_off_ledges() &&
            crate::doom::p_enemy::friends::mbf_intflags(mo as *mut mobj_t) &
            MIF_FALLING !=
            0;

    if (mo.flags & MF_CORPSE != 0 || falling_off_ledge) &&
        (mo.momx > FRACUNIT / 4
            || mo.momx < -FRACUNIT / 4
            || mo.momy > FRACUNIT / 4
            || mo.momy < -FRACUNIT / 4) &&
        mo.floorz !=
        (*(*mo.subsector).sector).floorheight { return; }

    if mo.momx >
        -STOPSPEED &&
        mo.momx <
        STOPSPEED &&
        mo.momy >
        -STOPSPEED &&
        mo.momy <
        STOPSPEED &&
        (player.is_null() || ((*player).cmd.forwardmove == 0 && (*player).cmd.sidemove == 0))
        {
            if !player.is_null()
            {
                let state_ptr  = mo.state as *mut State;
                let states_ptr = std::ptr::addr_of!(info::states) as *const State;
                let state_idx  = (state_ptr as usize - states_ptr as usize) / std::mem::size_of::<State>();
                let run_offset = state_idx as c_int - S_PLAY_RUN1;

                if (0..4).contains(&run_offset)
                {
                    // killough 10/98 (mbf p_mobj.c:308-311): don't affect the
                    // main player when a voodoo doll stops, except in old
                    // demos. This tree has no voodoo dolls (`players[].mo` is
                    // the only player mobj), so the guard is always true at
                    // 203 -- carried for the cite.
                    let voodoo_ok =
                        !crate::doom::compat::queries::mbf_engine_fixes() ||
                            (*player).mo as *mut c_void ==
                            mo as *mut mobj_t as *mut c_void;

                    if voodoo_ok { set_mobj_state(mo as *mut mobj_t, S_PLAY); }
                }
            }

            mo.momx = 0;
            mo.momy = 0;

            // killough 10/98 (mbf p_mobj.c:314-315): kill any bobbing
            // momentum too (except for voodoo dolls -- this tree spawns
            // none).
            if !player.is_null() &&
                (*player).mo as *mut mobj_t as *mut c_void ==
                mo as *mut mobj_t as *mut c_void
                {
                    (*player).momx = 0;
                    (*player).momy = 0;
                }
        }
    else if crate::doom::compat::queries::mbf_engine_fixes()
    {
        // killough 8/28/98 + 10/98 (mbf p_mobj.c:320-343): friction is
        // computed on demand via `P_GetFriction` (F3-B item 8); reducing
        // player momentum is no longer needed to reduce bobbing, so the
        // reference's follow-up `player->momx/momy` ORIG step (its
        // bob-momentum fields) has no counterpart here -- the bobbing
        // rewrite stays a documented render-side window.
        let friction = crate::doom::p_spec::friction::get_friction(mo as *mut mobj_t, std::ptr::null_mut());

        mo.momx = FixedMul(mo.momx, friction);
        mo.momy = FixedMul(mo.momy, friction);

        // killough 10/98 (mbf p_mobj.c:710-714): always decrease the
        // player's bobbing momentum by ORIG_FRICTION -- ice was reducing
        // it too slowly through the shared decay, which led to a pile of
        // kludges. Not for voodoo dolls (this tree spawns none).
        if !player.is_null() &&
            (*player).mo as *mut mobj_t as *mut c_void ==
            mo as *mut mobj_t as *mut c_void
            {
                (*player).momx = FixedMul((*player).momx, crate::doom::p_spec::friction::ORIG_FRICTION);
                (*player).momy = FixedMul((*player).momy, crate::doom::p_spec::friction::ORIG_FRICTION);
            }
    }
    else if crate::doom::compat::queries::boom_friction()
    {
        // phares 3/17/98 + 9/10/98 (boom p_mobj.c:275-294): friction was
        // adjusted by the `T_Friction` thinkers for icy or muddy floors;
        // otherwise it was never touched and remained at ORIG. When the
        // thing went nowhere this tic, the ORIGINAL friction applies --
        // keeps enough momentum around to break free when mildly stuck
        // in a wall. The stored friction is consumed and reset to the
        // ORIG sentinel for the next tic (`:293`).
        if oldx == mo.x && oldy == mo.y
        {
            mo.momx = FixedMul(mo.momx, crate::doom::p_spec::friction::ORIG_FRICTION);
            mo.momy = FixedMul(mo.momy, crate::doom::p_spec::friction::ORIG_FRICTION);
        }
        else
        {
            let friction = crate::doom::p_spec::friction::thing_friction(mo as *mut mobj_t);

            mo.momx = FixedMul(mo.momx, friction);
            mo.momy = FixedMul(mo.momy, friction);
        }

        crate::doom::p_spec::friction::reset_thing_friction(mo as *mut mobj_t);
    }
    else
    {
        // The frozen vanilla body (the goldens pin it): the constant
        // FRICTION deceleration.
        mo.momx = FixedMul(mo.momx, FRICTION);
        mo.momy = FixedMul(mo.momy, FRICTION);
    }
}

/// Apply one tic of Z (vertical) movement to `mo`.
///
/// Handles player view-height smoothing on step-ups, floating-monster altitude
/// tracking, gravity, floor and ceiling collisions, and Lost Soul bounce
/// (with version-correct bug emulation for the original v1.9 desync).
///
/// ## Technical Details
///
/// The Lost Soul floor bounce is emulated twice on purpose: at or
/// above `exe_ultimate` the flip happens when the floor is reached
/// (the corrected order), below it the flip happens after the
/// `momz = 0` clamp (the v1.9 order whose accidental double-negation
/// demos depend on). The float-tracking `dist`/`delta` gates, the
/// gravity init `-GRAVITY * 2` vs the `-GRAVITY` step, and the
/// view-height writes all run in the pinned statement order.
///
/// ## On Calling
///
/// `mo` must be a valid, non-null pointer to an `mobj_t` linked into
/// the active thinker list. May explode the mobj on a ceiling hit
/// (missiles); the caller re-checks via the thinker sentinel.
///
/// # Safety
///
/// `mo` must be a valid, non-null pointer to an `mobj_t` that is part of the
/// active thinker list.
#[doc(alias = "P_ZMovement")]
#[export_name = "P_ZMovement"]
pub unsafe extern "C" fn z_movement(mo: *mut mobj_t)
{
    let mo_ref = &mut *mo;

    // TEMP probe: dropped-shotgun floorz trace (Boom alignment campaign)
    if mo_ref.mobjtype ==
        77 &&
        mo_ref.x ==
        106478208 &&
        mo_ref.y ==
        -510084480 &&
        crate::doom::d_loop::gametic >=
        750 &&
        crate::doom::d_loop::gametic <=
        810
        {
            eprintln!(
            "ITEMZ g={} z={} floorz={} ceilingz={} momz={}",
            crate::doom::d_loop::gametic,
            mo_ref.z,
            mo_ref.floorz,
            mo_ref.ceilingz,
            mo_ref.momz
        );
        }

    let mo = mo_ref;
    let dist: c_int;
    let delta: c_int;

    //* killough 5/12/98 (dsda p_mobj.c:806-815): outside demo_compatibility
    //* the smooth-step adjustment belongs to the live player mobj only.
    //* Voodoo dolls share the player_t, so adjusting from a doll corrupts
    //* the real player's viewheight. Vanilla (including longtics) keeps the
    //* combined arm because demo_compatibility short-circuits the identity
    //* test there.
    let is_live_player =
        !mo.player.is_null() &&
            (crate::doom::compat::complevel::live_complevel()
            == crate::doom::compat::complevel::Complevel::Vanilla
            || ((*(mo.player as *mut PlayerT)).mo as *mut mobj_t) == mo);

    if is_live_player && mo.z < mo.floorz
    {
        let player = mo.player as *mut PlayerT;

        (*player).viewheight -= mo.floorz - mo.z;
        (*player).deltaviewheight = (VIEWHEIGHT - (*player).viewheight) >> 3;
    }

    mo.z += mo.momz;

    if mo.flags &
        MF_FLOAT !=
        0 &&
        !mo.target.is_null() &&
        mo.flags &
        MF_SKULLFLY ==
        0 &&
        mo.flags &
        MF_INFLOAT ==
        0
        {
            let target = mo.target;

            dist =  P_AproxDistance(mo.x - (*target).x, mo.y - (*target).y);
            delta = ((*target).z + (mo.height >> 1)) - mo.z;

            if delta < 0 && dist < -(delta * 3) { mo.z -= FLOATSPEED; }
            else if delta > 0 && dist < delta * 3 { mo.z += FLOATSPEED; }
        }

    if mo.z <= mo.floorz
    {
        // The bounce's placement is tier-dispatched: vanilla demos replay
        // the gameversion-dependent shape (the v1.9 post-zero bug vs the
        // 1.10 pre-zero fix), every Boom-family tier takes Boom 2.02's
        // unconditional pre-zero bounce (`compat::queries::soul_bounce_fixed`).
        let correct_lost_soul_bounce = crate::doom::compat::queries::soul_bounce_fixed() || gameversion >= exe_ultimate;

        if correct_lost_soul_bounce && mo.flags & MF_SKULLFLY != 0 { mo.momz = -mo.momz; }

        if mo.momz < 0
        {
            if !mo.player.is_null() && mo.momz < -GRAVITY * 8
            {
                let player = mo.player as *mut PlayerT;

                (*player).deltaviewheight = mo.momz >> 3;
                S_StartSound(mo as *mut mobj_t as *mut c_void, Sfx::Oof as c_int);
            }

            mo.momz = 0;
        }

        mo.z = mo.floorz;

        if !correct_lost_soul_bounce && mo.flags & MF_SKULLFLY != 0 { mo.momz = -mo.momz; }

        if mo.flags & MF_MISSILE != 0 && mo.flags & MF_NOCLIP == 0
        {
            explode_missile(mo as *mut mobj_t);
            return;
        }
    }
    else if crate::doom::compat::queries::mbf21_low_gravity() &&
        mo.flags2 &
        crate::doom::deh::mbf21::MF2_LOGRAV !=
        0
        {
            // mbf21 (dsda `p_mobj.c:1065-1071`): the `MF2_LOGRAV` low-
            // gravity arm -- an eighth of normal gravity, with the same
            // `momz == 0` initial-doubler the vanilla branch carries
            // (`-(gravity >> 3) * 2` vs `-gravity * 2`; GRAVITY is
            // FRACUNIT here, exactly dsda's doom-format `P_MobjGravity`).
            // The arm sits AHEAD of the free-fall branch in dsda's
            // else-if chain; no vanilla doom type seeds the bit, so it is
            // inert without a deh author or an `A_AddFlags` body. Below
            // the tier the arm is gated off (the recorded gate-drift
            // posture; the dsda arm itself is ungated).
            if mo.momz == 0 { mo.momz = -((GRAVITY >> 3) * 2); }
            else { mo.momz -= GRAVITY >> 3; }
        }
    else if mo.flags & MF_NOGRAVITY == 0
    {
        if mo.momz == 0 { mo.momz = -GRAVITY * 2; }
        else { mo.momz -= GRAVITY; }
    }

    if mo.z + mo.height > mo.ceilingz
    {
        if mo.momz > 0 { mo.momz = 0; }

        mo.z = mo.ceilingz - mo.height;

        if mo.flags & MF_SKULLFLY != 0 { mo.momz = -mo.momz; }

        if mo.flags & MF_MISSILE != 0 && mo.flags & MF_NOCLIP == 0 { explode_missile(mo as *mut mobj_t); }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::MF2_LOGRAV;

    use crate::doom::p_enemy::mbf21::test_support::{mobj, place_subsector, World};

    /// A fabricated floater: above the floor, below the ceiling, no
    /// player, no FLOAT flag -- `z_movement` runs the gravity chain
    /// and nothing else.
    unsafe fn floater(world: &mut World) -> *mut mobj_t
    {
        let mo = mobj();

        (*mo).z =        64 * FRACUNIT;
        (*mo).floorz =   -64 * FRACUNIT;
        (*mo).ceilingz = 256 * FRACUNIT;
        place_subsector(mo, world._subsector_box.as_mut_ptr());
        mo
    }

    /// The `MF2_LOGRAV` arm (dsda `p_mobj.c:1065-1071`): at the tier a
    /// flagged thing falls at an eighth gravity (the same `momz == 0`
    /// doubler the vanilla branch carries, at `gravity >> 3`); the
    /// arm sits AHEAD of the free-fall branch, so it also wins over
    /// `MF_NOGRAVITY` exactly like the reference's else-if chain; the
    /// unflagged thing keeps the vanilla fall; below the tier the
    /// authored bit is inert.
    #[test]
    fn lograv_halves_the_gravity_at_the_tier()
    {
        let mut world = World::install();

        unsafe 
        {
            // The seeded arm: momz 0 -> the doubled eighth-gravity
            // kick, then the eighth-gravity step.
            let mo = floater(&mut world);

            (*mo).flags2 = MF2_LOGRAV;

            z_movement(mo);
            assert_eq!((*mo).momz, -((GRAVITY >> 3) * 2), "the initial doubled kick");
            z_movement(mo);
            assert_eq!((*mo).momz, -((GRAVITY >> 3) * 2) - (GRAVITY >> 3), "the eighth step");

            // Ahead of NOGRAVITY: the reference chain tests LOGRAV
            // first, so a both-flagged thing still falls (at the low
            // rate) where NOGRAVITY alone would hang.
            let mo = floater(&mut world);

            (*mo).flags2 = MF2_LOGRAV;
            (*mo).flags =  MF_NOGRAVITY;
            z_movement(mo);
            assert_eq!((*mo).momz, -((GRAVITY >> 3) * 2), "LOGRAV wins over NOGRAVITY");

            // NOGRAVITY alone hangs (the vanilla branch untouched).
            let mo = floater(&mut world);

            (*mo).flags = MF_NOGRAVITY;
            z_movement(mo);
            assert_eq!((*mo).momz, 0, "NOGRAVITY alone hangs");

            // The unflagged thing keeps the vanilla fall.
            let mo = floater(&mut world);

            z_movement(mo);
            assert_eq!((*mo).momz, -GRAVITY * 2, "the vanilla doubled kick");
        }

        // Freeze pin: the authored bit is inert below the tier -- the
        // vanilla free-fall runs.
        set_live_complevel(Complevel::Vanilla);

        unsafe 
        {
            let mo = floater(&mut world);

            (*mo).flags2 = MF2_LOGRAV;
            z_movement(mo);
            assert_eq!((*mo).momz, -GRAVITY * 2, "below the tier the bit is inert");
        }
    }
}

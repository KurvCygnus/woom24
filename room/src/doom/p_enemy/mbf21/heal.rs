//! A_HealChase: the generalized archvile resurrection pointer --
//! the parameterized blockmap corpse probe (`pit_mbf21_heal_check`
//! with its module-local radius static) and the search-and-raise
//! sequence (`heal_corpse`), plus the fall-through-to-`A_Chase` body
//! that drives them -- the dsda `P_HealCorpse` / `PIT_VileCheck` /
//! `A_HealChase` ports split out of the mbf21 campaign module (F10
//! per-mechanism anatomy).

use std::ffi::c_void;

use std::os::raw::c_int;

use std::os::raw::c_uint;

use crate::doom::c_ffi::MAPBLOCKSHIFT;

use crate::doom::compat::queries::{mbf21_codepointers, mbf_friends, vile_ghost_fix};

use crate::doom::info::{
    MF_CORPSE, MF_FRIEND, MF_JUSTHIT, MF_SOLID, MobjInfo, NUMSTATES, S_NULL,
};

use crate::doom::m_fixed::{fixed_t, FRACUNIT};

use crate::doom::p_map::P_CheckPosition;

use crate::doom::p_maputl::P_BlockThingsIterator;

use crate::doom::p_mobj::P_SetMobjState;

use crate::doom::p_setup::{bmaporgx, bmaporgy};

use crate::doom::p_telept::mobj_t;

use crate::doom::s_sound::S_StartSound;

use crate::types::Boolean;


use super::super::chase::{action_chase, xspeed, yspeed};


use super::super::vile::{corpsehit, vileobj, viletryx, viletryy};

use super::super::consts::{CffiMobj, DI_NODIR};

use super::state_args;

/// Returns the absolute value of `x`; local substitute for `stdlib.h`
/// `abs` (the `vile.rs` module-local precedent).
#[inline]
fn abs(x: c_int) -> c_int
{
    if x < 0 { -x }
    else { x }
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
    if (*thing).flags & MF_CORPSE == 0 { return Boolean::TRUE; }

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
        (*corpsehit).flags |= MF_SOLID;

        let check = Boolean::from_raw(
            P_CheckPosition(
                corpsehit as *mut CffiMobj,
                (*corpsehit).x,
                (*corpsehit).y
            )
        );

        (*corpsehit).height = height;
        (*corpsehit).radius = radius;
        (*corpsehit).flags &= !MF_SOLID;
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
                    super::super::attacks::action_face_target(actor);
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
                    {
    // ! The copy rides the mbf_friends() tier gate: below the MBF tier
    // ! dsda's FRIEND (bit 34 of its 64-bit word) is never set and the
    // ! transfer is a no-op -- but our i32 FRIEND aliases MF_TRANSLUCENT
    // ! (bit 30), so a raw copy would visibly reroute that bit (it is
    // ! hashed) for any WAD with a translucent source. At the Mbf+ tiers
    // ! bit 30 IS the friend bit and this is the reference's verbatim copy.
    if crate::doom::compat::queries::mbf_friends()
    {
        (*corpsehit).flags = ((*info).flags & !MF_FRIEND) | ((*actor).flags & MF_FRIEND);
    }
    else
    {
        // ! Below the MBF tier the transfer term vanishes entirely (dsda's
        // ! FRIEND is bit 34 of its 64-bit word, set by no doom row), so the
        // ! reference still REPLACES the corpse's death-time flags with its
        // ! info row -- and our i32 FRIEND aliases MF_TRANSLUCENT (bit 30),
        // ! so the raw masked form would also strip/retransfer that bit.
        // ! The exact below-Mbf value is therefore the plain info row.
        (*corpsehit).flags = (*info).flags;
    }
    // e6y's resurrection mark (dsda `p_enemy.c:2077`) -- living flags
    // state, hashed; see [`crate::doom::info::MF_RESSURECTED`].
    (*corpsehit).flags |= crate::doom::info::MF_RESSURECTED;
}
                    (*corpsehit).health = (*info).spawnhealth;
                    (*corpsehit).target = std::ptr::null_mut();

                    // killough 9/9/98 - 8/29/98 (mbf p_enemy.c:1633-1640):
                    // at demo version 203+ clear the lastenemy slot and
                    // MF_JUSTHIT, then re-thread the corpse by its new
                    // classification. MBF-gated; old demos leave the
                    // fields alone.
                    if mbf_friends()
                    {
                        super::super::friends::mbf_set_lastenemy(corpsehit, std::ptr::null_mut());
                        (*corpsehit).flags &= !MF_JUSTHIT;
                        super::super::friends::mbf_rethread(corpsehit);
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

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::test_support::{arm_args, info_of, mobj, place_subsector, World};

    use crate::doom::info::
    {
        MF_COUNTKILL, MF_NOCLIP, MF_SHOOTABLE, S_POSS_RAISE1, S_VILE_HEAL1, S_VILE_HEAL2, states,
    };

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
            // e6y's resurrection mark rides the same write (dsda
            // `p_enemy.c:2077`, `flags |= MF_RESSURECTED`).
            assert_eq!(
                (*corpse).flags,
                MF_COUNTKILL | crate::doom::info::MF_RESSURECTED,
                "info flags, no FRIEND transfered, resurrection marked"
            );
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
}

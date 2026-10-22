//! Linedef-triggered door events: `EV_DoDoor` (the per-type spawner
//! over every sector tagged to the line), `EV_DoLockedDoor` (the key
//! check in front of it), and `EV_VerticalDoor` (the use-action with
//! the vanilla plat/door `specialdata` aliasing quirk) -- bit-exact
//! with the event half of `vendor/doomgeneric/p_doors.c`.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::raw::c_int;

use super::state::{
    it_blueskull, it_bluecard, it_redcard, it_redskull, it_yellowcard, it_yellowskull,
    locked_door_message, locked_object_message, vld_blazeClose, vld_blazeOpen, vld_blazeRaise,
    vld_close, vld_close30ThenOpen, vld_normal, vld_open, vldoor_t, VDOORSPEED, VDOORWAIT,
};
use super::thinker::T_VerticalDoor;
use crate::doom::c_ffi as cffi;
use crate::doom::c_ffi::mobj_t;
use crate::doom::d_player::PlayerT;
use crate::doom::m_fixed::FRACUNIT;
use crate::doom::p_ceilng::{ceiling_t, T_MoveCeiling};
use crate::doom::p_lights::{line_t, sector_t};
use crate::doom::p_plats::{plat_t, T_PlatRaise};
use crate::doom::p_setup::{sectors, sides};
use crate::doom::p_spec::{P_FindLowestCeilingSurrounding, P_FindSectorFromLineTag};
use crate::doom::p_tick::P_AddThinker;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::z_zone::{Z_Malloc, PU_LEVSPEC};

/// Linedef-triggered event: activate a key-locked door for `thing`.
///
/// Checks whether the player associated with `thing` holds any of the keys
/// required by `line`'s special number. Displays a message and plays `sfx_oof`
/// if the required key is absent, then returns `0`. If the key check passes,
/// delegates to `EV_DoDoor`.
///
/// Returns `1` if the door was activated, `0` otherwise.
///
/// # Safety
///
/// `line` and `thing` must be valid non-null pointers for the current map.
///
/// Lock-failure messages are routed through `DEH_String`, matching the C
/// original so Dehacked patches can override them.
#[no_mangle]
pub unsafe extern "C" fn EV_DoLockedDoor(
    line: *mut line_t,
    r#type: c_int,
    thing: *mut mobj_t,
) -> c_int
{
    let Some(p) = ((*thing).player as *mut PlayerT).as_mut()
    else { return 0; };

    match (*line).special as c_int
    {
        99 | 133 =>
        {
            if p.cards[it_bluecard] == 0 && p.cards[it_blueskull] == 0
            {
                p.message = locked_object_message((*line).special as c_int);
                S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
                return 0;
            }
        }
        134 | 135 =>
        {
            if p.cards[it_redcard] == 0 && p.cards[it_redskull] == 0
            {
                p.message = locked_object_message((*line).special as c_int);
                S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
                return 0;
            }
        }
        136 | 137 if p.cards[it_yellowcard] == 0 && p.cards[it_yellowskull] == 0 =>
        {
            p.message = locked_object_message((*line).special as c_int);
            S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
            return 0;
        }
        _ => {}
    }

    EV_DoDoor(line, r#type)
}

/// Linedef-triggered event: activate doors on all sectors tagged to `line`.
///
/// For each tagged sector that does not already have an active special,
/// allocates a `vldoor_t` thinker and configures it according to `type`.
/// Blaze variants move at `VDOORSPEED * 4`.
///
/// Returns `1` if at least one door was activated, `0` otherwise.
///
/// # Safety
///
/// `line` must be a valid non-null pointer for the current map; the global
/// `sectors` array must be initialised.
#[no_mangle]
pub unsafe extern "C" fn EV_DoDoor(line: *mut line_t, r#type: c_int) -> c_int
{
    let mut secnum: c_int = -1;
    let mut rtn: c_int = 0;

    while
    {
        secnum = P_FindSectorFromLineTag(line as *mut cffi::line_t, secnum);
        secnum
    } >= 0
    {
        let sec = sectors.add(secnum as usize);
        if !(*sec).specialdata.is_null() { continue; }

        rtn = 1;
        let door = Z_Malloc(
            size_of::<vldoor_t>() as c_int,
            PU_LEVSPEC,
            std::ptr::null_mut(),
        ) as *mut vldoor_t;
        P_AddThinker(&mut (*door).thinker);
        (*sec).specialdata = door as *mut c_void;

        (*door).thinker.function.acp1 = Some(
            core::mem::transmute::<
                unsafe extern "C" fn(*mut vldoor_t),
                unsafe extern "C" fn(*mut c_void),
            >(T_VerticalDoor)
        );
        (*door).sector = sec as *mut sector_t;
        (*door).r#type = r#type;
        (*door).topwait = VDOORWAIT;
        (*door).speed = VDOORSPEED;
        (*door).line = line;

        match r#type
        {
            x if x == vld_blazeClose =>
            {
                (*door).topheight = P_FindLowestCeilingSurrounding(sec);
                (*door).topheight -= 4 * FRACUNIT;
                (*door).direction = -1;
                (*door).speed = VDOORSPEED * 4;
                S_StartSound(
                    &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Bdcls as c_int,
                );
            }
            x if x == vld_close =>
            {
                (*door).topheight = P_FindLowestCeilingSurrounding(sec);
                (*door).topheight -= 4 * FRACUNIT;
                (*door).direction = -1;
                S_StartSound(
                    &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Dorcls as c_int,
                );
            }
            x if x == vld_close30ThenOpen =>
            {
                (*door).topheight = (*sec).ceilingheight;
                (*door).direction = -1;
                S_StartSound(
                    &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Dorcls as c_int,
                );
            }
            x if x == vld_blazeRaise || x == vld_blazeOpen =>
            {
                (*door).direction = 1;
                (*door).topheight = P_FindLowestCeilingSurrounding(sec);
                (*door).topheight -= 4 * FRACUNIT;
                (*door).speed = VDOORSPEED * 4;
                if(*door).topheight != (*sec).ceilingheight
                {
                    S_StartSound(
                        &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                        Sfx::Bdopn as c_int,
                    );
                }
            }
            x if x == vld_normal || x == vld_open =>
            {
                (*door).direction = 1;
                (*door).topheight = P_FindLowestCeilingSurrounding(sec);
                (*door).topheight -= 4 * FRACUNIT;
                if(*door).topheight != (*sec).ceilingheight
                {
                    S_StartSound(
                        &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                        Sfx::Doropn as c_int,
                    );
                }
            }
            _ => {}
        }
    }
    rtn
}

/// Linedef use-action: manually open or toggle the door behind `line`.
///
/// Only the front side of a linedef can be used (`side = 0`). Checks key
/// locks first (specials 26-28, 32-34). If the sector behind the line
/// already has an active thinker, toggles its direction (open doors begin
/// closing, and vice versa). Otherwise spawns a new `vldoor_t` thinker.
///
/// # Safety
///
/// `line` and `thing` must be valid non-null pointers for the current map;
/// the global `sides` array must be initialised.
///
/// Key-locked door messages are routed through `DEH_String`, matching the C
/// original so Dehacked patches can override them.
#[no_mangle]
pub unsafe extern "C" fn EV_VerticalDoor(line: *mut line_t, thing: *mut mobj_t)
{
    let side = 0;

    // Check for locks
    let player = (*thing).player as *mut PlayerT;

    match (*line).special as c_int
    {
        26 | 32 =>
        {
            let Some(player) = player.as_mut()
            else { return; };
            if player.cards[it_bluecard] == 0 && player.cards[it_blueskull] == 0
            {
                player.message = locked_door_message((*line).special as c_int);
                S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
                return;
            }
        }
        27 | 34 =>
        {
            let Some(player) = player.as_mut()
            else { return; };
            if player.cards[it_yellowcard] == 0 && player.cards[it_yellowskull] == 0
            {
                player.message = locked_door_message((*line).special as c_int);
                S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
                return;
            }
        }
        28 | 33 =>
        {
            let Some(player) = player.as_mut()
            else { return; };
            if player.cards[it_redcard] == 0 && player.cards[it_redskull] == 0
            {
                player.message = locked_door_message((*line).special as c_int);
                S_StartSound(std::ptr::null_mut(), Sfx::Oof as c_int);
                return;
            }
        }
        _ => {}
    }

    let sec = (*sides.offset((*line).sidenum[(side ^ 1) as usize] as isize)).sector;

    if !(*sec).specialdata.is_null()
    {
        let door = (*sec).specialdata as *mut vldoor_t;
        match(*line).special as c_int
        {
            1 | 26 | 27 | 28 | 117 =>
            {
                // mbf21 (developer_spec.md:584-586, the "Fix T_VerticalDoor
                // mistake" row -- a misnomer: the fix is this reversal gate;
                // dsda p_doors.c:699-733): the identity-gated arm. dsda's
                // `>= prboom_4` observable mapped onto the single-
                // `specialdata` model: a `T_VerticalDoor` thinker gets the
                // reversal toggle ("DEMOSYNC: we only read door->direction
                // now if it really is a door"); a ceiling/crusher-class
                // thinker is dsda's occupied non-door `ceilingdata` --
                // return 0, no action; a plat/floor-class thinker is dsda's
                // NULL `ceilingdata` -- fall through to the spawner below
                // (overwriting `specialdata`, which the vanilla
                // non-repeatable path already does).
                if crate::doom::compat::queries::mbf21_vertical_door_identity()
                {
                    let t_vdoor = Some(
                        core::mem::transmute::<
                            unsafe extern "C" fn(*mut vldoor_t),
                            unsafe extern "C" fn(*mut c_void),
                        >(T_VerticalDoor)
                    );
                    if (*door).thinker.function.acp1 == t_vdoor
                    {
                        if(*door).direction == -1 { (*door).direction = 1; }
                        else
                        {
                            if(*thing).player.is_null() { return; }
                            (*door).direction = -1;
                        }
                        return;
                    }
                    let t_moveceiling = Some(
                        core::mem::transmute::<
                            unsafe extern "C" fn(*mut ceiling_t),
                            unsafe extern "C" fn(*mut c_void),
                        >(T_MoveCeiling)
                    );
                    if (*door).thinker.function.acp1 == t_moveceiling { return; }
                    // plat/floor-class occupant: fall through to the spawner.
                }
                else
                {
                    // Frozen vanilla shape (doomgeneric p_doors.c:406-427):
                    // the `direction` alias is read and written before (or
                    // without) any identity check at every tier below mbf21.
                    if(*door).direction == -1 { (*door).direction = 1; }
                    else
                    {
                        if(*thing).player.is_null() { return; }
                        let t_vdoor = Some(
                            core::mem::transmute::<
                                unsafe extern "C" fn(*mut vldoor_t),
                                unsafe extern "C" fn(*mut c_void),
                            >(T_VerticalDoor)
                        );
                        let t_plat = Some(
                            core::mem::transmute::<
                                unsafe extern "C" fn(*mut plat_t),
                                unsafe extern "C" fn(*mut c_void),
                            >(T_PlatRaise)
                        );
                        if(*door).thinker.function.acp1 == t_vdoor { (*door).direction = -1; }
                        else if (*door).thinker.function.acp1 == t_plat
                        {
                            let plat = door as *mut plat_t;
                            (*plat).wait = -1;
                        }
                        else
                        {
                            eprintln!("EV_VerticalDoor: Tried to close something that wasn't a door.");
                            (*door).direction = -1;
                        }
                    }
                    return;
                }
            }
            _ => {}
        }
    }

    // for proper sound
    match(*line).special as c_int
    {
        117 | 118 =>
        {
            S_StartSound(
                &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                Sfx::Bdopn as c_int,
            );
        }
        1 | 31 =>
        {
            S_StartSound(
                &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                Sfx::Doropn as c_int,
            );
        }
        _ =>
        {
            S_StartSound(
                &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                Sfx::Doropn as c_int,
            );
        }
    }

    // new door thinker
    let door = Z_Malloc(
        size_of::<vldoor_t>() as c_int,
        PU_LEVSPEC,
        std::ptr::null_mut(),
    ) as *mut vldoor_t;
    P_AddThinker(&mut (*door).thinker);
    (*sec).specialdata = door as *mut c_void;
    (*door).thinker.function.acp1 = Some(
        core::mem::transmute::<
            unsafe extern "C" fn(*mut vldoor_t),
            unsafe extern "C" fn(*mut c_void),
        >(T_VerticalDoor)
    );
    (*door).sector = sec as *mut sector_t;
    (*door).direction = 1;
    (*door).speed = VDOORSPEED;
    (*door).topwait = VDOORWAIT;
    (*door).line = line;

    match(*line).special as c_int
    {
        1 | 26 | 27 | 28 => { (*door).r#type = vld_normal; }
        31..=34 =>
        {
            (*door).r#type = vld_open;
            (*line).special = 0;
        }
        117 =>
        {
            (*door).r#type = vld_blazeRaise;
            (*door).speed = VDOORSPEED * 4;
        }
        118 =>
        {
            (*door).r#type = vld_blazeOpen;
            (*line).special = 0;
            (*door).speed = VDOORSPEED * 4;
        }
        _ => {}
    }

    // find the top and bottom of the movement range
    (*door).topheight = P_FindLowestCeilingSurrounding(sec);
    (*door).topheight -= 4 * FRACUNIT;
}

#[cfg(test)]
mod tests
{
    use super::*;

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};
    use crate::doom::compat::demo::clear_boom_demo_state;
    use crate::doom::p_genlin::conformance::
    {
        boot_engine_once, monster_thing, player_thing, GenFixture,
    };
    use crate::doom::p_plats::plat_t;
    use crate::doom::p_tick::thinker_t;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    /// Stamps a fabricated thinker's acp1 with a typed action fn (the
    /// spawners' transmute shape).
    unsafe fn arm_acp1<T>(thinker: *mut thinker_t, action: unsafe extern "C" fn(*mut T))
    {
        (*thinker).function.acp1 = Some(
            core::mem::transmute::<
                unsafe extern "C" fn(*mut T),
                unsafe extern "C" fn(*mut c_void),
            >(action)
        );
    }

    /// Wires the fixture's trigger line as a special-1 door line whose
    /// back side (`sidenum[1] = 0` -- the `side ^ 1` probe) faces fixture
    /// sector 0.
    unsafe fn wire_door_line(f: &mut GenFixture) -> *mut line_t
    {
        let l = f.trigger_line(1, 0);
        (*l).sidenum[1] = 0;
        (*f.side(0)).sector = f.sector(0);
        l
    }

    /// The identity-gate flip (T8a audit row 2; dsda `p_doors.c:699-733`):
    /// a ceiling/crusher-class occupant of `specialdata` is dsda's
    /// occupied non-door `ceilingdata` -- at mbf21 the reversal returns
    /// with NO action (no aliased read, no corruption, no new door).
    /// Below the tier the frozen vanilla arm reads the aliased
    /// `vldoor_t.direction` (which lands on `ceiling_t.speed`, offset 48
    /// in both structs) and tramples it to -1 -- the pre-fix behavior,
    /// byte-pinned per tier.
    #[test]
    fn mbf21_ceiling_occupant_is_left_alone_frozen_tiers_corrupt()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();

        unsafe
        {
            let mut f = GenFixture::new(0);
            let line = wire_door_line(&mut f);
            let ceiling =
                Box::leak(Box::new(std::mem::zeroed::<ceiling_t>())) as *mut ceiling_t;
            arm_acp1(&mut (*ceiling).thinker, T_MoveCeiling);

            // mbf21: no action -- the ceiling bytes stand, no door spawns.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*f.sector(0)).specialdata = ceiling as *mut c_void;
            EV_VerticalDoor(line, player_thing());
            assert_eq!((*ceiling).speed, 0, "mbf21: the ceiling thinker is untouched");
            assert_eq!(
                (*f.sector(0)).specialdata,
                ceiling as *mut c_void,
                "mbf21: no new door spawns over the ceiling"
            );

            // Frozen half: the aliased corruption write at every lower tier.
            for tier in [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf]
            {
                set_live_complevel(tier);
                clear_boom_demo_state();
                (*ceiling).speed = 0;
                (*f.sector(0)).specialdata = ceiling as *mut c_void;
                EV_VerticalDoor(line, player_thing());
                assert_eq!(
                    (*ceiling).speed, -1,
                    "{tier:?}: the aliased corruption write"
                );
                assert_eq!(
                    (*f.sector(0)).specialdata,
                    ceiling as *mut c_void,
                    "{tier:?}: the frozen arm still spawns no door"
                );
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The plat-class mapping (the audit's structural decision (b)): a
    /// `T_PlatRaise` occupant is dsda's NULL `ceilingdata` (the plat lives
    /// in `floordata` there) -- at mbf21 the reversal falls through and a
    /// fresh door spawns over `specialdata`, the plat untouched; below the
    /// tier the frozen arm flips `plat.wait` to -1 and spawns nothing.
    #[test]
    fn mbf21_plat_occupant_falls_through_to_the_spawner()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();

        unsafe
        {
            let mut f = GenFixture::new(0);
            let line = wire_door_line(&mut f);
            let plat = Box::leak(Box::new(std::mem::zeroed::<plat_t>())) as *mut plat_t;
            arm_acp1(&mut (*plat).thinker, T_PlatRaise);
            (*plat).wait = 3;

            // mbf21: the fall-through -- a fresh vldoor_t takes the slot.
            set_live_complevel(Complevel::Mbf21);
            clear_boom_demo_state();
            (*f.sector(0)).specialdata = plat as *mut c_void;
            EV_VerticalDoor(line, player_thing());
            let new_door = (*f.sector(0)).specialdata as *mut vldoor_t;
            assert_ne!(
                new_door,
                plat as *mut vldoor_t,
                "mbf21: a fresh door spawned"
            );
            assert_eq!((*new_door).direction, 1, "mbf21: the fresh door opens");
            assert_eq!((*plat).wait, 3, "mbf21: the plat is untouched");

            // Vanilla pin: the frozen wait flip, no new door.
            set_live_complevel(Complevel::Vanilla);
            clear_boom_demo_state();
            (*f.sector(0)).specialdata = plat as *mut c_void;
            EV_VerticalDoor(line, player_thing());
            assert_eq!((*plat).wait, -1, "vanilla: the plat.wait flip");
            assert_eq!(
                (*f.sector(0)).specialdata,
                plat as *mut c_void,
                "vanilla: no new door"
            );
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }

    /// The identity pass-through: a real `T_VerticalDoor` occupant keeps
    /// the reversal toggle at mbf21 exactly like the frozen arm -- a
    /// closing door is reopened by anyone (a monster included), an
    /// opening/waiting door is closed by a player, and a monster pressing
    /// a moving door takes the no-action return WITHOUT the plat-class
    /// fall-through spawning a second door. Same inputs pinned at Vanilla
    /// through the frozen arm.
    #[test]
    fn mbf21_real_door_reversal_matches_the_frozen_arm()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        boot_engine_once();

        unsafe
        {
            for tier in [Complevel::Mbf21, Complevel::Vanilla]
            {
                set_live_complevel(tier);
                clear_boom_demo_state();

                let mut f = GenFixture::new(0);
                let line = wire_door_line(&mut f);
                let door = Box::leak(Box::new(std::mem::zeroed::<vldoor_t>())) as *mut vldoor_t;
                arm_acp1(&mut (*door).thinker, T_VerticalDoor);
                (*f.sector(0)).specialdata = door as *mut c_void;

                // Closing door + monster: reopens.
                (*door).direction = -1;
                EV_VerticalDoor(line, monster_thing());
                assert_eq!((*door).direction, 1, "{tier:?}: monster reopens");

                // Moving/open door + monster: no action, no spawn.
                (*door).direction = 1;
                EV_VerticalDoor(line, monster_thing());
                assert_eq!((*door).direction, 1, "{tier:?}: monster leaves it");
                assert_eq!(
                    (*f.sector(0)).specialdata,
                    door as *mut c_void,
                    "{tier:?}: no second door spawns"
                );

                // Open door + player: starts closing.
                (*door).direction = 0;
                EV_VerticalDoor(line, player_thing());
                assert_eq!((*door).direction, -1, "{tier:?}: player closes");
            }
        }

        set_live_complevel(Complevel::Vanilla);
        clear_boom_demo_state();
    }
}

//! The door thinker: `T_VerticalDoor`, the per-tic updater that drives
//! a `vldoor_t` through `T_MovePlane` on its sector's ceiling, runs
//! the direction / countdown machine, and removes finished doors --
//! bit-exact with the `T_VerticalDoor` half of
//! `vendor/doomgeneric/p_doors.c`. The `BoomDoorLight` capability
//! branches (double-closing-sound removal + tagged-sector light
//! toggling, `boom p_doors.c:143, 172-191, 251-273`) gate off the
//! vanilla arms at the Boom tier.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::raw::c_int;

use super::state::{
    result_crushed, result_pastdest, vld_blazeClose, vld_blazeOpen, vld_blazeRaise, vld_close,
    vld_close30ThenOpen, vld_genBlazeCdO, vld_genBlazeClose, vld_genBlazeOpen, vld_genBlazeRaise,
    vld_genCdO, vld_genClose, vld_genOpen, vld_genRaise, vld_normal, vld_open, vld_raiseIn5Mins,
    vldoor_t,
};
use crate::doom::compat::queries::door_light;
use crate::doom::i_timer::TICRATE;
use crate::doom::p_floor::T_MovePlane;
use crate::doom::p_lights::{EV_LightTurnOn, EV_TurnTagLightsOff};
use crate::doom::p_tick::P_RemoveThinker;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;

/// `GenLockedBase` (`boom p_spec.h:91`): manual-door generalized specials
/// sit above this bound; `(special & 6) == 6` marks the locked-door ones.
const GEN_LOCKED_BASE: c_int = 0x3800;

/// Whether `special` is on jff's manual-door list whose tagged sectors
/// toggle lights with the door (boom p_doors.c:178-190, 258-270).
fn door_light_special(special: c_int) -> bool
{
    matches!(special, 1 | 31 | 26 | 27 | 28 | 32 | 33 | 34 | 117 | 118)
}

/// The `BoomDoorLight` tail of a completed door move: drive the tagged
/// sectors' lights through the trigger line (boom p_doors.c:172-191 /
/// 251-273). `turn_on` picks `EV_LightTurnOn(line, 0)` vs
/// `EV_TurnTagLightsOff(line)`.
///
/// # Safety
///
/// `door` must be a valid door thinker with a valid (or null) `line`.
unsafe fn boom_door_light(door: *mut vldoor_t, turn_on: bool)
{
    let line = (*door).line;
    if line.is_null() { return; }
    if (*line).tag == 0 { return; }
    let special = (*line).special as c_int;
    // Both Boom arms (the generalized-locked check and jff's manual-door
    // list) drive the same light call -- the C switch/default split only
    // decides WHICH specials participate, so the port merges the arms.
    if (special > GEN_LOCKED_BASE && (special & 6) == 6) || door_light_special(special)
    {
        if turn_on { EV_LightTurnOn(line, 0); }
        else { EV_TurnTagLightsOff(line); }
    }
}

/// Per-tic update for a vertical door.
///
/// Dispatches on `door->direction`:
/// - `0` (waiting): counts down `topcountdown`, then starts closing or re-opening.
/// - `2` (initial wait): counts down `topcountdown`, then transitions to open.
/// - `-1` (moving down): calls `T_MovePlane`; handles crush, fully-closed, and
///   the `vld_close30ThenOpen` re-open delay.
/// - `1` (moving up): calls `T_MovePlane`; parks at top or removes thinker when done.
///
/// # Safety
///
/// `door` must be a valid, aligned, non-null pointer to a `vldoor_t` whose
/// `sector` pointer is also valid for the current map. Called exclusively by
/// the thinker dispatcher from `P_RunThinkers`.
#[no_mangle]
pub unsafe extern "C" fn T_VerticalDoor(door: *mut vldoor_t)
{
    let res: c_int;

    match(*door).direction
    {
        0 =>
        {
            // WAITING
            (*door).topcountdown -= 1;
            if(*door).topcountdown == 0
            {
                match(*door).r#type
                {
                    x if x == vld_blazeRaise || x == vld_genBlazeRaise =>
                    {
                        (*door).direction = -1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Bdcls as c_int,
                        );
                    }
                    x if x == vld_normal || x == vld_genRaise =>
                    {
                        (*door).direction = -1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Dorcls as c_int,
                        );
                    }
                    // The generalized close-then-open re-opens after the
                    // spawner's own delay, not close30ThenOpen's 30s
                    // (boom p_doors.c:161-165).
                    x if x == vld_genCdO =>
                    {
                        (*door).direction = 1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Doropn as c_int,
                        );
                    }
                    x if x == vld_genBlazeCdO =>
                    {
                        (*door).direction = 1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Bdopn as c_int,
                        );
                    }
                    x if x == vld_close30ThenOpen =>
                    {
                        (*door).direction = 1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Doropn as c_int,
                        );
                    }
                    _ => {}
                }
            }
        }
        2 =>
        {
            // INITIAL WAIT
            (*door).topcountdown -= 1;
            if(*door).topcountdown == 0
            {
                match(*door).r#type
                {
                    x if x == vld_raiseIn5Mins =>
                    {
                        (*door).direction = 1;
                        (*door).r#type = vld_normal;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Doropn as c_int,
                        );
                    }
                    _ => {}
                }
            }
        }
        -1 =>
        {
            // DOWN
            res = T_MovePlane(
                (*door).sector,
                (*door).speed,
                (*(*door).sector).floorheight,
                0,
                1,
                -1,
            );
            if res == result_pastdest
            {
                match(*door).r#type
                {
                    x if x == vld_blazeRaise || x == vld_blazeClose || x == vld_genBlazeRaise || x == vld_genBlazeClose =>
                    {
                        (*(*door).sector).specialdata = std::ptr::null_mut();
                        P_RemoveThinker(&mut (*door).thinker);
                        // killough 4/15/98: remove double-closing sound of
                        // blazing doors (boom p_doors.c:143): the vanilla
                        // sound is the compatibility arm.
                        if !door_light()
                        {
                            S_StartSound(
                                &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                                Sfx::Bdcls as c_int,
                            );
                        }
                    }
                    x if x == vld_normal || x == vld_close || x == vld_genRaise || x == vld_genClose =>
                    {
                        (*(*door).sector).specialdata = std::ptr::null_mut();
                        P_RemoveThinker(&mut (*door).thinker);
                    }
                    x if x == vld_close30ThenOpen =>
                    {
                        (*door).direction = 0;
                        (*door).topcountdown = TICRATE * 30;
                    }
                    // The generalized close-then-open pair waits the
                    // spawner's delay (boom p_doors.c:161-165).
                    x if x == vld_genCdO || x == vld_genBlazeCdO =>
                    {
                        (*door).direction = 0;
                        (*door).topcountdown = (*door).topwait;
                    }
                    _ => {}
                }
                // jff 1/31/98: turn lighting off in tagged sectors of
                // manual doors (boom p_doors.c:172-191).
                if door_light() { boom_door_light(door, false); }
            }
            else if res == result_crushed
            {
                match (*door).r#type
                {
                    // The close-and-stay pair does not bounce on an
                    // obstruction (boom p_doors.c:194-200).
                    x if x == vld_blazeClose || x == vld_close || x == vld_genClose || x == vld_genBlazeClose =>
                    {
                        /* DO NOT GO BACK UP! */
                    }
                    _ =>
                    {
                        (*door).direction = 1;
                        S_StartSound(
                            &(*(*door).sector).soundorg as *const [u8; 40] as *mut c_void,
                            Sfx::Doropn as c_int,
                        );
                    }
                }
            }
        }
        1 =>
        {
            // UP
            res = T_MovePlane((*door).sector, (*door).speed, (*door).topheight, 0, 1, 1);
            if res == result_pastdest
            {
                match(*door).r#type
                {
                    x if x == vld_blazeRaise || x == vld_normal || x == vld_genRaise || x == vld_genBlazeRaise =>
                    {
                        (*door).direction = 0;
                        (*door).topcountdown = (*door).topwait;
                    }
                    x if x == vld_close30ThenOpen || x == vld_blazeOpen || x == vld_open || x == vld_genBlazeOpen || x == vld_genOpen || x == vld_genCdO || x == vld_genBlazeCdO =>
                    {
                        (*(*door).sector).specialdata = std::ptr::null_mut();
                        P_RemoveThinker(&mut (*door).thinker);
                    }
                    _ => {}
                }
                // jff 1/31/98: turn lighting on in tagged sectors of
                // manual doors (boom p_doors.c:251-273).
                if door_light() { boom_door_light(door, true); }
            }
        }
        _ => {}
    }
}

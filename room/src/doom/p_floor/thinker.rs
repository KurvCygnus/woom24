//! The floor thinker: `T_MoveFloor`, the per-tic updater that drives
//! a `floormove_t` through `T_MovePlane`, plays the movement sound on
//! the shared cadence, and applies texture/special changes on
//! arrival -- bit-exact with the `T_MoveFloor` half of
//! `vendor/doomgeneric/p_floor.c`.

#![allow(non_snake_case)]

use std::ffi::{c_int, c_void};

use super::mover::T_MovePlane;
use super::state::{
    floor_donutRaise, floor_genFloorChg, floor_genFloorChg0, floor_genFloorChgT,
    floor_lowerAndChange, floormove_t, result_pastdest,
};
use super::stairlock;
use crate::doom::p_tick::{leveltime, thinker_t, P_RemoveThinker};
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;

/// Per-tic update for a moving floor.
///
/// Calls `T_MovePlane` every tic and plays `sfx_stnmov` every 8 tics. When the
/// floor reaches `floordestheight` (`result_pastdest`), it applies any pending
/// texture/special changes, removes the thinker, and plays `sfx_pstop`.
///
/// # Safety
///
/// `floor` must be a valid, aligned, non-null pointer to a `floormove_t`
/// whose embedded `sector` pointer is also valid for the current map.
/// Called exclusively by the thinker dispatcher from `P_RunThinkers`.
#[no_mangle]
pub unsafe extern "C" fn T_MoveFloor(floor: *mut floormove_t)
{
    {
        let sec = (*floor).sector;
        let sec_index = (sec as usize - crate::doom::p_setup::sectors as usize)
            / std::mem::size_of::<crate::doom::c_ffi::sector_t>();
        if sec_index == 89
            && leveltime >= 795
            && leveltime <= 810
        {
            eprintln!(
                "FLOOR89 g={} dir={} speed={} dest={} cur={}",
                leveltime,
                (*floor).direction,
                (*floor).speed,
                (*floor).floordestheight,
                (*sec).floorheight
            );
        }
    }
    let res = T_MovePlane(
        (*floor).sector,
        (*floor).speed,
        (*floor).floordestheight,
        (*floor).crush,
        0,
        (*floor).direction,
    );

    if(leveltime & 7) == 0
    {
        S_StartSound(
            &(*(*floor).sector).soundorg as *const [u8; 40] as *mut c_void,
            Sfx::Stnmov as c_int,
        );
    }

    if res == result_pastdest
    {
        (*(*floor).sector).specialdata = std::ptr::null_mut();

        // jff's generalized completion arms (boom p_floor.c:245-287):
        // the C lists ChgT/Chg0 (special + texture) and Chg (texture) in
        // BOTH the up and down switches with identical bodies, so the
        // port folds them into one transfer decision; donutRaise is the
        // up-only vanilla arm and lowerAndChange the down-only one. The
        // C's `sec->oldspecial = floor->oldspecial` transfer (:257/:280)
        // is a dead store in this tree -- the reader is Boom's
        // generalized SECTOR-type decoder (boomref §6), which this port
        // does not carry (the F3-B item is the LINE specials), so the
        // `floormove_t.oldspecial` field itself is not modeled.
        let t = (*floor).r#type;
        let transfer_special = (t == floor_donutRaise && (*floor).direction == 1)
            || (t == floor_lowerAndChange && (*floor).direction == -1)
            || t == floor_genFloorChgT
            || t == floor_genFloorChg0;
        let transfer_texture = transfer_special || t == floor_genFloorChg;
        if transfer_special
        {
            (*(*floor).sector).special = (*floor).newspecial as i16;
            (*(*floor).sector).floorpic = (*floor).texture;
        }
        else if transfer_texture
        {
            (*(*floor).sector).floorpic = (*floor).texture;
        }
        P_RemoveThinker(&mut (*floor).thinker as *mut thinker_t);

        // jff 2/26/98 (boom p_floor.c:796-818): the stair retrigger
        // lockout -- a generalized stair step promotes its lock and, when
        // the whole chain is done, releases it. Only generalized stairs
        // ever hold locks in this tree (the side-car starts empty), so
        // the lookup is a no-op for every vanilla mover. Runs before the
        // stop sound, the C's completion order.
        let sector_index = ((*floor).sector as *mut crate::doom::c_ffi::sector_t)
            .offset_from(crate::doom::p_setup::sectors) as usize;
        stairlock::release_on_completion(sector_index);

        S_StartSound(
            &(*(*floor).sector).soundorg as *const [u8; 40] as *mut c_void,
            Sfx::Pstop as c_int,
        );
    }
}

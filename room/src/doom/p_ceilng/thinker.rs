//! The ceiling thinker: `T_MoveCeiling`, the per-tic updater that
//! drives a `ceiling_t` through `T_MovePlane`, plays the movement
//! sound on the shared cadence (silent for `silentCrushAndRaise` and
//! the generalized silent crusher), and reacts to arrival/crush
//! results with C's direction-gated matrix.

#![allow(non_snake_case)]

use std::ffi::{c_int, c_void};

use super::events::P_RemoveActiveCeiling;
use super::state::{
    ceiling_t, crushAndRaise, fastCrushAndRaise, genCeiling, genCeilingChg, genCeilingChg0,
    genCeilingChgT, genCrusher, genSilentCrusher, lowerAndCrush, lowerToFloor, raiseToHighest,
    CEILSPEED, result_crushed, result_pastdest, silentCrushAndRaise,
};
use crate::doom::p_floor::T_MovePlane;
use crate::doom::p_tick::leveltime;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;

/// Per-tic update for a moving ceiling thinker.
///
/// Calls `T_MovePlane` with the target height selected by
/// `ceiling->direction`, then reacts to the result:
///
/// - **`direction == 0`**: stasis, no movement and no result handling.
/// - **`direction == 1`** (up): target `topheight`, never crushing.
/// - **`direction == -1`** (down): target `bottomheight` with the crusher
///   flag; obstacle handling and the `CEILSPEED / 8` slowdown apply only to
///   this stroke.
///
/// Arrival handling follows C's per-direction fall-through matrix: plain
/// movers are removed, `genCeilingChg*` applies its texture/special change
/// before removal, and the crushers reverse direction (with the
/// `silentCrushAndRaise` stop sound and speed restore where C has it).
///
/// Every 8 tics, a movement sound (`sfx_stnmov`) is played at the sector's
/// sound origin, except for `silentCrushAndRaise` and `genSilentCrusher`,
/// which suppress it.
///
/// Corresponds to `T_MoveCeiling` in `p_ceilng.c` and the generalized
/// crusher arms in Boom's `p_ceilng.c`.
///
/// # Safety
///
/// `ceiling` must be a valid, non-null pointer to a `ceiling_t` that is
/// currently linked in the thinker list and whose `sector` pointer is valid.
#[no_mangle]
pub unsafe extern "C" fn T_MoveCeiling(ceiling: *mut ceiling_t)
{
    let direction = (*ceiling).direction;

    // C's switch(direction): any value other than the two live
    // directions leaves the ceiling parked in stasis.
    if direction != 1 && direction != -1 { return; }

    // The up stroke never crushes (C passes false); only the down
    // stroke carries the crusher flag into T_MovePlane.
    let res = if direction == 1
    {
        T_MovePlane(
            (*ceiling).sector,
            (*ceiling).speed,
            (*ceiling).topheight,
            0,
            1,
            direction,
        )
    }
    else
    {
        T_MovePlane(
            (*ceiling).sector,
            (*ceiling).speed,
            (*ceiling).bottomheight,
            (*ceiling).crush,
            1,
            direction,
        )
    };

    if(leveltime & 7) == 0
    {
        match (*ceiling).r#type
        {
            x if x == silentCrushAndRaise || x == genSilentCrusher => {}
            _ =>
            {
                S_StartSound(
                    &(*(*ceiling).sector).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Stnmov as c_int,
                );
            }
        }
    }

    if res == result_pastdest
    {
        if direction == 1
        {
            // C's case 1 (up): arrival handlers.
            match (*ceiling).r#type
            {
                x if x == raiseToHighest || x == genCeiling =>
                {
                    P_RemoveActiveCeiling(ceiling);
                }
                x if x == genCeilingChgT || x == genCeilingChg0 =>
                {
                    // The C's `sec->oldspecial = ceiling->oldspecial`
                    // transfer is a dead store in this tree -- its reader
                    // is Boom's generalized SECTOR-type decoder, not
                    // ported; the field is not modeled for that reason.
                    (*(*ceiling).sector).special = (*ceiling).newspecial as i16;
                    (*(*ceiling).sector).ceilingpic = (*ceiling).texture;
                    P_RemoveActiveCeiling(ceiling);
                }
                x if x == genCeilingChg =>
                {
                    (*(*ceiling).sector).ceilingpic = (*ceiling).texture;
                    P_RemoveActiveCeiling(ceiling);
                }
                x if x == silentCrushAndRaise =>
                {
                    // C falls through to the crusher reversal below.
                    S_StartSound(
                        &(*(*ceiling).sector).soundorg as *const [u8; 40] as *mut c_void,
                        Sfx::Pstop as c_int,
                    );
                    (*ceiling).direction = -1;
                }
                x if x == genSilentCrusher || x == genCrusher || x == fastCrushAndRaise || x == crushAndRaise =>
                {
                    (*ceiling).direction = -1;
                }
                _ => {}
            }
        }
        else
        {
            // C's case -1 (down): arrival handlers.
            match (*ceiling).r#type
            {
                x if x == genSilentCrusher || x == genCrusher =>
                {
                    // Bottom of stroke: restore the spawner speed and go
                    // back up (boom p_ceilng.c:164-170).
                    if (*ceiling).oldspeed < CEILSPEED * 3 { (*ceiling).speed = (*ceiling).oldspeed; }
                    (*ceiling).direction = 1;
                }
                x if x == silentCrushAndRaise =>
                {
                    // C: pstop, then speed = CEILSPEED, then direction = 1.
                    S_StartSound(
                        &(*(*ceiling).sector).soundorg as *const [u8; 40] as *mut c_void,
                        Sfx::Pstop as c_int,
                    );
                    (*ceiling).speed = CEILSPEED;
                    (*ceiling).direction = 1;
                }
                x if x == crushAndRaise =>
                {
                    (*ceiling).speed = CEILSPEED;
                    (*ceiling).direction = 1;
                }
                x if x == fastCrushAndRaise => { (*ceiling).direction = 1; }
                x if x == genCeilingChgT || x == genCeilingChg0 =>
                {
                    (*(*ceiling).sector).special = (*ceiling).newspecial as i16;
                    (*(*ceiling).sector).ceilingpic = (*ceiling).texture;
                    P_RemoveActiveCeiling(ceiling);
                }
                x if x == genCeilingChg =>
                {
                    (*(*ceiling).sector).ceilingpic = (*ceiling).texture;
                    P_RemoveActiveCeiling(ceiling);
                }
                x if x == lowerAndCrush || x == lowerToFloor || x == genCeiling =>
                {
                    P_RemoveActiveCeiling(ceiling);
                }
                _ => {}
            }
        }
    }
    else if res == result_crushed
    {
        // C only handles obstacles on the down stroke.
        if direction != -1 { return; }
        match (*ceiling).r#type
        {
            x if x == silentCrushAndRaise || x == crushAndRaise || x == lowerAndCrush =>
            {
                (*ceiling).speed = CEILSPEED / 8;
            }
            // The generalized crushers' slow-down is gated on the
            // spawner speed (boom p_ceilng.c:213-219).
            x if (x == genCrusher || x == genSilentCrusher) && (*ceiling).oldspeed < CEILSPEED * 3 =>
            {
                (*ceiling).speed = CEILSPEED / 8;
            }
            _ => {}
        }
    }
}

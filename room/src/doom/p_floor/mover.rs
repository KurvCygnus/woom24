//! The shared plane-movement primitive: `T_MovePlane`, the per-tic
//! height mover used by the floor, ceiling, platform, and door
//! subsystems -- bit-exact with the `T_MovePlane` half of
//! `vendor/doomgeneric/p_floor.c`. The overshoot/landing decision
//! routes through [`dtmc::step_toward`]; every `P_ChangeSector`
//! call/restore pair stays at this call site in the original order.
//! The `BoomFloorClamp` capability branches (plane clamps + the
//! restore-always crushed shape, `boom p_floor.c:85-157`) gate the
//! vanilla arms at the Boom tier; the `P_CheckSector` swap inside
//! Boom's arms is the deferred msecnode window (compat::queries::
//! sector_check, F2-M3-T3 report).

#![allow(non_snake_case)]

use std::ffi::c_int;

use super::dtmc;
use super::state::{result_crushed, result_ok, result_pastdest};
use crate::doom::c_ffi as cffi;
use crate::doom::compat::queries::{floor_clamp, floor_periphery_check};
use crate::doom::m_fixed::fixed_t;
use crate::doom::p_lights::sector_t;
use crate::doom::p_map::{check_sector, P_ChangeSector};

/// Move a plane (floor or ceiling) one step toward `dest` and check for crushing.
///
/// Shared by the floor, ceiling, platform, and door subsystems.
///
/// `floorOrCeiling`: `0` = floor, `1` = ceiling.
/// `direction`: `1` = up, `-1` = down.
/// `crush`: non-zero enables crushing things caught by the moving plane.
///
/// Returns one of:
/// - `result_ok` — moved without incident.
/// - `result_crushed` — a thing was crushed; the plane may have been reversed.
/// - `result_pastdest` — the plane reached `dest` this tic.
#[no_mangle]
pub extern "C" fn T_MovePlane(
    sector: *mut sector_t,
    speed: fixed_t,
    dest: fixed_t,
    crush: c_int,
    floorOrCeiling: c_int,
    direction: c_int,
) -> c_int
{
    unsafe
    {
        let sec = &mut *sector;
        match floorOrCeiling
        {
            0 =>
            {
                // FLOOR
                match direction
                {
                    -1 =>
                    {
                        // DOWN
                        let (new_height, reached) = dtmc::step_toward(sec.floorheight, speed, dest, -1);
                        if reached
                        {
                            let lastpos = sec.floorheight;
                            sec.floorheight = new_height;
                            let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            if flag != 0
                            {
                                sec.floorheight = lastpos;
                                unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            }
                            return result_pastdest;
                        }
                        let lastpos = sec.floorheight;
                        sec.floorheight = new_height;
                        let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                        if flag != 0 && !floor_clamp()
                        {
                            // Vanilla: a thing under the plane stops the
                            // lowering (restore + report crushed). Boom:
                            // the plane keeps descending through the
                            // things (flag ignored, boom p_floor.c:93-102).
                            sec.floorheight = lastpos;
                            unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            return result_crushed;
                        }
                    }
                    1 =>
                    {
                        // UP
                        // jff 02/04/98: keep the floor from moving through
                        // the ceiling (boom p_floor.c:106-109); vanilla
                        // heads straight for `dest`.
                        let destheight = if floor_clamp() && dest > sec.ceilingheight
                        {
                            sec.ceilingheight
                        }
                        else
                        {
                            dest
                        };
                        let (new_height, reached) = dtmc::step_toward(sec.floorheight, speed, destheight, 1);
                        if reached
                        {
                            let lastpos = sec.floorheight;
                            sec.floorheight = new_height;
                            let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            if flag != 0
                            {
                                sec.floorheight = lastpos;
                                unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            }
                            return result_pastdest;
                        }
                        let lastpos = sec.floorheight;
                        sec.floorheight = new_height;
                        let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                        if flag != 0
                        {
                            if !floor_clamp()
                            {
                                // Vanilla bug: the height stays at the moved
                                // position when crushing (the early return).
                                if crush != 0 { return result_crushed; }
                            }
                            sec.floorheight = lastpos;
                            unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            return result_crushed;
                        }
                    }
                    _ => {}
                }
            }
            1 =>
            {
                // CEILING
                match direction
                {
                    -1 =>
                    {
                        // DOWN
                        // jff 02/04/98: keep the ceiling from moving through
                        // the floor (boom p_floor.c:150-153); vanilla heads
                        // straight for `dest`.
                        let destheight = if floor_clamp() && dest < sec.floorheight
                        {
                            sec.floorheight
                        }
                        else
                        {
                            dest
                        };
                        let (new_height, reached) = dtmc::step_toward(sec.ceilingheight, speed, destheight, -1);
                        if reached
                        {
                            let lastpos = sec.ceilingheight;
                            sec.ceilingheight = new_height;
                            let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            if flag != 0
                            {
                                sec.ceilingheight = lastpos;
                                unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            }
                            return result_pastdest;
                        }
                        let lastpos = sec.ceilingheight;
                        sec.ceilingheight = new_height;
                        let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                        if flag != 0
                        {
                            if crush != 0 { return result_crushed; }
                            sec.ceilingheight = lastpos;
                            unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            return result_crushed;
                        }
                    }
                    1 =>
                    {
                        // UP
                        let (new_height, reached) = dtmc::step_toward(sec.ceilingheight, speed, dest, 1);
                        if reached
                        {
                            let lastpos = sec.ceilingheight;
                            sec.ceilingheight = new_height;
                            let flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            if flag != 0
                            {
                                sec.ceilingheight = lastpos;
                                unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                            }
                            return result_pastdest;
                        }
                        let _lastpos = sec.ceilingheight;
                        sec.ceilingheight = new_height;
                        let _flag = unsafe { sector_impact(sector as *mut cffi::sector_t, crush) };
                        // The original C code has #if 0 here, so no crush check.
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        result_ok
    }
}


/// The `T_MovePlane` impact step, dispatched exactly as the references
/// dispatch it (`boom p_floor.c:98-162` / dsda the same): the vanilla
/// tier and every `comp[comp_floors]`-carrying arm take the blockmap
/// sweep (`P_ChangeSector`), the Boom+ tiers with the comp bit clear
/// take the periphery scan (`P_CheckSector`; the stateless membership
/// stand-in in `p_map::sector::check_sector` -- the msecnode list is
/// the deferred `Feature::BoomSectorCheck` window).
///
/// # Safety
/// `sector` must point at a live sector of the loaded map.
unsafe fn sector_impact(sector: *mut cffi::sector_t, crush: c_int) -> c_int
{
    if floor_periphery_check()
    {
        check_sector(sector, crush)
    }
    else
    {
        P_ChangeSector(sector, crush)
    }
}

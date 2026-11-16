//! Linedef-triggered plat events and the active-plat table
//! maintenance: `EV_DoPlat` (the per-type spawner whose perpetualRaise
//! arm draws one `P_Random` byte), `EV_StopPlat`, `P_ActivateInStasis`,
//! and the `P_AddActivePlat` / `P_RemoveActivePlat` table operations --
//! bit-exact with the event half of `vendor/doomgeneric/p_plats.c`.

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_int, c_void};

use super::state::{
    blazeDWUS, down, downWaitUpStay, in_stasis, perpetualRaise, plat_t,
    raiseAndChange, raiseToNearestAndChange, up, PLATSPEED, PLATWAIT,
};
use super::thinker::T_PlatRaise;
use crate::doom::c_ffi as cffi;
use crate::doom::i_timer::TICRATE;
use crate::doom::m_fixed::FRACUNIT;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_lights::{line_t, sector_t};
use crate::doom::p_setup::{sectors, sides};
use crate::doom::p_spec::{
    P_FindHighestFloorSurrounding, P_FindLowestFloorSurrounding, P_FindNextHighestFloor,
    P_FindSectorFromLineTag,
};
use crate::doom::p_tick::{P_AddThinker, P_RemoveThinker};
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::z_zone::{Z_Malloc, PU_LEVSPEC};
use crate::i_error;

/// Activate a platform mover on every sector whose tag matches `line->tag`.
///
/// For `perpetualRaise`, first reactivates any in-stasis platforms with the
/// same tag via [`P_ActivateInStasis`].
///
/// For each eligible sector (no existing special data):
/// 1. Allocates and links a new `plat_t` thinker.
/// 2. Initialises its parameters (speed, height targets, wait time, initial
///    status) based on `plattype`.
/// 3. Registers it in [`activeplats`].
///
/// The `amount` parameter is only used by `raiseAndChange` to set the target
/// height to `floorheight + amount * FRACUNIT`.
///
/// Returns `1` if at least one platform was activated, `0` otherwise.
///
/// Corresponds to `EV_DoPlat` in `p_plats.c`.
///
/// # Safety
///
/// `line` must be a valid, non-null pointer.  The global `sectors` and `sides`
/// arrays must be initialised for the current level.
#[no_mangle]
pub unsafe extern "C" fn EV_DoPlat(line: *mut line_t, plattype: c_int, amount: c_int) -> c_int
{
    let mut secnum: c_int = -1;
    let mut rtn: c_int = 0;

    match plattype
    {
        x if x == perpetualRaise => { P_ActivateInStasis((*line).tag as c_int); }
        _ => {}
    }

    while
    {
        secnum = P_FindSectorFromLineTag(line as *mut cffi::line_t, secnum);
        secnum
    } >= 0
    {
        let sec = sectors.add(secnum as usize);

        if !(*sec).specialdata.is_null() { continue; }

        rtn = 1;
        let plat = Z_Malloc(
            std::mem::size_of::<plat_t>() as c_int,
            PU_LEVSPEC,
            std::ptr::null_mut(),
        ) as *mut plat_t;
        P_AddThinker(&mut (*plat).thinker);

        (*plat).r#type = plattype;
        (*plat).sector = sec as *mut sector_t;
        (*plat).sector.as_mut().unwrap().specialdata = plat as *mut c_void;
        (*plat).thinker.function.acp1 = Some(core::mem::transmute::<
            unsafe extern "C" fn(*mut plat_t),
            unsafe extern "C" fn(*mut c_void),
        >(T_PlatRaise));
        (*plat).crush = 0;
        (*plat).tag = (*line).tag as c_int;

        match plattype
        {
            x if x == raiseToNearestAndChange =>
            {
                (*plat).speed = PLATSPEED / 2;
                let sidenum = (*line).sidenum[0] as isize;
                (*sec).floorpic = (*sides.offset(sidenum)).sector.as_mut().unwrap().floorpic;
                (*plat).high = P_FindNextHighestFloor(sec, (*sec).floorheight);
                (*plat).wait = 0;
                (*plat).status = up;
                (*sec).special = 0;
                S_StartSound(
                    &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Stnmov as c_int,
                );
            }
            x if x == raiseAndChange =>
            {
                (*plat).speed = PLATSPEED / 2;
                let sidenum = (*line).sidenum[0] as isize;
                (*sec).floorpic = (*sides.offset(sidenum)).sector.as_mut().unwrap().floorpic;
                (*plat).high = (*sec).floorheight + amount * FRACUNIT;
                (*plat).wait = 0;
                (*plat).status = up;
                S_StartSound(
                    &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Stnmov as c_int,
                );
            }
            x if x == downWaitUpStay =>
            {
                (*plat).speed = PLATSPEED * 4;
                (*plat).low = P_FindLowestFloorSurrounding(sec);
                if(*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
                (*plat).high = (*sec).floorheight;
                (*plat).wait = TICRATE * PLATWAIT;
                (*plat).status = down;
                S_StartSound(
                    &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Pstart as c_int,
                );
            }
            x if x == blazeDWUS =>
            {
                (*plat).speed = PLATSPEED * 8;
                (*plat).low = P_FindLowestFloorSurrounding(sec);
                if(*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
                (*plat).high = (*sec).floorheight;
                (*plat).wait = TICRATE * PLATWAIT;
                (*plat).status = down;
                S_StartSound(
                    &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Pstart as c_int,
                );
            }
            x if x == perpetualRaise =>
            {
                (*plat).speed = PLATSPEED;
                (*plat).low = P_FindLowestFloorSurrounding(sec);
                if(*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
                (*plat).high = P_FindHighestFloorSurrounding(sec);
                if(*plat).high < (*sec).floorheight { (*plat).high = (*sec).floorheight; }
                (*plat).wait = TICRATE * PLATWAIT;
                (*plat).status = P_Random_class(PrClass::Plats) & 1;
                S_StartSound(
                    &(*sec).soundorg as *const [u8; 40] as *mut c_void,
                    Sfx::Pstart as c_int,
                );
            }
            _ => {}
        }
        P_AddActivePlat(plat);
    }
    rtn
}

/// Restart all in-stasis platforms whose tag equals `tag`.
///
/// Restores `status` from `oldstatus` and reinstates `T_PlatRaise` as the
/// thinker callback.  Called by [`EV_DoPlat`] for the `perpetualRaise` type.
/// The scan bound follows the live table (the grown heap table at Boom).
///
/// Corresponds to `P_ActivateInStasis` in `p_plats.c`.
#[no_mangle]
pub extern "C" fn P_ActivateInStasis(tag: c_int)
{
    unsafe
    {
        for i in 0..super::state::activeplats_extent()
        {
            let p = super::state::activeplats_at(i);
            if !p.is_null() && (*p).tag == tag && (*p).status == in_stasis
            {
                (*p).status = (*p).oldstatus;
                (*p).thinker.function.acp1 = Some(core::mem::transmute::<
                    unsafe extern "C" fn(*mut plat_t),
                    unsafe extern "C" fn(*mut c_void),
                >(T_PlatRaise));
            }
        }
    }
}

/// Suspend all active platforms whose tag matches `line->tag`.
///
/// Saves `status` to `oldstatus`, sets `status` to `in_stasis`, and sets the
/// thinker function to `None` so the callback is skipped.  The platform
/// remains in the active-plat table and can be resumed by
/// [`P_ActivateInStasis`]. The scan bound follows the live table (the
/// grown heap table at Boom).
///
/// Corresponds to `EV_StopPlat` in `p_plats.c`.
///
/// # Safety
///
/// `line` must be a valid, non-null pointer.
#[no_mangle]
pub extern "C" fn EV_StopPlat(line: *mut line_t) -> c_int
{
    unsafe
    {
        for j in 0..super::state::activeplats_extent()
        {
            let p = super::state::activeplats_at(j);
            if !p.is_null() && (*p).status != in_stasis && (*p).tag == (*line).tag as c_int
            {
                (*p).oldstatus = (*p).status;
                (*p).status = in_stasis;
                (*p).thinker.function.acv = None;
            }
        }
    }
    1
}

/// Register `plat` in the first available slot of the active-plat table.
///
/// At Vanilla the table is the 30-slot static array and a full table
/// calls `I_Error` and aborts. At the Boom tier the table grows past
/// the vanilla width by doubling (Boom removes the plat limit by
/// moving to a linked list, `boom p_plats.c:41, 393-399`; the grown
/// table is this port's behaviorally-equivalent shape) and the fatal
/// arm is unreachable.
///
/// Corresponds to `P_AddActivePlat` in `p_plats.c`.
#[no_mangle]
pub extern "C" fn P_AddActivePlat(plat: *mut plat_t)
{
    unsafe
    {
        for i in 0..super::state::activeplats_extent()
        {
            if super::state::activeplats_at(i).is_null()
            {
                super::state::activeplats_set(i, plat);
                return;
            }
        }
        if crate::doom::compat::queries::enabled(
            crate::doom::compat::features::Feature::LimitRemoval,
        )
        {
            super::state::activeplats_pool_push(plat);
            return;
        }
        i_error!("P_AddActivePlat: no more plats!");
    }
}

/// Unlink and schedule deallocation of the active platform `plat`.
///
/// Clears `sector->specialdata`, calls [`P_RemoveThinker`] (which marks the
/// thinker for deferred `Z_Free`), and nulls the matching slot in
/// the active-plat table.  Calls `I_Error` if the platform is not found.
///
/// Corresponds to `P_RemoveActivePlat` in `p_plats.c`.
#[no_mangle]
pub extern "C" fn P_RemoveActivePlat(plat: *mut plat_t)
{
    unsafe
    {
        for i in 0..super::state::activeplats_extent()
        {
            if plat == super::state::activeplats_at(i)
            {
                let hit = super::state::activeplats_at(i);
                (*hit).sector.as_mut().unwrap().specialdata = std::ptr::null_mut();
                P_RemoveThinker(&mut (*hit).thinker);
                super::state::activeplats_set(i, std::ptr::null_mut());
                return;
            }
        }
        i_error!("P_RemoveActivePlat: can't find plat!");
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::c_void;

    use super::super::state::{
        plat_t, ACTIVEPLATS_HEAP, ACTIVEPLATS_HEAP_CAP, ACTIVEPLATS_HEAP_LEN,
        ACTIVEPLATS_LIVE_BASE, ACTIVEPLATS_LIVE_LEN,
    };
    use super::{P_ActivateInStasis, P_AddActivePlat, P_RemoveActivePlat};
    use crate::doom::compat::complevel::{live_complevel, set_live_complevel, Complevel};
    use crate::doom::p_lights::sector_t;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK as LOCK;

    /// A fresh zeroed plat thinker with a real (leaked) backing sector,
    /// so `P_RemoveActivePlat`'s `specialdata` write is well-formed.
    fn make_plat(tag: i32) -> *mut plat_t
    {
        unsafe
        {
            let sector = Box::into_raw(Box::new(std::mem::zeroed::<sector_t>()));
            let plat = Box::into_raw(Box::new(std::mem::zeroed::<plat_t>()));
            (*plat).tag = tag;
            (*plat).sector = sector;
            (*sector).specialdata = plat as *mut c_void;
            plat
        }
    }

    //* Boom-tier overflow survival (F2-M3-T4): 40 simultaneous plats blow
    //* past the vanilla 30-slot table; every add must land (the vanilla
    //* arm would reach the fatal I_Error), the table must carry the
    //* static prefix over, holes must be reused, and the stasis scan
    //* must cover the grown extent. Direct API drive under the engine
    //* lock (EV_DoPlat needs a loaded map).
    #[test]
    fn plat_table_grows_past_the_vanilla_width_at_boom()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let tier_b = live_complevel();
            let activeplats_b = std::ptr::addr_of!(super::super::state::activeplats).read();
            let pool_b = (
                ACTIVEPLATS_HEAP,
                ACTIVEPLATS_HEAP_CAP,
                ACTIVEPLATS_HEAP_LEN,
                ACTIVEPLATS_LIVE_BASE,
                ACTIVEPLATS_LIVE_LEN,
            );

            set_live_complevel(Complevel::Boom);
            // A clean level: wipe the static table and detach any heap.
            std::ptr::addr_of_mut!(super::super::state::activeplats)
                .write([std::ptr::null_mut(); super::super::state::MAXPLATS]);
            super::super::state::activeplats_pool_reset();

            let mut plats: Vec<*mut plat_t> = (0..40).map(|i| make_plat(1000 + i)).collect();
            for p in plats.iter()
            {
                P_AddActivePlat(*p); // the Boom arm must never reach I_Error
            }
            assert_eq!(
                super::super::state::activeplats_extent(),
                40,
                "the table must have grown past the vanilla width"
            );
            for (i, p) in plats.iter().enumerate()
            {
                assert_eq!(super::super::state::activeplats_at(i), *p, "slot {i}");
            }

            // Hole reuse: remove one and re-add; it must land in the hole.
            P_RemoveActivePlat(plats[35]);
            assert_eq!(super::super::state::activeplats_at(35), std::ptr::null_mut());
            let extra = make_plat(999);
            P_AddActivePlat(extra);
            assert_eq!(super::super::state::activeplats_at(35), extra, "the hole must be reused");
            assert_eq!(super::super::state::activeplats_extent(), 40);

            // The stasis scan covers the grown extent: suspend plats[10]
            // by hand, then resume by tag.
            (*plats[10]).status = super::super::state::in_stasis;
            (*plats[10]).oldstatus = super::super::state::up;
            P_ActivateInStasis(1010);
            assert_eq!((*plats[10]).status, super::super::state::up, "stasis scan must reach the grown table");

            // Cleanup: reclaim the plat/sector allocations.
            for (i, p) in plats.iter().enumerate()
            {
                if i != 35
                {
                    drop(Box::from_raw(*p));
                    drop(Box::from_raw((*(*p)).sector));
                }
            }
            drop(Box::from_raw(extra));
            drop(Box::from_raw(plats[35]));
            drop(Box::from_raw((*plats[35]).sector));

            // Restore.
            set_live_complevel(tier_b);
            std::ptr::addr_of_mut!(super::super::state::activeplats).write(activeplats_b);
            (
                ACTIVEPLATS_HEAP,
                ACTIVEPLATS_HEAP_CAP,
                ACTIVEPLATS_HEAP_LEN,
                ACTIVEPLATS_LIVE_BASE,
                ACTIVEPLATS_LIVE_LEN,
            ) = pool_b;
        }
    }

    //* The Vanilla arm keeps the M2 shape: the scan bound is the M2
    //* query (30) over the static array, and adds fill the first null
    //* slot in order.
    #[test]
    fn plat_table_stays_the_static_array_at_vanilla()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let tier_b = live_complevel();
            let activeplats_b = std::ptr::addr_of!(super::super::state::activeplats).read();

            set_live_complevel(Complevel::Vanilla);
            assert_eq!(super::super::state::activeplats_extent(), 30);
            let p = make_plat(7);
            P_AddActivePlat(p);
            assert_eq!(super::super::state::activeplats[0], p);
            P_RemoveActivePlat(p);
            assert_eq!(super::super::state::activeplats[0], std::ptr::null_mut());
            drop(Box::from_raw(p));
            drop(Box::from_raw((*p).sector));

            set_live_complevel(tier_b);
            std::ptr::addr_of_mut!(super::super::state::activeplats).write(activeplats_b);
        }
    }
}

//! Sector height-change propagation: the crush-state statics and the
//! blockmap sweep that gibs, drops, or crushes things which no longer fit
//! after a floor/ceiling move -- bit-exact with the sector-changing half
//! of `vendor/doomgeneric/p_map.c`.

use std::ffi::{c_int, c_uint, c_void};
use std::ptr;

use crate::doom::c_ffi::{line_t as LineT, mobj_t, sector_t, subsector_t, MAPBLOCKSHIFT};
use crate::doom::m_bbox::BBox;
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_inter::P_DamageMobj;
use crate::doom::p_maputl::{P_BlockLinesIterator, P_BlockThingsIterator, P_BoxOnLineSide};
use crate::doom::p_mobj::{P_RemoveMobj, P_SetMobjState, P_SpawnMobj};
use crate::doom::p_setup::{bmaporgx, bmaporgy};
use crate::doom::p_tick::leveltime;

use super::consts::{MF_DROPPED, MF_SHOOTABLE, MF_SOLID, MT_BLOOD, S_GIBS};
use super::move_::thing_height_clip;
use super::state::TeleptMobj;

/// Non-zero when things that do not fit during a sector-height change should
/// take crush damage (10 HP every 4 tics).
///
/// Set by `change_sector` from the `crunch` parameter.
#[no_mangle]
pub static mut crushchange: c_int = 0; // boolean

/// Set to non-zero by `pit_change_sector` if any thing no longer fits
/// after a sector-height change.
///
/// Returned by `change_sector`; a truthy value tells the caller to
/// either continue crushing or revert the sector height.
#[no_mangle]
pub static mut nofit: c_int = 0; // boolean

/// Blockmap thing iterator callback for `change_sector`.
///
/// Calls `thing_height_clip` on each thing. If the thing fits, returns 1.
/// If it does not fit: dead things are gibbed, dropped items are removed,
/// non-shootable things are ignored (assumed decorative), and live shootable
/// things set `nofit` and optionally receive crush damage with a blood
/// spray every 4 tics.
///
/// Always returns 1 to continue checking other things.
///
/// ## Technical Details
///
/// The gib/drop/crush ladder is decision-order demo surface, and the
/// blood-spray momentum pair `(P_Random() - P_Random()) << 12` is two
/// RNG draws whose COUNT and ORDER are pinned by the F9 goldens (the
/// `leveltime & 3` gate decides only whether the pair fires). The
/// `crushchange`/`nofit` statics are also the spechit overrun emulation's
/// write targets 13/14 (catalog entry 1 / G1) -- a trampled value here is
/// demo-observable by design.
///
/// ## On Calling
///
/// C ABI callback passed to `P_BlockThingsIterator` by `change_sector`
/// (retained via the `PIT_ChangeSector` export pin); never call it
/// directly. `thing` must be a valid, non-null pointer to an initialised
/// `mobj_t`; `crushchange` must be set by `change_sector` before
/// iteration. Single-threaded sim only.
///
/// # Safety
///
/// Raw `mobj_t` dereferences and global crush-state mutation; see On
/// Calling.
#[doc(alias = "PIT_ChangeSector")]
#[export_name = "PIT_ChangeSector"]
pub unsafe extern "C" fn pit_change_sector(thing: *mut mobj_t) -> c_uint
{
    if thing_height_clip(thing) != 0 { return 1; }
    let thing = &mut *thing;
    if thing.health <= 0
    {
        P_SetMobjState(thing as *const _ as *mut TeleptMobj, S_GIBS);
        thing.flags &= !MF_SOLID;
        thing.height = 0;
        thing.radius = 0;
        return 1;
    }
    if thing.flags & MF_DROPPED != 0
    {
        P_RemoveMobj(thing as *const _ as *mut TeleptMobj);
        return 1;
    }
    if thing.flags & MF_SHOOTABLE == 0 { return 1; }
    nofit = 1;
    if crushchange != 0 && leveltime & 3 == 0
    {
        P_DamageMobj(
            thing as *const _ as *mut TeleptMobj,
            ptr::null_mut(),
            ptr::null_mut(),
            10,
        );
        let mo = P_SpawnMobj(thing.x, thing.y, thing.z + thing.height / 2, MT_BLOOD);
        (*mo).momx = (P_Random_class(PrClass::Crush) - P_Random_class(PrClass::Crush)) << 12;
        (*mo).momy = (P_Random_class(PrClass::Crush) - P_Random_class(PrClass::Crush)) << 12;
    }
    1
}

/// Propagate a floor or ceiling height change in `sector` to all nearby things.
///
/// Re-checks height constraints for every thing in the blockmap cells that
/// overlap `sector->blockbox`. Returns non-zero if any thing no longer fits
/// (i.e. `nofit` was set). If `crunch` is zero and this returns non-zero,
/// the caller should revert the sector height and call this again.
///
/// ## Technical Details
///
/// The `nofit = 0` / `crushchange = crunch` reset order and the
/// x-outer/y-inner `blockbox` sweep order decide the visit order and the
/// return value the mover logic (p_floor/p_ceilng/p_plats/p_doors) acts
/// on; the return feeds their revert/retry loop, so it is
/// movement-visible.
///
/// ## On Calling
///
/// `sector` must be a valid, non-null pointer to an initialised
/// `sector_t` whose `blockbox` indices are within the blockmap bounds.
/// Consumed by the shared mover logic through the `P_ChangeSector`
/// root shim. Single-threaded sim only.
///
/// # Safety
///
/// Raw `sector_t` / `mobj_t` dereferences; see On Calling.
#[doc(alias = "P_ChangeSector")]
#[export_name = "P_ChangeSector"]
pub unsafe extern "C" fn change_sector(sector: *mut sector_t, crunch: c_int) -> c_int
{
    nofit = 0;
    crushchange = crunch;
    let sec = &*sector;
    // ! TEMP probe: which mover calls P_ChangeSector near the Lunatic MAP01 dropped shotgun
    if crate::doom::d_loop::gametic >= 15 && crate::doom::d_loop::gametic <= 30
    {
        eprintln!(
            "CSEC2 g={} sec={} fl={} ch={} bb=({},{})..({},{})",
            crate::doom::d_loop::gametic,
            (sector as usize - crate::doom::p_setup::sectors as usize)
                / std::mem::size_of::<sector_t>(),
            sec.floorheight,
            sec.ceilingheight,
            sec.blockbox[0], sec.blockbox[1], sec.blockbox[2], sec.blockbox[3],
        );
    }
    for x in sec.blockbox[BBox::LEFT]..=sec.blockbox[BBox::RIGHT]
    {
        for y in sec.blockbox[BBox::BOTTOM]..=sec.blockbox[BBox::TOP] { P_BlockThingsIterator(x, y, Some(pit_change_sector)); }
    }
    nofit
}

/// Static scratchpad for the stateless msecnode membership probe: the
/// moving sector under test and whether the probed thing touches it.
static mut SECNODE_PROBE_SECTOR: *mut sector_t = ptr::null_mut();
static mut SECNODE_PROBE_HIT: c_int = 0;
static mut SECNODE_PROBE_BBOX: [c_int; 4] = [0; 4];

/// Blockmap-line callback for [`thing_touches_sector`]: mirrors
/// `PIT_GetSectors` (`p_map.c`, `P_CreateSecNodeList`) -- every line whose
/// bbox overlaps the probe bbox and that actually crosses it contributes
/// its front and back sectors.
unsafe extern "C" fn pit_get_sectors(ld: *mut LineT) -> c_uint
{
    let probe = SECNODE_PROBE_SECTOR;
    let bbox = SECNODE_PROBE_BBOX;
    let line = &*ld;
    if bbox[BBox::RIGHT] <= line.bbox[BBox::LEFT]
        || bbox[BBox::LEFT] >= line.bbox[BBox::RIGHT]
        || bbox[BBox::TOP] <= line.bbox[BBox::BOTTOM]
        || bbox[BBox::BOTTOM] >= line.bbox[BBox::TOP]
    {
        return 1;
    }
    if P_BoxOnLineSide(SECNODE_PROBE_BBOX.as_mut_ptr(), ld) != -1 { return 1; }
    if line.frontsector as *mut sector_t == probe || line.backsector as *mut sector_t == probe
    {
        SECNODE_PROBE_HIT = 1;
        return 0;
    }
    1
}

/// Whether `thing` is in `sector`'s reference `touching_thinglist` sense:
/// its own subsector sector, or any sector on either side of a line its
/// bbox actually crosses (`P_CreateSecNodeList` membership, statelessly
/// recomputed). The msecnode list is the deferred
/// [`Feature::BoomSectorCheck`] window; this predicate reproduces its
/// membership per call without the `mobj_t`/`sector_t` growth.
unsafe fn thing_touches_sector(thing: *mut mobj_t, sector: *mut sector_t) -> bool
{
    let thing = &*thing;
    let subsector = thing.subsector as *const subsector_t;
    if !subsector.is_null() && (*subsector).sector == sector as *mut c_void { return true; }
    SECNODE_PROBE_SECTOR = sector;
    SECNODE_PROBE_HIT = 0;
    let radius = thing.radius;
    SECNODE_PROBE_BBOX = [
        thing.x - radius,
        thing.y - radius,
        thing.x + radius,
        thing.y + radius,
    ];
    let shift = MAPBLOCKSHIFT;
    // ! `P_GetSafeBlockX/Y` clamp (`boom p_maputl.c`); the plain shift can
    // go negative for negative map coords and silently drop edge cells.
    let clamp_block = |v: c_int, org: c_int, limit: c_int| -> c_int
    {
        ((v - org) >> shift).clamp(0, limit - 1)
    };
    let xl = clamp_block(SECNODE_PROBE_BBOX[BBox::LEFT], bmaporgx, crate::doom::p_setup::bmapwidth);
    let xh = clamp_block(SECNODE_PROBE_BBOX[BBox::RIGHT], bmaporgx, crate::doom::p_setup::bmapwidth);
    let yl = clamp_block(SECNODE_PROBE_BBOX[BBox::BOTTOM], bmaporgy, crate::doom::p_setup::bmapheight);
    let yh = clamp_block(SECNODE_PROBE_BBOX[BBox::TOP], bmaporgy, crate::doom::p_setup::bmapheight);
    let mut bx = xl;
    while bx <= xh && SECNODE_PROBE_HIT == 0
    {
        let mut by = yl;
        while by <= yh && SECNODE_PROBE_HIT == 0
        {
            P_BlockLinesIterator(bx, by, Some(pit_get_sectors));
            by += 1;
        }
        bx += 1;
    }
    SECNODE_PROBE_HIT != 0
}

/// Boom's `P_CheckSector` (`boom p_map.c` jff 3/19/98): propagate a sector
/// height change over the sector's own things instead of the whole
/// `blockbox` sweep, gated by [`floor_clamp`]'s comp_floors mirror at the
/// callers exactly as the references gate it (`!comp[comp_floors]`).
///
/// Consumes `sector.touching_thinglist` (the msecnode list maintained by
/// `P_SetThingPosition`/`P_UnsetThingPosition`) with killough's
/// front-to-back restart scan: process each unvisited node, then restart
/// from the head, until every node is marked. The list is deliberately
/// stale between moves (`P_XYMovement` exits early for zero-momentum
/// things), which is the reference behavior a stateless recomputation
/// cannot reproduce.
///
/// # Safety
/// The map must be live and things must be position-linked
/// (`P_SetThingPosition`); raw `mobj_t` dereferences over the msecnode
/// threads.
pub unsafe fn check_sector(sector: *mut sector_t, crunch: c_int) -> c_int
{
    nofit = 0;
    crushchange = crunch;
    let nodes = (*sector).touching_thinglist as *mut crate::doom::p_map::secnodes::msecnode_t;
    // Mark all things invalid.
    let mut n = nodes;
    while !n.is_null()
    {
        (*n).visited = 0;
        n = (*n).m_snext;
    }
    // killough 4/4/98: scan front-to-back, restart after each processed
    // thing, until all are marked.
    let mut n = nodes;
    loop
    {
        if n.is_null()
        {
            break;
        }
        if (*n).visited == 0
        {
            (*n).visited = 1;
            if ((*(*n).m_thing).flags & crate::doom::info::MF_NOBLOCKMAP) == 0
            {
                // ! TEMP probe: periphery candidate at g 21..23
                if crate::doom::d_loop::gametic >= 21 && crate::doom::d_loop::gametic <= 23
                {
                    eprintln!(
                        "PCAND g={} sec={} th={} type={} x={} y={} z={} fz={} h={} fl={}",
                        crate::doom::d_loop::gametic,
                        (sector as usize).wrapping_sub(crate::doom::p_setup::sectors as usize)
                            / std::mem::size_of::<sector_t>(),
                        0i64,
                        (*(*n).m_thing).type_,
                        (*(*n).m_thing).x, (*(*n).m_thing).y, (*(*n).m_thing).z,
                        (*(*n).m_thing).floorz,
                        (*(*n).m_thing).health, (*(*n).m_thing).flags,
                    );
                }
                pit_change_sector((*n).m_thing);
            }
            n = nodes; // restart from the head
        }
        else
        {
            n = (*n).m_snext;
        }
    }
    nofit
}

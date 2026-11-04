//! Sector-node bookkeeping (`msecnode_t`): the per-thing list of sectors a
//! thing currently touches and the per-sector `touching_thinglist`.
//!
//! Ported from `BoomSectorCheck`-era Boom (`p_map.c` phares 3/14/98, with
//! killough 4/4/98/4/7/98 steady-state scanning). The list is deliberately
//! STALE between moves: `P_XYMovement` exits early for zero-momentum things
//! without relinking, so `P_CheckSector` sees the sectors the thing touched
//! at its last real move, exactly like the reference. A stateless
//! recomputation cannot reproduce that and mis-selects candidates for
//! things riding moving floors.

#![allow(non_snake_case)]

use std::ffi::{c_int, c_uint, c_void};
use std::ptr;

use crate::doom::c_ffi::{line_t, mobj_t, sector_t, MAPBLOCKSHIFT};
use crate::doom::m_bbox::BBox;
use crate::doom::p_maputl::{P_BlockLinesIterator2, P_BoxOnLineSide};

/// One entry of a thing's touching-sector list (`msecnode_t` in
/// `r_defs.h`). Doubly threaded: `m_tprev/m_tnext` walk the thing's list
/// (`sector_list` / `touching_sectorlist`), `m_sprev/m_snext` walk the
/// sector's `touching_thinglist`.
#[repr(C)]
pub struct msecnode_t
{
    pub m_sector: *mut sector_t,
    pub m_thing: *mut mobj_t,
    pub m_tprev: *mut msecnode_t,
    pub m_tnext: *mut msecnode_t,
    pub m_sprev: *mut msecnode_t,
    pub m_snext: *mut msecnode_t,
    /// killough 4/4/98, 4/7/98: per-scan processing mark.
    pub visited: c_int,
}

/// Head of the thing-thread being built by [`P_CreateSecNodeList`]; parked
/// here by `P_UnsetThingPosition` and consumed by `P_SetThingPosition`.
pub static mut sector_list: *mut msecnode_t = ptr::null_mut();

/// Free pool of secnodes (`P_GetSecnode`/`P_PutSecnode`; dsda uses a block
/// allocator, we use a simple LIFO free list over the heap).
static mut secnode_freelist: *mut msecnode_t = ptr::null_mut();

/// Per-line dedup mark for [`PIT_GetSectors`] (`validcount2` in the
/// reference line_t).
pub static mut validcount2: c_int = 0;

unsafe fn P_GetSecnode() -> *mut msecnode_t
{
    if !secnode_freelist.is_null()
    {
        let node = secnode_freelist;
        secnode_freelist = (*node).m_tnext;
        node
    }
    else
    {
        Box::into_raw(Box::new(std::mem::zeroed()))
    }
}

unsafe fn P_PutSecnode(node: *mut msecnode_t)
{
    (*node).m_tnext = secnode_freelist;
    secnode_freelist = node;
}

/// Add `thing` to sector `s`'s touching list, reusing an existing node on
/// `nextnode`'s thing-thread when one already targets `s` (marking it
/// "keep"). Matches `P_AddSecnode` (`p_map.c`).
unsafe extern "C" fn P_AddSecnode(
    s: *mut sector_t,
    thing: *mut mobj_t,
    nextnode: *mut msecnode_t,
) -> *mut msecnode_t
{
    let mut node = nextnode;
    while !node.is_null()
    {
        if (*node).m_sector == s
        {
            (*node).m_thing = thing; // Yes. Setting m_thing says 'keep it'.
            return nextnode;
        }
        node = (*node).m_tnext;
    }
    let node = P_GetSecnode();
    (*node).visited = 0;
    (*node).m_sector = s;
    (*node).m_thing = thing;
    (*node).m_tprev = ptr::null_mut();
    (*node).m_tnext = nextnode;
    if !nextnode.is_null()
    {
        (*nextnode).m_tprev = node;
    }
    (*node).m_sprev = ptr::null_mut();
    (*node).m_snext = (*s).touching_thinglist as *mut msecnode_t;
    if !(*node).m_snext.is_null()
    {
        (*(*node).m_snext).m_sprev = node;
    }
    (*s).touching_thinglist = node as *mut c_void;
    node
}

/// Delete a node from both threads and return the next thing-thread node.
/// Matches `P_DelSecnode` (`p_map.c`).
unsafe extern "C" fn P_DelSecnode(node: *mut msecnode_t) -> *mut msecnode_t
{
    if node.is_null()
    {
        return ptr::null_mut();
    }
    let tp = (*node).m_tprev;
    let tn = (*node).m_tnext;
    if !tp.is_null()
    {
        (*tp).m_tnext = tn;
    }
    if !tn.is_null()
    {
        (*tn).m_tprev = tp;
    }
    let sp = (*node).m_sprev;
    let sn = (*node).m_snext;
    if !sp.is_null()
    {
        (*sp).m_snext = sn;
    }
    else
    {
        (*(*node).m_sector).touching_thinglist = sn as *mut c_void;
    }
    if !sn.is_null()
    {
        (*sn).m_sprev = sp;
    }
    P_PutSecnode(node);
    tn
}

/// Free a whole thing-thread (`P_DelSeclist`).
pub unsafe extern "C" fn P_DelSeclist(mut node: *mut msecnode_t)
{
    while !node.is_null()
    {
        node = P_DelSecnode(node);
    }
}

/// Scratchpad for the membership scan (the reference uses the shared
/// `tmthing`/`tmbbox` globals).
static mut SECNODE_THING: *mut mobj_t = ptr::null_mut();
static mut SECNODE_BBOX: [c_int; 4] = [0; 4];

/// `PIT_GetSectors` (`p_map.c`): every line whose bbox the probe bbox
/// overlaps and that it actually crosses contributes its front sector (and
/// its back sector when it differs). No blocking/impassable checks.
unsafe extern "C" fn PIT_GetSectors(ld: *mut line_t) -> c_uint
{
    let line = &*ld;
    let bbox = SECNODE_BBOX;
    // ! TEMP probe: scan activity for the PLAYER thing at g21..23
    if crate::doom::d_loop::gametic >= 21
        && crate::doom::d_loop::gametic <= 23
        && !SECNODE_THING.is_null()
        && (*SECNODE_THING).type_ == 0
        && (*SECNODE_THING).x > 0
    {
        eprintln!(
            "PITS g={} line_bbox=({},{},{},{}) probe_bbox=({},{},{},{})",
            crate::doom::d_loop::gametic,
            line.bbox[0], line.bbox[1], line.bbox[2], line.bbox[3],
            bbox[0], bbox[1], bbox[2], bbox[3],
        );
    }
    if bbox[BBox::RIGHT] <= line.bbox[BBox::LEFT]
        || bbox[BBox::LEFT] >= line.bbox[BBox::RIGHT]
        || bbox[BBox::TOP] <= line.bbox[BBox::BOTTOM]
        || bbox[BBox::BOTTOM] >= line.bbox[BBox::TOP]
    {
        return 1;
    }
    if P_BoxOnLineSide(SECNODE_BBOX.as_mut_ptr(), ld) != -1
    {
        return 1;
    }
    sector_list = P_AddSecnode(line.frontsector as *mut sector_t, SECNODE_THING, sector_list);
    if !line.backsector.is_null() && line.backsector != line.frontsector
    {
        sector_list = P_AddSecnode(line.backsector as *mut sector_t, SECNODE_THING, sector_list);
    }
    1
}

/// `P_CreateSecNodeList` (`p_map.c`): rebuild `sector_list` for `thing` at
/// `(x, y)`. Existing nodes whose `m_thing` is still NULL after the scan
/// (i.e. sectors vacated since `P_UnsetThingPosition` parked the old list)
/// are deleted; kept nodes carry their sector-thread links over.
pub unsafe extern "C" fn P_CreateSecNodeList(thing: *mut mobj_t, x: c_int, y: c_int)
{
    // First, clear out the existing m_thing fields (keep the nodes).
    let mut node = sector_list;
    while !node.is_null()
    {
        (*node).m_thing = ptr::null_mut();
        node = (*node).m_tnext;
    }

    SECNODE_THING = thing;
    let radius = (*thing).radius;
    SECNODE_BBOX = [y + radius, y - radius, x - radius, x + radius];

    validcount2 += 1;

    // `P_GetSafeBlockX/Y` do NOT clamp (dsda `p_maputl.c`): the raw shift,
    // and the iterator's own bounds check skips out-of-map cells.
    let raw_block = |v: c_int, org: c_int| -> c_int { (v - org) >> MAPBLOCKSHIFT };
    // ! TEMP probe: raw cell math for the player at g21..23
    if crate::doom::d_loop::gametic >= 21 && crate::doom::d_loop::gametic <= 23 && (*thing).type_ == 0 && x > 0
    {
        eprintln!(
            "RAW g={} left-org={} right-org={} shift={}",
            crate::doom::d_loop::gametic,
            SECNODE_BBOX[BBox::LEFT].wrapping_sub(crate::doom::p_setup::bmaporgx),
            SECNODE_BBOX[BBox::RIGHT].wrapping_sub(crate::doom::p_setup::bmaporgx),
            MAPBLOCKSHIFT,
        );
    }
    let xl = raw_block(SECNODE_BBOX[BBox::LEFT], crate::doom::p_setup::bmaporgx);
    let xh = raw_block(SECNODE_BBOX[BBox::RIGHT], crate::doom::p_setup::bmaporgx);
    let yl = raw_block(SECNODE_BBOX[BBox::BOTTOM], crate::doom::p_setup::bmaporgy);
    let yh = raw_block(SECNODE_BBOX[BBox::TOP], crate::doom::p_setup::bmaporgy);
    // ! TEMP probe: player scan window at g21..23
    if crate::doom::d_loop::gametic >= 21
        && crate::doom::d_loop::gametic <= 23
        && (*thing).type_ == 0
        && x > 0
    {
        eprintln!(
            "CSNWIN g={} x={} y={} bbox=({},{},{},{}) cells=({},{})..({},{}) org=({},{}) dim=({},{})",
            crate::doom::d_loop::gametic, x, y,
            SECNODE_BBOX[0], SECNODE_BBOX[1], SECNODE_BBOX[2], SECNODE_BBOX[3],
            xl, yl, xh, yh,
            crate::doom::p_setup::bmaporgx, crate::doom::p_setup::bmaporgy,
            crate::doom::p_setup::bmapwidth, crate::doom::p_setup::bmapheight,
        );
    }
    let mut bx = xl;
    while bx <= xh
    {
        let mut by = yl;
        while by <= yh
        {
            P_BlockLinesIterator2(bx, by, Some(PIT_GetSectors));
            by += 1;
        }
        bx += 1;
    }

    // ! TEMP probe: which thing got a secnode list built, early tics
    if crate::doom::d_loop::gametic <= 25
    {
        let ss = (*thing).subsector as *mut crate::doom::c_ffi::subsector_t;
        eprintln!(
            "CSNL g={} type={} x={} y={} sub_sec={}",
            crate::doom::d_loop::gametic, (*thing).type_, x, y,
            if ss.is_null() { -1 } else {
                (((*ss).sector as usize).wrapping_sub(crate::doom::p_setup::sectors as usize)
                    / std::mem::size_of::<crate::doom::c_ffi::sector_t>()) as i64
            },
        );
    }
    // Add the sector of the (x, y) point.
    let ss = (*thing).subsector as *mut crate::doom::c_ffi::subsector_t;
    sector_list = P_AddSecnode((*ss).sector as *mut sector_t, thing, sector_list);

    // ! TEMP probe: list contents for the player at g 21..23
    if crate::doom::d_loop::gametic >= 21 && crate::doom::d_loop::gametic <= 23 && (*thing).type_ == 0
    {
        let mut count = 0;
        let mut has798 = 0;
        let mut node = sector_list;
        while !node.is_null()
        {
            if !(*node).m_thing.is_null()
            {
                count += 1;
                let idx = ((*node).m_sector as usize)
                    .wrapping_sub(crate::doom::p_setup::sectors as usize)
                    / std::mem::size_of::<crate::doom::c_ffi::sector_t>();
                if idx == 798 { has798 = 1; }
            }
            node = (*node).m_tnext;
        }
        eprintln!("CSNLIST g={} count={} has798={}", crate::doom::d_loop::gametic, count, has798);
    }
    // Delete any nodes where m_thing stayed NULL (vacated sectors).
    let mut node = sector_list;
    while !node.is_null()
    {
        if (*node).m_thing.is_null()
        {
            if node == sector_list
            {
                sector_list = (*node).m_tnext;
            }
            node = P_DelSecnode(node);
        }
        else
        {
            node = (*node).m_tnext;
        }
    }
}

/// Free the secnode pool at map teardown (`P_FreeSecNodeList`).
pub unsafe extern "C" fn P_FreeSecNodeList()
{
    while !secnode_freelist.is_null()
    {
        let next = (*secnode_freelist).m_tnext;
        drop(Box::from_raw(secnode_freelist));
        secnode_freelist = next;
    }
}

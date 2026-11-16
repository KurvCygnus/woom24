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

use crate::doom::c_ffi::{line_t, mobj_t, sector_t, MAPBLOCKSHIFT};
use crate::doom::compat::complevel::{live_complevel, Complevel};
use crate::doom::m_bbox::BBox;
use crate::doom::p_maputl::{P_BlockLinesIterator2, P_BoxOnLineSide};
use std::ffi::{c_int, c_uint, c_void};
use std::ptr;
use super::state::{tmbbox, tmthing, tmx, tmy};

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
    pub visited: c_int
}

/// Head of the thing-thread being built by [`P_CreateSecNodeList`]; parked
/// here by `P_UnsetThingPosition` and consumed by `P_SetThingPosition`.
pub static mut sector_list: *mut msecnode_t  = ptr::null_mut();

/// Free pool of secnodes (`P_GetSecnode`/`P_PutSecnode`; dsda uses a block
/// allocator, we use a simple LIFO free list over the heap).
static mut secnode_freelist: *mut msecnode_t = ptr::null_mut();

/// Per-line dedup mark for [`PIT_GetSectors`] (`validcount2` in the
/// reference line_t).
pub static mut validcount2: c_int            = 0;

unsafe fn P_GetSecnode() -> *mut msecnode_t
{
    if !secnode_freelist.is_null()
    {
        let node = secnode_freelist;

        secnode_freelist = (*node).m_tnext;
        node
    }
    else { Box::into_raw(Box::new(std::mem::zeroed())) }
}

unsafe fn P_PutSecnode(node: *mut msecnode_t)
{
    (*node).m_tnext =  secnode_freelist;
    secnode_freelist = node;
}

/// Add `thing` to sector `s`'s touching list, reusing an existing node on
/// `nextnode`'s thing-thread when one already targets `s` (marking it
/// "keep"). Matches `P_AddSecnode` (`p_map.c`).
unsafe extern "C" fn P_AddSecnode(
    s: *mut sector_t,
    thing: *mut mobj_t,
    nextnode: *mut msecnode_t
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

    (*node).visited =  0;
    (*node).m_sector = s;
    (*node).m_thing =  thing;
    (*node).m_tprev =  ptr::null_mut();
    (*node).m_tnext =  nextnode;

    if !nextnode.is_null() { (*nextnode).m_tprev = node; }

    (*node).m_sprev = ptr::null_mut();
    (*node).m_snext = (*s).touching_thinglist as *mut msecnode_t;

    if !(*node).m_snext.is_null() { (*(*node).m_snext).m_sprev = node; }

    (*s).touching_thinglist = node as *mut c_void;
    node
}

/// Delete a node from both threads and return the next thing-thread node.
/// Matches `P_DelSecnode` (`p_map.c`).
unsafe extern "C" fn P_DelSecnode(node: *mut msecnode_t) -> *mut msecnode_t
{
    if node.is_null() { return ptr::null_mut(); }

    let tp = (*node).m_tprev;
    let tn = (*node).m_tnext;

    if !tp.is_null() { (*tp).m_tnext = tn; }

    if !tn.is_null() { (*tn).m_tprev = tp; }

    let sp = (*node).m_sprev;
    let sn = (*node).m_snext;

    if !sp.is_null() { (*sp).m_snext = sn; }
    else { (*(*node).m_sector).touching_thinglist = sn as *mut c_void; }

    if !sn.is_null() { (*sn).m_sprev = sp; }

    P_PutSecnode(node);
    tn
}

/// Free a whole thing-thread (`P_DelSeclist`).
pub unsafe extern "C" fn P_DelSeclist(mut node: *mut msecnode_t) { while !node.is_null() { node = P_DelSecnode(node); } }

/// `PIT_GetSectors` (`p_map.c`): every line whose bbox the probe bbox
/// overlaps and that it actually crosses contributes its front sector (and
/// its back sector when it differs). No blocking/impassable checks. The
/// probe reads the SHARED `tmthing`/`tmbbox` collision scratchpad, exactly
/// like the reference -- see the save/leak note on [`P_CreateSecNodeList`].
unsafe extern "C" fn PIT_GetSectors(ld: *mut line_t) -> c_uint
{
    let line = &*ld;

    if tmbbox[BBox::RIGHT] <=
        line.bbox[BBox::LEFT] ||
        tmbbox[BBox::LEFT] >=
        line.bbox[BBox::RIGHT] ||
        tmbbox[BBox::TOP] <=
        line.bbox[BBox::BOTTOM] ||
        tmbbox[BBox::BOTTOM] >=
        line.bbox[BBox::TOP] { return 1; }

    if P_BoxOnLineSide(
        std::ptr::addr_of_mut!(tmbbox[0]),
        ld
    ) !=
        -1 { return 1; }

    sector_list = P_AddSecnode(line.frontsector as *mut sector_t, tmthing, sector_list);

    if !line.backsector.is_null() && line.backsector != line.frontsector
        { sector_list = P_AddSecnode(line.backsector as *mut sector_t, tmthing, sector_list); }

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
        node =            (*node).m_tnext;
    }

    // The membership scan reads the SHARED `tmthing`/`tmbbox` collision
    // scratchpad (the reference's PIT_GetSectors has no parameters of its
    // own). cph 2002: this scan is called *from* collision callbacks
    // (P_SetThingPosition mid-move; the death->spawn chains reachable
    // from PIT_CheckThing's slam/damage arms), so the save/restore is a
    // DEMO-VISIBLE surface: at Boom/MBF complevels the reference
    // DELIBERATELY leaks the assignment -- "for Boom/MBF demos we have
    // to preserve the buggy behavior" (dsda `p_map.c:3553-3561`: the
    // restore runs only at `compatibility_level <
    // boom_compatibility_compatibility || >= prboom_3` -- Vanilla only
    // on this tree's tier set). An exploded skull's slam tail then lands
    // on whatever the nested link re-pointed `tmthing` to (e.g. a
    // freshly spawned MF_DROPPED clip), leaving the skull itself
    // untouched -- luall-1917 tic 35054 hinges on exactly that. The
    // `tmx`/`tmy`/`tmbbox` restore carries the same Vanilla-only gate.
    let saved_tmthing = tmthing;
    let saved_tmx     = tmx;
    let saved_tmy     = tmy;

    tmthing = thing;
    tmx =     x;
    tmy =     y;

    let radius = (*thing).radius;

    tmbbox[BBox::TOP] =    y + radius;
    tmbbox[BBox::BOTTOM] = y - radius;
    tmbbox[BBox::RIGHT] =  x + radius;
    tmbbox[BBox::LEFT] =   x - radius;

    validcount2 += 1;

    // `P_GetSafeBlockX/Y` do NOT clamp (dsda `p_maputl.c`): the raw shift,
    // and the iterator's own bounds check skips out-of-map cells.
    let raw_block = |v: c_int, org: c_int| -> c_int { (v - org) >> MAPBLOCKSHIFT };
    let xl        = raw_block(tmbbox[BBox::LEFT], crate::doom::p_setup::bmaporgx);
    let xh        = raw_block(tmbbox[BBox::RIGHT], crate::doom::p_setup::bmaporgx);
    let yl        = raw_block(tmbbox[BBox::BOTTOM], crate::doom::p_setup::bmaporgy);
    let yh        = raw_block(tmbbox[BBox::TOP], crate::doom::p_setup::bmaporgy);
    let mut bx    = xl;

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

    // Add the sector of the (x, y) point.
    let ss = (*thing).subsector as *mut crate::doom::c_ffi::subsector_t;

    sector_list = P_AddSecnode((*ss).sector as *mut sector_t, thing, sector_list);

    // Delete any nodes where m_thing stayed NULL (vacated sectors).
    let mut node = sector_list;

    while !node.is_null()
    {
        if (*node).m_thing.is_null()
        {
            if node == sector_list { sector_list = (*node).m_tnext; }

            node = P_DelSecnode(node);
        }
        else { node = (*node).m_tnext; }
    }

    if live_complevel() == Complevel::Vanilla
    {
        tmthing = saved_tmthing;
        tmx =     saved_tmx;
        tmy =     saved_tmy;

        // killough/cph (dsda `p_map.c:3594-3601`): the tmx/tmy restore
        // carries its own gate, and the tmbbox rebuild is additionally
        // guarded by `if (tmthing)` -- the very first secnode scan of a
        // process (the title-demo player spawn, before any collision
        // activity) parks a NULL `tmthing`, and the unguarded radius
        // deref is an access violation, not a benign stale bbox. The
        // bbox simply keeps its zero-init shape when there is nothing
        // to rebuild from.
        if !tmthing.is_null()
        {
            tmbbox[BBox::TOP] =    tmy + (*tmthing).radius;
            tmbbox[BBox::BOTTOM] = tmy - (*tmthing).radius;
            tmbbox[BBox::RIGHT] =  tmx + (*tmthing).radius;
            tmbbox[BBox::LEFT] =   tmx - (*tmthing).radius;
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

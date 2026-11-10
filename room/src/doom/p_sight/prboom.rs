//! The prboom sight: the reentrant `P_CheckSight` (killough 4/19/98, cph's
//! `los_t` rework) with the `P_CrossBSPNode_PrBoom` walk and the
//! `P_CrossSubsector_PrBoom` line tests over the per-subsector precomputed
//! `sslines` table. The matured reference runs this algorithm at every
//! complevel; vanilla DOOM walks the BSP with per-line slope tests instead
//! (`bsp.rs` -- `P_CrossBSPNode`), and the two diverge on corner-grazing
//! rays, so the algorithm is demo-visible and tier-dispatched by
//! `compat::queries::prboom_sight`.
//!
//! ## Original Fn Name Mapping
//!
//! | Original (C) | New location | Notes |
//! |--------------|--------------|-------|
//! | `los_t` / `los` | [`Los`] / [`LOS`] | the reentrant sight state, module-static like the reference's static `los` |
//! | `P_DivlineSide` | [`divline_side`] | the horizontal-node arm reads `x` at every tier this port ships (`compatibility_level < prboom_4` always holds -- the decision log's prboom_4 note) |
//! | `P_DivlineCrossed` | [`divline_crossed`] | both endpoints on one side |
//! | `P_InitSubsectorsLines` | [`init_subsectors_lines`] | the per-subsector dedup'd `sslines` build (`p_setup.c:3583-3675`), called from `P_SetupLevel` |
//! | `P_CrossSubsector_PrBoom` | [`cross_subsector_prboom`] | bbox reject + the double divline-cross tests + the `los.minz/maxz` occluder rejection, verbatim |
//! | `P_CrossBSPNode_PrBoom` | [`cross_bsp_node_prboom`] | the iterative walk with the two-sided `side2` test, verbatim |
//! | `P_CheckSight` (reentrant) | [`check_sight_prboom`] | REJECT + the los setup + the walk; the fake-floor arm and the same-subsector shortcut land with the MBF campaign (both are dead here) |
//!
//! The products in [`divline_side`] and the coordinate adds in
//! [`cross_subsector_prboom`] wrap explicitly (gcc-release-bit-identical;
//! debug builds must not panic on WAD input).

// ! The walk state (`los_t`, the ssline tables) is a file-scope static
// ! scratchpad mirroring dsda's `los`/`sslines` globals; every consumer is
// ! the single-threaded sim, so the static-mut reference idiom is the
// ! deliberate port shape here (the freeze-zone file idiom elsewhere).
#![allow(static_mut_refs)]

use std::ffi::c_int;

use crate::doom::c_ffi::{divline_t, line_t, seg_t};
use crate::doom::m_fixed::{FixedDiv, FRACBITS};
use crate::doom::p_setup::globals::{nodes, numsubsectors, segs, subsectors};
use crate::doom::r_main::validcount;
use crate::doom::p_setup::{numnodes, numsectors, rejectmatrix};

/// `NF_SUBSECTOR` (`r_defs.h`): the subsector flag in a node child.
const NF_SUBSECTOR: c_int = 0x8000;
/// `BOXLEFT`..`BOXTOP`: the bbox slot indices (`m_bbox.h`).
const BOXLEFT: usize = 0;
const BOXRIGHT: usize = 1;
const BOXBOTTOM: usize = 2;
const BOXTOP: usize = 3;

/// `ML_BLOCKEVERYTHING` (`doomdata.h:186`): the zdoom solid-line flag.
const BLOCKEVERYTHING: c_int = 0x8000;
/// `ML_BLOCKSIGHT` (`doomdata.h:192`): the sight-blocking flag. Our
/// `line_t.flags` mirror is the LP64 oracle's `short`; bit 18 cannot land
/// in it, so this test reads zero on this engine exactly as the vanilla
/// layout would -- the flag is carried by the wider reference layout only.
const BLOCKSIGHT: c_int = 0x00040000;

/// `ssline_t` (`r_defs.h:409-418`): one dedup'd linedef of a subsector,
/// with the linedef's endpoints and bbox copied in.
pub struct SsLine
{
    pub seg: *mut seg_t,
    pub linedef: *mut line_t,
    pub x1: c_int,
    pub y1: c_int,
    pub x2: c_int,
    pub y2: c_int,
    pub bbox: [c_int; 4],
}

/// `los_t` (`p_sight.c:429-437`): the reentrant sight state.
struct Los
{
    sightzstart: c_int,
    t2x: c_int,
    t2y: c_int,
    strace: divline_t,
    topslope: c_int,
    bottomslope: c_int,
    bbox: [c_int; 4],
    maxz: c_int,
    minz: c_int,
}

/// The reference's `static los_t los` (cph - made static).
static mut LOS: Los = Los {
    sightzstart: 0,
    t2x: 0,
    t2y: 0,
    strace: divline_t { x: 0, y: 0, dx: 0, dy: 0 },
    topslope: 0,
    bottomslope: 0,
    bbox: [0; 4],
    maxz: 0,
    minz: 0,
};

/// The per-subsector dedup'd line table (`sslines` + `sslines_indexes`).
static mut SSLINES_INDEXES: Vec<usize> = Vec::new();
static mut SSLINES: Vec<SsLine> = Vec::new();

/// `P_DivlineSide` (`p_sight.c:443-455`): side 0 (front), 1 (back), or 2
/// (on). The horizontal-node arm reads `x` unconditionally: the reference's
/// gate is `compatibility_level < prboom_4`, which holds at every tier this
/// port ships (the decision log's prboom_4 note). The products wrap like
/// the reference's gcc build.
fn divline_side(x: c_int, y: c_int, node: &divline_t) -> c_int
{
    if node.dx == 0
    {
        if x == node.x
        {
            2
        }
        else if x <= node.x
        {
            (node.dy > 0) as c_int
        }
        else
        {
            (node.dy < 0) as c_int
        }
    }
    else if node.dy == 0
    {
        if x == node.y
        {
            2
        }
        else if y <= node.y
        {
            (node.dx < 0) as c_int
        }
        else
        {
            (node.dx > 0) as c_int
        }
    }
    else
    {
        let right = (y.wrapping_sub(node.y) >> FRACBITS).wrapping_mul(node.dx >> FRACBITS);
        let left = (x.wrapping_sub(node.x) >> FRACBITS).wrapping_mul(node.dy >> FRACBITS);
        if right < left
        {
            0
        }
        else if right == left
        {
            2
        }
        else
        {
            1
        }
    }
}

/// `P_DivlineCrossed` (`p_sight.c:457-460`): both endpoints on one side.
fn divline_crossed(x1: c_int, y1: c_int, x2: c_int, y2: c_int, node: &divline_t) -> bool
{
    divline_side(x1, y1, node) == divline_side(x2, y2, node)
}

/// `P_InitSubsectorsLines` (`p_setup.c:3583-3675`): build the per-subsector
/// dedup'd line table. A linedef appearing in several segs of one subsector
/// is entered once (the validcount scratch marks it); each entry copies the
/// LINEDEF's endpoints and bbox, and keeps the seg for its sectors. The
/// builder also clears every linedef's validcount/validcount2 scratch
/// words, exactly as the reference does at the end of the build.
///
/// # Safety
///
/// `segs`/`subsectors`/`lines` must describe the freshly loaded map; called
/// from `P_SetupLevel` before any sight consumer runs.
pub unsafe fn init_subsectors_lines()
{
    SSLINES_INDEXES.clear();
    SSLINES.clear();

    let mut count: usize = 0;
    SSLINES_INDEXES.resize(numsubsectors as usize + 1, 0);

    for num in 0..numsubsectors as usize
    {
        let ss = &*subsectors.add(num);
        let firstline = ss.firstline as isize;
        let numlines = ss.numlines as isize;

        SSLINES_INDEXES[num] = count;

        for i in 0..numlines
        {
            let seg = segs.offset(firstline + i);
            if (*seg).linedef.is_null()
            {
                continue;
            }
            (*(*seg).linedef).validcount = 0;
            (*(*seg).linedef).validcount2 = 0;
        }

        for i in 0..numlines
        {
            let seg = segs.offset(firstline + i);
            if (*seg).linedef.is_null()
            {
                continue;
            }
            if (*(*seg).linedef).validcount == 1
            {
                continue;
            }
            (*(*seg).linedef).validcount = 1;
            count += 1;
        }
    }

    SSLINES_INDEXES[numsubsectors as usize] = count;
    SSLINES.clear();
    SSLINES.reserve(count);

    for num in 0..numsubsectors as usize
    {
        let ss = &*subsectors.add(num);
        let firstline = ss.firstline as isize;
        let numlines = ss.numlines as isize;

        for i in 0..numlines
        {
            let seg = segs.offset(firstline + i);
            if (*seg).linedef.is_null()
            {
                continue;
            }
            (*(*seg).linedef).validcount = 0;
            (*(*seg).linedef).validcount2 = 0;
        }

        for i in 0..numlines
        {
            let seg = segs.offset(firstline + i);
            if (*seg).linedef.is_null()
            {
                continue;
            }
            if (*(*seg).linedef).validcount == 1
            {
                continue;
            }
            (*(*seg).linedef).validcount = 1;

            let ld = (*seg).linedef;
            SSLINES.push(SsLine {
                seg,
                linedef: ld,
                x1: (*(*ld).v1).x,
                y1: (*(*ld).v1).y,
                x2: (*(*ld).v2).x,
                y2: (*(*ld).v2).y,
                // Our linedef bbox slots are TOP=0/BOTTOM=1/LEFT=2/RIGHT=3
                // (the c2rust order); the walk reads the C order
                // LEFT/RIGHT/BOTTOM/TOP, so the copy permutes.
                bbox: [
                    (*ld).bbox[crate::doom::m_bbox::BBox::LEFT],
                    (*ld).bbox[crate::doom::m_bbox::BBox::RIGHT],
                    (*ld).bbox[crate::doom::m_bbox::BBox::BOTTOM],
                    (*ld).bbox[crate::doom::m_bbox::BBox::TOP],
                ],
            });
        }
    }

    for i in 0..crate::doom::p_setup::globals::numlines as usize
    {
        let ld = crate::doom::p_setup::globals::lines.add(i);
        (*ld).validcount = 0;
        (*ld).validcount2 = 0;
    }
}

/// Drop the ssline table (its entries point into the loaded map's
/// seg/linedef storage; the test fixtures call this when their boxes die
/// so no later sight call walks dangling entries).
pub unsafe fn clear_subsectors_lines()
{
    SSLINES_INDEXES.clear();
    SSLINES.clear();
}

/// `P_CrossSubsector_Boom` (`p_sight.c:738-845`): the subsector walk the
/// oracle runs at `boom_202_compatibility` (the `P_CrossSubsector`
/// dispatcher picks it at every Boom-family tier, `e6y.c:701-711`). The
/// PrBoom variant's `los.maxz/minz` z-space reject is absent, the
/// `ML_BLOCKEVERYTHING | ML_BLOCKSIGHT` solid test is present, the
/// closed-door quick test runs before the frac, and the polyobj tail is
/// dead (no polyobj maps on any tier this port targets).
///
/// # Safety
///
/// The `sslines` table must be built for the loaded map ([`init_subsectors_lines`]).
unsafe fn cross_subsector_prboom(num: c_int) -> bool
{
    let idx = num as usize;
    let mut opentop: c_int;
    let mut openbottom: c_int;

    // check lines
    let mut si = SSLINES_INDEXES[idx];
    let last = SSLINES_INDEXES[idx + 1];

    while si < last
    {
        let ssline = &SSLINES[si];
        si += 1;

        // OPTIMIZE: killough 4/20/98: quick bounding-box rejection test
        if ssline.bbox[BOXLEFT] > LOS.bbox[BOXRIGHT]
            || ssline.bbox[BOXRIGHT] < LOS.bbox[BOXLEFT]
            || ssline.bbox[BOXBOTTOM] > LOS.bbox[BOXTOP]
            || ssline.bbox[BOXTOP] < LOS.bbox[BOXBOTTOM]
        {
            (*ssline.linedef).validcount = validcount;
            continue;
        }

        // line isn't crossed?
        if divline_crossed(ssline.x1, ssline.y1, ssline.x2, ssline.y2, &LOS.strace)
        {
            (*ssline.linedef).validcount = validcount;
            continue;
        }

        let divl = divline_t {
            x: ssline.x1,
            y: ssline.y1,
            dx: ssline.x2.wrapping_sub(ssline.x1),
            dy: ssline.y2.wrapping_sub(ssline.y1),
        };

        // line isn't crossed?
        if divline_crossed(LOS.strace.x, LOS.strace.y, LOS.t2x, LOS.t2y, &divl)
        {
            (*ssline.linedef).validcount = validcount;
            continue;
        }

        // allready checked other side?
        if (*ssline.linedef).validcount == validcount
        {
            continue;
        }

        (*ssline.linedef).validcount = validcount;

        // stop because it is not two sided anyway; the Boom-tier solid
        // flags (ML_BLOCKEVERYTHING, ML_BLOCKSIGHT) block the sight too
        let flags = (*ssline.linedef).flags as c_int;
        if flags & crate::doom::c_ffi::LinedefFlag::TWOSIDED as c_int == 0
            || flags & (BLOCKEVERYTHING | BLOCKSIGHT) != 0
        {
            return false;
        }

        // crosses a two sided line
        let front = (*ssline.seg).frontsector;
        let back = (*ssline.seg).backsector;

        // no wall to block sight with?
        if (*front).floorheight == (*back).floorheight
            && (*front).ceilingheight == (*back).ceilingheight
        {
            continue;
        }

        // possible occluder
        opentop = if (*front).ceilingheight < (*back).ceilingheight
        {
            (*front).ceilingheight
        }
        else
        {
            (*back).ceilingheight
        };
        openbottom = if (*front).floorheight > (*back).floorheight
        {
            (*front).floorheight
        }
        else
        {
            (*back).floorheight
        };

        // quick test for totally closed doors
        if openbottom >= opentop
        {
            return false; // stop
        }

        let frac = intercept_vector_prboom(&LOS.strace, &divl);

        if (*front).floorheight != (*back).floorheight
        {
            let slope = FixedDiv(openbottom - LOS.sightzstart, frac);
            if slope > LOS.bottomslope
            {
                LOS.bottomslope = slope;
            }
        }

        if (*front).ceilingheight != (*back).ceilingheight
        {
            let slope = FixedDiv(opentop - LOS.sightzstart, frac);
            if slope < LOS.topslope
            {
                LOS.topslope = slope;
            }
        }

        if LOS.topslope <= LOS.bottomslope
        {
            return false; // stop
        }
    }

    // passed the subsector ok
    true
}

/// `P_InterceptVector` (`p_maputl.c`, the i64-intermediate form the WIP
/// fixed): `frac = (v2->dy * (v1->x + v1->dx - v2->x) + v2->dx * (v2->y -
/// v1->y)) / ...` -- re-expressed through the shared helper to keep one
/// implementation.
fn intercept_vector_prboom(v2: &divline_t, v1: &divline_t) -> c_int
{
    crate::doom::p_maputl::P_InterceptVector(
        std::ptr::addr_of!(*v2) as *mut divline_t,
        std::ptr::addr_of!(*v1) as *mut divline_t,
    )
}

/// `P_CrossBSPNode_PrBoom` (`p_sight.c:870-891`): the iterative BSP walk
/// with the two-sided partition test.
///
/// # Safety
///
/// `nodes` must describe the loaded map; `LOS` must hold this call's state.
unsafe fn cross_bsp_node_prboom(mut bspnum: c_int) -> bool
{
    while bspnum & NF_SUBSECTOR == 0
    {
        let bsp = &*nodes.add(bspnum as usize);

        let node_dl = divline_t { x: bsp.x, y: bsp.y, dx: bsp.dx, dy: bsp.dy };
        let side = divline_side(LOS.strace.x, LOS.strace.y, &node_dl) & 1;
        let side2 = divline_side(LOS.t2x, LOS.t2y, &node_dl);

        if side == side2
        {
            bspnum = bsp.children[side as usize] as c_int; // doesn't touch the other side
        }
        else
        {
            // the partition plane is crossed here
            if !cross_bsp_node_prboom(bsp.children[side as usize] as c_int)
            {
                return false; // cross the starting side
            }
            bspnum = bsp.children[(side as usize) ^ 1] as c_int; // cross the ending side
        }
    }

    cross_subsector_prboom(if bspnum == -1 { 0 } else { bspnum & !NF_SUBSECTOR })
}

/// The `P_CheckSight` body for the prboom-sight tiers (`p_sight.c:909-1000`):
/// REJECT, the los setup (with the bbox and the maxz/minz extremes -- the
/// z-optimisation is lxdoom-gated and dead at every tier this port ships),
/// then the prboom BSP walk. The fake-floor arm (`heightsec != -1`,
/// killough 4/19/98) and the same-subsector shortcut
/// (`compatibility_level >= mbf`, killough 11/98) land with the MBF
/// campaign (both are dead here: the port has no `heightsec` field and no
/// Mbf tier is latched by this demo set).
///
/// # Safety
///
/// `t1`/`t2` must be valid live mobjs whose subsectors point into the
/// loaded map (the `P_CheckSight` contract).
pub(super) unsafe fn check_sight_prboom(t1: *mut crate::doom::p_telept::mobj_t,
                                        t2: *mut crate::doom::p_telept::mobj_t) -> c_int
{
    // The runtime sector array uses c_ffi's layout; index with its size
    // (the checks.rs pattern).
    let sec_size = std::mem::size_of::<crate::doom::c_ffi::sector_t>() as isize;
    let s1 = (((*(*t1).subsector).sector as *const u8)
        .offset_from(crate::doom::p_setup::sectors as *const u8)
        / sec_size) as c_int;
    let s2 = (((*(*t2).subsector).sector as *const u8)
        .offset_from(crate::doom::p_setup::sectors as *const u8)
        / sec_size) as c_int;
    let pnum = s1 * numsectors + s2;

    // First check for trivial rejection.
    if *rejectmatrix.add((pnum >> 3) as usize) & (1 << (pnum & 7)) != 0
    {
        return 0; // can't possibly be connected
    }

    // An unobstructed LOS is possible. Now look from eyes of t1 to any part
    // of t2.
    validcount += 1;

    LOS.sightzstart = (*t1).z + (*t1).height - ((*t1).height >> 2);
    LOS.topslope = ((*t2).z + (*t2).height) - LOS.sightzstart;
    LOS.bottomslope = (*t2).z - LOS.sightzstart;
    LOS.strace.x = (*t1).x;
    LOS.strace.y = (*t1).y;
    LOS.t2x = (*t2).x;
    LOS.t2y = (*t2).y;
    LOS.strace.dx = LOS.t2x - LOS.strace.x;
    LOS.strace.dy = LOS.t2y - LOS.strace.y;

    if (*t1).x > (*t2).x
    {
        LOS.bbox[BOXRIGHT] = (*t1).x;
        LOS.bbox[BOXLEFT] = (*t2).x;
    }
    else
    {
        LOS.bbox[BOXRIGHT] = (*t2).x;
        LOS.bbox[BOXLEFT] = (*t1).x;
    }

    if (*t1).y > (*t2).y
    {
        LOS.bbox[BOXTOP] = (*t1).y;
        LOS.bbox[BOXBOTTOM] = (*t2).y;
    }
    else
    {
        LOS.bbox[BOXTOP] = (*t2).y;
        LOS.bbox[BOXBOTTOM] = (*t1).y;
    }

    // cph - the min/max z optimisation is lxdoom-gated; dead at every tier
    // this port ships, so the extremes disable it exactly as the reference
    // does.
    LOS.maxz = c_int::MAX;
    LOS.minz = c_int::MIN;

    // the head node is the last node output
    cross_bsp_node_prboom(numnodes - 1) as c_int
}

#[cfg(test)]
mod tests
{
    use crate::doom::c_ffi::{line_t, sector_t, seg_t, subsector_t, vertex_t, LinedefFlag};
    use crate::doom::m_bbox::BBox;
    use crate::doom::m_fixed::FRACUNIT;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

    use super::{SSLINES, SSLINES_INDEXES};
    use super::init_subsectors_lines;

    /// The `sslines` build (`P_InitSubsectorsLines`, dsda
    /// `p_setup.c:3851`): a linedef shared by several segs lands in the
    /// table ONCE per subsector (the dedup rides the linedef's
    /// validcount scratch), and the copied bbox is permuted from this
    /// port's slot order (TOP=0/BOTTOM=1/LEFT=2/RIGHT=3) into the walk's
    /// C order (LEFT/RIGHT/BOTTOM/TOP). The luall-1917 tic-0 desync after
    /// the sight port was exactly a missing permutation here.
    #[test]
    fn ssline_build_dedups_and_permutes_bbox()
    {
        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        unsafe
        {
            // Backing stores travel with the fixture (raw pointers into
            // function-local Boxes would dangle before the assertions).
            let mut verts: Vec<vertex_t> = vec![std::mem::zeroed(); 2];
            let mut sectors: Vec<sector_t> = vec![std::mem::zeroed(); 1];
            let mut lines: Vec<line_t> = vec![std::mem::zeroed(); 2];
            let mut segs: Vec<seg_t> = vec![std::mem::zeroed(); 3];
            let mut subs: Vec<subsector_t> = vec![std::mem::zeroed(); 2];

            verts[1].x = 0;
            verts[1].y = 4 * FRACUNIT;
            lines[0].v1 = &mut verts[0];
            lines[0].v2 = &mut verts[1];
            lines[0].dx = 0;
            lines[0].dy = 4 * FRACUNIT;
            lines[0].flags = LinedefFlag::TWOSIDED as i16;
            // Our slot order: [TOP, BOTTOM, LEFT, RIGHT].
            lines[0].bbox = [3 * FRACUNIT, -1 * FRACUNIT, -2 * FRACUNIT, 2 * FRACUNIT];
            lines[0].frontsector = &mut sectors[0] as *mut sector_t as *mut _;
            lines[0].backsector = &mut sectors[0] as *mut sector_t as *mut _;

            lines[1].v1 = &mut verts[0];
            lines[1].v2 = &mut verts[1];
            lines[1].dx = 0;
            lines[1].dy = 4 * FRACUNIT;
            lines[1].flags = LinedefFlag::TWOSIDED as i16;
            lines[1].bbox = [0, 0, 0, 0];
            lines[1].frontsector = &mut sectors[0] as *mut sector_t as *mut _;
            lines[1].backsector = &mut sectors[0] as *mut sector_t as *mut _;

            // Subsector 0 borders the split line 0 with BOTH its segs
            // (a BSP split line borders several segs on one side): the
            // dedup must keep ONE entry for it. Subsector 1 carries the
            // distinct line 1.
            segs[0].linedef = &mut lines[0];
            segs[1].linedef = &mut lines[0];
            segs[2].linedef = &mut lines[1];
            subs[0].firstline = 0;
            subs[0].numlines = 2;
            subs[1].firstline = 2;
            subs[1].numlines = 1;

            let segs_before = crate::doom::p_setup::globals::segs;
            let subs_before = crate::doom::p_setup::globals::subsectors;
            let nss_before = crate::doom::p_setup::globals::numsubsectors;
            let lines_before = crate::doom::p_setup::globals::lines;
            let nlines_before = crate::doom::p_setup::globals::numlines;

            crate::doom::p_setup::globals::segs = segs.as_mut_ptr();
            crate::doom::p_setup::globals::subsectors = subs.as_mut_ptr();
            crate::doom::p_setup::globals::numsubsectors = 2;
            crate::doom::p_setup::globals::lines = lines.as_mut_ptr();
            crate::doom::p_setup::globals::numlines = 2;

            init_subsectors_lines();

            let nss = SSLINES_INDEXES.len();
            let total = *SSLINES_INDEXES.last().unwrap();
            let dedup_ok = nss == 3 && total == 2
                && SSLINES_INDEXES[0] == 0
                && SSLINES_INDEXES[1] == 1
                && SSLINES_INDEXES[2] == 2;
            let dedup_witness = SSLINES[0].linedef == &mut lines[0] as *mut line_t
                && SSLINES[1].linedef == &mut lines[1] as *mut line_t;

            // Restore the engine globals BEFORE asserting so a failure
            // cannot poison the shared statics for the next test.
            crate::doom::p_setup::globals::segs = segs_before;
            crate::doom::p_setup::globals::subsectors = subs_before;
            crate::doom::p_setup::globals::numsubsectors = nss_before;
            crate::doom::p_setup::globals::lines = lines_before;
            crate::doom::p_setup::globals::numlines = nlines_before;

            assert!(
                dedup_ok && dedup_witness,
                "the split line dedups within its subsector; the indexes partition per subsector"
            );

            assert_eq!(SSLINES[0].linedef, &mut lines[0] as *mut line_t, "entry 0 carries the linedef");
            assert_eq!(
                SSLINES[0].bbox,
                [-2 * FRACUNIT, 2 * FRACUNIT, -1 * FRACUNIT, 3 * FRACUNIT],
                "the bbox copies in the walk's C order LEFT/RIGHT/BOTTOM/TOP"
            );
            assert_eq!(SSLINES[0].x2, 0, "the endpoints ride the vertices");
            assert_eq!(SSLINES[0].y2, 4 * FRACUNIT);
        }
    }
}

//! Visplane pool management: the per-frame reset, the startup no-op, the
//! pool search/claim, and the split-or-extend decision. The pool-limit
//! divergence (C `I_Error`s at 128 visplanes, Rust returns null) and the
//! unchecked `lastvisplane` growth in `check_plane` are vanilla-faithful
//! carries -- limit-removal intake, never normalized here.

use std::ffi::{c_int, c_short};
use std::ptr;

use crate::doom::i_video::SCREENWIDTH;
use crate::doom::m_fixed::{fixed_t, FixedDiv};
use crate::doom::r_draw::{viewheight, viewwidth};
use crate::doom::r_main::centerxfrac;
use crate::doom::r_sky;
use crate::doom::tables::{self, ANG90, ANGLETOFINESHIFT, FINEMASK};

use super::state::{
    basexscale, baseyscale, ceilingclip, ceilingplane, cachedheight, finecosine, floorclip,
    floorplane, lastopening, lastvisplane, openings, OPENINGS_HEAP, OPENINGS_HEAP_CAP,
    OPENINGS_LIVE_BASE, OPENINGS_LIVE_CAP, visplane_t, visplanes, VISPLANES_HEAP,
    VISPLANES_HEAP_CAP, VISPLANES_LIVE_BASE, VISPLANES_LIVE_CAP,
};

/// Initialises the plane renderer at game startup.
///
/// The C source contains only a comment `"Doh!"`.  There is nothing to
/// initialise; the function exists so that `R_Init` can call it unconditionally
/// alongside the other renderer subsystems.
///
/// Exported as `#[no_mangle]` for C callers.
#[doc(alias = "R_InitPlanes")]
#[export_name = "R_InitPlanes"]
pub extern "C" fn init_planes() {
    // Doh! — nothing to do here, matching original C
}

/// Resets all plane state at the start of each frame.
///
/// Initialises clip arrays, rewinds the visplane and opening allocation
/// pointers, clears the per-row height cache, and recomputes the base
/// texture-step scales from the current `viewangle`.
///
/// Exported as `#[no_mangle]` for C callers.
///
/// # Safety
///
/// Writes to several `static mut` renderer globals and reads `viewwidth`,
/// `viewheight`, and `viewangle`.  Must be called exactly once per frame
/// before any BSP traversal begins.
#[doc(alias = "R_ClearPlanes")]
#[export_name = "R_ClearPlanes"]
pub extern "C" fn clear_planes() {
    unsafe {
        let vw = viewwidth as usize;
        let vh = viewheight as c_short;

        for i in 0..vw {
            floorclip[i] = vh;
            ceilingclip[i] = -1;
        }

        // Boom tier: the frame's visplane arena and openings buffer are
        // the zeroed heap backings (Feature::LimitRemoval, F2-M3-T4),
        // allocated at the vanilla capacities on first use and kept
        // across frames. Vanilla tier: the static arrays, verbatim.
        if crate::doom::compat::queries::enabled(
            crate::doom::compat::features::Feature::LimitRemoval,
        ) {
            visplanes_pool_ensure();
            openings_pool_ensure();
        }
        else {
            VISPLANES_LIVE_BASE = ptr::null_mut();
            VISPLANES_LIVE_CAP = 0;
            OPENINGS_LIVE_BASE = ptr::null_mut();
            OPENINGS_LIVE_CAP = 0;
        }

        lastvisplane = visplanes_pool_base();
        lastopening = openings_pool_base();

        // Reset cache heights
        for h in std::slice::from_raw_parts_mut(std::ptr::addr_of_mut!(cachedheight[0]), 200) { *h = 0; }

        // Left to right mapping
        let angle = (crate::doom::r_main::viewangle.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT;
        basexscale = FixedDiv(finecosine(angle as usize), centerxfrac);
        baseyscale = 0i32.wrapping_sub(FixedDiv(
            tables::finesine[angle as usize & FINEMASK as usize],
            centerxfrac,
        ));
    }
}

// ---------------------------------------------------------------------------
// Boom-tier pool mechanics (F2-M3-T4, `Feature::LimitRemoval`)
// ---------------------------------------------------------------------------

/// Base of the live visplane arena (heap backing at Boom, else the
/// static array). The search, claim and draw passes all read the pool
/// through this; at Vanilla it is `&visplanes[0]` exactly as before.
#[inline]
pub(crate) fn visplanes_pool_base() -> *mut visplane_t {
    let base = unsafe { VISPLANES_LIVE_BASE };
    if base.is_null() { unsafe { std::ptr::addr_of_mut!(visplanes[0]) } } else { base }
}

/// Live capacity of the visplane arena. At Vanilla this is the M2 cap
/// query answered with today's 128, so the vanilla pool-full shape is
/// reproduced bit for bit.
#[inline]
pub(crate) fn visplanes_pool_cap() -> usize {
    let cap = unsafe { VISPLANES_LIVE_CAP };
    if cap == 0 { crate::doom::compat::limits::max_visplanes() } else { cap }
}

/// Point the live arena at the Boom heap backing, allocating it at the
/// vanilla capacity on first use (zeroed: matches the static pool's
/// `.bss` origin and Boom's `calloc`-shaped planes). The frame then
/// claims only from the heap.
pub(crate) fn visplanes_pool_ensure() {
    unsafe {
        if VISPLANES_HEAP.is_null() {
            let cap = crate::doom::compat::limits::max_visplanes();
            VISPLANES_HEAP = crate::doom::compat::pool::alloc_zeroed_elems::<visplane_t>(cap);
            VISPLANES_HEAP_CAP = cap;
        }
        VISPLANES_LIVE_BASE = VISPLANES_HEAP;
        VISPLANES_LIVE_CAP = VISPLANES_HEAP_CAP;
    }
}

/// Grow the visplane arena by doubling. This is the visplane-side
/// analogue of Boom's per-plane `calloc` (whose planes never move): a
/// dense arena moves, so every live visplane pointer is rebased here --
/// the allocation watermark [`lastvisplane`] and the two in-flight
/// plane pointers `floorplane` / `ceilingplane` that r_bsp stored from
/// `R_FindPlane` and r_segs carries across `R_StoreWallRange` calls.
/// No other visplane pointers exist at growth time: `R_CheckPlane`'s
/// `pl` argument is rebased by its own capacity guard before any
/// dereference, and the draw pass runs after the traversal.
pub(crate) fn grow_visplanes() {
    unsafe {
        let old_base = visplanes_pool_base();
        let old_cap = visplanes_pool_cap();
        let used = lastvisplane.offset_from(old_base) as usize;
        let new_cap = old_cap * 2;
        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<visplane_t>(new_cap);
        std::ptr::copy_nonoverlapping(old_base, fresh, used);
        if !VISPLANES_HEAP.is_null() {
            crate::doom::compat::pool::free_elems(VISPLANES_HEAP, VISPLANES_HEAP_CAP);
        }
        VISPLANES_HEAP = fresh;
        VISPLANES_HEAP_CAP = new_cap;
        VISPLANES_LIVE_BASE = fresh;
        VISPLANES_LIVE_CAP = new_cap;

        // Rebase every live plane pointer by its old-arena offset.
        let rebase = |pl: *mut visplane_t| -> *mut visplane_t {
            if pl.is_null() {
                pl
            } else {
                fresh.add(pl.offset_from(old_base) as usize)
            }
        };
        lastvisplane = fresh.add(used);
        floorplane = rebase(floorplane);
        ceilingplane = rebase(ceilingplane);
    }
}

/// Base of the live openings buffer (heap backing at Boom, else the
/// static array). `R_StoreWallRange`'s slice handouts and the drawseg
/// pointer fixup read the buffer through this; at Vanilla it is
/// `&openings[0]` exactly as before.
#[inline]
pub(crate) fn openings_pool_base() -> *mut c_short {
    let base = unsafe { OPENINGS_LIVE_BASE };
    if base.is_null() { unsafe { std::ptr::addr_of_mut!(openings[0]) } } else { base }
}

/// Live capacity of the openings buffer. At Vanilla this is the M2 cap
/// query answered with today's array size (the sizing cap; the tier
/// has no logical openings check).
#[inline]
pub(crate) fn openings_pool_cap() -> usize {
    let cap = unsafe { OPENINGS_LIVE_CAP };
    if cap == 0 { crate::doom::compat::limits::max_openings() } else { cap }
}

/// Point the live openings buffer at the Boom heap backing, allocating
/// it at the vanilla capacity on first use; `clear_planes` rewires
/// `lastopening` to the returned base.
pub(crate) fn openings_pool_ensure() {
    unsafe {
        if OPENINGS_HEAP.is_null() {
            let cap = crate::doom::compat::limits::max_openings();
            OPENINGS_HEAP = crate::doom::compat::pool::alloc_zeroed_elems::<c_short>(cap);
            OPENINGS_HEAP_CAP = cap;
        }
        OPENINGS_LIVE_BASE = OPENINGS_HEAP;
        OPENINGS_LIVE_CAP = OPENINGS_HEAP_CAP;
    }
}

/// Shift one stored openings pointer by the realloc delta when -- and
/// only when -- it addresses the old buffer (`ds->p + ds->x1` is the
/// real address; the drawsegs store column-offset pointers, so `p`
/// itself may sit a few entries before the base). Sentinel pointers
/// (`negonearray` / `screenheightarray`) fail the range test and stay.
/// boom `r_segs.c:462-470`, the jff 8/9/98 ZDoom borrow.
#[inline]
unsafe fn adjust_openings_ptr(
    p: *mut c_short,
    x1: c_int,
    old_base: *mut c_short,
    old_last: *mut c_short,
    delta: isize,
) -> *mut c_short {
    let at = p.wrapping_offset(x1 as isize);
    if at >= old_base && at <= old_last { (p as isize + delta) as *mut c_short } else { p }
}

/// Grow the openings scratch buffer so `need` `c_short` entries fit
/// (killough 1/6/98 + 2/1/98, boom `r_segs.c:435-470`): the whole old
/// extent is copied, `lastopening` is rebased from its saved offset,
/// and -- the classic crash site -- every openings pointer already
/// stored in a committed drawseg is shifted by the realloc delta.
/// Vanilla has no check here at all; this arm is Boom-only.
pub(crate) fn grow_openings(need: usize) {
    unsafe {
        let old_base = openings_pool_base();
        let old_cap = openings_pool_cap();
        let old_last = lastopening;

        let mut new_cap = old_cap;
        while need > new_cap { new_cap *= 2; }

        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<c_short>(new_cap);
        std::ptr::copy_nonoverlapping(old_base, fresh, old_cap);
        if !OPENINGS_HEAP.is_null() {
            crate::doom::compat::pool::free_elems(OPENINGS_HEAP, OPENINGS_HEAP_CAP);
        }
        OPENINGS_HEAP = fresh;
        OPENINGS_HEAP_CAP = new_cap;
        OPENINGS_LIVE_BASE = fresh;
        OPENINGS_LIVE_CAP = new_cap;
        lastopening = fresh.add(old_last.offset_from(old_base) as usize);

        // jff 8/9/98: adjust the openings pointers stored in the
        // drawsegs committed so far this frame.
        let delta = fresh as isize - old_base as isize;
        let mut ds = crate::doom::r_bsp::state::drawsegs_pool_base();
        let end = crate::doom::r_bsp::state::ds_p;
        while ds < end {
            (*ds).maskedtexturecol = adjust_openings_ptr(
                (*ds).maskedtexturecol,
                (*ds).x1,
                old_base,
                old_last,
                delta,
            );
            (*ds).sprtopclip =
                adjust_openings_ptr((*ds).sprtopclip, (*ds).x1, old_base, old_last, delta);
            (*ds).sprbottomclip =
                adjust_openings_ptr((*ds).sprbottomclip, (*ds).x1, old_base, old_last, delta);
            ds = ds.add(1);
        }
    }
}

/// Returns a visplane for the given `height`, `picnum`, and `lightlevel`.
///
/// Searches the already-allocated visplanes for an exact match.  If none is
/// found, claims the next free slot from the pool and initialises it.
/// All sky flats (`picnum == skyflatnum`) share a single visplane at height 0
/// and light level 0.
///
/// At Vanilla, returns a null pointer if the visplane pool (128 entries) is
/// exhausted (the C source would call `I_Error` instead). At the Boom tier
/// the pool is the growable heap arena and "full" doubles the arena instead
/// (`Feature::LimitRemoval`, F2-M3-T4; Boom heap-allocates planes uncapped,
/// `boom r_plane.c:30-64, 203-252`), so the null return is unreachable
/// there.
///
/// Exported as `#[no_mangle]` for C callers.
///
/// # Safety
///
/// Reads and writes the `static mut` globals [`visplanes`], [`lastvisplane`],
/// and `r_sky::skyflatnum`.  The returned pointer is valid for the lifetime
/// of the current frame (until the next `clear_planes` call). At Boom the
/// arena may move on a later growth; stored plane pointers are rebased by
/// [`grow_visplanes`], pointers must not be cached across calls.
// FIXME: C aborts with I_Error on MAXVISPLANES overflow; Rust returns null.
//        Callers in r_segs dereference the result unconditionally, which will
//        cause undefined behavior if the limit is hit. (Vanilla tier only:
//        the Boom arm grows the arena instead.)
#[doc(alias = "R_FindPlane")]
#[export_name = "R_FindPlane"]
pub extern "C" fn find_plane(
    height: fixed_t,
    picnum: c_int,
    lightlevel: c_int,
) -> *mut visplane_t {
    unsafe {
        let mut h = height;
        let mut ll = lightlevel;

        // All sky planes map together
        if picnum == r_sky::skyflatnum {
            h = 0;
            ll = 0;
        }

        // Search existing visplanes
        let mut check = visplanes_pool_base();
        let end = lastvisplane;

        while check < end {
            if h == (*check).height && picnum == (*check).picnum && ll == (*check).lightlevel { return check; }
            check = check.add(1);
        }

        // Need a new visplane. The cap reads the M2 query through the
        // live-pool accessors (the vanilla pair reproduces the F2-M2
        // comparison exactly); at Boom "full" grows the arena.
        if lastvisplane.offset_from(visplanes_pool_base()) as usize
            >= visplanes_pool_cap()
        {
            if crate::doom::compat::queries::enabled(
                crate::doom::compat::features::Feature::LimitRemoval,
            ) {
                grow_visplanes();
            }
            else {
                // Would call I_Error — for now just return null
                return ptr::null_mut();
            }
        }

        let new_vp = lastvisplane;
        lastvisplane = lastvisplane.add(1);

        (*new_vp).height = h;
        (*new_vp).picnum = picnum;
        (*new_vp).lightlevel = ll;
        (*new_vp).minx = SCREENWIDTH as c_int;
        (*new_vp).maxx = -1;

        // memset top to 0xFF
        for t in (*new_vp).top.iter_mut() { *t = 0xFF; }

        new_vp
    }
}

/// Ensures the visplane `pl` can accommodate the column range `[start, stop]`.
///
/// If the range does not overlap any already-filled column in `pl`, the
/// plane's `minx`/`maxx` bounds are extended to cover the union and `pl` is
/// returned unchanged.  Otherwise a new visplane with the same flat/height/
/// lightlevel is allocated for `[start, stop]` and returned.
///
/// Exported as `#[no_mangle]` for C callers.
///
/// # Safety
///
/// Reads and writes the `static mut` globals [`lastvisplane`] and the
/// [`visplane_t`] pointed to by `pl`.  `pl` must be a non-null pointer to a
/// valid, frame-lived visplane obtained from `find_plane`.
#[doc(alias = "R_CheckPlane")]
#[export_name = "R_CheckPlane"]
pub extern "C" fn check_plane(mut pl: *mut visplane_t, start: c_int, stop: c_int) -> *mut visplane_t {
    unsafe {
        let intrl = if start < (*pl).minx { (*pl).minx } else { start };
        let unionl = if start < (*pl).minx { start } else { (*pl).minx };

        let intrh = if stop > (*pl).maxx { (*pl).maxx } else { stop };
        let unionh = if stop > (*pl).maxx { stop } else { (*pl).maxx };

        // Check for overlap in the intersection range
        let mut x = intrl;
        while x <= intrh {
            if(*pl).top[x as usize] != 0xFF { break; }
            x += 1;
        }

        if x > intrh {
            // No overlap — extend the visplane
            (*pl).minx = unionl;
            (*pl).maxx = unionh;
            return pl;
        }

        // Boom tier: the append must extend the arena first, and the
        // growth moves it, so `pl` is rebased from its saved index
        // before anything below dereferences it (the vanilla pool has
        // no bound here at all -- the unchecked-claim divergence
        // documented at the module root; at Boom the arena grows).
        if crate::doom::compat::queries::enabled(
            crate::doom::compat::features::Feature::LimitRemoval,
        ) {
            let pl_index = pl.offset_from(visplanes_pool_base());
            if lastvisplane.offset_from(visplanes_pool_base()) as usize
                >= visplanes_pool_cap()
            {
                grow_visplanes();
                pl = visplanes_pool_base().offset(pl_index);
            }
        }

        // Make a new visplane
        let new_vp = lastvisplane;
        lastvisplane = lastvisplane.add(1);

        (*new_vp).height = (*pl).height;
        (*new_vp).picnum = (*pl).picnum;
        (*new_vp).lightlevel = (*pl).lightlevel;
        (*new_vp).minx = start;
        (*new_vp).maxx = stop;

        for t in (*new_vp).top.iter_mut() { *t = 0xFF; }

        new_vp
    }
}

#[cfg(test)]
mod tests
{
    use std::ffi::c_short;

    use super::super::state::{
        ceilingplane, floorplane, lastopening, lastvisplane, visplane_t, visplanes, OPENINGS_HEAP,
        OPENINGS_HEAP_CAP, OPENINGS_LIVE_BASE, OPENINGS_LIVE_CAP, VISPLANES_HEAP,
        VISPLANES_HEAP_CAP, VISPLANES_LIVE_BASE, VISPLANES_LIVE_CAP,
    };
    use super::{
        find_plane, grow_openings, openings_pool_base, openings_pool_ensure, visplanes_pool_base,
        visplanes_pool_cap, visplanes_pool_ensure,
    };
    use crate::doom::compat::complevel::{live_complevel, set_live_complevel, Complevel};
    use crate::doom::m_fixed::FRACUNIT;
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK as LOCK;

    type DrawsegP = *mut crate::doom::r_bsp::types::drawseg_t;

    /// Snapshot of every global the pool drives touch; every test
    /// restores it so a failing assert cannot poison sibling tests (the
    /// engine statics lock is held for the whole window).
    struct PlaneSnap
    {
        tier: Complevel,
        lastvisplane: *mut visplane_t,
        floorplane: *mut visplane_t,
        ceilingplane: *mut visplane_t,
        lastopening: *mut c_short,
        visplanes_heap: (*mut visplane_t, usize, *mut visplane_t, usize),
        openings_heap: (*mut c_short, usize, *mut c_short, usize),
        ds_p: DrawsegP,
        drawsegs_heap: (DrawsegP, usize, DrawsegP, usize),
    }

    fn snap() -> PlaneSnap
    {
        unsafe
        {
            PlaneSnap
            {
                tier: live_complevel(),
                lastvisplane,
                floorplane,
                ceilingplane,
                lastopening,
                visplanes_heap: (
                    VISPLANES_HEAP,
                    VISPLANES_HEAP_CAP,
                    VISPLANES_LIVE_BASE,
                    VISPLANES_LIVE_CAP,
                ),
                openings_heap: (
                    OPENINGS_HEAP,
                    OPENINGS_HEAP_CAP,
                    OPENINGS_LIVE_BASE,
                    OPENINGS_LIVE_CAP,
                ),
                ds_p: crate::doom::r_bsp::state::ds_p,
                drawsegs_heap: (
                    crate::doom::r_bsp::state::DRAWSEGS_HEAP,
                    crate::doom::r_bsp::state::DRAWSEGS_HEAP_CAP,
                    crate::doom::r_bsp::state::DRAWSEGS_LIVE_BASE,
                    crate::doom::r_bsp::state::DRAWSEGS_LIVE_CAP,
                ),
            }
        }
    }

    fn restore(s: PlaneSnap)
    {
        unsafe
        {
            set_live_complevel(s.tier);
            lastvisplane = s.lastvisplane;
            floorplane = s.floorplane;
            ceilingplane = s.ceilingplane;
            lastopening = s.lastopening;
            (VISPLANES_HEAP, VISPLANES_HEAP_CAP, VISPLANES_LIVE_BASE, VISPLANES_LIVE_CAP) =
                s.visplanes_heap;
            (OPENINGS_HEAP, OPENINGS_HEAP_CAP, OPENINGS_LIVE_BASE, OPENINGS_LIVE_CAP) =
                s.openings_heap;
            crate::doom::r_bsp::state::ds_p = s.ds_p;
            (
                crate::doom::r_bsp::state::DRAWSEGS_HEAP,
                crate::doom::r_bsp::state::DRAWSEGS_HEAP_CAP,
                crate::doom::r_bsp::state::DRAWSEGS_LIVE_BASE,
                crate::doom::r_bsp::state::DRAWSEGS_LIVE_CAP,
            ) = s.drawsegs_heap;
        }
    }

    //* Boom-tier overflow survival (F2-M3-T4): 300 distinct plane claims
    //* blow past the vanilla 128 cap; every claim must land in the grown
    //* arena, none null (the vanilla full shape).
    #[test]
    fn visplane_pool_survives_past_the_vanilla_cap_at_boom()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = snap();
        unsafe
        {
            set_live_complevel(Complevel::Boom);
            visplanes_pool_ensure();
            lastvisplane = visplanes_pool_base();
            floorplane = std::ptr::null_mut();
            ceilingplane = std::ptr::null_mut();
            assert_ne!(
                visplanes_pool_base(),
                std::ptr::addr_of_mut!(visplanes[0]),
                "the Boom frame must claim from the heap arena"
            );
            let mut prev: usize = 0;
            for i in 0..300
            {
                let p = find_plane(i * FRACUNIT, 1000, 0);
                assert!(!p.is_null(), "claim {} must survive past the vanilla cap", i);
                assert_ne!(p as usize, prev, "claims must be distinct slots");
                prev = p as usize;
            }
            let base = visplanes_pool_base();
            assert_eq!(lastvisplane.offset_from(base), 300);

            restore(s);
        }
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    //* The growth fixup: the in-flight plane pointers r_bsp/r_segs hold
    //* (floorplane/ceilingplane) must rebase onto the moved arena with
    //* their contents intact, and the watermark count must survive.
    #[test]
    fn visplane_growth_rebases_the_inflight_plane_pointers()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = snap();
        unsafe
        {
            set_live_complevel(Complevel::Boom);
            visplanes_pool_ensure();
            lastvisplane = visplanes_pool_base();
            floorplane = std::ptr::null_mut();
            ceilingplane = std::ptr::null_mut();

            let h0 = 3000 * FRACUNIT; // outside the loop's range: no duplicate
            let h_last = 127 * FRACUNIT;
            let first = find_plane(h0, 1000, 0);
            for i in 1..128
            {
                find_plane(i * FRACUNIT, 1000, 0);
            }
            let last = lastvisplane.sub(1);
            floorplane = first;
            ceilingplane = last;
            assert_eq!((*first).height, h0);
            assert_eq!((*last).height, h_last);

            // Claim 129: the arena is exactly full (128 planes), so the
            // claim grows it and rebases the two in-flight pointers.
            let p129 = find_plane(999 * FRACUNIT, 1000, 0);
            assert!(!p129.is_null());
            assert_ne!(
                visplanes_pool_base(),
                std::ptr::addr_of_mut!(visplanes[0]),
                "the arena must be the heap backing"
            );
            let base = visplanes_pool_base();
            let fp = floorplane;
            let cp = ceilingplane;
            assert_eq!(fp, base, "floorplane must rebase to the moved slot 0");
            assert_eq!((*fp).height, h0, "the pointed-to plane must carry over");
            assert_eq!(cp, base.add(127), "ceilingplane must rebase to slot 127");
            assert_eq!((*cp).height, h_last);
            assert_eq!(lastvisplane.offset_from(base), 129);

            restore(s);
        }
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }

    //* The Vanilla arm keeps the M2 shape verbatim: claims come from the
    //* static array and claim 129 returns the pool-full null.
    #[test]
    fn find_plane_still_returns_null_at_the_vanilla_cap()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = snap();
        unsafe
        {
            set_live_complevel(Complevel::Vanilla);
            assert_eq!(visplanes_pool_cap(), 128);
            lastvisplane = std::ptr::addr_of_mut!(visplanes[0]);
            for i in 0..128
            {
                assert!(!find_plane(i * FRACUNIT, 1001, 0).is_null());
            }
            assert!(
                find_plane(5000 * FRACUNIT, 1001, 0).is_null(),
                "the vanilla pool-full null must be preserved"
            );
            restore(s);
        }
    }

    //* THE fixup under test (report R3): openings growth must shift every
    //* openings pointer already stored in a committed drawseg by the
    //* realloc delta -- and only those (sentinels and out-of-range
    //* pointers stay). boom r_segs.c:462-470. Direct API drive: the whole
    //* R_StoreWallRange path needs a rendered map; the ADJUST loop is the
    //* crash-site surface.
    #[test]
    fn openings_growth_shifts_the_drawsegs_stored_pointers()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = snap();
        unsafe
        {
            set_live_complevel(Complevel::Boom);
            openings_pool_ensure();
            crate::doom::r_bsp::state::drawsegs_pool_ensure();

            let obase = openings_pool_base();
            let dbase = crate::doom::r_bsp::state::drawsegs_pool_base();

            // Paint the buffer so copy correctness is checkable.
            for i in 0..1024
            {
                *obase.add(i) = (i as c_short) ^ 0x5A;
            }

            // Two committed drawsegs in column-offset shape (the stored
            // pointer is `real - x1`), one boundary pointer at exactly
            // the old watermark, one out-of-range pointer, and the two
            // renderer sentinels.
            let negone = std::ptr::addr_of_mut!(crate::doom::r_things::negonearray[0]);
            let screenh = std::ptr::addr_of_mut!(crate::doom::r_things::screenheightarray[0]);

            let ds0 = dbase;
            let ds1 = dbase.add(1);
            (*ds0).x1 = 5;
            (*ds0).maskedtexturecol = obase.add(100 - 5);
            (*ds0).sprtopclip = obase.add(150 - 5);
            (*ds0).sprbottomclip = negone;
            (*ds1).x1 = 3;
            (*ds1).maskedtexturecol = obase.add(300 - 3); // at = 300 > old watermark
            (*ds1).sprtopclip = obase.add(250 - 3); // at = 250 == old watermark
            (*ds1).sprbottomclip = screenh;

            crate::doom::r_bsp::state::ds_p = dbase.add(2);
            lastopening = obase.add(250);

            grow_openings(crate::doom::compat::limits::max_openings() + 1);

            let nbase = openings_pool_base();
            assert_ne!(nbase, obase, "the buffer must have moved");
            let delta = nbase as isize - obase as isize;
            assert_eq!(lastopening.offset_from(nbase), 250, "the watermark must rebase");

            // In-range pointers shift by exactly the delta...
            assert_eq!((*ds0).maskedtexturecol as isize, obase.add(95) as isize + delta);
            assert_eq!((*ds0).sprtopclip as isize, obase.add(145) as isize + delta);
            // ...including the boundary case (at == the old watermark shifts).
            assert_eq!((*ds1).sprtopclip as isize, obase.add(247) as isize + delta);
            // Out-of-range stays.
            assert_eq!((*ds1).maskedtexturecol, obase.add(297));
            // Sentinels stay.
            assert_eq!((*ds0).sprbottomclip, negone);
            assert_eq!((*ds1).sprbottomclip, screenh);

            // The shifted pointers deref to the painted values (the copy
            // carried the whole live extent).
            assert_eq!(*(*ds0).maskedtexturecol.add(5), (100 as c_short) ^ 0x5A);
            assert_eq!(*(*ds0).sprtopclip.add(5), (150 as c_short) ^ 0x5A);
            assert_eq!(*(*ds1).sprtopclip.add(3), (250 as c_short) ^ 0x5A);
            // Out-of-range still reads the OLD buffer (unchanged).
            assert_eq!(*(*ds1).maskedtexturecol.add(3), (300 as c_short) ^ 0x5A);

            restore(s);
        }
        // restore the process-default tier: this test's set must not leak
        set_live_complevel(Complevel::Vanilla);
    }
}

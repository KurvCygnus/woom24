//! The BSP traversal's mutable frame state: the three constants, the
//! diagnostic probe counter and seg-index helper, the `cliprange_t`
//! occlusion-entry type, the 7 `#[no_mangle]` statics of `r_bsp.c`, and
//! the module-private `solidsegs` / `newend` / `CHECKCOORD`. One data
//! home; upstream names + C linkage retained. `r_segs` consumes
//! `curline`/`frontsector`/`backsector`/`drawsegs`/`ds_p` (the
//! module-pair contract), `r_things` scans `drawsegs`/`ds_p` back-to-front
//! during sprite clipping -- every root path is held by the re-export
//! block in `mod.rs`.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::ffi::c_int;
use std::ptr;

use crate::doom::p_setup::segs;

use super::types::{drawseg_t, line_t, seg_t, side_t, sector_t, ZERO_DRAWSEG};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Maximum number of draw-segs that can be prepared in a single frame.
pub(super) const MAXDRAWSEGS: usize = 256;

/// Maximum number of solid clip-ranges tracked by the occlusion list.
pub(super) const MAXSEGS: usize = 32;

/// Flag bit in a BSP child index indicating the child is a subsector leaf,
/// not an interior node. Matches `NF_SUBSECTOR` in `doomdef.h`.
pub(super) const NF_SUBSECTOR: u32 = 0x8000;

// ---------------------------------------------------------------------------
// Diagnostic probes for the "walls disappear / different room appears" bug
// ---------------------------------------------------------------------------
//
// Enable with `RUST_LOG=room::doom::r_bsp=trace`. These are gated at TRACE so
// the existing debug log stays usable; terminate the app the moment the
// glitch appears and we inspect the tail of the trace.

/// Monotonically increasing frame counter used by diagnostic trace logging.
/// Incremented once per frame in `clear_clip_segs`.
pub(super) static mut PROBE_FRAME: u64 = 0;

/// Returns the index of `line` within the global `segs` array, or -1 if
/// either pointer is null. Used only for diagnostic trace logging.
#[inline]
pub(super) unsafe fn seg_index(line: *const seg_t) -> isize {
    if segs.is_null() || line.is_null() {
        -1
    } else {
        (line as isize - segs as isize) / std::mem::size_of::<seg_t>() as isize
    }
}

// ---------------------------------------------------------------------------
// cliprange_t (internal)
// ---------------------------------------------------------------------------

/// A solid horizontal screen-column range `[first, last]` that has been fully
/// covered by a previously drawn wall. The `solidsegs` array is a sorted,
/// non-overlapping list of these ranges, bounded by two sentinel entries.
/// Mirrors the `cliprange_t` struct defined locally in `r_bsp.c`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct cliprange_t {
    /// First (leftmost) solid column in this range, inclusive.
    pub first: c_int,
    /// Last (rightmost) solid column in this range, inclusive.
    pub last: c_int,
}

// ---------------------------------------------------------------------------
// Globals exported with #[no_mangle]
// ---------------------------------------------------------------------------

/// The seg currently being processed by `R_AddLine` and passed down to
/// `R_StoreWallRange`. Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut curline: *mut seg_t = ptr::null_mut();

/// The sidedef of the current seg (`curline->sidedef`). Set by `R_StoreWallRange`
/// in `r_segs.c`. Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut sidedef: *mut side_t = ptr::null_mut();

/// The linedef of the current seg (`curline->linedef`). Set by `R_StoreWallRange`
/// in `r_segs.c`. Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut linedef: *mut line_t = ptr::null_mut();

/// The sector on the front side of the current seg. Set by `subsector`
/// and read by `r_segs.c` and `r_plane`. Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut frontsector: *mut sector_t = ptr::null_mut();

/// The sector on the back side of the current seg, or null for single-sided
/// lines. Set by `add_line` and read by `r_segs.c`.
/// Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut backsector: *mut sector_t = ptr::null_mut();

/// Fixed-size array of prepared draw-segs for the current frame. Filled
/// sequentially via [`ds_p`]. Exported as `#[no_mangle]` for C callers
/// (read during sprite clipping in `r_things.c`).
#[no_mangle]
pub static mut drawsegs: [drawseg_t; MAXDRAWSEGS] = [ZERO_DRAWSEG; MAXDRAWSEGS];

/// Pointer to the next free slot in [`drawsegs`]. Advanced by
/// `R_StoreWallRange` each time a new draw-seg is committed.
/// Exported as `#[no_mangle]` for C callers.
#[no_mangle]
pub static mut ds_p: *mut drawseg_t = ptr::null_mut();

// ---------------------------------------------------------------------------
// Boom-tier drawsegs pool (F2-M3-T4, `Feature::LimitRemoval`)
// ---------------------------------------------------------------------------

/// Heap backing of the drawsegs pool at the Boom tier; null at Vanilla
/// (the static [`drawsegs`] array is the whole pool) and before the
/// frame's `R_ClearDrawSegs` first ran at Boom. Grown by doubling from
/// the vanilla capacity, `boom r_segs.c:410-417` shape.
pub(crate) static mut DRAWSEGS_HEAP: *mut drawseg_t = ptr::null_mut();

/// Capacity of [`DRAWSEGS_HEAP`] in `drawseg_t` elements (0 while null).
pub(crate) static mut DRAWSEGS_HEAP_CAP: usize = 0;

/// The pool the current frame writes: rebased to [`DRAWSEGS_HEAP`] by
/// `clear_draw_segs` at Boom, null at Vanilla (accessors fall back to
/// the static array + the M2 cap query, so the vanilla path reads
/// exactly the pre-T4 values).
pub(crate) static mut DRAWSEGS_LIVE_BASE: *mut drawseg_t = ptr::null_mut();

/// Live capacity of the frame's pool (0 = the vanilla fallback).
pub(crate) static mut DRAWSEGS_LIVE_CAP: usize = 0;

/// Base of the live drawsegs pool (heap backing at Boom, else the
/// static array). Every drawseg scanner (`r_things` sprite clipping)
/// and the `R_StoreWallRange` cap check reads the pool through this.
#[inline]
pub(crate) fn drawsegs_pool_base() -> *mut drawseg_t
{
    let base = unsafe { DRAWSEGS_LIVE_BASE };
    if base.is_null() { unsafe { std::ptr::addr_of_mut!(drawsegs[0]) } } else { base }
}

/// One-past-the-end capacity pointer of the live drawsegs pool. At
/// Vanilla this is the M2 cap comparison reproduced
/// (`addr_of!(drawsegs[0]) + compat::limits::max_drawsegs()`).
#[inline]
pub(crate) fn drawsegs_pool_end() -> *mut drawseg_t
{
    let base = drawsegs_pool_base();
    let cap = unsafe { DRAWSEGS_LIVE_CAP };
    let cap = if cap == 0 { crate::doom::compat::limits::max_drawsegs() } else { cap };
    base.wrapping_add(cap)
}

/// Grow the live drawsegs pool by doubling (boom `r_segs.c:410-417`):
/// the used prefix is copied into a fresh zeroed buffer and `ds_p` is
/// rebased via its saved offset (`jff 8/9/98` -- the ZDoom-borrowed
/// fix). Callers reach this only through the `R_StoreWallRange` full
/// branch, which the Boom profile selects; the first call grows out of
/// the static array (contents carried over, static array never freed).
pub(crate) fn drawsegs_pool_grow()
{
    unsafe
    {
        let old_base = drawsegs_pool_base();
        let old_cap = DRAWSEGS_LIVE_CAP;
        let old_cap = if old_cap == 0 { crate::doom::compat::limits::max_drawsegs() } else { old_cap };
        let used = ds_p.offset_from(old_base) as usize;
        let new_cap = old_cap * 2;
        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<drawseg_t>(new_cap);
        std::ptr::copy_nonoverlapping(old_base, fresh, used);
        if !DRAWSEGS_HEAP.is_null()
        {
            crate::doom::compat::pool::free_elems(DRAWSEGS_HEAP, DRAWSEGS_HEAP_CAP);
        }
        DRAWSEGS_HEAP = fresh;
        DRAWSEGS_HEAP_CAP = new_cap;
        DRAWSEGS_LIVE_BASE = fresh;
        DRAWSEGS_LIVE_CAP = new_cap;
        ds_p = fresh.add(used);
    }
}

/// Point the live pool at the Boom heap backing, allocating it at the
/// vanilla capacity on first use. Called from `clear_draw_segs` when
/// the Boom profile is live; the frame then writes only the heap.
pub(crate) fn drawsegs_pool_ensure()
{
    unsafe
    {
        if DRAWSEGS_HEAP.is_null()
        {
            let cap = crate::doom::compat::limits::max_drawsegs();
            DRAWSEGS_HEAP = crate::doom::compat::pool::alloc_zeroed_elems::<drawseg_t>(cap);
            DRAWSEGS_HEAP_CAP = cap;
        }
        DRAWSEGS_LIVE_BASE = DRAWSEGS_HEAP;
        DRAWSEGS_LIVE_CAP = DRAWSEGS_HEAP_CAP;
        ds_p = DRAWSEGS_HEAP;
    }
}

/// Clear the live-pool override so the accessors fall back to the
/// static array; the Vanilla arm of `clear_draw_segs`.
pub(crate) fn reset_drawsegs_live()
{
    unsafe
    {
        DRAWSEGS_LIVE_BASE = ptr::null_mut();
        DRAWSEGS_LIVE_CAP = 0;
    }
}

// ---------------------------------------------------------------------------
// Module-local state
// ---------------------------------------------------------------------------

/// Sorted array of solid screen-column ranges (clip list). Entries
/// `[0..newend)` are valid; the first and last entries are permanent
/// sentinels initialized by `clear_clip_segs`.
pub(super) static mut solidsegs: [cliprange_t; MAXSEGS] =
    [cliprange_t { first: 0, last: 0 }; MAXSEGS];

/// One-past-the-end pointer into [`solidsegs`], tracking how many ranges are
/// currently active. Maintained by `clip_solid_wall_segment` and reset by
/// `clear_clip_segs`.
pub(super) static mut newend: *mut cliprange_t = ptr::null_mut();

// checkcoord — 12 rows, only 11 initialised in C (rows 3 and 7 are {0})
/// Lookup table that selects the two diagonal corners of a bounding box to
/// use for angle computation in `check_bbox`, indexed by the 4-bit
/// combined viewer-position code `(boxy << 2) | boxx`. Four rows are
/// zero-filled and never meaningfully indexed: row 5 is the `boxpos == 5`
/// case (viewer inside the box) where `check_bbox` returns early before
/// reaching the table; rows 3 and 7 correspond to `boxx == 3`, which is
/// impossible because `boxx` can only be 0, 1, or 2; row 11 is padding
/// added by Rust to complete the array (the C original has only 11 entries,
/// indices 0-10). Each entry is four `BBox::{TOP,BOTTOM,LEFT,RIGHT}` indices.
/// Mirrors the `checkcoord` table from `r_bsp.c`.
pub(super) static CHECKCOORD: [[c_int; 4]; 12] = [
    [3, 0, 2, 1],
    [3, 0, 2, 0],
    [3, 1, 2, 0],
    [0, 0, 0, 0],
    [2, 0, 2, 1],
    [0, 0, 0, 0],
    [3, 1, 3, 0],
    [0, 0, 0, 0],
    [2, 0, 3, 1],
    [2, 1, 3, 1],
    [2, 1, 3, 0],
    [0, 0, 0, 0], // C has no 12th row; zero-padded
];

#[cfg(test)]
mod tests
{
    use std::ffi::c_int;

    use super::{
        drawsegs, drawsegs_pool_base, drawsegs_pool_end, drawsegs_pool_ensure, drawsegs_pool_grow,
        ds_p, DRAWSEGS_HEAP, DRAWSEGS_HEAP_CAP, DRAWSEGS_LIVE_BASE, DRAWSEGS_LIVE_CAP,
    };
    use crate::doom::compat::complevel::{live_complevel, set_live_complevel, Complevel};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK as LOCK;

    //* Boom-tier overflow survival (F2-M3-T4): 300 committed drawsegs
    //* blow past the vanilla 256 cap; the pool must double and carry the
    //* whole prefix over, with ds_p rebased. The drive mimics
    //* R_StoreWallRange's full branch exactly (same comparison, same
    //* grow call) under the engine lock.
    #[test]
    fn drawsegs_pool_survives_past_the_vanilla_cap_at_boom()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let ds_p_b = ds_p;
            let heap_b = (DRAWSEGS_HEAP, DRAWSEGS_HEAP_CAP, DRAWSEGS_LIVE_BASE, DRAWSEGS_LIVE_CAP);
            let tier_b = live_complevel();

            set_live_complevel(Complevel::Boom);
            drawsegs_pool_ensure();
            let static_base = std::ptr::addr_of_mut!(drawsegs[0]);
            assert_ne!(
                drawsegs_pool_base(),
                static_base,
                "the Boom frame must write the heap pool"
            );

            let mut stored = 0usize;
            while stored < 300
            {
                if ds_p == drawsegs_pool_end() { drawsegs_pool_grow(); }
                (*ds_p).x1 = stored as c_int;
                ds_p = ds_p.add(1);
                stored += 1;
            }
            // The base reads the LIVE backing: the growth moved the pool
            // mid-drive and the count runs from the final base.
            let base = drawsegs_pool_base();
            assert_eq!(ds_p.offset_from(base), 300);
            for i in 0..300usize
            {
                assert_eq!((*base.add(i)).x1, i as c_int, "drawseg {i} carried over the growth");
            }

            set_live_complevel(tier_b);
            (DRAWSEGS_HEAP, DRAWSEGS_HEAP_CAP, DRAWSEGS_LIVE_BASE, DRAWSEGS_LIVE_CAP) = heap_b;
            ds_p = ds_p_b;
        }
    }

    //* The Vanilla pool keeps the M2 shape: the live base is the static
    //* array and the cap end is exactly the M2 query's offset.
    #[test]
    fn drawsegs_pool_stays_the_static_array_at_vanilla()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let tier_b = live_complevel();
            set_live_complevel(Complevel::Vanilla);
            assert_eq!(drawsegs_pool_base(), std::ptr::addr_of_mut!(drawsegs[0]));
            assert_eq!(
                drawsegs_pool_end(),
                std::ptr::addr_of_mut!(drawsegs[0]).add(crate::doom::compat::limits::max_drawsegs())
            );
            set_live_complevel(tier_b);
        }
    }
}

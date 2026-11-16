//! Vissprite projection: the per-frame pool reset, the pool allocator, the
//! world-sprite projector (which reads the interpolation board's sampled
//! positions), and the BSP per-sector collection pass.

use std::ffi::{c_int, c_void};
use std::ptr;

use crate::doom::c_ffi::{vissprite_t, MINZ};
use crate::i_error;
use crate::doom::info::*;
use crate::doom::m_fixed::{FixedDiv, FixedMul, FRACBITS, FRACUNIT};
use crate::doom::r_bsp::sector_t;
use crate::doom::r_data::{colormaps, spriteoffset, spritetopoffset, spritewidth};
use crate::doom::r_draw::viewwidth;
use crate::doom::r_main::{
    centerxfrac, detailshift, extralight, fixedcolormap, projection, scalelight, validcount,
    viewcos, viewx, viewy, viewz, viewsin, R_PointToAngle,
};
use crate::doom::tables::ANG45;

use super::state::{
    FF_FRAMEMASK, FF_FULLBRIGHT, LIGHTLEVELS, LIGHTSCALESHIFT, LIGHTSEGSHIFT, MAXLIGHTSCALE,
    overflowsprite, spritedef_t, spritelights, sprites, vissprite_p, vissprites,
    VISSPRITES_HEAP, VISSPRITES_HEAP_CAP, VISSPRITES_LIVE_BASE, VISSPRITES_LIVE_CAP,
};

use super::state::numsprites;

/// Reset the vissprite pool to empty at the start of each frame.
///
/// Resets `vissprite_p` to the beginning of the `vissprites` array so that
/// the next frame can overwrite all previous entries.
/// Exported as `#[no_mangle]` for C callers.
///
/// At the Boom tier the frame's pool is the heap backing
/// (`Feature::LimitRemoval`, F2-M3-T4), allocated at the vanilla
/// capacity on first use and persisting across frames; the vanilla
/// static array stays the Vanilla-tier pool, untouched.
///
/// # Safety
/// Must be called once per frame before any call to `R_AddSprites` or
/// `R_ProjectSprite`. No other thread may access `vissprites` concurrently.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `r_main` imports the upstream name through the root shim.
#[doc(alias = "R_ClearSprites")]
#[export_name = "R_ClearSprites"]
pub unsafe extern "C" fn clear_sprites()
{
    if crate::doom::compat::queries::enabled(crate::doom::compat::features::Feature::LimitRemoval)
    {
        vissprites_pool_ensure();
    }
    else
    {
        VISSPRITES_LIVE_BASE = std::ptr::null_mut();
        VISSPRITES_LIVE_CAP = 0;
        vissprite_p = std::ptr::addr_of_mut!(vissprites[0]);
    }
}

/// Base of the live vissprite pool (heap backing at Boom, else the
/// static array). The pool scanner (`R_SortVisSprites`, `R_DrawMasked`)
/// reads the pool through this.
#[inline]
pub(crate) fn vissprites_pool_base() -> *mut vissprite_t
{
    let base = unsafe { VISSPRITES_LIVE_BASE };
    if base.is_null() { unsafe { std::ptr::addr_of_mut!(vissprites[0]) } } else { base }
}

/// One-past-the-end capacity pointer of the live vissprite pool. At
/// Vanilla this is the M2 cap comparison reproduced
/// (`addr_of!(vissprites[0]) + compat::limits::max_vissprites()`).
#[inline]
pub(crate) fn vissprites_pool_end() -> *mut vissprite_t
{
    let base = vissprites_pool_base();
    let cap = unsafe { VISSPRITES_LIVE_CAP };
    let cap = if cap == 0 { crate::doom::compat::limits::max_vissprites() } else { cap };
    base.wrapping_add(cap)
}

/// Point the live pool at the Boom heap backing, allocating it at the
/// vanilla capacity on first use; the frame then writes only the heap.
pub(crate) fn vissprites_pool_ensure()
{
    unsafe
    {
        if VISSPRITES_HEAP.is_null()
        {
            let cap = crate::doom::compat::limits::max_vissprites();
            VISSPRITES_HEAP = crate::doom::compat::pool::alloc_zeroed_elems::<vissprite_t>(cap);
            VISSPRITES_HEAP_CAP = cap;
        }
        VISSPRITES_LIVE_BASE = VISSPRITES_HEAP;
        VISSPRITES_LIVE_CAP = VISSPRITES_HEAP_CAP;
        vissprite_p = VISSPRITES_HEAP;
    }
}

/// Grow the live vissprite pool by doubling (`boom r_things.c:291-298`):
/// the used prefix is copied into a fresh zeroed buffer and
/// `vissprite_p` is rebased via its saved offset. Callers reach this
/// only through the `R_NewVisSprite` full branch, which the Boom
/// profile selects; the first call grows out of the static array
/// (contents carried over, static array never freed).
pub(crate) fn vissprites_pool_grow()
{
    unsafe
    {
        let old_base = vissprites_pool_base();
        let old_cap = VISSPRITES_LIVE_CAP;
        let old_cap = if old_cap == 0 { crate::doom::compat::limits::max_vissprites() } else { old_cap };
        let used = vissprite_p.offset_from(old_base) as usize;
        let new_cap = old_cap * 2;
        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<vissprite_t>(new_cap);
        std::ptr::copy_nonoverlapping(old_base, fresh, used);
        if !VISSPRITES_HEAP.is_null()
        {
            crate::doom::compat::pool::free_elems(VISSPRITES_HEAP, VISSPRITES_HEAP_CAP);
        }
        VISSPRITES_HEAP = fresh;
        VISSPRITES_HEAP_CAP = new_cap;
        VISSPRITES_LIVE_BASE = fresh;
        VISSPRITES_LIVE_CAP = new_cap;
        vissprite_p = fresh.add(used);
    }
}

/// Allocate the next vissprite slot from the pool and return a pointer to it.
///
/// If the pool is full (`MAXVISSPRITES` entries already allocated this
/// frame) returns a pointer to `overflowsprite` so the caller can write
/// without crashing; the overflow record is silently discarded. At the
/// Boom tier the pool is the heap backing and "full" grows it by
/// doubling instead (F2-M3-T4, `Feature::LimitRemoval`; boom
/// `r_things.c:291-298`), so the sentinel is unreachable there.
/// Exported as `#[no_mangle]` for C callers.
///
/// # Safety
/// Must only be called after `R_ClearSprites` has been called this frame.
/// The returned pointer is valid until the next `R_ClearSprites` call.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// freeze-zone callers reach it through the root shim.
#[doc(alias = "R_NewVisSprite")]
#[export_name = "R_NewVisSprite"]
pub unsafe extern "C" fn new_vis_sprite() -> *mut vissprite_t {
    // The logical cap reads the compat::limits query (F2-M2); the pool
    // array keeps the `MAXVISSPRITES` const for sizing. At the Boom tier
    // the pool is the heap backing and "full" grows by doubling instead
    // of dropping the sprite into `overflowsprite`
    // (boom r_things.c:291-298).
    if vissprite_p == vissprites_pool_end()
    {
        if crate::doom::compat::queries::enabled(crate::doom::compat::features::Feature::LimitRemoval)
        {
            vissprites_pool_grow();
        }
        else { return &raw mut overflowsprite; }
    }
    vissprite_p = vissprite_p.add(1);
    vissprite_p.sub(1)
}

/// Project a map object (thing) into screen space and, if visible, fill a
/// vissprite record for later drawing.
///
/// Transforms the thing's world position relative to the viewpoint, rejects
/// it if behind the view plane or too far off-axis, selects the correct sprite
/// lump based on the player's viewing angle and the thing's rotation set,
/// computes screen-space left/right column bounds, and writes all drawing
/// parameters (scale, light, texture offsets) into a new `vissprite_t`.
/// Exported as `#[no_mangle]` for C callers (called from `R_AddSprites`).
///
/// # Safety
/// - `thing` must be a valid, non-null `mobj_t` pointer.
/// - `sprites`, `numsprites`, `spriteoffset`, `spritewidth`, and
///   `spritetopoffset` must all be initialised by `R_InitSprites` before this
///   function is called.
/// - `viewx`, `viewy`, `viewz`, `viewcos`, `viewsin`, `projection`,
///   `centerxfrac`, `viewwidth`, and `spritelights` must be valid for the
///   current frame.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// freeze-zone callers reach it through the root shim.
#[doc(alias = "R_ProjectSprite")]
#[export_name = "R_ProjectSprite"]
pub unsafe extern "C" fn project_sprite(thing: *mut c_void) {
    let thing = thing as *mut crate::doom::c_ffi::mobj_t;

    // F1 M1: sprite placement reads the interpolation board's sampled
    // position/angle when uncapped rendering is active; the sample falls back
    // to the live values under the guard set (spawn, missile first pair,
    // paused, teleport snap, board off), keeping the vanilla path unchanged.
    let pos = crate::doom::r_interp::sample_mobj(thing);

    // Transform the origin point.
    let tr_x = pos.x - viewx;
    let tr_y = pos.y - viewy;

    let gxt = FixedMul(tr_x, viewcos);
    let gyt = -FixedMul(tr_y, viewsin);

    let tz = gxt - gyt;

    // Thing is behind view plane?
    if tz < MINZ { return; }

    let xscale = FixedDiv(projection, tz);

    let gxt = -FixedMul(tr_x, viewsin);
    let gyt = FixedMul(tr_y, viewcos);
    let tx = -(gyt + gxt);

    // Too far off the side?
    if tx.abs() > (tz << 2) { return; }

    // Decide which patch to use for sprite relative to player.
    if(*thing).sprite as u32 >= numsprites as u32 { i_error!("R_ProjectSprite: invalid sprite number {}", (*thing).sprite); }

    let sprdef = &*(sprites as *mut spritedef_t).add((*thing).sprite as usize);
    // MBF reference (r_things.c:456-462) I_Errors unconditionally on a bad
    // frame — the behavior is not gated behind a feature and the zero-frame
    // case reports rather than skipping silently (F2-M4 wave review M-item).
    if ((*thing).frame & FF_FRAMEMASK) >= sprdef.numframes {
        if sprdef.numframes == 0 {
            i_error!("R_ProjectSprite: sprite lump not present in this WAD");
        }
        i_error!(
            "R_ProjectSprite [THING]: invalid sprite frame {} : {}",
            (*thing).sprite,
            (*thing).frame
        );
    }
    let sprframe = &*sprdef
        .spriteframes
        .add(((*thing).frame & FF_FRAMEMASK) as usize);

    let (lump, flip): (c_int, c_int);
    if sprframe.rotate == 0 {
        // Use single rotation for all views.
        lump = sprframe.lump[0] as c_int;
        flip = sprframe.flip[0] as c_int;
    } else {
        // Choose a different rotation based on player view.
        let ang = R_PointToAngle(pos.x, pos.y);
        let rot = ((ang
            .wrapping_sub(pos.angle)
            .wrapping_add((ANG45 / 2) * 9))
            >> 29) as usize;
        lump = sprframe.lump[rot] as c_int;
        flip = sprframe.flip[rot] as c_int;
    }

    // Calculate edges of the shape.
    let mut tx = tx - *spriteoffset.add(lump as usize);
    let x1 = (centerxfrac + FixedMul(tx, xscale)) >> FRACBITS;

    // Off the right side?
    if x1 > viewwidth { return; }

    tx += *spritewidth.add(lump as usize);
    let x2 = ((centerxfrac + FixedMul(tx, xscale)) >> FRACBITS) - 1;

    // Off the left side.
    if x2 < 0 { return; }

    // Store information in a vissprite.
    let vis = new_vis_sprite();
    (*vis).mobjflags = (*thing).flags as c_int;
    (*vis).scale = xscale << detailshift;
    (*vis).gx = pos.x;
    (*vis).gy = pos.y;
    (*vis).gz = pos.z;
    (*vis).gzt = pos.z + *spritetopoffset.add(lump as usize);
    (*vis).texturemid = (*vis).gzt - viewz;
    (*vis).x1 = if x1 < 0 { 0 } else { x1 };
    (*vis).x2 = if x2 >= viewwidth { viewwidth - 1 } else { x2 };
    let iscale = FixedDiv(FRACUNIT, xscale);

    if flip != 0 {
        (*vis).startfrac = *spritewidth.add(lump as usize) - 1;
        (*vis).xiscale = -iscale;
    } else {
        (*vis).startfrac = 0;
        (*vis).xiscale = iscale;
    }

    if(*vis).x1 > x1 { (*vis).startfrac += (*vis).xiscale * ((*vis).x1 - x1); }
    (*vis).patch = lump;

    // Get light level.
    if (*thing).flags & MF_SHADOW != 0 {
        // Shadow draw.
        (*vis).colormap = ptr::null_mut();
    } else if !fixedcolormap.is_null() {
        // Fixed map.
        (*vis).colormap = fixedcolormap;
    } else if (*thing).frame & FF_FULLBRIGHT != 0 {
        // Full bright.
        (*vis).colormap = colormaps;
    } else {
        // Diminished light.
        let mut index = (xscale >> (LIGHTSCALESHIFT - detailshift as u32)) as usize;
        if index >= MAXLIGHTSCALE { index = MAXLIGHTSCALE - 1; }
        (*vis).colormap = *spritelights.add(index);
    }
}

/// Add all things in a sector to the vissprite list during BSP traversal.
///
/// Called once per unique sector encountered while traversing the BSP tree.
/// Uses `sec.validcount` to skip sectors that were already processed this
/// frame (a sector can appear in multiple subsectors). Sets `spritelights`
/// from the sector's light level, then calls `R_ProjectSprite` for every
/// thing in the sector's thing list.
/// Exported as `#[no_mangle]` for C callers.
///
/// # Safety
/// - `sec` must be a valid, non-null `sector_t` pointer.
/// - `validcount`, `scalelight`, `extralight` must be initialised for the
///   current frame before this function is called.
///
/// The pre-move export symbol is kept with `#[export_name]` below;
/// `r_bsp` imports the upstream name through the root shim.
#[doc(alias = "R_AddSprites")]
#[export_name = "R_AddSprites"]
pub unsafe extern "C" fn add_sprites(sec: *mut sector_t) {
    let sec = &*sec;

    // BSP is traversed by subsector.
    // A sector might have been split into several subsectors during BSP building.
    // Thus we check whether it's already added.
    if sec.validcount == validcount { return; }

    // Well, now it will be done.
    (*(sec as *const sector_t as *mut sector_t)).validcount = validcount;

    let lightnum = (sec.lightlevel >> LIGHTSEGSHIFT as i16) as c_int + extralight;

    if lightnum < 0 { spritelights = scalelight[0].as_mut_ptr(); }
    else if lightnum >= LIGHTLEVELS as c_int { spritelights = scalelight[LIGHTLEVELS - 1].as_mut_ptr(); }
    else { spritelights = scalelight[lightnum as usize].as_mut_ptr(); }

    // Handle all things in sector.
    let mut thing = sec.thinglist as *mut crate::doom::c_ffi::mobj_t;
    while !thing.is_null() {
        project_sprite(thing as *mut c_void);
        thing = (*thing).snext as *mut crate::doom::c_ffi::mobj_t;
    }
}

#[cfg(test)]
mod tests
{
    use std::collections::HashSet;

    use super::super::state::{overflowsprite, vissprite_p, vissprites};
    use super::{clear_sprites, new_vis_sprite, vissprites_pool_base, vissprites_pool_end};
    use crate::doom::compat::complevel::{live_complevel, set_live_complevel, Complevel};
    use crate::doom::violations::ENGINE_STATICS_TEST_LOCK as LOCK;

    //* Boom-tier overflow survival (F2-M3-T4): 300 pool claims blow past
    //* the vanilla 128 cap; every claim must land in the grown heap pool,
    //* none in the discard sentinel. Direct API drive under the engine
    //* lock (the full R_ProjectSprite path needs a rendered map; the
    //* allocator + grow are the limit-bearing surface under test).
    #[test]
    fn vissprite_pool_survives_past_the_vanilla_cap_at_boom()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let vissprite_p_b = vissprite_p;
            let heap_b = (
                super::super::state::VISSPRITES_HEAP,
                super::super::state::VISSPRITES_HEAP_CAP,
                super::super::state::VISSPRITES_LIVE_BASE,
                super::super::state::VISSPRITES_LIVE_CAP,
            );
            let tier_b = live_complevel();

            set_live_complevel(Complevel::Boom);
            clear_sprites();
            assert_ne!(
                vissprites_pool_base(),
                std::ptr::addr_of_mut!(vissprites[0]),
                "the Boom frame must write the heap pool"
            );
            let overflow = std::ptr::addr_of_mut!(overflowsprite);
            let mut seen: HashSet<usize> = HashSet::new();
            for _ in 0..300
            {
                let vis = new_vis_sprite();
                assert_ne!(vis, overflow, "no claim may fall into the discard sentinel");
                assert!(seen.insert(vis as usize), "pool slots must be distinct");
            }
            // The base reads the LIVE backing: two growths (128 -> 256 ->
            // 512) moved the pool mid-drive, and the watermark counts
            // from the final base.
            let base = vissprites_pool_base();
            assert_eq!(vissprite_p.offset_from(base), 300);
            assert!(vissprites_pool_end().offset_from(base) >= 300);

            // Restore.
            set_live_complevel(tier_b);
            (
                super::super::state::VISSPRITES_HEAP,
                super::super::state::VISSPRITES_HEAP_CAP,
                super::super::state::VISSPRITES_LIVE_BASE,
                super::super::state::VISSPRITES_LIVE_CAP,
            ) = heap_b;
            vissprite_p = vissprite_p_b;
        }
    }

    //* The Vanilla arm keeps the M2 shape verbatim: claim 129 reads the
    //* discard sentinel, the static array stays the whole pool.
    #[test]
    fn vissprite_pool_still_overflows_at_the_vanilla_cap()
    {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe
        {
            let vissprite_p_b = vissprite_p;
            let tier_b = live_complevel();

            set_live_complevel(Complevel::Vanilla);
            clear_sprites();
            assert_eq!(
                vissprites_pool_base(),
                std::ptr::addr_of_mut!(vissprites[0]),
                "the Vanilla frame must write the static pool"
            );
            vissprite_p = std::ptr::addr_of_mut!(vissprites[0]).add(128);
            let vis = new_vis_sprite();
            assert_eq!(
                vis,
                std::ptr::addr_of_mut!(overflowsprite),
                "the vanilla overflow must still redirect to the discard sentinel"
            );

            set_live_complevel(tier_b);
            vissprite_p = vissprite_p_b;
        }
    }
}

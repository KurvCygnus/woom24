//! Plat state and vocabulary: the `repr(C)` `plat_t` thinker state,
//! the fixed-size `activeplats` table, and the movement/type/return
//! constants -- bit-exact with the data half of
//! `vendor/doomgeneric/p_plats.c` and `p_local.h`.

#![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]

use std::os::raw::c_int;

use crate::doom::m_fixed::{fixed_t, FRACUNIT};
use crate::doom::p_lights::sector_t;
use crate::doom::p_tick::thinker_t;

/// Default platform movement speed: 1 fixed-point unit per tic.
///
/// Individual platform types multiply or divide this value:
/// `downWaitUpStay` uses `PLATSPEED * 4`, `blazeDWUS` uses `PLATSPEED * 8`,
/// and `raiseAndChange`/`raiseToNearestAndChange` use `PLATSPEED / 2`.
/// Widened to `pub(crate)` for the generalized lift spawner
/// (`p_genlin`, boom p_genlin.c:562-578: 2/4/8/16).
pub const PLATSPEED: fixed_t = FRACUNIT;

/// Unitless platform wait count; multiplied by `TICRATE` at call sites to give
/// the actual wait duration in tics (3 × 35 = 105 tics ≈ 3 s at 35 Hz).
/// Widened to `pub(crate)` for the generalized lift spawner's delay table
/// (`boom p_genlin.c:581-595`).
pub const PLATWAIT: c_int = 3;

/// Maximum number of simultaneously active platform thinkers.
///
/// Matches `MAXPLATS` in `p_local.h`.  If all slots are full,
/// [`P_AddActivePlat`](crate::doom::p_plats::P_AddActivePlat) calls `I_Error`
/// and the engine aborts.
pub(super) const MAXPLATS: usize = 30;

// result_e enum values returned by T_MovePlane.
/// `T_MovePlane` result: the floor moved without incident.
pub(super) const result_ok: c_int = 0;
/// `T_MovePlane` result: the floor crushed something while moving.
pub(super) const result_crushed: c_int = 1;
/// `T_MovePlane` result: the floor reached its destination height.
pub(super) const result_pastdest: c_int = 2;

// plat_e enum values — current platform motion state.
/// Platform is moving upward toward `high`.
pub(super) const up: c_int = 0;
/// Platform is moving downward toward `low`.
pub const down: c_int = 1;
/// Platform has reached a target and is counting down before reversing.
pub(super) const waiting: c_int = 2;
/// Platform has been suspended; its thinker callback is suppressed.
pub(super) const in_stasis: c_int = 3;

// plattype_e enum values — platform behaviour types.
/// Perpetually bounces between the lowest and highest surrounding floor heights.
pub(super) const perpetualRaise: c_int = 0;
/// Lowers to the lowest surrounding floor, waits, then rises back and stops.
pub(super) const downWaitUpStay: c_int = 1;
/// Rises by `amount` units while matching the front sidedef's floor texture,
/// then stops.
pub(super) const raiseAndChange: c_int = 2;
/// Rises to the next higher surrounding floor while matching texture, then
/// stops.
pub(super) const raiseToNearestAndChange: c_int = 3;
/// Like [`downWaitUpStay`] but at twice the speed (`PLATSPEED * 8`).
pub(super) const blazeDWUS: c_int = 4;

//* Generalized plat thinker types (boom p_spec.h:352-353) -- consumed by
//* the p_genlin lift spawner (F3-B item 1b); `genLift` joins
//* `T_PlatRaise`'s remove-at-top list, `genPerpetual` rides the vanilla
//* oscillation state machine unchanged (`boom p_plats.c:98-108`). Values
//* continue the local enum; nothing serializes or index-matches them.
/// `genLift`: a generalized lift (one down-wait-up stroke).
pub const genLift: c_int = 5;
/// `genPerpetual`: a generalized perpetual lift (oscillates).
pub const genPerpetual: c_int = 6;

/// Per-sector thinker for an active platform mover.
///
/// Allocated via `Z_Malloc` and linked into the thinker list.  The `thinker`
/// field must be at offset 0 (verified by the compile-time assertions in
/// `layout_checks`) so that a `*mut plat_t` can be cast safely to
/// `*mut thinker_t`.
///
/// Layout matches the C `plat_t` struct.  The overall size is 72 bytes on
/// 64-bit targets.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct plat_t
{
    /// Thinker header — must be at offset 0.
    pub thinker: thinker_t,
    /// The sector whose floor this thinker is moving.
    pub sector: *mut sector_t,
    /// Current movement speed in fixed-point units per tic.
    pub speed: fixed_t,
    /// Lower target height (destination when moving down).
    pub low: fixed_t,
    /// Upper target height (destination when moving up).
    pub high: fixed_t,
    /// Total tics to wait at a target before reversing (set from `PLATWAIT`).
    pub wait: c_int,
    /// Remaining tics in the current wait period; decremented each tic.
    pub count: c_int,
    /// Current motion state: one of `up`, `down`, `waiting`, `in_stasis`.
    pub status: c_int,
    /// Saved status used to resume after stasis.
    pub oldstatus: c_int,
    /// Non-zero if the platform damages things it crushes (unused for plats).
    pub crush: c_int,
    /// Linedef tag that activated this platform.
    pub tag: c_int,
    /// Platform behaviour type (one of the `plattype_e` integer constants).
    pub r#type: c_int,
}

#[cfg(target_pointer_width = "64")]
mod layout_checks
{
    use super::*;
    const _: () = assert!(std::mem::size_of::<plat_t>() == 72);
    const _: () = assert!(std::mem::offset_of!(plat_t, thinker) == 0);
    const _: () = assert!(std::mem::offset_of!(plat_t, sector) == 24);
    const _: () = assert!(std::mem::offset_of!(plat_t, speed) == 32);
    const _: () = assert!(std::mem::offset_of!(plat_t, low) == 36);
    const _: () = assert!(std::mem::offset_of!(plat_t, high) == 40);
    const _: () = assert!(std::mem::offset_of!(plat_t, wait) == 44);
    const _: () = assert!(std::mem::offset_of!(plat_t, count) == 48);
    const _: () = assert!(std::mem::offset_of!(plat_t, status) == 52);
    const _: () = assert!(std::mem::offset_of!(plat_t, oldstatus) == 56);
    const _: () = assert!(std::mem::offset_of!(plat_t, crush) == 60);
    const _: () = assert!(std::mem::offset_of!(plat_t, tag) == 64);
    const _: () = assert!(std::mem::offset_of!(plat_t, r#type) == 68);
}

/// Table of all currently active platform thinkers.
///
/// Null entries represent free slots.
/// [`P_AddActivePlat`](crate::doom::p_plats::P_AddActivePlat) fills the first
/// null slot;
/// [`P_RemoveActivePlat`](crate::doom::p_plats::P_RemoveActivePlat) nulls the
/// matching slot.  Unlike ceilings, overflowing this table is a fatal error.
///
/// Exported as `activeplats` for C linkage.
#[no_mangle]
pub static mut activeplats: [*mut plat_t; MAXPLATS] = [std::ptr::null_mut(); MAXPLATS];

// ---------------------------------------------------------------------------
// Boom-tier active-plat table (F2-M3-T4, `Feature::LimitRemoval`)
// ---------------------------------------------------------------------------

/// Heap backing of the active-plat table at the Boom tier
/// (doubling-grown from the vanilla width); null at Vanilla and until
/// the first Boom-tier `P_AddActivePlat` overflow-append. Boom removes
/// the plat limit by moving the table to a linked list
/// (`boom p_plats.c:41, 393-399`); this port keeps the table shape and
/// grows it instead -- `plat_t` is layout-pinned (72 bytes, savegame
/// read field-wise), so Boom's `plat->list` backpointer cannot be added,
/// and a growable table is behaviorally equivalent (unbounded plats,
/// hole-reuse scan order preserved).
pub(crate) static mut ACTIVEPLATS_HEAP: *mut *mut plat_t = std::ptr::null_mut();

/// Capacity of [`ACTIVEPLATS_HEAP`] in slots (0 while null).
pub(crate) static mut ACTIVEPLATS_HEAP_CAP: usize = 0;

/// Live extent of the heap table (slots may be null holes); 0 while null.
pub(crate) static mut ACTIVEPLATS_HEAP_LEN: usize = 0;

/// The table the level currently reads and writes; null at Vanilla
/// (accessors fall back to the static array, so the vanilla path reads
/// exactly the pre-T4 values).
pub(crate) static mut ACTIVEPLATS_LIVE_BASE: *mut *mut plat_t = std::ptr::null_mut();

/// Live extent of the current table (0 = the vanilla fallback, whose
/// extent is the M2 cap query).
pub(crate) static mut ACTIVEPLATS_LIVE_LEN: usize = 0;

/// Slot `i` of the live active-plat table.
///
/// # Safety
///
/// `i` must be below [`activeplats_extent`].
pub(crate) unsafe fn activeplats_at(i: usize) -> *mut plat_t
{
    *activeplats_base().add(i)
}

/// Write `plat` into slot `i` of the live table (null clears the slot).
///
/// # Safety
///
/// `i` must be below [`activeplats_extent`].
pub(crate) unsafe fn activeplats_set(i: usize, plat: *mut plat_t)
{
    *activeplats_base().add(i) = plat;
}

/// Base of the live active-plat table (heap backing at Boom, else the
/// static array).
#[inline]
fn activeplats_base() -> *mut *mut plat_t
{
    let base = unsafe { ACTIVEPLATS_LIVE_BASE };
    if base.is_null() { unsafe { std::ptr::addr_of_mut!(activeplats[0]) } } else { base }
}

/// Live extent of the active-plat table (the scan bound of all four
/// table operations). At Vanilla this is the M2 query answered with
/// today's 30 slots; at Boom it follows the grown heap table.
#[inline]
pub(crate) fn activeplats_extent() -> usize
{
    let len = unsafe { ACTIVEPLATS_LIVE_LEN };
    if len == 0 { crate::doom::compat::limits::max_plats() } else { len }
}

/// Append `plat` past the live extent of the Boom heap table, growing
/// it by doubling when full. Callers reach this only after the
/// hole-scan found no free slot at the Boom tier; the vanilla width is
/// carried over on the first append out of the static array (which is
/// never freed), and a level reset rewinds the live extent to the
/// persistent (empty) heap table.
///
/// # Safety
///
/// Boom-tier only (`Feature::LimitRemoval`): callers branch on the
/// capability before reaching here.
pub(crate) unsafe fn activeplats_pool_push(plat: *mut plat_t)
{
    if ACTIVEPLATS_HEAP.is_null()
    {
        // First ever append: carry the full static table over (the
        // hole-scan just found it full) and grow past it.
        let old_extent = crate::doom::compat::limits::max_plats();
        let new_cap = old_extent * 2;
        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<*mut plat_t>(new_cap);
        std::ptr::copy_nonoverlapping(std::ptr::addr_of!(activeplats[0]), fresh, old_extent);
        ACTIVEPLATS_HEAP = fresh;
        ACTIVEPLATS_HEAP_CAP = new_cap;
        ACTIVEPLATS_LIVE_BASE = fresh;
        ACTIVEPLATS_HEAP_LEN = old_extent;
        ACTIVEPLATS_LIVE_LEN = old_extent;
    }
    else if ACTIVEPLATS_LIVE_BASE.is_null()
    {
        // Reattach the persistent heap table after a level reset.
        ACTIVEPLATS_LIVE_BASE = ACTIVEPLATS_HEAP;
        ACTIVEPLATS_LIVE_LEN = ACTIVEPLATS_HEAP_LEN;
    }
    if ACTIVEPLATS_LIVE_LEN == ACTIVEPLATS_HEAP_CAP
    {
        let new_cap = ACTIVEPLATS_HEAP_CAP * 2;
        let fresh = crate::doom::compat::pool::alloc_zeroed_elems::<*mut plat_t>(new_cap);
        std::ptr::copy_nonoverlapping(ACTIVEPLATS_HEAP, fresh, ACTIVEPLATS_HEAP_CAP);
        crate::doom::compat::pool::free_elems(ACTIVEPLATS_HEAP, ACTIVEPLATS_HEAP_CAP);
        ACTIVEPLATS_HEAP = fresh;
        ACTIVEPLATS_HEAP_CAP = new_cap;
        ACTIVEPLATS_LIVE_BASE = fresh;
    }
    *ACTIVEPLATS_LIVE_BASE.add(ACTIVEPLATS_LIVE_LEN) = plat;
    ACTIVEPLATS_HEAP_LEN = ACTIVEPLATS_LIVE_LEN + 1;
    ACTIVEPLATS_LIVE_LEN += 1;
}

/// Rewind the Boom heap table for a fresh level (capacity persists);
/// no-op at Vanilla. Called from `P_SpawnSpecials`'s table clear.
pub(crate) fn activeplats_pool_reset()
{
    unsafe
    {
        ACTIVEPLATS_HEAP_LEN = 0;
        ACTIVEPLATS_LIVE_LEN = 0;
        ACTIVEPLATS_LIVE_BASE = std::ptr::null_mut();
    }
}

#[cfg(test)]
mod tests
{
    use crate::doom::p_plats::plat_t;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    const PLAT_T_SIZEOF: usize = 72;
    const PLAT_T_THINKER: usize = 0;
    const PLAT_T_SECTOR: usize = 24;
    const PLAT_T_SPEED: usize = 32;
    const PLAT_T_LOW: usize = 36;
    const PLAT_T_HIGH: usize = 40;
    const PLAT_T_WAIT: usize = 44;
    const PLAT_T_COUNT: usize = 48;
    const PLAT_T_STATUS: usize = 52;
    const PLAT_T_OLDSTATUS: usize = 56;
    const PLAT_T_CRUSH: usize = 60;
    const PLAT_T_TAG: usize = 64;
    const PLAT_T_TYPE: usize = 68;

    /// `plat_t` must keep the exact C layout (72 bytes): the thinker
    /// state is `Z_Malloc`-allocated by `size_of` and `p_saveg`
    /// reads the struct field-wise through the module-root path, so
    /// size and field offsets are load-bearing.
    #[test]
    fn plat_t_layout_matches_c()
    {
        let _g = LOCK.lock().unwrap();
        assert_eq!(std::mem::size_of::<plat_t>(), PLAT_T_SIZEOF);
        assert_eq!(std::mem::offset_of!(plat_t, thinker), PLAT_T_THINKER);
        assert_eq!(std::mem::offset_of!(plat_t, sector), PLAT_T_SECTOR);
        assert_eq!(std::mem::offset_of!(plat_t, speed), PLAT_T_SPEED);
        assert_eq!(std::mem::offset_of!(plat_t, low), PLAT_T_LOW);
        assert_eq!(std::mem::offset_of!(plat_t, high), PLAT_T_HIGH);
        assert_eq!(std::mem::offset_of!(plat_t, wait), PLAT_T_WAIT);
        assert_eq!(std::mem::offset_of!(plat_t, count), PLAT_T_COUNT);
        assert_eq!(std::mem::offset_of!(plat_t, status), PLAT_T_STATUS);
        assert_eq!(std::mem::offset_of!(plat_t, oldstatus), PLAT_T_OLDSTATUS);
        assert_eq!(std::mem::offset_of!(plat_t, crush), PLAT_T_CRUSH);
        assert_eq!(std::mem::offset_of!(plat_t, tag), PLAT_T_TAG);
        assert_eq!(std::mem::offset_of!(plat_t, r#type), PLAT_T_TYPE);
    }
}

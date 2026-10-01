//! The growable heap backing for the F2-M3-T4 limit pools. At the Boom
//! tier (`Feature::LimitRemoval`) every M2 pool -- visplanes, drawsegs,
//! vissprites, openings, spechit, plats -- moves from its static array
//! onto a zeroed heap buffer that doubles on demand, so the vanilla
//! arrays stay untouched (Vanilla tier byte-identical) while Boom
//! survives overflow exactly as the reference ports do (Boom's own
//! buffers are `realloc`-doubling or `calloc`-shaped; see annex §5).
//!
//! This module is only the allocation substrate: each pool module owns
//! its backing statics, its per-frame/per-level reset, and its growth
//! fixups (the openings fixup that rebases the drawsegs' stored
//! pointers is the non-trivial one). New elements read as zero --
//! matching both `calloc` (Boom's `new_visplane`, `realloc`-grown
//! tables in practice) and the static pools' `.bss` origin, so
//! never-initialized pool fields keep their vanilla zero pattern.

/// Allocate `len` elements of `T`, zeroed. `len == 0` yields a dangling
/// (non-null, unaligned-free) pointer, so "no buffer yet" stays
/// representable without a separate null check at every accessor.
///
/// Aborts through the allocator's OOM handler on failure -- pool
/// exhaustion by doubling is an allocation failure, not a game state.
pub(crate) fn alloc_zeroed_elems<T>(len: usize) -> *mut T
{
    if len == 0 { return std::ptr::NonNull::<T>::dangling().as_ptr(); }
    let layout = std::alloc::Layout::array::<T>(len).expect("pool layout overflow");
    let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
    if ptr.is_null() { std::alloc::handle_alloc_error(layout); }
    ptr.cast::<T>()
}

/// Free a buffer from [`alloc_zeroed_elems`] (same type, same length).
///
/// # Safety
///
/// `ptr` must have come from [`alloc_zeroed_elems::<T>`] with `len`
/// elements and must not be freed twice; it must not be the dangling
/// zero-length pointer.
pub(crate) unsafe fn free_elems<T>(ptr: *mut T, len: usize)
{
    if len == 0 { return; }
    let layout = std::alloc::Layout::array::<T>(len).expect("pool layout overflow");
    std::alloc::dealloc(ptr.cast(), layout);
}

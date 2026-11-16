//! The movement collision scratchpad: process-global state written by
//! `move_.rs`'s `check_position` / `teleport_move` and read by the
//! blockmap callbacks (`pit_check_line`, `pit_check_thing`), carried
//! verbatim from the monolithic `p_map.rs` with upstream names retained
//! (data tier; the F10 wave B2b renaming scope is functions only). The
//! `TeleptMobj` alias is the shared vocabulary for the cross-module
//! `p_inter` / `p_mobj` calls that expect `p_telept`'s local `mobj_t`.

#![allow(non_upper_case_globals)]

use std::ffi::c_int;
use std::ptr;

use crate::doom::c_ffi::{line_t, mobj_t};
use crate::doom::m_fixed::fixed_t;

use super::consts::{DEH_DEFAULT_SPECIES_INFIGHTING, MAXSPECIALCROSS};

/// Type alias used when calling functions in `p_telept` that expect its own
/// local `mobj_t` definition (all `#[repr(C)]` layouts are identical).
pub(super) type TeleptMobj = crate::doom::p_telept::mobj_t;

/// Axis-aligned bounding box of the thing currently being position-checked.
///
/// Set by `check_position` / `teleport_move` before iterating over
/// blockmap cells. Indices follow `BBox` (TOP, BOTTOM, LEFT, RIGHT).
#[no_mangle]
pub static mut tmbbox: [fixed_t; 4] = [0; 4];

/// Pointer to the map object currently being tested by `check_position`.
///
/// Used by the blockmap iterator callbacks (`pit_check_thing`,
/// `pit_check_line`) to access the moving object without passing it through
/// the C-style function-pointer interface.
#[no_mangle]
pub static mut tmthing: *mut mobj_t = ptr::null_mut();

/// Cached copy of `tmthing->flags` for the current position check.
///
/// Avoids repeated pointer dereferences inside tight blockmap loops.
#[no_mangle]
pub(crate) static mut tmflags: i64 = 0;

/// Destination x-coordinate being tested in the current position check.
#[no_mangle]
pub static mut tmx: fixed_t = 0;

/// Destination y-coordinate being tested in the current position check.
#[no_mangle]
pub static mut tmy: fixed_t = 0;

/// Whether the teleport in flight may stomp (kill anything occupying the
/// destination), latched once by `teleport_move` before the blockmap
/// walk (`mbf p_map.c:97, 212-214` -- killough 8/9/98). The vanilla
/// inline `player || gamemap == 30` conjunction feeds the same latch
/// below the Mbf tier, so the gate the stomp callback reads is
/// observably identical there.
#[no_mangle]
pub static mut telefrag: c_int = 0; // boolean

/// Set to non-zero by `try_move` when the gap between floor and ceiling
/// is large enough for the thing to fit, even if other constraints still
/// block the move.
///
/// Callers (e.g. floating monsters) read this to decide whether to keep
/// trying to ascend or descend rather than giving up entirely.
#[no_mangle]
pub static mut floatok: c_int = 0; // boolean

/// Highest floor height touched during the current position check.
///
/// Updated by `pit_check_line` as two-sided linedefs are crossed.
/// After `check_position` returns, this is the floor the thing would
/// stand on at the tested position.
#[no_mangle]
pub static mut tmfloorz: fixed_t = 0;

/// Lowest ceiling height encountered during the current position check.
///
/// Updated by `pit_check_line`. After `check_position` returns, this
/// is the ceiling height at the tested position.
#[no_mangle]
pub static mut tmceilingz: fixed_t = 0;

/// Lowest floor height seen across all contacted sectors during the check.
///
/// Monsters will not move to a position where `tmfloorz - tmdropoffz`
/// exceeds 24 map units unless they have `MF_DROPOFF` or `MF_FLOAT`.
#[no_mangle]
pub static mut tmdropoffz: fixed_t = 0;

/// killough 11/98 (`mbf p_map.c:707`, `felldown`): whether the move
/// `P_TryMove` just validated was a deliberate dropoff (more than 24
/// down, no gravity). MBF reads it in `P_Move`'s z-snap (`mbf
/// p_enemy.c:422-424`: a falling monster does not snap to the floor at
/// demo version 203). Never set below the MBF tier -- the write sits in
/// the MBF dropoff-clipping arm only.
#[no_mangle]
pub static mut felldown: bool = false;

/// The linedef that produced the current value of `tmceilingz`.
///
/// Missiles use this to avoid exploding against "sky hack" walls: if the
/// ceiling line's front sector has the sky flat, the missile silently
/// disappears instead of spawning a puff.
#[no_mangle]
pub static mut ceilingline: *mut line_t = ptr::null_mut();

/// killough 8/1/98 (`mbf p_map.c:74-76`): the linedef that last set
/// `tmfloorz`. Read only by `try_move`'s MBF `tmunstuck` escape arm
/// (`mbf p_map.c:724-726`); reset with the other scratchpad line
/// records by `check_position` (`mbf p_map.c:645`).
#[no_mangle]
pub static mut floorline: *mut line_t = ptr::null_mut();

/// killough 8/1/98 (`mbf p_map.c:74-76`): the linedef that BLOCKED (or
/// last narrowed the opening for) the move. Written at every tier -- at
/// Vanilla/Boom it only re-splits the door-stuck tail's `good != 0`
/// answer into bits, which that tail never reads -- and read by
/// MBF's `pr_opendoor` classification (`good & 1`, `mbf
/// p_enemy.c:412`). Reset by `check_position` (`mbf p_map.c:645`).
#[no_mangle]
pub static mut blockline: *mut line_t = ptr::null_mut();

/// killough 8/1/98 (`mbf p_map.c:78`, set `:647-650`): whether the
/// current position check may escape a sticky situation -- the mover is
/// a player's own mobj (not a voodoo doll) AND the tier carries MBF's
/// `demo_version >= 203` engine fixes. Always false below Mbf, so every
/// `tmunstuck &&` arm reduces to the vanilla unconditional block there.
#[no_mangle]
pub static mut tmunstuck: bool = false;

/// Array of special linedefs crossed during the current move attempt.
///
/// Filled by `pit_check_line`; processed by `try_move` once the move
/// is confirmed valid. Kept separate so specials are not triggered for
/// moves that ultimately fail.
#[no_mangle]
pub static mut spechit: [*mut line_t; MAXSPECIALCROSS] = [ptr::null_mut(); MAXSPECIALCROSS];

/// Number of valid entries currently in `spechit`.
#[no_mangle]
pub static mut numspechit: c_int = 0;

// ---------------------------------------------------------------------------
// Boom-tier spechit pool (F2-M3-T4, `Feature::LimitRemoval`)
// ---------------------------------------------------------------------------

/// Heap backing of the spechit table at the Boom tier (doubling-grown
/// from the vanilla width, `boom p_map.c:341-347` shape); null at
/// Vanilla and until the first Boom-tier store. The per-tic counter
/// [`numspechit`] resets every move attempt, but the backing persists
/// so repeated growth is amortized across a Boom demo.
pub(crate) static mut SPECHIT_HEAP: *mut *mut line_t = ptr::null_mut();

/// Capacity of [`SPECHIT_HEAP`] in slots (0 while null).
pub(crate) static mut SPECHIT_HEAP_CAP: usize = 0;

/// The table the current tic reads and writes; null at Vanilla
/// (accessors fall back to the static array, so the vanilla path reads
/// exactly the pre-T4 values).
pub(crate) static mut SPECHIT_LIVE_BASE: *mut *mut line_t = ptr::null_mut();

/// Live capacity of the tic's table (0 = the vanilla fallback).
pub(crate) static mut SPECHIT_LIVE_CAP: usize = 0;

// ---------------------------------------------------------------------------
// Runtime DEHacked-tunable global.
//
// Same class as `p_inter/state.rs`'s `deh_*` pickups: the reference's
// species-infighting switch (woof `deh_misc.c:110-117`), seeded to the
// vanilla off value, written by the DeHacked loader (`doom::deh::apply`)
// and read by `pit_check_thing`'s same-species missile gate -- the
// consumption site the reference names (`PIT_CheckThing`, `p_map.c`).
// ---------------------------------------------------------------------------

/// When 0, monsters of the same species cannot hurt each other with
/// projectiles; a `Misc` patch's `Monsters Infight = 221` sets it to 1.
pub static mut deh_species_infighting: c_int = DEH_DEFAULT_SPECIES_INFIGHTING;

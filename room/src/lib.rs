//! Top-level crate module for the `room` engine.
//!
//! `room` is a Rust port of `chocolate-doom`/`doomgeneric`.  This file is the
//! library crate root that re-exports the major subsystems:
//!
//! - [`audio`] - audio backend control plane ([`audio::AudioBackend`] trait,
//!   shell-installed factory) plus the pure SFX/music decoding helpers that
//!   replace the SDL2 audio plumbing in `i_sound.c` / `i_oplmusic.c`.
//! - [`doom`] - per-`.c`-file Rust ports living under `vendor/doomgeneric/`.
//! - [`headless`] - thread-local frame/tick counters used by the testing and
//!   benchmarking harnesses to run the engine without a window or audio device.
//! - [`types`] - cross-cutting FFI-safe type aliases (currently just the
//!   tri-state [`types::Boolean`] mirroring Doom's `unsigned int boolean`).
//!
//! The GPU/winit player lives in the `room-shell-native` shell crate
//! (`shells/native`); the struct-size dumper remains in
//! `src/bin/struct_sizes.rs`. Both, together with the test harness in
//! `doom::c_tests`, consume this crate.
//!
//! # Crate-wide lints
//!
//! Several lints are intentionally relaxed because the codebase is mid-port:
//! - `clippy::missing_safety_doc` - filled in progressively per-symbol; tracked
//!   by the documentation drive in `DOCUMENTING.md`.
//! - `dead_code`, `clashing_extern_declarations`, `private_interfaces` -
//!   symbols are defined for FFI completeness even when Rust does not yet
//!   call them, and a few `libc` prototypes intentionally differ.
//! - `unpredictable_function_pointer_comparisons` - Doom's thinker dispatch
//!   identifies thinkers by comparing their action function pointers; this is
//!   reliable within a single statically-linked binary.
//! - `clippy::not_unsafe_ptr_arg_deref` - many `extern "C"` ports accept raw
//!   pointers that the C callers (re)validate before invoking.
//! - `clippy::needless_range_loop`, `clippy::explicit_counter_loop` - direct
//!   index loops are kept where the originals were so the diff with C stays
//!   minimal; many arrays are `static mut` and would otherwise need
//!   `slice::from_raw_parts` wrappers.

// TODO: Add `# Safety` documentation to all unsafe functions.
#![allow(clippy::missing_safety_doc)]
// ! The C2Rust port shares the engine's simulation state through `static
// ! mut` globals (the vanilla `.bss` model). The 2024-edition
// ! `static_mut_refs` lint flags every access; rewriting them all to raw
// ! pointers is churn across the frozen sim modules, and the aliasing the
// ! lint guards against cannot occur -- the engine is single-threaded by
// ! design (determinism is a product constraint).
#![allow(static_mut_refs)]
// This crate is a C-to-Rust port. Many symbols are defined for FFI completeness
// but not yet called from Rust code; libc functions are redeclared with
// compatible-but-different types; and internal pointer types are intentionally
// less visible than their containing statics.
#![allow(dead_code, clashing_extern_declarations, private_interfaces)]
// Doom thinker dispatch compares function pointers for identity within a single
// binary, which is a well-understood and reliable pattern in this context.
#![allow(unpredictable_function_pointer_comparisons)]
// This is a C-to-Rust port: extern "C" functions routinely take raw pointer
// arguments that are dereferenced in the body. The C callers ensure validity.
#![allow(clippy::not_unsafe_ptr_arg_deref)]
// C-style indexed loops are idiomatic in this port; many arrays are static mut,
// so converting to iterators would require from_raw_parts complexity.
#![allow(clippy::needless_range_loop, clippy::explicit_counter_loop)]

pub mod audio;

pub mod doom;

pub mod headless;

pub mod types;

/// No-op doomgeneric platform callbacks for the unit-test binary.
///
/// The unit tests link the engine library without the real platform layer
/// (`shells/native` — the platform layer crate, which defines the real
/// `DG_*` callbacks), so the test binary cannot resolve them on its own.
/// Integration tests (`tests/demo_playthrough.rs`) carry their own
/// copies of these stubs; this module only exists under `cfg(test)` and is
/// never part of the shipped library.
#[cfg(test)]
mod dg_test_stubs
{
    #[no_mangle]
    extern "C" fn DG_Init() {}

    #[no_mangle]
    extern "C" fn DG_DrawFrame() {}

    #[no_mangle]
    extern "C" fn DG_SleepMs(_ms: u32) {}

    #[no_mangle]
    extern "C" fn DG_GetTicksMs() -> u32 { 0 }

    #[no_mangle]
    extern "C" fn DG_GetKey(_pressed: *mut i32, _doom_key: *mut u8) -> i32 { 0 }

    #[no_mangle]
    extern "C" fn DG_SetWindowTitle(_title: *const std::ffi::c_char) {}
}

// Re-export `dhat` when the `dhat-heap` Cargo feature is enabled so binaries
// can install the heap profiler without listing `dhat` as a direct dependency.
#[cfg(feature = "dhat-heap")]
pub use dhat;

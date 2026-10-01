//! F1 M3 — Wide-mode frame anchors (its own test binary on purpose, exactly
//! like `video_anchor.rs`: one engine per process is the only shape where a
//! golden is a function of the tree alone).
//!
//! Two Wide configs, each pinned by a BLESS-captured deterministic frame-hash
//! golden (FNV-1a 64 over the presented BGRA bytes) plus a frozen final
//! simulation state:
//!
//! 1. `854x480 Wide fov=100` (validates to a 856-wide raster) — applied
//!    BEFORE the drive, the boot-time shape (`?aspect=wide&fov=100` /
//!    `-aspect wide -fov 100`).
//! 2. `1280x720 Wide fov=90` — applied MID-GAME at gametic 1200, the live
//!    reconfiguration shape (`woom24_set_video` / a second argv apply).
//!
//* Both configs run serially in ONE test function on purpose: the boot is
//* strictly once per process (the shared harness's first-boot-wins latch)
//* and every `video_cfg::apply` mutates process-global renderer state, so
//* the fixed order is part of the golden's provenance — the same shape the
//* `video_raster` sweep uses. Phase 2's goldens are therefore functions of
//* (tree, phase-1 drive, phase-2 apply, settle pumps); every step of that
//* sequence is itself deterministic on the shared fake clock (the engine's
//* `TryRunTics` input waits and the `D_Display` wipe loop advance the same
//* fake timeline, never wall time).
//!
//* BLESS provenance (2026-09-30, commit fbaad67 tree + the Task 4 shell
//* entry, which touches no engine code): captured with the exact drive
//* below — boot, apply, exact-cadence drive to gametic 1200, 2 settle
//* pumps at +35 ms each (phase 2: apply, then the same 2 settle pumps).
//* The constants were pasted from one BLESS run and re-verified identical
//* across two further consecutive runs of the frozen file.
//!
//* Sim-isolation coverage: the frozen FinalStates are the empirical pin — a
//* Wide-path change that leaks into the simulation moves them while the
//! frame goldens move only on render changes (and vice versa). Phase 1's
//! state equals the canonical `EXPECTED` (frame_split_common) on every
//! field except `rndindex` 69 -> 93: the documented pre-drive
//! non-default-raster attract shift, reproduced under pure VanillaStretch
//! at the same raster (Tasks 1-3 report deviation 5) — it predates M3 and
//! is mode-independent, which is also why `EXPECTED` itself is NOT asserted
//! here. Structurally, `video_cfg`'s `LIVE_FOV`/`LIVE_WIDE` are private
//! statics behind accessor functions with no `p_*`/`g_*` path (reviewer
//! check, F1 M3 plan Task 5 Step 2).

#![allow(non_snake_case, non_upper_case_globals)]

// This binary only drives `boot`/`run`/`capture`/`assert_matches` from the
// shared harness; the canonical-`EXPECTED` compare half
// (`assert_matches_expected`) belongs to the frame/pump-split binaries and is
// unused here by design (the anchors freeze their own per-config states).
#[allow(dead_code)]
mod frame_split_common;

use frame_split_common::boot;

use room::doom::video_cfg::{self, AspectMode, VideoConfig};

/// FNV-1a 64-bit over the presented BGRA bytes. Hand-rolled (instead of
/// `std::hash::DefaultHasher`) so the golden stays stable across std
/// versions — same shape as `video_anchor.rs`'s local copy.
fn hash_frame(bytes: &[u8]) -> u64
{
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes
    {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Byte hash (FNV-1a 64) of the presented frame after the phase-1 drive:
/// boot, apply `854x480 Wide fov=100` (raster validates to 856x480, present
/// buffer pass-through at the raster's own size), the exact-cadence drive to
/// gametic 1200, then 2 settle pumps at +35 ms. BLESS 2026-09-30.
const GOLDEN_WIDE_854X480_FOV100: u64 = 0x075da851aadee659;

/// Byte hash of the presented frame after the phase-2 switch: apply
/// `1280x720 Wide fov=90` mid-game (after phase 1's full drive), then the
/// same 2 settle pumps at +35 ms. BLESS 2026-09-30.
const GOLDEN_WIDE_1280X720_FOV90: u64 = 0x78a48f8879973935;

/// Final simulation state at the end of the phase-1 drive (captured together
/// with [`GOLDEN_WIDE_854X480_FOV100`]); see the module doc for the
/// `rndindex` 93 provenance.
static STATE_WIDE_854X480_FOV100: frame_split_common::FinalState =
    frame_split_common::FinalState
    {
        gametic: 1200,
        leveltime: 1029,
        gamestate: 0,
        rndindex: 93,
        prndindex: 122,
        health: 65,
        armorpoints: 85,
        killcount: 11,
        readyweapon: 2,
        ammo: [39, 8, 0, 0],
        mo_x: 70314354,
        mo_y: 60036173,
        mo_z: 3670016,
        mo_angle: 2248146944,
    };

/// Final simulation state after the phase-2 switch and settle pumps (the sim
/// advances through the pumps; captured together with
/// [`GOLDEN_WIDE_1280X720_FOV90`]).
static STATE_WIDE_1280X720_FOV90: frame_split_common::FinalState =
    frame_split_common::FinalState
    {
        gametic: 1216,
        leveltime: 1045,
        gamestate: 0,
        rndindex: 109,
        prndindex: 224,
        health: 65,
        armorpoints: 85,
        killcount: 12,
        readyweapon: 2,
        ammo: [39, 15, 0, 0],
        mo_x: 65407114,
        mo_y: 59264068,
        mo_z: 3670016,
        mo_angle: 2248146944,
    };

/// Pumps `n` render frames on the shared fake clock (+35 ms each — one
/// render step at the engine's 35 Hz cadence per pump), so a freshly applied
/// config's deferred view rebuild (`setsizeneeded` -> `R_ExecuteSetViewSize`
/// on the next `D_Display`) executes and the presented frame carries the
/// applied projection in its settled shape. The tics the engine pumps across
/// these frames (and its internal clock consumption in `TryRunTics`) are
/// part of the frozen golden's provenance.
fn pump_settle(frames: u32)
{
    for _ in 0..frames
    {
        let t = frame_split_common::clock() + 35;
        frame_split_common::set_clock(t);
        room::doom::d_main::doomgeneric_frame(t);
    }
}

/// The FNV-1a 64 hash of the current doomgeneric present buffer.
fn hash_presented() -> u64
{
    let (dg_w, dg_h) = room::doom::doomgeneric::dg_res();
    let bytes = unsafe
    {
        let ptr = room::doom::doomgeneric::DG_ScreenBuffer as *const u8;
        assert!(!ptr.is_null(), "DG_ScreenBuffer must be allocated after boot");
        std::slice::from_raw_parts(ptr, dg_w * dg_h * 4)
    };
    hash_frame(bytes)
}

#[test]
fn wide_frame_anchors_match_the_blessed_goldens()
{
    boot();

    // -- Phase 1: boot-time Wide shape ---------------------------------------
    // 854 validates to 856 (widths round up to a multiple of 4, crispy
    // i_video.c:1769-1772); the present buffer passes through at the raster's
    // own size (>= the 640x400 present target).
    video_cfg::apply(VideoConfig::new(854, 480, AspectMode::Wide, 100))
        .expect("phase-1 config must validate and apply");
    assert!(video_cfg::live_aspect_wide(), "phase 1 must run Wide");
    assert_eq!(video_cfg::live_fov(), 100);
    let state1 = frame_split_common::run(false);
    pump_settle(2);
    assert_eq!(
        room::doom::doomgeneric::dg_res(),
        (856, 480),
        "phase-1 present must be the validated 856x480 raster"
    );
    let got = hash_presented();
    assert_eq!(
        got, GOLDEN_WIDE_854X480_FOV100,
        "854x480 Wide fov=100 frame diverged from the blessed golden (FNV-1a {got:#018x})"
    );
    frame_split_common::assert_matches(&state1, &STATE_WIDE_854X480_FOV100, "wide_854x480_fov100");

    // -- Phase 2: live mid-game switch ---------------------------------------
    video_cfg::apply(VideoConfig::new(1280, 720, AspectMode::Wide, 90))
        .expect("phase-2 config must validate and apply");
    assert!(video_cfg::live_aspect_wide(), "phase 2 must run Wide");
    assert_eq!(video_cfg::live_fov(), 90);
    pump_settle(2);
    assert_eq!(
        room::doom::doomgeneric::dg_res(),
        (1280, 720),
        "phase-2 present must be the 1280x720 raster"
    );
    let state2 = frame_split_common::capture();
    let got = hash_presented();
    assert_eq!(
        got, GOLDEN_WIDE_1280X720_FOV90,
        "1280x720 Wide fov=90 frame diverged from the blessed golden (FNV-1a {got:#018x})"
    );
    frame_split_common::assert_matches(&state2, &STATE_WIDE_1280X720_FOV90, "wide_1280x720_fov90");
}

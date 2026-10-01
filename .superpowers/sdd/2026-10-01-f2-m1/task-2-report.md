# F2-M1 Task 2 Report — compat::demo detection policy + strict

**Date:** 2026-10-01
**Commit:** `feat(compat): demo detection policy - explicit, header, heuristic, strict (F2-M1)`
**Status:** COMPLETE. Execution plan `docs/specs/2026-10-01-f2-m1-complevel-execution.md`
Task 2; binding spec `docs/specs/2026-10-01-f2-m1-complevel-backbone.md`.

## What landed

- `room/src/doom/compat/demo.rs` (filled from the Task 1 stub):
  - `DetectOutcome { Format(DemoFormat), Unknown { demoversion: c_int } }` --
    `Unknown` carries the header byte so g_game reproduces its exact
    `c_printf3` context; compat never formats engine messages.
  - `DetectionPolicy { explicit: Option<DemoFormat>, strict: bool }` -- pure
    data; argv parsing stays in Task 3.
  - `walk(demo, tic)` -- level-block structure probe (13-byte header; tics
    to a `0x80` marker at a tic boundary; 1 marker byte; 7-byte level
    header; exact-consume accept).
  - `probe_longtics(demo) -> Option<DemoFormat>` -- walks under both tic
    widths; self-consistent only under 5-byte tics -> Longtics, only under
    4 -> Vanilla, else None.
  - `detect_outcome(demo, demoversion, policy, vanilla_version)` -- policy
    order: explicit > header byte (vanilla code -> Vanilla,
    `DOOM_191_VERSION` 111 -> Longtics) > heuristic; strict short-circuits
    to `Unknown` (caller raises).
  - Task 3 forward-stubs per plan note (c): `static mut EXPLICIT/STRICT` +
    accessors `explicit_format()` (None) / `strict_demo()` (false).
  - `#[cfg(test)] mod tests`: the seven plan tests plus one defaults pin
    (8 tests total).
- `room/src/doom/g_game/demo.rs` -- `do_play_demo` header check (former
  lines 421-440) rewired onto `detect_outcome`: `Format(Longtics)` ->
  `longtics = 1`, `Format(Vanilla)` -> `longtics = 0`, `Unknown` ->
  strict ? `I_Error` : exact `c_printf3` + `longtics = 0`. Imports gained
  `CStr`, `c_uint`, the compat::demo surface, `W_CheckNumForName`,
  `W_LumpLength`, `crate::i_error`; the function-local
  `use ...::DOOM_191_VERSION` (now unused there) was removed. Doc comment
  updated to describe the policy delegation. Nothing before/after the
  replaced chain was touched.
- `room/src/doom/compat/complevel.rs` -- the two review-nit doc fixes
  (below).

## Binding decisions (delegated points, disclosed)

1. **Strict `I_Error` placement: the caller (g_game), not compat.** The
   `Unknown` arm in `do_play_demo` branches on `policy.strict`:
   `i_error!`-facade `I_Error` vs `c_printf3`. Rationale: `I_Error` in this
   port takes a single pre-formatted C string, and the message bytes belong
   to g_game (the plan's own `DetectOutcome` doc: "compat never formats
   engine messages"); keeping compat pure also keeps the strict test a
   pure outcome assertion (no process-exit capture needed). The strict
   message text is the same message with the `%i/%i/%s` values filled via
   Rust formatting (identical rendered bytes to the printf output for
   these ASCII cases).
2. **Lump-length expression (plan note a) -- exact form used:**
   ```rust
   let lumpnum = W_CheckNumForName(defdemoname);            // c_int, -1 = absent
   let lump_len = if lumpnum < 0 { 0 } else { W_LumpLength(lumpnum as c_uint).max(0) as usize };
   let consumed = demo_p.offset_from(demobuffer) as usize;
   std::slice::from_raw_parts(demobuffer as *const u8, lump_len.max(consumed))
   ```
   The plan's `w_lump_length` name does not exist; the graduated API is
   `w_wad::W_LumpLength` (re-export of `cache::lump_length`, `c_uint` ->
   `c_int`). Absent-lump (-1, unreachable in practice since
   `W_CacheLumpName` just resolved the name) degrades to an empty slice,
   so the probe declines and the Unknown path behaves as today.

## TDD evidence (RED -> GREEN)

1. RED: tests written first against the stub-only module.
   `cargo test -p room --lib compat` -> `error[E0423]/E0432`:
   "unresolved imports `super::detect_outcome`, `super::explicit_format`,
   `super::probe_longtics`, `super::strict_demo`, `super::DetectOutcome`,
   `super::DetectionPolicy`" -- failing because the feature is missing.
2. GREEN: implementation added; same command -> `test result: ok. 10
   passed; 0 failed` (7 plan tests + defaults pin + 2 Task 1 mod tests).
   The RED run caught one real implementation bug before it could ship
   (see deviation 1).

## Gates (sequential, bounded <=300 s, all exit 0)

- `cargo test -p room --lib compat`: 10 passed / 0 failed.
- `cargo build -p room`: Finished dev profile.
- Full `cargo test -p room`: 563 passed / 0 failed across all targets;
  lib 533 (525 + 8 new). **demo_playthrough 2/2 passed (15.2 s) -- the
  vanilla-header path is byte-identical; every golden unmoved** (scenario
  x21, frame/video suites all green).
- `cargo clippy -p room --all-targets`: 141 `^warning:` lines = exact
  baseline; zero warnings point into `compat/demo.rs`,
  `compat/complevel.rs`, or `g_game/demo.rs` (verified by grep). The 4
  warnings my first draft added (`repeat().take()` ->
  `iter::repeat_n`) were fixed within the task, not left.
- Extra (beyond gate): `cargo build -p room --target
  wasm32-unknown-unknown` -- the `room` LIB compiles clean on wasm; the
  build then fails at the `struct_sizes` BIN link stage. Stash-verified
  PRE-EXISTING (identical failure with all three Task 2 files stashed,
  i.e. on the Task 1 base). No new `extern "C"` declarations, no variadic
  FFI added; the printf goes through the per-arity `c_printf3` wrapper
  (wasm FFI rule holds).

## Deviations from the plan text (all disclosed)

1. **`walk` guard order fixed (plan bug, caught by the RED test).** The
   plan's walk checks `pos + tic > demo.len()` BEFORE inspecting
   `demo[pos]`, so a demo ending with the `0x80` marker at a tic boundary
   (i.e. every well-formed single-level demo) fails BOTH walks and the
   plan's own `unknown_header_heuristic_probe_detects_longtics` fixture
   can never detect anything. Minimal reorder: the marker byte is
   inspected whenever any byte remains; only non-marker positions require
   a full tic (matching the reader, which checks the marker before each
   tic read). Flagged with a `// !` comment at the site.
2. **Header fixture byte 109, not the plan's 90.** The plan's helper
   comment claimed "G_VanillaVersionCode for doom1_9 == 90"; the actual
   table (`g_game/dtmc.rs vanilla_version_code_for`) returns 109 for
   v1.9. The tests pass `vanilla_version` explicitly, so 109 keeps the
   plan's shape while matching engine truth.
3. **Heuristic-failure test asserts `Unknown { demoversion: 200 }`,** per
   the dispatcher briefing, which resolves the plan's elided
   "assert Format(Vanilla)" shorthand: the observable outcome is Unknown;
   "continue-as-vanilla" is the caller's printf + `longtics = 0`
   continuation.
4. **`longtics = 0` is now explicit in the Unknown arm.** Room's old
   else-branch left `longtics` stale; reference chocolate-doom
   (`g_game.c` G_DoPlayDemo) sets `longtics = false` unconditionally
   before the branch. Plan-directed; only observable in the corner where
   a longtics event preceded an unknown-header playback within one
   session. Demos that play today (whitelisted headers) are unaffected --
   demo_playthrough is the proof.
5. **Eighth test `policy_accessors_default_inert`** pins the Task 2
   stubs' defaults (TDD cover for the note-(c) accessors; Task 3's argv
   pass is their only writer).
6. **Style/authority nits:** `detect_outcome`'s signature kept on one
   line (121 cols < the ~150 soft budget; plan wrapped it);
   `c_uint` import added for `W_LumpLength`'s parameter type;
   `iter::repeat_n` instead of `repeat().take()` (zero-NEW clippy gate).

## Doc nits fixed in the same commit (from Task 1 review)

- `complevel.rs` enum doc no longer claims "set at boot from
  `-complevel` (F2-M1 Task 3)" as a live fact: in M1 nothing sets or
  reads the tier (M2+ queries are its readers; F2-M3 makes `-complevel`
  a real tier selector).
- `complevel.rs` setter doc no longer cites the nonexistent
  `demo::detect` reader: nothing in M1 reads the live tier, and the demo
  format policy is `demo::detect_outcome` on its own
  `DetectionPolicy`, not the tier.

## Notes for Task 3 dispatch

- `EXPLICIT`/`STRICT` statics in `compat/demo.rs` are the argv writers'
  targets; `init_from_argv()` plugs into `explicit_format()` /
  `strict_demo()` with no further g_game changes (the policy struct is
  already assembled per playback).
- The `policy_accessors_default_inert` test will need
  `violations::ENGINE_STATICS_TEST_LOCK` serialization once Task 3 makes
  the accessors stateful under argv-driven tests.
- Ledger line appended:
  `docs/specs/2026-09-26-f10-rolling-graduation.md` (F2 M1 Task 2) --
  local-only by policy; this report is tracked per Task 1 precedent.

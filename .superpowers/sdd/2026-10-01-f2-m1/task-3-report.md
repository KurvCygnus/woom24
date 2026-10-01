# F2-M1 Task 3 Report — `-complevel` / `-strict-demo` entry points

**Date:** 2026-10-01
**Commit:** `feat(compat): -complevel and -strict-demo entry points (F2-M1)`
**Status:** COMPLETE. Execution plan `docs/specs/2026-10-01-f2-m1-complevel-execution.md`
Task 3; binding spec `docs/specs/2026-10-01-f2-m1-complevel-backbone.md`.

## What landed

- `room/src/doom/compat/demo.rs`:
  - `init_from_argv()` -- the one-shot argv pass. `-complevel vanilla|longtics`
    (case-insensitive, via `crt::strcasecmp`, the same contract as m_argv's own
    parm-name scan) latches `EXPLICIT`; `-strict-demo` latches `STRICT`; an
    unrecognized value aborts through `crate::i_error!` naming the value and
    listing the supported set (`vanilla, longtics`). An absent parm keeps the
    inert defaults. `-longtics` is deliberately NOT read here (record-side
    modifier, stays in g_game's settings chain).
  - `parse_complevel_value(value: *const c_char) -> Option<DemoFormat>` --
    the pure parse; `None` = unknown value, which `init_from_argv` raises as
    the `I_Error`.
  - Doc pass: module doc, `EXPLICIT`/`STRICT`/accessor/`DetectionPolicy` docs
    no longer speak of "Task 3" in future tense; the boot-time one-shot
    contract and the M1 format-only mapping are stated at the statics.
- `room/src/doom/d_main/boot.rs` -- `doom_main` calls
  `crate::doom::compat::demo::init_from_argv()` immediately after
  `D_BindVariables()`, before `M_LoadDefaults()` (see decision 1).
- `room/src/doom/d_main/mod.rs` -- the `D_DoomMain` shim-table row's init-order
  text now reads "parm scan -> compat argv latch (F2-M1) -> M_LoadDefaults"
  (doc-only; keeps the hash-bearing order description truthful).
- `room/src/doom/compat/complevel.rs` -- enum doc updated: the M1 `-complevel`
  selector maps to the demo-format override, NOT a tier write; the live tier
  stays `Vanilla` and nothing reads it (F2-M3 turns the selector into a real
  tier table).

## Binding decisions (delegated points, disclosed)

1. **Call site: `d_main`'s bind-variables-adjacent position** (of the two
   plan-sanctioned options). `doom_main`: `D_BindVariables();` ->
   `init_from_argv();` -> `M_LoadDefaults();`. Rationale: groups the latch with
   the boot's command-line/config pass, guarantees it precedes any playback
   detection (`G_DoPlayDemo` is deferred to the tic loop), and covers every
   shell -- all boots converge on `doomgeneric_Create` -> `D_DoomMain`
   (scenario twins and demo_playthrough included; their argv never carries
   `-complevel`, so the latch is a defaults no-op there -- goldens unmoved,
   demo_playthrough 2/2 is the proof). No first-use lazy init at the detect
   call site: `do_play_demo` keeps reading the accessors unchanged.
2. **`check_parm_with_args(check, 1)` instead of the plan's `check_parm` +
   read-`myargv[p+1]`.** The one-follower window makes "parm present" and "value
   exists" one fact, so the value read cannot step past argv; a bare trailing
   `-complevel` scans as absent and keeps the defaults (pinned by
   `init_from_argv_without_value_keeps_defaults`). The plan's form would read
   out of bounds for a trailing `-complevel`.
3. **Unknown-value `I_Error` tested end to end via a self-exec child** (the
   `scenario_harness` pattern: parent re-runs `current_exe` filtered to the
   test name with an env var; the child branch installs the argv and takes the
   real `I_Error` exit). `I_Error` terminates the process, so no in-process
   assertion is possible; the parent asserts non-zero exit + stderr naming the
   value and listing the supported set. The parse itself additionally has a
   pure test (`complevel_value_parse_rejects_unknown`), keeping the
   process-exit machinery to one test. The filter is the test fn name as a
   libtest substring filter (no `--exact`), so the child filter cannot drift
   when the module path moves.
4. **m_argv API path: `m_argv::lookup::{check_parm, check_parm_with_args}`**
   (graduated names, explicit submodule path). The module root only re-exports
   the legacy `M_CheckParm`/`M_CheckParmWithArgs` aliases for freeze-zone
   callers; compat is new L1 terrain and uses the graduated names.
5. **Tests save/restore under `ENGINE_STATICS_TEST_LOCK`** (the shared lock per
   briefing + Task 2's dispatch note): each argv-shaped test snapshots
   `(EXPLICIT, STRICT)` and the argv pair, restores all of it on exit
   (leave-no-trace). `policy_accessors_default_inert` gained the same lock, as
   Task 2's report flagged.

## TDD evidence (RED -> GREEN)

1. RED: tests written first. `cargo test -p room --lib compat` -> E0432
   "unresolved imports `super::init_from_argv`, `super::parse_complevel_value`"
   + E0425 for the statics path fixes -- failing because the feature is
   missing.
2. GREEN: same command -> `test result: ok. 20 passed; 0 failed` (10 pre-existing
   + 10 new). The new set: latch longtics / latch vanilla case-insensitive /
   latch strict / latch both / no-parm defaults / bare-parm defaults / parse
   rejects unknown / unknown-value I_Error child / argv longtics forces
   Longtics on a vanilla-header buffer / argv vanilla forces Vanilla on a
   111-header buffer.

## Gates (sequential, bounded <=300 s, all exit 0)

- `cargo test -p room --lib compat`: 20 passed / 0 failed.
- `cargo build -p room`: Finished dev profile (2.81 s).
- Full `cargo test -p room`: 573 passed / 0 failed (563 baseline + 10 new);
  lib 543. **demo_playthrough 2/2 passed (15.1 s) -- the no-argv latch is a
  defaults no-op, the vanilla-header path stays byte-identical; all goldens
  unmoved.** scenario twin 21/21.
- `cargo clippy -p room --all-targets`: 141 `^warning:` lines = exact baseline;
  zero warnings in `compat/demo.rs`, `compat/complevel.rs`, `d_main/boot.rs`,
  `d_main/mod.rs` (grep-verified).
- Extra (beyond gate): `cargo build -p room --target wasm32-unknown-unknown
  --lib` -- clean (6.19 s). The child-process test machinery is `#[cfg(test)]`-
  only and never reaches the wasm artifact.

## Deviations from the plan text (all disclosed)

1. `check_parm_with_args(..., 1)` instead of `check_parm` + raw `p+1` read
   (decision 2 -- plan bug avoided).
2. Unknown-value test shape: pure-parse test + self-exec child abort test,
   instead of a literal "call init and expect I_Error" (impossible in-process;
   decision 3).
3. Graduated m_argv names via `m_argv::lookup::`, not the legacy root aliases
   (decision 4).
4. `d_main/mod.rs` shim-table row text updated (doc-only, outside the plan's
   two-file list) so the boot-order description stays truthful.
5. The `m_argv` state import in tests goes through the module-root re-export
   (`crate::doom::m_argv::{myargc, myargv}`), matching the root's public
   surface.

## Notes for Task 4 dispatch

- `EXPLICIT`/`STRICT` are live latched statics now: any future test asserting
  them must take `ENGINE_STATICS_TEST_LOCK` and restore (the fixture in
  `compat/demo.rs::tests` is the pattern).
- The roundtrip golden can force longtics recording either via the
  `longtics` static (plan's free-terrain route) or by booting with
  `-complevel longtics` (now a real supported path -- it sets the playback/
  record format explicitly); `-longtics` semantics were intentionally left
  untouched.
- Ledger line appended to
  `docs/specs/2026-09-26-f10-rolling-graduation.md` (local-only by policy);
  this report is tracked per Task 1/2 precedent.

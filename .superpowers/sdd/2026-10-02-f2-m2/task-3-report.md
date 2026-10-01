# F2-M2 Task 3 Report — docs + ledger

**Date:** 2026-10-02
**Commit:** (this commit) `docs: F2-M2 limit-removing infrastructure landed (F2-M2)`
**Status:** COMPLETE. Execution plan
`docs/specs/2026-10-02-f2-m2-limit-removing-execution.md` Task 3.

## What landed

- `docs/DESIGN.md` — F2 row: "M2 (limit-removing) next" replaced by the
  distilled "M2 landed" summary: `Feature::LimitRemoval` wired into the
  capability/profile matrix with the Vanilla profile staying empty
  (zero behavior change); every logical limit CHECK site converted to
  `compat::limits::max_*()` queries (visplane pool, drawsegs,
  vissprites, spechit store bound + drain guards, plat scans; openings
  has no check site -- array-sized only; the `MAXSPECIALCROSS_ORIGINAL`
  trample trigger stays verbatim per the workarounds catalog); removed
  limit values activate with the Boom profile in M3.
- `docs/vanilla-workarounds.md` (catalog entry 1 resync, same change):
  - "Where we emulate it" cites move to the post-conversion line
    numbers: guarded store + trigger now `p_map/move.rs:228-233`
    (was :226-228 -- the F2-M2 comment insert + Rule-2 decompression
    shifted the region), `try_move` drain now `:477` (was :472),
    `chase.rs:225` unchanged (in-place edit, no line shift).
  - Both Rust snippets now show the query form
    (`crate::doom::compat::limits::max_specialcross()`).
  - New closing paragraph under "Constants": since F2-M2 the store
    bound + drain guards read the query (Vanilla row == `MAXSPECIALCROSS`
    == 20; shapes/values unchanged at Vanilla), and the
    `MAXSPECIALCROSS_ORIGINAL` compare stays hardcoded BY DESIGN -- it
    is the trample trigger, not a removable limit.
- Ledger: three F2 M2 lines (Task 1 / Task 2 / Task 3) appended to
  `docs/specs/2026-09-26-f10-rolling-graduation.md` after the F2 M1
  Task 4 block (git-ignored file; local-only by the working-specs
  policy).

## Gates (docs-only commit; suite re-run on the exact tree)

- Full `cargo test -p room`: green, 0 failed -- lib 543;
  demo_playthrough 2/2; demo_roundtrip 3/3; frame_split x2 1/1+1/1;
  scenario_harness 21/21; video_anchor / video_raster / video_wide 1/1
  (anchor 0x841405eea75ee285 unmoved); struct_sizes 0/1-ignored
  (pre-existing); doc-tests 0/1-ignored.
- `cargo clippy -p room --all-targets`: 141 `^warning:` lines = exact
  baseline, zero NEW.

## Deviations from the plan text (disclosed)

1. The plan said "entry 1's site cite -- the moved guard line number
   resyncs (p_map/move.rs:226 region)". The region moved further than a
   bare line-number bump (to :228-233) because Task 2's comment insert
   and the style-mandated decompression shifted it; both snippets in
   the catalog were also refreshed to the query form so the doc's code
   blocks do not lie.
2. `chase.rs` cite stayed `:225` (in-place single-line edit; the plan's
   file list implied a possible shift that did not happen).

## F2-M2 closeout state

Three commits over `846590a..HEAD` (f8f9fbc, a68226d, this). Next per
the execution plan: wave review, then F2-M3 brainstorm (Boom profile:
removed rows + codec + capabilities -- the first tier that ANSWERS
`Feature::LimitRemoval`; the spechit removed row is grow-by-doubling per
the Boom reference, not "32").

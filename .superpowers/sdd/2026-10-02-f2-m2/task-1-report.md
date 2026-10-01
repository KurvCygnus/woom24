# F2-M2 Task 1 Report — LimitRemoval capability wired, vanilla rows pinned

**Date:** 2026-10-02
**Commit:** (this commit) `feat(compat): LimitRemoval capability wired, vanilla rows pinned (F2-M2)`
**Status:** COMPLETE. Execution plan
`docs/specs/2026-10-02-f2-m2-limit-removing-execution.md` Task 1; binding spec
`docs/specs/2026-10-01-f2-m2-limit-removing.md`.

## What landed

- `room/src/doom/compat/features.rs` — first capability variant:
  `Feature::LimitRemoval` (doc: logical limits read the `compat::limits`
  queries; Boom-tier profiles return the removed values -- lands F2-M3;
  Vanilla keeps every cap because vanilla demo synchronization requires
  them). `ALL` extended to `&[Feature::LimitRemoval]`. Module doc updated
  from the M1 "empty enum scaffold" wording to the M2 state (Vanilla's
  profile stays empty; F2-M3's Boom tier answers the capability).
- `room/src/doom/compat/profiles.rs` — UNTOUCHED: `Vanilla => &[]` already
  satisfies the plan ("LimitRemoval is defined but not enabled at
  Vanilla"); the matrix test's `assert_eq!(profile(Vanilla), &[])` passes
  unchanged.
- `room/src/doom/compat/limits.rs` — every query's doc gains a
  "Removed row (F2-M3 Boom profile):" paragraph; bodies stay vanilla
  values (128 / 4096*64 / 256 / 128 / 30 / p_map::MAXSPECIALCROSS).
  Removed rows recorded: visplanes -> grow-to-pool (crispy `r_plane.c`
  `numvisplanes` doubling via `I_Realloc`; dsda `r_plane.c` dynamic
  visplanes); drawsegs / vissprites / openings / plats -> grow
  (crispy grow-arrays shape); specialcross -> **no numeric row exists to
  copy** (see the research finding below). Module doc updated: M2 keeps
  every body vanilla-unconditional; F2-M3 picks the row from the live
  tier's profile behind `Feature::LimitRemoval`.
- `room/src/doom/compat/mod.rs` — matrix test keeps
  `assert_eq!(profile(Complevel::Vanilla), &[] as &[Feature])` and adds
  the ALL-membership walk: every capability a tier's row enables must be
  present in `features::ALL` (no stray capabilities). Test doc updated to
  the M2 state.

## Research finding (self-resolved against the reference, per the spec)

The plan's step 3 wrote "specialcross -> the boom value 32? -- copy from
`reference/boom` `p_map.c`/`doomdef.h` at M3". Checked the reference
(read-only): **Boom 2.02 defines no `MAXSPECIALCROSS` at all** --
killough removed the limit by array doubling
(`reference/boom/src/p_map.c:342-346`: `spechit_max = spechit_max ?
spechit_max*2 : 8` + `realloc`). Neither MBF nor Woof nor dsda-doom
carry a numeric Boom row either. So the M3 Boom removed-row for
`max_specialcross` is "grow by doubling from 8", not "32"; the
`limits.rs` doc records this with the citation and resolves the plan's
"?" explicitly. No code follows from it in M2 (body stays the vanilla
20-slot read).

## TDD evidence

1. RED: with only the matrix test's `Feature::ALL` walk added (test
   referencing the not-yet-existing variant path), `cargo test -p room
   --lib compat` -> `error[E0599]: no variant, associated function, or
   constant named 'ALL' found for enum 'Feature'` (ALL is a module-level
   const, not an associated const; fixed by importing
   `super::features::{Feature, ALL}`).
2. GREEN: variant + `ALL` extension landed; same command -> `20 passed;
   0 failed` (18 pre-existing + matrix walk + live-tier, compat suite).

## Gates (sequential, bounded <=300 s, exit 0)

- `cargo test -p room --lib compat`: 20 passed / 0 failed.
- Full `cargo test -p room`: green, 0 failed across all targets --
  lib 543; demo_playthrough 2/2 (15.8 s); demo_roundtrip 3/3;
  frame_split_exact 1/1 + frame_split_jittered 1/1; scenario_harness
  21/21 (incl. flows); video_anchor / video_raster / video_wide 1/1
  each; struct_sizes 0/1-ignored (pre-existing wasm-bin shape);
  doc-tests 0/1-ignored. **All goldens unmoved** (video_anchor
  0x841405eea75ee285 baked in the passing test).
- `cargo clippy -p room --all-targets`: 141 `^warning:` lines = exact
  baseline; zero NEW; the only "compat" grep hits are the literal
  `rust_2024_compatibility` note text (baseline shape per F2-M1).

## Deviations from the plan text (all disclosed, none behavioral)

1. **`Feature::ALL` -> `ALL` import:** the matrix walk first wrote
   `Feature::ALL` and failed to compile (E0599) -- `ALL` is a free const
   in `features`, not an enum associated const. Imported as
   `use super::features::{Feature, ALL};`; the assertion now reads
   `ALL.contains(cap)` and the message names `features::ALL`.
2. **profiles.rs untouched:** the plan lists it as a file to modify, but
   its only required property (`Vanilla => &[]`) already holds; an edit
   would be churn in a file whose doc is still accurate.
3. **specialcross removed-row text:** the plan's "boom value 32? -- copy
   ... at M3" replaced by the reference-verified statement (no numeric
   Boom row; array doubling from 8, `reference/boom` p_map.c:342).
4. ASCII punctuation only; em dashes as `--`; no doc comments carry the
   `// !` markers.

## Notes for Task 2 dispatch

- Sites to convert (grep-verified today): visplane.rs:125
  (`>= MAXVISPLANES`), wall.rs:195 (`add(MAXDRAWSEGS)` pointer-end
  check), project.rs:62 (`add(MAXVISSPRITES)`), move.rs:226 (store
  bound; :228 `MAXSPECIALCROSS_ORIGINAL` trample stays VERBATIM),
  move.rs:472 + chase.rs:225 (drain skip bounds), events.rs:181/213/238/262
  (`0..MAXPLATS` scans). `MAXOPENINGS` has NO logical check site
  (array-sized only in r_plane/state.rs:266; `lastopening` is advanced
  in wall.rs without any bound check, matching vanilla) -> document in
  limits.rs, skip conversion.
- Census grep pre-conversion baseline (3 hits, all in-scope):
  move.rs:228 (trample exception), move.rs:472, visplane.rs:125.
- p_enemy/mod.rs:72's doc sentence ("move_step keeps reading
  `crate::doom::p_map::MAXSPECIALCROSS` by full path") goes stale when
  chase.rs:225 converts; resync that doc cite in Task 2.
- `docs/specs/` is git-ignored (ledger line lives in
  `docs/specs/2026-09-26-f10-rolling-graduation.md`, local-only by
  policy); this report is tracked under `.superpowers/sdd/`.

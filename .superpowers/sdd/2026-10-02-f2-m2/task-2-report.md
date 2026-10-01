# F2-M2 Task 2 Report — limit checks read compat::limits queries

**Date:** 2026-10-02
**Commit:** (this commit) `feat(compat): limit checks read compat::limits queries (F2-M2)`
**Status:** COMPLETE. Execution plan
`docs/specs/2026-10-02-f2-m2-limit-removing-execution.md` Task 2; binding spec
`docs/specs/2026-10-01-f2-m2-limit-removing.md` (deliverables 2 + 3).

## Sites converted (const -> `crate::doom::compat::limits::max_*()`)

| Site | Was | Now |
|---|---|---|
| `r_plane/visplane.rs` `find_plane` pool-full guard (:125 -> :126) | `>= MAXVISPLANES` | `>= max_visplanes()`; `MAXVISPLANES` dropped from the state import (the const stays for array sizing in state.rs) |
| `r_segs/wall.rs` `store_wall_range` pool-full silent ignore (:195) | `.add(MAXDRAWSEGS)` | `.add(max_drawsegs())` + a 2-line site comment (query = logical cap; array keeps r_bsp's const); `MAXDRAWSEGS` dropped from the import |
| `r_things/project.rs` `new_vis_sprite` overflow redirect (:62) | `.add(MAXVISSPRITES)` | `.add(max_vissprites())` + site comment; `MAXVISSPRITES` dropped from the import |
| `p_map/move.rs` `pit_check_line` spechit STORE BOUND (:226) | `< MAXSPECIALCROSS` | `< max_specialcross()`; the condition no longer fits Rule-2 compression (~160 cols with the full path) so the one-liner decompressed to Allman — body byte-identical. Two added `//?` lines record the query read + the unchanged Vanilla value. **:228 trample trigger VERBATIM** (text-identical line, now :233 after the comment insert): `if numspechit > MAXSPECIALCROSS_ORIGINAL { spechit_overrun(...); }` — catalog entry 1 untouched. `MAXSPECIALCROSS` dropped from the consts import; `MAXSPECIALCROSS_ORIGINAL` stays |
| `p_map/move.rs` `try_move` drain skip (:472) | `>= MAXSPECIALCROSS` | `>= max_specialcross()` (stays compressed, ~101 cols) |
| `p_enemy/chase.rs` `move_step` drain skip (:225) | `>= crate::doom::p_map::MAXSPECIALCROSS` | `>= crate::doom::compat::limits::max_specialcross()` |
| `p_plats/events.rs` four `activeplats` scans (:181/:213/:238/:262) | `0..MAXPLATS` x4 | `0..max_plats()` x4 (free-slot scan w/ fatal `I_Error` + the three pure array scans, per the plan's consistency clause); `MAXPLATS` dropped from the state import (the const stays for `activeplats` sizing in p_plats/state.rs) |

## Openings: no consumption site exists — documented, skipped

Grep `maxopenings|MAXOPENINGS`: the name exists ONLY as the array-sizing
const (`r_plane/state.rs:41`) and its array decl (:266) plus doc prose.
`r_segs/wall.rs` advances `lastopening` (lines :359/:427/:435) with NO
bound check — matching vanilla C, which has no openings check either
(the overflow is the vanilla memory shape, limit-removal intake). The
plan's skip clause applies; `limits.rs::max_openings` now documents this
finding ("NO logical CHECK site exists ... Documented and skipped").

## Doc cites resynced (comment-only, disclosed)

- `compat/limits.rs` — every query's doc now names its CHECK site(s) in
  the query form and states the array-sizing split (the module doc also
  records the rule: array-sizing consts are NOT converted). The
  max_drawsegs row documents the duplicated-pair outcome: CHECK unified
  through the query; in this tree the spec's "two static arrays" reduce
  to ONE array (`r_bsp`'s) + a duplicate r_segs const that only fed the
  CHECK.
- `p_enemy/mod.rs` :71-76 + the spechit-drain bullet — resynced from
  "move_step keeps reading `crate::doom::p_map::MAXSPECIALCROSS` by full
  path" to the query form (with the Vanilla == 20 equivalence note).
- `p_map/mod.rs` :37-44 + the `MAXSPECIALCROSS` re-export path-stability
  comment — the full-path consumer is now `compat::limits` (the
  re-export stays: the query body reads it).
- `r_segs/mod.rs` state-table row — "11 private constants
  (`HEIGHTBITS`..`MAXDRAWSEGS`)" -> "10 ... (`HEIGHTBITS`..`FINEMASK`)"
  with the F2-M2 retirement note.

## Duplicate-const removal (disclosed)

`r_segs/state.rs` `MAXDRAWSEGS` (the duplicated pair's r_segs half) is
DELETED: its only consumer was the converted wall.rs CHECK, so keeping
it would be a fresh dead-code warning against the zero-NEW gate. The
ARRAY keeps r_bsp's `MAXDRAWSEGS` (:108) exactly as the spec prescribes
("the two static arrays keep their own consts (array sizing)" — this
tree has one array; documented in limits.rs and r_segs/mod.rs).

## Census conformance

The plan's grep after conversion (full output):

```
$ grep -rnE ">=? ?MAX(VISPLANES|DRAWSEGS|VISSPRITES|SPECIALCROSS|PLATS)" room/src/doom/
room/src/doom/p_map/move.rs:233:        if numspechit > MAXSPECIALCROSS_ORIGINAL { spechit_overrun(ld as *const _ as *mut _); }
```

One hit = the trample trigger, a documented exception (catalog entry 1,
not a removable limit; the line text is byte-identical to the
pre-conversion :228). The array-sizing consts, c_ffi extern const and
limits.rs never matched this regex shape (`<`/`0..`/`.add()` forms and
definitions).

Broader self-check (all remaining `MAX(VISPLANES|DRAWSEGS|VISSPRITES|
SPECIALCROSS|PLATS|OPENINGS)` references outside limits.rs docs): every
hit is exactly one of — array-sizing consts + their arrays
(p_plats/state.rs:30/:132, r_bsp/state.rs:25/:108, r_plane/state.rs
:35/:41/:217/:233/:266, r_things/state.rs:18/:124, p_map/state.rs:15/:95,
p_map/consts.rs:16/:23); the c_ffi extern const surface
(c_ffi/consts.rs:234, c_ffi/mod.rs:114, c_tests/p_spec_c.rs:115,
p_spec/spawn.rs:107 — the array-reset scan stays on the extern const per
the global constraint); the trample trigger + its import
(move.rs:30/:233); the p_map root re-export feeding the query
(p_map/mod.rs:181); and spechit.rs TEST code (:103/:213 — the trampoline
tests iterate the actual array width, array-sizing semantics, not a
logical limit check).

## Gates (sequential, bounded <=300 s, exit 0)

- `cargo build -p room`: clean (no errors, no unused/dead warnings from
  the touched files).
- Full `cargo test -p room`: green, 0 failed — lib 543; demo_playthrough
  2/2 (16.0 s); demo_roundtrip 3/3; frame_split_exact + frame_split_
  jittered 1/1 each; scenario_harness 21/21 (incl. flows);
  video_anchor / video_raster / video_wide 1/1 each (anchor
  0x841405eea75ee285 unmoved); struct_sizes 0/1-ignored (pre-existing);
  doc-tests 0/1-ignored. **All goldens byte-identical — the conversion
  is behavior-identical BY CONSTRUCTION (Vanilla query values == the
  converted consts) and the goldens prove it.**
- `cargo clippy -p room --all-targets`: 141 `^warning:` lines = exact
  baseline; zero NEW.

## Deviations from the plan text (all disclosed, none behavioral)

1. **store-bound decompression:** substituting the full-path query into
   the compressed one-liner overshoots the ~140-col Rule-2 cap; the
   body decompressed to Allman (body statement unchanged).
2. **r_segs duplicate const deleted** instead of kept: dead after the
   conversion (see above); the spec's array-sizing premise documented.
3. **Doc resync beyond the listed files** (p_enemy/mod.rs, p_map/mod.rs,
   r_segs/mod.rs): their prose pinned the OLD read forms; left as-is
   they would lie. Comment-only edits.
4. **Trample line number resync deferred to Task 3** per the plan
   (move.rs:226-228 region is now :231-233; vanilla-workarounds.md
   entry 1's cite updates in the docs commit).

## Notes for Task 3 dispatch

- vanilla-workarounds.md entry 1 cites `p_map/move.rs:226-228` — the
  region is now **:231-233** (two `//?` lines inserted above the store
  bound); the drain-cite "move.rs:472" is unchanged.
- DESIGN.md F2 row (:51) still says "M2 (limit-removing) next".
- Ledger file: `docs/specs/2026-09-26-f10-rolling-graduation.md`
  (git-ignored; F2 M2 lines follow the F2 M1 Task 4 block).

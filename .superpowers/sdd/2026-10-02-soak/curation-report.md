# Curation report — Live-Corpus Soak real demos (F9-M5 maintainer pass)

Date: 2026-10-03 · Branch: `main` · Sources surveyed: DSDA (dsdarchive.com),
/idgames mirror (youfailit.net), idgames fullsort index, Freedoom GitHub tree,
dsda.info (turned out to be an unrelated site — TLS also broken), doomshack.org
(unreachable).

## Source survey (why these entries)

- **/idgames `lmps/` tree is vanilla-only for our purposes**: the demo tree
  froze in 2016 and its population is 1995-2000 vanilla recordings (header
  109). No Freedoom demos exist anywhere public that we could find (DSDA has
  no Freedoom IWAD category; the /idgames index has zero `freedoom` hits; the
  freedoom repo's `lumps/demo*_p*.lmp` are vanilla-format title-loop demos
  baked into the vendored WADs). Vendored-IWAD-only entries are therefore not
  reachable with real demos today.
- **Every real Boom/MBF demo needs a commercial IWAD** (doom2.wad / doom.wad
  / tnt / plutonia). No legal auto-download URL exists for any of them, so
  the schema gained the minimal `local` source kind: a hand-placed,
  sha256-pinned cache file with no `url`; absent → `SOAK SKIP` (CI included).
  Manifest version stays 1 (strictly additive; unknown sources already
  hard-error in the parser).
- **DSDA serves demos only as zips**, so the fetch contract (runbook loop +
  CI step, same shape) gained a `.zip` branch: download, `unzip -j -C`,
  land the single `.lmp` under the manifest's `file` name (may differ from
  the archive's inner name, including case). Proven verified end-to-end by
  clearing the cache and refetching — all four demos came back byte-identical
  to the pins.
- Demos were chosen by port label from DSDA's per-map tables, then the label
  was **verified against the bytes** (authoritative): Boom 2.02 demos carry
  `ca 1d 42 6f 6f 6d e6` at offset 0, MBF v2.03 demos `cb 1d 4d 42 46 e6`.
  All five candidates matched their labels at the byte level.

## Disclosed schema/pipeline extensions (minimal)

1. `SoakSource::Local` (`"local"`): cache-dir file, `sha256` required, `url`
   forbidden, absent → skip. ~15 lines in `soak_common/mod.rs` + unit tests.
2. `demo_tic_count` rewritten as the **engine-faithful walk** (4-byte tics
   from the header end to the first `0x80` at a tic boundary): real
   prboom+/dsda-doom cl9 demos append an extended-metadata block
   (PWAD/FEATURES/PORTNAME/VERSION/CMDLINE records) AFTER the end marker;
   the old whole-file remainder check rejected them outright. The engine
   never reads past the marker (the soak drive is capped before it), so the
   walk reproduces exactly what playback consumes. All pre-existing
   `demo_tic_count` unit cases pass unchanged; new case covers a trailer
   containing a decoy `0x80`.
3. Zip-aware fetch loop (runbook + `.github/workflows/ci.yml`, same shape).

Not extended: no xfail marking exists in the schema (v1); a failing entry
therefore cannot live in the manifest — see FINDING-1.

## Wired entries (all verified: real `-playdemo` boot, header-driven
detection to the manifest kind, two-run per-tic hash determinism, bless pin
written + clean re-run compared)

| entry | kind | demo sha256 | tics driven | final state hash | series sha256 | outcome |
|---|---|---|---|---|---|---|
| `boom-lv01o560` | boom | `c7de7638d4db59ec22a53067e692fd0fbc49308384c1b4a6def9012ca41c040a` | 758 | `0xf8b6fc626c0781be` | `7e8157d0b1c02cfba606e2a5e0c5f8d1d03192354cfca36b5341693824502bb4` | PASS |
| `boom-no313297` | boom | `aae0f481df4afbf1a54ee71a7318af7a56f83dc52a1dff9f6a974e0e2693ae01` | 1427 | `0x2afd011da38eea2a` | `fc1b935c42644cac3b36e95fd8c41cf963879de9aad06c336d4d40aeb55eb0ec` | PASS |
| `mbf-lv01-004` | mbf | `b7fd2c1e3a2a425bdb6966ce5a5eb828756550c15055b014768986b20cfaf842` | 246 | `0xc5b2a50b3eebee5f` | `1cff6fa22103bc3fd508e232bf1c2de6ca533f9bb3cf6fc731f9efcf88f317b3` | PASS |
| `mbf-bt19-031` | mbf | `b45ba337c2780a48694f5a519e0a38ca7ad35aa6f9c9514190d3464099db4014` | 1373 | `0x99865d297c56d50a` | `202b37fbbedae5ade0f0f0edd5b36e852a3b62dd02343921c9ae4e5dd6336786` | PASS |

All four run on `doom2.wad` source `local`
(`10d67824b11025ddd9198e8cfc87ca335ee6e2d3e63af4180fa9b8a471893255`,
canonical v1.9, 14,604,584 bytes — supplied from the maintainer's own copy
at `/d/Games/DOOM/iwads/doom2.wad` on this host; never committed). Per-entry
provenance (source URL, author, run context, redistribution terms) lives in
the manifest `provenance` strings; the runbook's corpus section carries the
human table.

Verification evidence: bless run `SOAK BLESS` ×5 (selftest pin rewritten
byte-identical — recording determinism held), clean re-run 14/14 green,
then the full `RUST_TEST_THREADS=1 cargo test -p room --locked` suite green
(670 lib + 14 live_soak + all golden binaries).

## FINDING-1 (oracle catch, entry withheld): `boom-d2m7uvfast`

- Demo: Ling's Doom2 MAP07 tyson run 2:55.23, PrBoom+ 2.5.1.4 **cl9** (2014),
  DSDA `…/files/demos/doom2/30981/lv07f255.zip` → `d2m7uvfast.lmp`
  (sha256 `321fae9ecc2a1799548f1e5cd30d4eef4a3a27b77c216e3933c4edaec7e8f1c5`,
  6256 tics, Boom 2.02 header verified).
- Behavior: boots cleanly, detected → Boom tier, plays **5146 tics**, then
  the playback child dies: `panic at room\src\doom\r_segs\wall.rs:393:
  attempt to add with overflow` — the statement
  `rw_toptexturemid += (*sidedef).rowoffset;` (plain `i32` add;
  `G_StoreWallRds` wall-texture middle computation). Vanilla C wraps on
  overflow; this port runs the test profile with overflow checks, so the
  wrap becomes a panic (a shipped overflow-checks-off build would wrap like
  the C and keep rendering).
- Reading: either (a) the demo desynced earlier and steered the player into
  a wall-texture state vanilla inputs never produce, or (b) MAP07 geometry
  + sidedef `rowoffset` values alone can overflow `vtop + textheight` —
  both variants are engine-side (missing wrapping arithmetic in wall
  texturing and/or a Boom-tier desync), i.e. exactly the compat-tier gap
  this corpus exists to expose. NOT diagnosed further here (no engine-code
  changes in this pass).
- Disposition: the schema has no xfail marking, so per the curation flow
  the entry is **moved to this report for the maintainer** instead of
  staying in the manifest (a manifest entry must not be red). Re-curate
  `boom-d2m7uvfast` (bytes + pin above are final) once `r_segs` wall
  arithmetic is made wrapping; the bless pin will be produced by the first
  post-fix run.
- Honesty note: three of the DSDA demos' hand-written `.txt` files say
  "complevel 2" while the bytes and DSDA's DB say Boom (cl9). The bytes are
  the authority; documented in the runbook corpus section.

## Provenance terms

Demos are freely redistributable data (public DSDA archive submissions;
DSDA distributes them openly). `doom2.wad` is a copyrighted id Software
asset — pinned, never committed/bundled/fetched; the entries skip wherever
it is absent. No WAD redistribution beyond the already-vendored pattern.

## Gate evidence (this host)

- `RUST_TEST_THREADS=1 cargo test -p room --locked`: EXIT 0 — 670 lib unit
  tests, live_soak 14, demo_playthrough 2, demo_roundtrip 9,
  scenario_harness 21, frame_split ×2, sprite ×2, video ×3. Goldens
  unmoved.
- `cargo clippy -p room --locked`: 0 findings (CI shape).
- `cargo clippy -p room --all-targets --locked`: 143 = exactly the stashed
  baseline (two doc-list warnings introduced mid-pass were fixed; zero NEW).
- wasm build gate not applicable: no web-layer files touched.
- Fetch loop proven by cache wipe + full refetch (hash-diff clean, including
  the uppercase-inner-name zip via `unzip -C`).

## Ledger

| Item | Where it deferred from | Note |
|---|---|---|
| `boom-d2m7uvfast` re-curation | FINDING-1 above | unblocks after `r_segs/wall.rs` wrapping-arithmetic fix; demo bytes + pins are final in this report |
| doom.wad (registered E1-E3) Boom/MBF entries | curation pass scope | same `local` pattern applies; maintainer may pin their doom.wad and extend |
| Freedoom-compat demos | mission preference | none exist publicly today; re-survey when the Freedoom speedrun scene produces archives or DSDA adds the IWAD |
| CI first run of the extended manifest | this pass | the four entries will print `SOAK SKIP` on the runner (no doom2.wad); the manifest-keyed cache refetch covers the four zip demos |

# E2E Fixtures — vendored IWADs

Provenance record for the large binary fixtures the e2e layer (F9) and the
M5 soak plan consume. WAD files are stored via git-lfs (`.gitattributes`:
`doom1.wad` exact-name entry, `*.wad` pattern); they are never committed as
regular git blobs (AGENTS.md, constraint 1).

## `doom1.wad` (shareware IWAD, primary regression vector)

- Source: supplied by the maintainer (shareware `doom1.wad`, v1.9).
- Copyrighted id Software asset — present in the repo for the demo-exact
  regression suite only; never redistribute outside this private fork.
- Used by: all five scenario flows (`shells/web/scripts/scenarios/*.json`),
  the host twin (`cargo test -p room --test scenario_harness`), and upstream
  room's `demo_playthrough` test.

## `freedoom1.wad` / `freedoom2.wad` (Freedoom 0.13.0, soak IWAD candidates)

Vendored 2026-09-26 by Task 7 of the F9 e2e-infra plan (maintainer-approved
2026-09-25) as storage-only soak-corpus fixtures. The 2026-10-03 curation
pass found no real public Boom/MBF demos recorded on Freedoom (the DSDA has
no Freedoom category; the /idgames demo tree carries none), so the landed
curated entries run on the maintainer-supplied `doom2.wad` instead — the
Freedoom WADs stay vendored as the designated free-IWAD targets for future
entries.

- Release: **Freedoom v0.13.0**, published 2024-01-29.
- Release URL: <https://github.com/freedoom/freedoom/releases/tag/v0.13.0>
- Artifact: `freedoom-0.13.0.zip`
  (<https://github.com/freedoom/freedoom/releases/download/v0.13.0/freedoom-0.13.0.zip>)
- Archive integrity: SHA256 `3f9b264f3e3ce503b4fb7f6bdcb1f419d93c7b546f4df3e874dd878db9688f59`,
  matching the project-signed checksum manifest
  (`freedoom-0.13.0-CHECKSUM`, PGP-signed by the Freedoom release key).
- License verification: the archive ships `COPYING.txt`, which is the
  **BSD-3-Clause** license verbatim ("Copyright © 2001-2024, Contributors to
  the Freedoom project"; redistribution in source and binary forms
  permitted with the three standard conditions). Redistribution of the WADs
  is therefore allowed with the license notice preserved — this file is the
  repo's sole attribution pointer for the vendored Freedoom binaries; no
  other licensing doc in the repo carries the notice.
- Per-file SHA256 (as extracted from the verified archive):

  | file | size (bytes) | sha256 |
  |---|---|---|
  | `freedoom1.wad` | 28795076 | `7323bcc168c5a45ff10749b339960e98314740a734c30d4b9f3337001f9e703d` |
  | `freedoom2.wad` | 28787748 | `a8772e088847032510d97ba2312406a6998f21cbab44d4ff10696faa9c0ecd4b` |

- Fallback path (gitignore + CI fetch) was NOT needed: the license check
  passed on first inspection.

## Soak corpus (F9-M5)

The live-corpus soak (`room/tests/live_soak.rs`) is manifest-driven:
`room/tests/fixtures/soak/manifest.json` is the runtime provenance record —
every entry carries a mandatory `provenance` string naming where its demo
came from, and every downloaded file carries its own `sha256` pin (verified
in Rust before an entry runs). Runbook, entry list and curation flow:
`docs/e2e/live-soak.md`.

- `boom-selftest`: demo source `selftest` — produced by the test binary
  itself (in-engine Boom recording, the `demo_roundtrip` boom drive) into
  the cache dir, byte-pinned by `sha256`
  (`ffea240f272b438a62d5090fc8cc08e7bdeb4a77a83b323301d79bf8eef2b849`).
  Fully offline against the vendored shareware IWAD.
- Curated corpus (2026-10-03 curation pass, four entries): real public
  Boom/MBF demos from the DSDA public archive (dsdarchive.com), demos
  auto-fetched and pinned per entry (`boom-lv01o560`, `boom-no313297`,
  `mbf-lv01-004`, `mbf-bt19-031`; per-entry provenance lines live in the
  manifest). They replay on **`doom2.wad`, source `"local"`** — the
  maintainer's own copy of the canonical v1.9 IWAD, hand-placed into the
  cache dir under its pin
  (`10d67824b11025ddd9198e8cfc87ca335ee6e2d3e63af4180fa9b8a471893255`,
  14,604,584 bytes). `doom2.wad` is a copyrighted id Software asset: it is
  never committed, bundled or fetched; absent → the entries print
  `SOAK SKIP` (CI included). The demos themselves are freely redistributable
  data (DSDA public archive submissions).
- A fifth curated candidate (Ling's MAP07 boom demo `d2m7uvfast.lmp`) is
  withheld as a finding — see the curation report and the runbook's corpus
  section.

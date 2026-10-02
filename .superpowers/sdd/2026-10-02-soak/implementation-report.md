# Implementation report — Live-Corpus Soak Infrastructure (F9-M5 realization)

Date: 2026-10-02 · Branch: `main` · Commits: `86a3eaa` (manifest + sha256 + binary),
`6c11be4` (CI + docs). Maintainer-ordered post-MBF round; design as confirmed in the
order (manifest-driven, fetch outside the tests, sha256 self-contained in Rust, cache
dir + env override, one engine per process, non-blocking CI job).

## What landed

### Chunk 1 — `86a3eaa` feat(test)

- `room/tests/soak_common/mod.rs` (new): the shared support module —
  - strict manifest model (`version`/`entries`; per-entry `name`/`kind`/`iwad`/`demos`/
    `pwads`/`max_tics`/`provenance`; unknown keys are hard errors, the scenario_harness
    parser shape mirrored, minus booleans — the schema has none and the scanner rejects
    `true`/`false` with a schema-shaped error);
  - std-only SHA-256 (FIPS 180-4; unit tests carry the standard NIST vectors: empty,
    "abc", the two-block alphabet message, the 1,000,000-'a' vector, plus a
    block-boundary sweep 54..=66);
  - cache paths (`WOOM24_SOAK_CACHE` → `~/.cache/woom24/soak/`, HOME/USERPROFILE/temp
    fallback), manifest override `WOOM24_SOAK_MANIFEST`, bless mode `WOOM24_SOAK_BLESS=1`;
  - demo byte-layout reader (Boom/MBF: 109-byte header + 4-byte tics + one DEMOMARKER);
  - parent→child job spec (env-carried JSON, strict parse on the child side);
  - bless doc model + parsers/writers (final `state_hash`, tic count, SHA-256 of the
    whole per-tic hash series).
- `room/tests/live_soak.rs` (new): one engine per process (the `demo_roundtrip` /
  `scenario_harness` self-exec pattern; the parent never boots the engine). Per entry:
  resolve (vendored → repo root; cache/selftest → cache dir) → absent file = printed
  `SOAK SKIP <name>: <reason>`, test passes → present-but-wrong = hard fail → sha256
  verify every pin → drive `min(max_tics, demo length)` tics in TWO fresh playback
  children (`-playdemo <file>`, no `-complevel`: the REAL `G_DoPlayDemo` detection path;
  child asserts `demoplayback`, header-driven detection, the manifest kind's tier) →
  per-tic series must be identical → bless compare (or rewrite in bless mode).
  The record role produces `selftest` demos in-engine (`-complevel boom -record`, the
  exact demo_roundtrip boom drive) into the cache when absent — the pipeline is fully
  offline; a failed recording is a hard fail, never a skip.
- `room/tests/fixtures/soak/manifest.json` (new): v1 ships exactly one entry,
  `boom-selftest` (kind `boom`, vendored `doom1.wad`, selftest demo
  `boom-selftest.lmp`, max_tics 300). The demo bytes are pinned:
  `ffea240f272b438a62d5090fc8cc08e7bdeb4a77a83b323301d79bf8eef2b849` — recorded twice
  on this host, byte-identical both times (and the bootstrapping run printed the hash
  before failing the placeholder pin, which is the documented re-pin flow).
- `room/tests/fixtures/soak/boom-selftest.bless.json` (new, committed): 300 tics, final
  `0xe111f6b1a2fcae2c`, series sha `0c793d3cff67b20057d873b833bbec808a6409ac2f6610dbc96a8d242db935f4`.
- `.gitignore`: re-include `room/tests/fixtures/soak/**` (the pre-existing `*.json`
  rule swallowed the manifest + bless pins; same treatment as the scenario manifests).

### Chunk 2 — `6c11be4` feat(ci)

- `.github/workflows/ci.yml`: separate `live-soak` job, `continue-on-error: true`
  (F9's non-blocking designation), `actions/cache@v4` on `~/.cache/woom24/soak` keyed
  `soak-${{ hashFiles('room/tests/fixtures/soak/manifest.json') }}`, the fetch OUTSIDE
  the tests (jq extracts `url`+`file` pairs from the manifest — jq ships with the
  runner and doubles as a manifest syntax check; curl per URL with --retry 3), then
  `cargo test -p room --test live_soak --locked`. Header comment updated (three-job →
  four-job; the M5 placeholder note replaced by the landed shape).
- `docs/e2e/live-soak.md` (new): the runbook — fetch command (same shape CI/local),
  cache path + env overrides, BLESS flow, how to add a corpus entry (parser rules,
  shareware+PWAD caveat, 8-char lump-name note, `max_tics` guidance).
- `docs/e2e/fixtures.md`: soak-corpus section — the manifest recorded as the runtime
  provenance record; selftest demo pin; freedoom as the designated target IWADs.
- `docs/DESIGN.md` F9 row + `README.md` (testing bullet + docs/e2e bullet): M5 landed.

## Key decisions (disclosed)

1. **Selftest demo = third source kind (`"selftest"`)** alongside `"vendored"` /
   `"cache"`: the manifest schema in the order only named the two, but the offline
   pipeline proof requires an in-engine producer; url-less, sha-pinned, forbidden on
   IWADs.
2. **Demo-length cap**: the parent reads the demo's tic count from the verified bytes
   and drives `min(max_tics, demo_len)` — the DEMOMARKER tic is never consumed, so the
   upstream-inherited deferred-`-playdemo` end-of-demo dead-stack read
   (`G_CheckDemoStatus` → `W_ReleaseLumpName`, documented in demo_roundtrip) can never
   fire. Short external demos are therefore playable to their full length.
3. **Skip vs fail split**: `EntryError::Skip` (files absent — pass with a printed
   notice) vs `EntryError::Fail` (present but wrong — hard). A first-cut version
   conflated them (a failed selftest recording skipped the entry); caught by the
   placeholder-pin bootstrap run and fixed before commit.
4. **Windows `canonicalize` verbatim paths**: `\\?\C:\...` is stripped before paths
   enter the engine argv (the engine derives the `-playdemo` lump name from the full
   path and would truncate the verbatim prefix into noise). The remaining full-path
   lump-name truncation is engine behavior, warning-only, and harmless — the playback
   lookup uses `demolumpname` (documented at the playback role).
5. **sha256 as a full copy one-shot** (tens of MiB, offline test tooling) — no
   streaming state machine, keeping the ~100-line zero-dep budget.
6. **The scanner drops the `Bool` variant** (the soak schema carries no booleans);
   `true`/`false` are rejected with a clear schema error rather than parsed into a
   dead variant (zero-warning discipline).

## Gate evidence (real output, this host)

- `cargo test -p room --locked`: **12/12 test binaries green** — 605 lib unit tests,
  demo_playthrough 2, demo_roundtrip 9, live_soak 12 (incl. FIPS vectors + the full
  pipeline), scenario_harness 21, frame_split ×2, sprite ×2, video ×3 — goldens unmoved.
- `cargo clippy -p room --all-targets`: **145** (= the recorded baseline, zero NEW;
  three new findings in my code — 2× `chunks_exact_to_as_chunks`, 1× `useless_vec` —
  fixed before commit); `cargo clippy` (CI shape): **0**.
- Pipeline runs: bless-mode run wrote the pin; clean re-run compares green
  (`SOAK PASS boom-selftest ... tics=300 final=0xe111f6b1a2fcae2c`); skip path probed
  with a temp manifest (absent cache file → `SOAK SKIP ... test result: ok`); tamper
  path probed (one flipped cache byte → hard fail with both hashes printed, then
  restored).
- CI YAML parsed (`yaml.safe_load`) — the job itself has not run on a runner yet
  (first push will exercise it; `continue-on-error` keeps it non-blocking).
- wasm build gate not applicable: no web-layer files touched (test/CI/docs only).

## Ledger (deferred / next passes)

| Item | Where it deferred from | Note |
|---|---|---|
| External Boom/MBF corpus entries | maintainer curation pass | README/doc carries the exact entry recipe; the schema/parser are ready (`kind`: `boom`/`mbf`) |
| `vanilla`/`longtics` demo kinds | schema v2 bump | additive: new `SoakKind` arms + demo_tic_count layouts (13-byte header, 4/5-byte tics); parser is strict so nothing silently accepts them now |
| M5's original "long-horizon soak" framing (Freedoom target_iwad marathon runs) | F9 plan wording | this round lands the infrastructure + CI job; long-horizon budgets (bigger `max_tics`, corpus size) ride on the same job when the maintainer curates entries |
| CI selftest cross-platform pin proof | first CI run | the bless pin was produced on Windows; state hashes are the F9 cross-target currency, so a Linux divergence would be a finding surfaced by the non-blocking job, not a gate break |

## Concerns

- The committed bless pin's cross-platform stability is assumed (F9's wasm↔host
  parity thesis) but unproven until the CI job's first run; the job is
  continue-on-error, so a divergence shows as an annotated failure, not a red tree.
- The `-playdemo` full-path lump-name truncation warning is engine-side cosmetic
  noise in child logs (documented at the playback role in `tests/live_soak.rs`); not
  fixed here (freeze-zone discipline; upstreamable finding if it ever matters).

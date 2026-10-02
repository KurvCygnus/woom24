# Live-Corpus Soak (F9-M5) — runbook

The soak replays EXTERNAL Boom/MBF corpus demos through the real engine path
(`-playdemo` boot → `G_DoPlayDemo` header detection, no `-complevel`) and
asserts what a live corpus can honestly assert:

- **completion without `I_Error`** (the playback child exits cleanly);
- **two-run determinism** (two fresh engine processes produce identical
  per-tic `state_hash` series);
- **final-state regression pins** (bless files next to the manifest).

Everything is manifest-driven: `room/tests/fixtures/soak/manifest.json`.
Downloads happen OUTSIDE the tests — the tests never touch the network. A
file that is absent means its entry is skipped (`SOAK SKIP <name>: ...` on
stdout, the test passes); a file that IS present but wrong (hash mismatch,
`I_Error`, determinism break, bless drift) is a hard failure.

## The cache

Downloaded files live in `~/.cache/woom24/soak/` (CI `actions/cache` uses the
same path, keyed on the manifest's hash). Overrides:

| env | meaning |
|---|---|
| `WOOM24_SOAK_CACHE` | cache dir override (default `~/.cache/woom24/soak/`) |
| `WOOM24_SOAK_MANIFEST` | manifest path override (default the committed one) |
| `WOOM24_SOAK_BLESS=1` | rewrite the bless pins instead of comparing |

## Fetch (CI and local use the same command shape)

```bash
mkdir -p ~/.cache/woom24/soak
jq -r '.entries[] | (.iwad, .demos[], .pwads[]) | select(.url != null) | "\(.url)\t\(.file)"' \
  room/tests/fixtures/soak/manifest.json |
while IFS=$'\t' read -r url file; do
  curl -fsSL --retry 3 -o ~/.cache/woom24/soak/"$file" "$url"
done
```

(`jq` ships with the GitHub runners and doubles as a manifest syntax check.
Locally any JSON-tool-free alternative works too: the loop is only a
url→file table.) Every cache entry carries its own `sha256` pin and the Rust
side re-verifies every hash before an entry runs — a truncated or wrong
upload fails loudly.

Then run the suite:

```bash
cargo test -p room --test live_soak --locked
```

## The selftest entry (offline pipeline proof)

v1 ships exactly one entry, `boom-selftest`: kind `boom`, vendored
`doom1.wad`, demo source `selftest`. Its demo is NOT downloaded — when the
cache file `boom-selftest.lmp` is absent, the test binary records it
in-engine (the `demo_roundtrip` boom drive: `-complevel boom -record`, 300
tics, 100 held `key_right`), writes it into the cache, verifies the pinned
`sha256`, then replays it twice. The whole pipeline — record, hash-verify,
detection, determinism, bless — therefore runs fully offline, in CI too
(the shareware IWAD is vendored via git-lfs).

The recorded bytes are pinned by hash: if the engine's Boom recording ever
changes, the entry fails with both hashes printed. That is a finding —
verify by hand (the `demo_roundtrip` goldens must stay green), then re-pin
the manifest `sha256` and re-bless (below), disclosing both in the change.

## The BLESS flow

Each entry's pin lives at `room/tests/fixtures/soak/<name>.bless.json` and
carries, per demo: the driven tic count, the final `state_hash`
(`0x%016x`), and the SHA-256 of the whole per-tic hash series. Without a pin
the run prints `SOAK NOTE` and passes (first observation); with a pin it
compares and fails on drift.

```bash
# re-pin (after a deliberate engine change or manifest edit):
WOOM24_SOAK_BLESS=1 cargo test -p room --test live_soak --locked
# inspect + commit the rewritten <name>.bless.json
```

The committed pin is produced on one host and compared on every host (CI
included): state hashes are the F9 cross-target ledger currency, so a
cross-platform divergence here is a FINDING (bisect it), exactly like a
wasm-vs-host ledger mismatch.

## Adding a corpus entry (maintainer flow)

1. Put the demo where it can be downloaded (release asset, pinned mirror)
   and pick an IWAD: a vendored repo file (`freedoom1.wad` / `freedoom2.wad`
   / `doom1.wad`) or another cache download.
2. Compute the pin: `sha256sum <demo.lmp>` (lowercase hex, 64 chars).
3. Append an entry to `room/tests/fixtures/soak/manifest.json`:

```json
{
  "name": "my-boom-demo",
  "kind": "boom",
  "iwad": { "source": "vendored", "file": "freedoom1.wad" },
  "demos": [
    {
      "source": "cache",
      "url": "https://host/path/demo.lmp",
      "file": "my-boom-demo.lmp",
      "sha256": "<64 hex chars>"
    }
  ],
  "pwads": [],
  "max_tics": 10000,
  "provenance": "where the demo came from, who recorded it, on which port"
}
```

Rules the parser enforces (unknown keys are hard errors — the schema is the
corpus contract):

- `kind`: `boom` or `mbf` (additive later by schema version bump).
- demo `file` must end in `.lmp`; entry `name` is ASCII `[A-Za-z0-9._-]`
  (it names the bless pin and the log lines).
- `source: "cache"` requires `url` + `sha256`; `source: "selftest"` requires
  `sha256` and takes no `url`; `source: "vendored"` resolves against the
  repo root and takes no `url`.
- `max_tics` caps each run; a demo shorter than the cap is driven to its own
  length (the end-of-demo marker is never consumed).
- Keep the first 8 characters of the cache file names distinct across demos
  (the engine derives the lump name from the file path and truncates to
  8 chars).

Caveats worth knowing before curating:

- **Shareware + PWAD is fatal**: the engine refuses `-file` with the
  shareware IWAD ("You cannot -file with the shareware version"). Pair PWADs
  with `freedoom1.wad` / `freedoom2.wad`.
- `max_tics` on CI: the soak job's budget is minutes, not hours — prefer
  entries in the low tens of thousands of tics until the job earns a longer
  timeout.
- Provenance is mandatory text: say where the demo came from. Large binary
  fixture provenance (licenses, checksums) is additionally recorded in
  `docs/e2e/fixtures.md`.

## CI

`.github/workflows/ci.yml` carries a separate `live-soak` job:
`continue-on-error: true` (F9's non-blocking designation — external corpus
health must never gate the tree), the corpus cache keyed on
`hashFiles('room/tests/fixtures/soak/manifest.json')`, the fetch step above,
then `cargo test -p room --test live_soak --locked`. Skipped entries print
`SOAK SKIP` and pass; the selftest entry always runs.

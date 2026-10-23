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
  echo "fetching $url -> $file"
  case "$url" in
    *.zip)
      tmp=$(mktemp -d)
      curl -fsSL --retry 3 -o "$tmp/corpus.zip" "$url"
      unzip -j -C "$tmp/corpus.zip" '*.lmp' -d "$tmp"
      mv "$(find "$tmp" -maxdepth 1 -iname '*.lmp' | head -1)" ~/.cache/woom24/soak/"$file"
      rm -rf "$tmp"
      ;;
    *)
      curl -fsSL --retry 3 -o ~/.cache/woom24/soak/"$file" "$url"
      ;;
  esac
done
```

(`jq` ships with the GitHub runners and doubles as a manifest syntax check.
Locally any JSON-tool-free alternative works too: the loop is only a
url→file table. A `.zip` url — DSDA serves demos only as zips — is
downloaded and unpacked, and its single `.lmp` lands under the manifest's
`file` name, which may differ from the archive's inner name.) Every cache
entry carries its own `sha256` pin and the Rust side re-verifies every hash
before an entry runs — a truncated or wrong upload fails loudly.

Files with source `"local"` carry no `url`: nobody fetches them (see the
source-kind rules below); an entry whose local file is absent prints
`SOAK SKIP` and passes.

Then run the suite:

```bash
cargo test -p room --test live_soak --locked
```

## The selftest entry (offline pipeline proof)

The manifest always ships `boom-selftest` first: kind `boom`, vendored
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

## The curated corpus (real public Boom/MBF demos)

Five candidates were curated; **four are wired into the manifest**, each
with its bless pin committed. Every demo's header bytes were verified to
carry the Boom 2.02 (`202` + `Boom`) or MBF v2.03 (`203` + `MBF`) signature,
so the real detection path routes them to the manifest's kind:

| entry | kind | demo | what it is |
|---|---|---|---|
| `boom-lv01o560` | boom | `lv01o560.lmp` | MAP01 nomo 0:05.60, legionnaire79, DSDA-Doom 0.28.2 cl9, 2025 |
| `boom-no313297` | boom | `no313297.lmp` | MAP31 nomo 0:32.97, InTraining, DSDA-Doom 0.24.2 cl9, 2022 |
| `mbf-lv01-004` | mbf | `lv01-004.lmp` | MAP01 UV-speed TAS 0:04.97, Cameron Prosser, TASMBF, 2001 |
| `mbf-bt19-031` | mbf | `bt19-031.lmp` | MAP19 nomo TAS 0:31.91, Sedlo, MBF, 2000 |

A fifth candidate, Ling's MAP07 tyson demo (`d2m7uvfast.lmp`, PrBoom+
2.5.1.4 cl9, 2014), is **withheld as a recorded finding**: playback panics
at tic 5146/6256 in `r_segs/wall.rs:393` (`rw_toptexturemid +=
(*sidedef).rowoffset` — non-wrapping add; vanilla C wraps). The soak schema
has no xfail marking, so per the curation flow the entry moved to the
maintainer report instead of the manifest; re-curate it once the wall
texturing arithmetic is made wrapping.

Demos arrive through the fetch loop (DSDA serves zips); the prboom+/dsda-doom
metadata trailer after the end marker is engine-invisible by design (the
drive never consumes the marker).

All four run on **doom2.wad, source `local`** (pinned
`10d67824b11025ddd9198e8cfc87ca335ee6e2d3e63af4180fa9b8a471893255`, the
canonical v1.9 IWAD of 14,604,584 bytes): copyrighted, no legal download URL
exists, so nobody fetches it. To replay the curated corpus locally, place
your `doom2.wad` into the cache dir under that pin:

```bash
sha256sum doom2.wad   # must print the pinned hash (a wrong file fails loudly)
cp doom2.wad ~/.cache/woom24/soak/doom2.wad
```

Without it the four entries print `SOAK SKIP` (CI included — the curated
corpus is a maintainer-run oracle; the selftest keeps CI covered). A
different IWAD build fails the hash pin loudly: these demos were recorded on
1.9 and must be replayed on 1.9.

Provenance terms: the demos are freely redistributable data (public DSDA
archive submissions); each entry's manifest `provenance` names the DSDA
distribution URL, the author, the run and the recording port. The
hand-written DSDA `.txt` files for three of the Boom demos say
"complevel 2"; the demo bytes (and DSDA's own DB labels) say Boom-format —
the bytes are the authority, and the soak's detection assertion is exactly
about the bytes.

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
- `source: "cache"` requires `url` + `sha256`; a `.zip` url means the fetch
  step unpacks the archive's single `.lmp` under `file` (DSDA's distribution
  shape). `source: "selftest"` requires `sha256` and takes no `url`;
  `source: "vendored"` resolves against the repo root and takes no `url`.
- `source: "local"` requires `sha256` and takes no `url`: the maintainer
  hand-places the file into the cache dir (a pinned copyrighted IWAD such as
  `doom2.wad` has no legal download URL — never commit or upload it).
  Entries needing an absent local file print `SOAK SKIP` and pass, so CI
  runs the selftest while the curated corpus replays wherever the IWAD is
  supplied.
- `max_tics` caps each run; a demo shorter than the cap is driven to its own
  length (the end-of-demo marker is never consumed). The tic count is read
  with the engine-faithful walk: 4-byte tics from the header end to the
  first `0x80` at a tic boundary — prboom+/dsda-doom append a metadata
  block (PWAD/PORTNAME/CMDLINE records) after the marker on real cl9 demos,
  and the engine never reads past it.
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

## MBF21 candidates (curation posture, F3-C C3)

No mbf21 entries are curated yet: the `kind` enum carries only `boom` /
`mbf` (additive later by schema version bump, per the parser rules). When
the first mbf21 candidate is curated, three standing rules apply — the
surfaced windows are documented desync windows, never silent ones:

- **OPTIONS-carrying mapsets are excluded** until the
  OPTIONS-lump-at-map-load work lands. Real mbf21 mapsets ship an OPTIONS
  lump this tree does not read yet, so a live demo on such a mapset
  desyncs regardless of how faithfully the demo format itself is
  replayed. Screen candidates by mapset, not just by demo.
- **The voodooscroller and friendly_spawn windows defer their demos.**
  The comp[30] / comp[29] consumer arms landed inert (this tree has no
  voodoo dolls, and the MBF-era `A_Spawn` codepointer body does not
  exist — a patch assigning it already desyncs at the DeHacked layer).
  A candidate whose mapset rests a voodoo doll on a slow scroller, or
  whose deh patch assigns `A_Spawn`, is excluded until those surfaces
  land.
- **The dsda differential is the acceptance authority.** Before an mbf21
  entry enters the manifest, the same demo + IWAD must replay
  observably-identically under dsda-doom side by side (the
  differential-testing pattern) — header detection alone (the 221
  signature) proves the format, not the behavior.

## CI

`.github/workflows/ci.yml` carries a separate `live-soak` job:
`continue-on-error: true` (F9's non-blocking designation — external corpus
health must never gate the tree), the corpus cache keyed on
`hashFiles('room/tests/fixtures/soak/manifest.json')`, the fetch step above,
then `cargo test -p room --test live_soak --locked`. Skipped entries print
`SOAK SKIP` and pass; the selftest entry always runs.

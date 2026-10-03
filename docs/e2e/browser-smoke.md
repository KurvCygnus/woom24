# Browser Golden Smoke (F9-M4) — runbook

The browser smoke is the third leg of F9's e2e story: the Node scenario runner
(Task 3) proves the wasm engine's frame/state digests headlessly; the browser
smoke drives the **real production wasm artifact** (`shells/web/www`) in a
**real browser** (playwright's bundled chromium) through the shell's real UI:

```
IWAD file picker -> launcher panel -> Start -> title screen
  -> ESC menu -> New Game -> Episode 1 -> "I'm too young to die" -> E1M1
  -> hold ArrowUp -> the presented frame changes
```

Assertions per stage:

| Stage | Asserts |
|---|---|
| boot | status shows the IWAD prompt (the stable post-init text; the "wasm ok" line is transient), no uncaught page errors, launcher panel visible with `IWAD: freedoom1.wad` + `Start` |
| start | `data-woom24-started` DOM marker set (engine exists), launcher torn down, canvas non-blank (PNG size probe), **`title.png` golden** |
| new game | **`main-menu.png` golden**, **`e1m1-spawn.png` golden** (full HUD visible ~5 s after the skill pick, past the screen wipe) |
| smoke | ~28 tics of forward motion change the presented frame (PNG bytes differ — deterministic encoding, so equal bytes would mean a frozen engine) |

## Layout

Everything lives under `shells/web/e2e/` (peer of the shell's `scripts/`):

| File | Role |
|---|---|
| `package.json` / `package-lock.json` | the only npm dependency: `@playwright/test` (maintainer-approved for F9-M4; not a Rust crate — the dependency freeze does not apply) |
| `playwright.config.ts` | single worker (the three tests form one serial boot flow), tolerance config, static-server webServer |
| `static-server.mjs` | zero-dependency static server for `shells/web/www` (correct `application/wasm` MIME, no cache) |
| `global-setup.mjs` | fails fast with the build recipe when the wasm pkg is missing (the build is never hidden inside playwright startup) |
| `tests/browser-smoke.spec.ts` | the suite |
| `tests/browser-smoke.spec.ts-snapshots/*.png` | the committed goldens |

## Run locally

Prerequisites: node + npm (the repo's node install ships corepack:
`corepack npm ...` works wherever bare `npm` is missing), the
`wasm32-unknown-unknown` rustup target, `wasm-bindgen-cli` 0.2.121 (the build
script enforces the lockstep), and a one-time
`npx playwright install chromium`.

```bash
# 1. build the production artifact (the suite refuses to run without it)
bash shells/web/scripts/build-www.sh
#    (windows: powershell -NoProfile -ExecutionPolicy Bypass -File shells/web/scripts/build-www.ps1)

# 2. deps (first run only)
cd shells/web/e2e && npm install && npx playwright install chromium

# 3. run
npm test
```

The suite serves `shells/web/www` on `127.0.0.1:8129` itself (reuse an
already-running instance outside CI); it never touches the network beyond
localhost.

## Goldens and re-blessing

The goldens are **canvas-only screenshots** (`#screen` element, engine
framebuffer content — no DOM text), so one set serves every OS; the config's
`snapshotPathTemplate` drops playwright's automatic platform suffix.

Browser rendering is not bit-deterministic across GPUs/drivers, and the smoke
runs on the real wall clock (35 tics/s via rAF; capture tics are never pinned).
The F9-M4 design decision is therefore **structural assertions + tolerant
screenshot diff — never exact hashes**:

- `expect(...).toHaveScreenshot` with `maxDiffPixelRatio: 0.05` (5% of the
  1280x800 canvas ≈ 51k pixels; per-pixel color tolerance stays playwright's
  default 0.2).
- Measured on the development machine (windows, real GPU): `title.png` and
  `main-menu.png` diff by **0 pixels** between runs; `e1m1-spawn.png` diffs by
  **336 pixels** (~0.03% — HUD face glance + animated texture phase). The 5%
  budget is ~150x the observed noise and still fails hard on any structural
  break (blank canvas, wrong screen, missing HUD, menu mis-navigation).
- Structural (tolerance-independent) checks on top: boot-marker attribute,
  launcher DOM text, canvas non-blank PNG-size probe, frame-to-frame change
  under movement input.

Re-bless (after any intentional visual change):

```bash
cd shells/web/e2e && npm run test:bless    # playwright test --update-snapshots
```

Commit the three updated PNGs. Always eyeball a `git diff` of the goldens
before committing — a bless that silently captured the wrong screen is a
regression oracle pointing the wrong way.

## The boot-completion DOM marker

The engine's start entries are invisible to hosts until the init pipeline
returns, and the `woom24-started` document event is transient. The loader
(`shells/web/www/woom24.js`) therefore also sets a persistent
`data-woom24-started="1"` attribute on `<html>` on both start paths (launcher
event + standard entry). The smoke waits on that attribute; it is pure shell
surface — the engine never sees it.

## CI

The `browser-e2e` job in `.github/workflows/ci.yml` runs the same suite on
every push (ubuntu, LFS checkout provides `freedoom1.wad`, `--with-deps`
installs chromium's system libraries). It is **NON-BLOCKING**
(`continue-on-error: true`) like the live soak: browser/GPU variance must
never gate the tree. `test-results/` (failure traces) upload as a workflow
artifact. Note the goldens are shared cross-platform (see above); if the linux
runner's SwiftShader GL rasterization ever drifts past the 5% budget, the job
annotates the failure without turning the tree red.

## Scope guards

- The suite is a **smoke**, not a determinism oracle — tic-exact regression
  detection stays with the Node scenario runner + cross-target ledger gate
  (they hash the engine framebuffer; the browser cannot).
- The IWAD input is the LFS-tracked `freedoom1.wad`, used read-only. WAD files
  are never committed outside LFS and never fetched at runtime (the shell's
  own constraint-1 contract is untouched: the *test* serves the artifact, the
  *engine* still fetches nothing).
- The suite must keep working with the production pkg — if a test seems to
  need the `harness` feature, the design is wrong.

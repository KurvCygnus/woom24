// F9-M4 browser golden smoke: chromium drives the real production wasm build
// (shells/web/www) over a local static server. Runbook: docs/e2e/browser-smoke.md
import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests",
  // The three tests form one serial boot flow (one page, one engine instance).
  workers: 1,
  fullyParallel: false,
  retries: 0,
  timeout: 120_000,
  globalSetup: "./global-setup.mjs",

  use: {
    baseURL: "http://127.0.0.1:8129",
    headless: true,
    viewport: { width: 1280, height: 900 },
    deviceScaleFactor: 1,
    trace: "retain-on-failure",
  },

  expect: {
    toHaveScreenshot: {
      // Browser rendering is not bit-deterministic across GPUs/BLINK runs
      // (F9-M4 design decision: structural assertions + tolerant screenshot
      // diff, never exact hashes). 5% of the 1280x800 canvas absorbs the
      // known nondeterministic regions (menu/title skull blink, in-game
      // animated textures + HUD face) while still failing hard on any
      // structural break (blank canvas, wrong screen, missing HUD, menu
      // mis-navigation).
      animations: "disabled",
      caret: "hide",
      maxDiffPixelRatio: 0.05,
    },
  },

  // Default template minus the {platform} segment: the goldens are
  // canvas-only screenshots (engine framebuffer, no DOM text), so one set of
  // snapshots is shared across OSes instead of one per platform.
  snapshotPathTemplate: "{snapshotDir}/{testFileDir}/{testFileName}-snapshots/{arg}{ext}",

  webServer: {
    command: "node static-server.mjs",
    url: "http://127.0.0.1:8129/",
    reuseExistingServer: !process.env.CI,
    timeout: 30_000,
  },

  reporter: [["list"]],
});

// F9-M4 browser golden smoke: boot -> new game -> play a bit, through the
// shell's real UI (file picker -> launcher Start -> doom menu) in real
// chromium against the production wasm artifact. Runbook + re-bless recipe:
// docs/e2e/browser-smoke.md
import { expect, test, type Page } from "@playwright/test";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
// tests/ -> e2e -> web -> shells -> repo root.
const REPO_ROOT = path.resolve(HERE, "..", "..", "..", "..");
// LFS-tracked Freedoom IWAD, used strictly as a read-only harness input.
const IWAD = path.join(REPO_ROOT, "freedoom1.wad");

// Structural "canvas is non-blank" probe without a PNG decoder: a solid-color
// 640x400 canvas PNG encodes to well under 10 KB, any engine frame to an
// order of magnitude more.
const NON_BLANK_MIN_BYTES = 30_000;

test.describe.serial("browser smoke", () => {
  let page: Page;

  test.beforeAll(async ({ browser }) => {
    page = await browser.newPage();
  });

  test("boot: wasm module initializes and the launcher panel appears", async () => {
    const pageErrors: string[] = [];
    page.on("pageerror", (e) => pageErrors.push(String(e)));

    await page.goto("/");
    // Boot signal: the loader overwrites its transient "wasm ok" text in the
    // same tick, so the stable observable state after a successful wasm init
    // is the IWAD prompt (the failure path shows "wasm load failed" instead).
    await expect(page.locator("#status")).toHaveText(/Select a local IWAD file to start/, {
      timeout: 30_000,
    });

    // Minimal entry: the shell's real IWAD file picker.
    await page.locator("body > input[type=file][accept='.wad']").setInputFiles(IWAD);

    const launcher = page.locator("#woom24-launcher");
    await expect(launcher).toBeVisible();
    await expect(launcher).toContainText("IWAD: freedoom1.wad");
    await expect(launcher.locator("button")).toHaveText("Start");
    expect(pageErrors, "no uncaught page errors during boot").toEqual([]);
  });

  test("start: engine boots into the title screen", async () => {
    await page.locator("#woom24-launcher button").click();

    // Boot-completion DOM marker: the loader sets it when the engine's
    // woom24-started latch fires (init pipeline returned, engine exists).
    await expect(page.locator("html[data-woom24-started='1']")).toBeAttached({ timeout: 60_000 });
    // The launcher tears itself down on a successful boot.
    await expect(page.locator("#woom24-launcher")).toHaveCount(0);

    // The first presented frames land on the static title screen.
    await page.waitForTimeout(2_500);
    const title = await page.locator("#screen").screenshot();
    expect(title.byteLength).toBeGreaterThan(NON_BLANK_MIN_BYTES);
    await expect(page.locator("#screen")).toHaveScreenshot("title.png");
  });

  test("new game: menu navigation reaches E1M1 and input moves the view", async () => {
    // Escape opens the main menu (key_menu_activate) and Enter confirms
    // (key_menu_forward). Item 0 of every menu: New Game -> Episode 1
    // ("Knee-Deep in the Dead") -> "I'm too young to die" ->
    // G_DeferedInitNew -> E1M1 (room/src/doom/m_menu/tables.rs item order).
    await page.keyboard.press("Escape");
    await page.waitForTimeout(400);
    await expect(page.locator("#screen")).toHaveScreenshot("main-menu.png");

    await page.keyboard.press("Enter"); // New Game
    await page.waitForTimeout(400);
    await page.keyboard.press("Enter"); // Episode 1
    await page.waitForTimeout(400);
    await page.keyboard.press("Enter"); // Skill: I'm too young to die

    // Level load + screen wipe settle within a few wall seconds at 35 tics/s.
    await page.waitForTimeout(5_000);
    await expect(page.locator("#screen")).toHaveScreenshot("e1m1-spawn.png");

    // Smoke interaction: ~28 tics of forward motion must change the frame
    // (PNG encoding is deterministic, so equal bytes would mean equal pixels
    // = a frozen engine).
    const before = await page.locator("#screen").screenshot();
    await page.keyboard.down("ArrowUp");
    await page.waitForTimeout(800);
    await page.keyboard.up("ArrowUp");
    const after = await page.locator("#screen").screenshot();
    expect(after.byteLength).toBeGreaterThan(NON_BLANK_MIN_BYTES);
    expect(Buffer.compare(before, after), "frame must change under movement input").not.toBe(0);
  });
});

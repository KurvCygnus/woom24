// Fails fast (with the build recipe) when the production wasm pkg is missing,
// instead of letting every test fail on a blank page. The build itself is
// deliberately NOT run here: playwright's webServer would inherit a
// multi-minute cargo build into every test invocation's startup budget; the
// runbook (docs/e2e/browser-smoke.md) and CI both build explicitly.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WASM = path.resolve(HERE, "..", "www", "pkg", "room_shell_web_bg.wasm");

export default function () {
  if (!fs.existsSync(WASM)) {
    console.error(
      "browser e2e: shells/web/www/pkg/room_shell_web_bg.wasm is missing.\n" +
        "Build the production artifact first:\n" +
        "  bash shells/web/scripts/build-www.sh          (linux/macos)\n" +
        "  powershell -NoProfile -ExecutionPolicy Bypass -File shells/web/scripts/build-www.ps1  (windows)",
    );
    process.exit(1);
  }
}

// F9-M4 browser smoke: zero-dependency static server for shells/web/www.
// The wasm artifact needs http:// (file:// cannot stream-compile wasm), and
// the playwright config's webServer probes this server before running the
// suite. Equivalent to `python -m http.server` but with the MIME types the
// shell needs (application/wasm matters: instantiateStreaming requires it),
// no cache (a stale pkg would poison a fresh bless) and no directory listing.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
// The served tree is the shell's www/ (index.html + woom24.js + pkg/).
const ROOT = path.resolve(HERE, "..", "www");
const PORT = Number(process.env.PORT ?? 8129);

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json",
  ".png": "image/png",
};

http.createServer((req, res) => {
  let pathname;
  try {
    pathname = decodeURIComponent(new URL(req.url ?? "/", "http://127.0.0.1").pathname);
  } catch {
    res.writeHead(400).end();
    return;
  }
  if (pathname.endsWith("/")) pathname += "index.html";
  const file = path.normalize(path.join(ROOT, pathname));
  if (!file.startsWith(ROOT + path.sep) && file !== ROOT) {
    res.writeHead(403).end();
    return;
  }
  fs.readFile(file, (err, data) => {
    if (err) {
      res.writeHead(404).end("not found");
      return;
    }
    res.writeHead(200, {
      "content-type": MIME[path.extname(file).toLowerCase()] ?? "application/octet-stream",
      "cache-control": "no-store",
    });
    res.end(data);
  });
}).listen(PORT, "127.0.0.1", () => {
  console.log(`woom24 e2e static server: http://127.0.0.1:${PORT}/ (root: ${ROOT})`);
});

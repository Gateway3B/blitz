#!/usr/bin/env node
// Renders every HTML page of a directory in Chrome and in Blitz at the same
// viewport and reports how much each pair differs.
//
//   node g3/tools/parity.mjs <pages-dir> --out <out-dir>
//        [--width 390] [--height 844] [--scale 2] [--filter text]
//        [--chrome path/to/chrome] [--blitz path/to/g3_render] [--fresh] [--sheets]
//        [--blitz-dir dir-of-pngs-and-rects] [--root "#id" | ".class"]
//
// Writes <out>/chrome/*.png, <out>/blitz/*.png, <out>/diff/*.png,
// <out>/report.json and <out>/report.html (worst pages first); --sheets also
// writes <out>/sheet/*.png, the three side by side.
//
// The score is the share of 4x4 CSS-pixel cells whose average colour differs
// by more than 24/255 in any channel, so anti-aliasing and sub-pixel text
// differences don't count but a missing icon or a shifted row does.
// It also compares every element's border box (Blitz layout against
// getBoundingClientRect) and lists the innermost elements whose size differs:
// those are the causes, everything around them is a consequence.
// Screenshots are reused when they are newer than their page; --fresh retakes
// them. Build the Blitz side first:
//   cargo build --release --example g3_render
import { execFile, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { decodePng, encodePngRgb } from "./png.mjs";

const args = process.argv.slice(2);
const flag = (name) => args.includes(name);
const option = (name, fallback) => (flag(name) ? args[args.indexOf(name) + 1] : fallback);
const pagesDir = path.resolve(args[0] ?? ".");
const outDir = path.resolve(option("--out", path.join(pagesDir, "parity")));
const width = Number(option("--width", 390));
const height = Number(option("--height", 844));
const scale = Number(option("--scale", 2));
const filter = option("--filter", "");
const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const exe = process.platform === "win32" ? ".exe" : "";
const blitz = path.resolve(option("--blitz", path.join(repo, `target/release/examples/g3_render${exe}`)));
const chrome = option(
  "--chrome",
  [
    process.env.CHROME,
    "C:/Program Files/Google/Chrome/Application/chrome.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ].find((candidate) => candidate && fs.existsSync(candidate)),
);
const CELL = 4; // CSS px
const THRESHOLD = 24;

const run = (file, argv) =>
  new Promise((resolve, reject) =>
    execFile(file, argv, { maxBuffer: 1 << 26 }, (error, stdout, stderr) => (error ? reject(new Error(`${file}: ${stderr || error.message}`)) : resolve(stdout))),
  );
const mtime = (file) => (fs.existsSync(file) ? fs.statSync(file).mtimeMs : 0);
const stale = (png, page) => flag("--fresh") || mtime(png) < mtime(page);

const pages = fs
  .readdirSync(pagesDir)
  .filter((name) => name.endsWith(".html") && name.includes(filter))
  .sort()
  .map((name) => ({ name: name.slice(0, -5), file: path.join(pagesDir, name) }));
if (!pages.length) throw new Error(`No .html pages in ${pagesDir}`);
for (const dir of ["chrome", "blitz", "diff", "sheet"]) fs.mkdirSync(path.join(outDir, dir), { recursive: true });
// --blitz-dir: PNGs and rects rendered elsewhere (an app's own headless
// renderer) instead of g3_render's.
const blitzDir = option("--blitz-dir") && path.resolve(option("--blitz-dir"));
const dirOf = (dir) => (dir === "blitz" && blitzDir ? blitzDir : path.join(outDir, dir));
const png = (dir, page) => path.join(dirOf(dir), `${page.name}.png`);
const rectsFile = (dir, page) => path.join(dirOf(dir), `${page.name}.rects.json`);
// The same rows as `g3_render --rects`: [depth, tag, id, class, x, y, width, height, font-size].
const RECTS = `JSON.stringify([...document.querySelectorAll("*")].map((e) => {
  let depth = 0;
  for (let p = e.parentElement; p; p = p.parentElement) depth++;
  const r = e.getBoundingClientRect();
  return [depth, e.localName, e.id, e.getAttribute("class") ?? "", r.x, r.y, r.width, r.height, parseFloat(getComputedStyle(e).fontSize)];
}))`;

// Chrome, driven over the DevTools protocol: the command-line screenshot
// can't go narrower than the minimum window width (about 500px on Windows).
if (!chrome) throw new Error("Chrome not found; pass --chrome");
const chromePages = pages.filter((page) => stale(png("chrome", page), page.file));
if (chromePages.length) {
  const profile = fs.mkdtempSync(path.join(outDir, "profile-"));
  const browser = spawn(chrome, ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--disable-extensions", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
  try {
    const portFile = path.join(profile, "DevToolsActivePort");
    for (let i = 0; !fs.existsSync(portFile); i++) {
      if (i > 200) throw new Error("Chrome did not start");
      await sleep(100);
    }
    const [port, browserPath] = fs.readFileSync(portFile, "utf8").trim().split("\n");
    const socket = new WebSocket(`ws://127.0.0.1:${port}${browserPath}`);
    await new Promise((resolve, reject) => ((socket.onopen = resolve), (socket.onerror = reject)));
    let nextId = 0;
    const pending = new Map(), waiters = [];
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message.id) {
        const { resolve, reject } = pending.get(message.id);
        pending.delete(message.id);
        message.error ? reject(new Error(message.error.message)) : resolve(message.result);
      } else {
        const index = waiters.findIndex((w) => w.method === message.method && w.sessionId === message.sessionId);
        if (index >= 0) waiters.splice(index, 1)[0].resolve(message.params);
      }
    };
    const send = (method, params = {}, sessionId) =>
      new Promise((resolve, reject) => {
        pending.set(++nextId, { resolve, reject });
        socket.send(JSON.stringify({ id: nextId, method, params, sessionId }));
      });
    const event = (method, sessionId) => new Promise((resolve) => waiters.push({ method, sessionId, resolve }));
    await Promise.all(
      Array.from({ length: 4 }, async () => {
        const { targetId } = await send("Target.createTarget", { url: "about:blank" });
        const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
        await send("Page.enable", {}, sessionId);
        await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false }, sessionId);
        for (let page; (page = chromePages.shift()); ) {
          const loaded = event("Page.loadEventFired", sessionId);
          await send("Page.navigate", { url: pathToFileURL(page.file).href }, sessionId);
          await loaded;
          // Fonts, and a moment for first-paint transitions to settle. (A timer:
          // requestAnimationFrame does not fire in a background tab.)
          await send("Runtime.evaluate", { expression: "document.fonts.ready.then(() => new Promise((r) => setTimeout(r, 150)))", awaitPromise: true }, sessionId);
          const { data } = await send("Page.captureScreenshot", { format: "png" }, sessionId);
          fs.writeFileSync(png("chrome", page), Buffer.from(data, "base64"));
          const rects = await send("Runtime.evaluate", { expression: RECTS, returnByValue: true }, sessionId);
          fs.writeFileSync(rectsFile("chrome", page), rects.result.value);
        }
      }),
    );
    socket.close();
  } finally {
    browser.kill();
    await sleep(300);
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
}

// Blitz, all stale pages in one process.
const blitzPages = blitzDir ? [] : pages.filter((page) => stale(png("blitz", page), page.file));
const failures = {};
for (let i = 0; i < blitzPages.length; i += 40) {
  const batch = blitzPages.slice(i, i + 40);
  const argv = ["--rects", "--width", width, "--height", height, "--scale", scale, "--out", path.join(outDir, "blitz")].map(String);
  try {
    await run(blitz, [...argv, ...batch.map((page) => page.file)]);
  } catch {
    // One page took the batch down: render them one by one to find it.
    for (const page of batch) {
      if (!stale(png("blitz", page), page.file)) continue;
      await run(blitz, [...argv, page.file]).catch((error) => (failures[page.name] = String(error.message).trim().split("\n").slice(-3).join(" ")));
    }
  }
}

// Compare.
function cells(image) {
  const size = CELL * scale, cols = Math.floor(image.width / size), rows = Math.floor(image.height / size);
  const out = new Float32Array(cols * rows * 3);
  for (let cy = 0; cy < rows; cy++)
    for (let cx = 0; cx < cols; cx++) {
      let r = 0, g = 0, b = 0;
      for (let y = cy * size; y < (cy + 1) * size; y++)
        for (let x = cx * size; x < (cx + 1) * size; x++) {
          const i = (y * image.width + x) * image.channels;
          r += image.rows[i]; g += image.rows[i + 1]; b += image.rows[i + 2];
        }
      out.set([r / size ** 2, g / size ** 2, b / size ** 2], (cy * cols + cx) * 3);
    }
  return { cols, rows, out };
}

// Chrome, Blitz and the difference side by side at one pixel per CSS pixel.
function sheet(a, b, heat, heatCols) {
  const gap = 8, out = Buffer.alloc((width * 3 + gap * 2) * height * 3, 255);
  const put = (column, x, y, rgb) => out.set(rgb, (y * (width * 3 + gap * 2) + column * (width + gap) + x) * 3);
  const shrink = (image, x, y) => {
    let sum = [0, 0, 0];
    for (let dy = 0; dy < scale; dy++)
      for (let dx = 0; dx < scale; dx++) {
        const i = ((y * scale + dy) * image.width + x * scale + dx) * image.channels;
        for (let c = 0; c < 3; c++) sum[c] += image.rows[i + c];
      }
    return sum.map((v) => v / scale ** 2);
  };
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) {
      put(0, x, y, shrink(a, x, y));
      put(1, x, y, shrink(b, x, y));
      const cell = (Math.min(Math.floor(y / CELL), Math.floor(heat.length / 3 / heatCols) - 1) * heatCols + Math.min(Math.floor(x / CELL), heatCols - 1)) * 3;
      put(2, x, y, heat.subarray(cell, cell + 3));
    }
  return encodePngRgb(width * 3 + gap * 2, height, out);
}

const results = [];
for (const page of pages) {
  const result = { name: page.name, score: 1, note: failures[page.name] };
  results.push(result);
  if (!fs.existsSync(png("blitz", page)) || !fs.existsSync(png("chrome", page))) {
    result.note ??= "not rendered";
    continue;
  }
  const a = decodePng(fs.readFileSync(png("chrome", page))), b = decodePng(fs.readFileSync(png("blitz", page)));
  if (a.width !== b.width || a.height !== b.height) {
    result.note = `sizes differ: chrome ${a.width}x${a.height}, blitz ${b.width}x${b.height}`;
    continue;
  }
  const ca = cells(a), cb = cells(b);
  let different = 0;
  const heat = Buffer.alloc(ca.cols * ca.rows * 3);
  for (let i = 0; i < ca.cols * ca.rows; i++) {
    const delta = Math.max(...[0, 1, 2].map((c) => Math.abs(ca.out[i * 3 + c] - cb.out[i * 3 + c])));
    if (delta > THRESHOLD) different++;
    // Grey Chrome rendering, tinted red where the two differ.
    const grey = 255 - (255 - (ca.out[i * 3] + ca.out[i * 3 + 1] + ca.out[i * 3 + 2]) / 3) * 0.35;
    heat.set(delta > THRESHOLD ? [255, Math.max(0, 200 - delta * 2), Math.max(0, 200 - delta * 2)] : [grey, grey, grey], i * 3);
  }
  result.score = different / (ca.cols * ca.rows);
  fs.writeFileSync(png("diff", page), encodePngRgb(ca.cols, ca.rows, heat));
  if (flag("--sheets")) fs.writeFileSync(png("sheet", page), sheet(a, b, heat, ca.cols));
}

// Element boxes: which elements have a different size in Blitz, counting only
// the innermost ones (a parent that is taller because its child is taller is
// a consequence, not a cause).
const causes = new Map();
const TOLERANCE = 0.75;
// --root "#id" or ".class": compare only that element's subtree, for pages
// whose markup around it differs (a static page against a mounted app).
const root = option("--root");
function subtree(rows) {
  if (!root) return rows;
  const start = rows.findIndex((row) => (root[0] === "#" ? row[2] === root.slice(1) : row[3].split(/\s+/).includes(root.slice(1))));
  if (start < 0) return [];
  let end = start + 1;
  while (end < rows.length && rows[end][0] > rows[start][0]) end++;
  return rows.slice(start, end).map((row) => [row[0] - rows[start][0], ...row.slice(1)]);
}
for (const result of results) {
  const page = pages.find((p) => p.name === result.name);
  if (!fs.existsSync(rectsFile("chrome", page)) || !fs.existsSync(rectsFile("blitz", page))) continue;
  const a = subtree(JSON.parse(fs.readFileSync(rectsFile("chrome", page), "utf8"))), b = subtree(JSON.parse(fs.readFileSync(rectsFile("blitz", page), "utf8")));
  if (a.length !== b.length || a.some((row, i) => row[1] !== b[i][1])) {
    result.boxes = `element trees differ (chrome ${a.length}, blitz ${b.length})`;
    continue;
  }
  const hidden = (row) => row[6] === 0 && row[7] === 0;
  const delta = a.map((row, i) => (hidden(row) && hidden(b[i]) ? [0, 0] : [b[i][6] - row[6], b[i][7] - row[7]]));
  const wrong = delta.map(([w, h]) => Math.abs(w) > TOLERANCE || Math.abs(h) > TOLERANCE);
  const hasWrongChild = new Array(a.length).fill(false), stack = [];
  for (let i = 0; i < a.length; i++) {
    stack.length = a[i][0];
    if (wrong[i] && stack.length) hasWrongChild[stack.at(-1)] = true;
    stack.push(i);
  }
  result.boxes = { elements: a.length, wrong: wrong.filter(Boolean).length, causes: [] };
  const note = (name, what, id) => {
    result.boxes.causes.push(`${what}${id ? ` #${id}` : ""}`);
    const entry = causes.get(name) ?? { count: 0, pages: new Set(), example: what };
    entry.count++;
    entry.pages.add(result.name);
    causes.set(name, entry);
  };
  const label = ([, tag, , cls]) => `${tag}${cls ? "." + cls.split(/\s+/)[0] : ""}`;
  // A font size is a cause where it differs but the parent's does not.
  stack.length = 0;
  for (let i = 0; i < a.length; i++) {
    stack.length = a[i][0];
    const parent = stack.at(-1), differs = (j) => Math.abs(a[j][8] - b[j][8]) > 0.05;
    if (!hidden(a[i]) && differs(i) && (parent === undefined || !differs(parent))) note(`${label(a[i])} font-size`, `${label(a[i])}  font-size ${a[i][8]}->${b[i][8]}`, a[i][2]);
    stack.push(i);
  }
  for (let i = 0; i < a.length; i++) {
    if (!wrong[i] || hasWrongChild[i]) continue;
    const [, tag, id, cls] = a[i];
    const name = label(a[i]);
    const what = `${name}  ${Math.abs(delta[i][0]) > TOLERANCE ? `w ${a[i][6].toFixed(1)}->${b[i][6].toFixed(1)} ` : ""}${Math.abs(delta[i][1]) > TOLERANCE ? `h ${a[i][7].toFixed(1)}->${b[i][7].toFixed(1)}` : ""}`.trim();
    note(name, what, id);
  }
}

results.sort((x, y) => y.score - x.score || x.name.localeCompare(y.name));
fs.writeFileSync(path.join(outDir, "report.json"), JSON.stringify({ width, height, scale, cell: CELL, threshold: THRESHOLD, pages: results }, null, 1));
const percent = (score) => `${(score * 100).toFixed(1)}%`;
const escapeHtml = (text) => String(text).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
fs.writeFileSync(
  path.join(outDir, "report.html"),
  `<!doctype html><meta charset="utf-8"><title>Blitz parity</title>
<style>body{font:14px system-ui;margin:16px;background:#f4f4f5}section{background:#fff;margin:0 0 16px;padding:12px;border-radius:8px}
h2{font-size:15px;margin:0 0 8px}.row{display:flex;gap:12px;align-items:flex-start}figure{margin:0}figcaption{color:#666;font-size:12px}
img{width:${Math.min(width, 300)}px;border:1px solid #ddd;image-rendering:auto}</style>
<h1>Blitz parity: ${pages.length} pages at ${width}x${height}</h1>
${results
  .map(
    (r) => `<section><h2>${escapeHtml(r.name)} — ${percent(r.score)}${r.note ? ` (${escapeHtml(r.note)})` : ""}</h2><div class="row">
${["chrome", "blitz", "diff"].map((dir) => `<figure><img loading="lazy" src="${dir}/${encodeURIComponent(r.name)}.png"><figcaption>${dir}</figcaption></figure>`).join("")}
</div></section>`,
  )
  .join("\n")}`,
);

const buckets = [0.005, 0.02, 0.1, 1.01];
const labels = ["match (<0.5%)", "close (<2%)", "off (<10%)", "broken (>=10%)"];
const counts = buckets.map((limit, i) => results.filter((r) => r.score < limit && r.score >= (buckets[i - 1] ?? -1)).length);
for (const r of results.filter((r) => r.score >= 0.02)) console.log(`${percent(r.score).padStart(6)}  ${r.name}${r.note ? `  (${r.note})` : ""}`);
if (causes.size) {
  console.log("\nElements whose own size differs (innermost only), by how often:");
  for (const [name, entry] of [...causes].sort((x, y) => y[1].count - x[1].count).slice(0, Number(option("--causes", 30))))
    console.log(`${String(entry.count).padStart(5)} on ${String(entry.pages.size).padStart(3)} pages  ${name}   e.g. ${entry.example}`);
}
console.log(labels.map((label, i) => `${counts[i]} ${label}`).join(", "));
console.log(`mean ${percent(results.reduce((sum, r) => sum + r.score, 0) / results.length)} over ${results.length} pages; ${path.join(outDir, "report.html")}`);

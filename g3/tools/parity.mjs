#!/usr/bin/env node
// Renders every HTML page of a directory in Chrome and in Blitz at the same
// viewport and reports how much each pair differs.
//
//   node g3/tools/parity.mjs <pages-dir> --out <out-dir>
//        [--width 390] [--height 844] [--scale 2] [--filter text]
//        [--chrome path/to/chrome] [--blitz path/to/g3_render] [--fresh]
//
// Writes <out>/chrome/*.png, <out>/blitz/*.png, <out>/diff/*.png,
// <out>/report.json and <out>/report.html (worst pages first).
//
// The score is the share of 4x4 CSS-pixel cells whose average colour differs
// by more than 24/255 in any channel, so anti-aliasing and sub-pixel text
// differences don't count but a missing icon or a shifted row does.
// Screenshots are reused when they are newer than their page; --fresh retakes
// them. Build the Blitz side first:
//   cargo build --release --example g3_render
import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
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
for (const dir of ["chrome", "blitz", "diff"]) fs.mkdirSync(path.join(outDir, dir), { recursive: true });
const png = (dir, page) => path.join(outDir, dir, `${page.name}.png`);

// Chrome, a few pages at a time (each needs its own profile directory).
if (!chrome) throw new Error("Chrome not found; pass --chrome");
const profiles = fs.mkdtempSync(path.join(outDir, "profile-"));
const queue = pages.filter((page) => stale(png("chrome", page), page.file));
await Promise.all(
  Array.from({ length: 4 }, async (_, worker) => {
    for (let page; (page = queue.shift()); ) {
      await run(chrome, [
        "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--disable-extensions",
        `--user-data-dir=${path.join(profiles, String(worker))}`,
        `--force-device-scale-factor=${scale}`, `--window-size=${width},${height}`,
        "--virtual-time-budget=2000", `--screenshot=${png("chrome", page)}`,
        pathToFileURL(page.file).href,
      ]);
    }
  }),
);
fs.rmSync(profiles, { recursive: true, force: true, maxRetries: 5 });

// Blitz, all stale pages in one process.
const blitzPages = pages.filter((page) => stale(png("blitz", page), page.file));
const failures = {};
for (let i = 0; i < blitzPages.length; i += 40) {
  const batch = blitzPages.slice(i, i + 40);
  const argv = ["--width", width, "--height", height, "--scale", scale, "--out", path.join(outDir, "blitz")].map(String);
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
console.log(labels.map((label, i) => `${counts[i]} ${label}`).join(", "));
console.log(`mean ${percent(results.reduce((sum, r) => sum + r.score, 0) / results.length)} over ${results.length} pages; ${path.join(outDir, "report.html")}`);

#!/usr/bin/env node
// Reads a screenshot of g3/probes/*.html and reports which probes are green.
//   node g3/tools/probe-report.mjs <probe.html> <screenshot.png> [--scale 2] [--json out.json]
// Rows are 20 CSS px tall with a 20x16 swatch at x=0; see the probe file.
import { readFileSync, writeFileSync } from "node:fs";
import { decodePng } from "./png.mjs";

const [htmlPath, pngPath, ...rest] = process.argv.slice(2);
const option = (name, fallback) => (rest.includes(name) ? rest[rest.indexOf(name) + 1] : fallback);
const scale = Number(option("--scale", 2));

const html = readFileSync(htmlPath, "utf8");
const probes = [...html.matchAll(/<div class="row[^"]*" id="([^"]+)">.*?>([^<>]+)<\/div>\s*$/gm)].map((m) => ({ id: m[1], label: m[2].trim() }));
const image = decodePng(readFileSync(pngPath));
const pixel = (x, y) => {
  const i = (Math.round(y * scale) * image.width + Math.round(x * scale)) * image.channels;
  return [image.rows[i], image.rows[i + 1], image.rows[i + 2]];
};
const classify = ([r, g, b]) => (g > 90 && r < 80 && b < 80 ? "pass" : r > 180 && g < 80 && b < 80 ? "fail" : "other");

const results = probes.map((probe, index) => {
  // Centre of the swatch, and a second sample for stroke/dash probes.
  const samples = [pixel(10, index * 20 + 10), pixel(5, index * 20 + 10)];
  const states = samples.map(classify);
  const state = states.every((s) => s === "pass") ? "pass" : states.includes("fail") ? "fail" : "other";
  return { ...probe, state, rgb: samples[0].join(",") };
});
const count = (state) => results.filter((r) => r.state === state).length;
for (const r of results) if (r.state !== "pass") console.log(`${r.state.toUpperCase().padEnd(5)} ${r.id.padEnd(15)} ${r.label}  [${r.rgb}]`);
console.log(`${count("pass")} pass, ${count("fail")} fail, ${count("other")} unreadable of ${results.length}`);
if (option("--json")) writeFileSync(option("--json"), JSON.stringify(results, null, 1));

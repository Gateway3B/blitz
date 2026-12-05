#!/usr/bin/env node
// Reads a screenshot of g3/probes/*.html and reports which probes are green.
//   node g3/tools/probe-report.mjs <probe.html> <screenshot.png> [--scale 2] [--json out.json]
// Rows are 20 CSS px tall with a 20x16 swatch at x=0; see the probe file.
import { readFileSync, writeFileSync } from "node:fs";
import { inflateSync } from "node:zlib";

const [htmlPath, pngPath, ...rest] = process.argv.slice(2);
const option = (name, fallback) => (rest.includes(name) ? rest[rest.indexOf(name) + 1] : fallback);
const scale = Number(option("--scale", 2));

function decodePng(file) {
  let header, data = [];
  for (let offset = 8; offset < file.length; ) {
    const length = file.readUInt32BE(offset);
    const type = file.toString("latin1", offset + 4, offset + 8);
    const body = file.subarray(offset + 8, offset + 8 + length);
    offset += 12 + length;
    if (type === "IHDR") header = { width: body.readUInt32BE(0), height: body.readUInt32BE(4), depth: body[8], colour: body[9] };
    else if (type === "IDAT") data.push(body);
  }
  const channels = { 2: 3, 6: 4 }[header.colour];
  if (!channels || header.depth !== 8) throw new Error(`Unsupported PNG (colour ${header.colour}, depth ${header.depth})`);
  const stride = header.width * channels;
  const raw = inflateSync(Buffer.concat(data));
  const rows = Buffer.alloc(stride * header.height);
  for (let y = 0; y < header.height; y++) {
    const filter = raw[y * (stride + 1)], source = y * (stride + 1) + 1, target = y * stride;
    for (let x = 0; x < stride; x++) {
      const left = x >= channels ? rows[target + x - channels] : 0;
      const up = y ? rows[target - stride + x] : 0;
      const upLeft = y && x >= channels ? rows[target - stride + x - channels] : 0;
      const p = left + up - upLeft, pa = Math.abs(p - left), pb = Math.abs(p - up), pc = Math.abs(p - upLeft);
      const paeth = pa <= pb && pa <= pc ? left : pb <= pc ? up : upLeft;
      rows[target + x] = (raw[source + x] + [0, left, up, (left + up) >> 1, paeth][filter]) & 0xff;
    }
  }
  return { ...header, channels, rows };
}

const html = readFileSync(htmlPath, "utf8");
const probes = [...html.matchAll(/<div class="row" id="([^"]+)">.*?>([^<>]+)<\/div>\s*$/gm)].map((m) => ({ id: m[1], label: m[2].trim() }));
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

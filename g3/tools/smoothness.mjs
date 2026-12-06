#!/usr/bin/env node
// Records how smoothly an app draws on an Android device: the time every
// frame reached the screen while a scripted gesture runs, from the
// compositor's own log (`dumpsys SurfaceFlinger --latency`). That includes
// the GPU and everything else between the app and the glass, which the
// headless frame timers cannot see.
//
//   node g3/tools/smoothness.mjs --package com.example.App [--serial ID]
//       [--json out.json] [--video out-dir] [--repeat 3]
//       --run "scroll down: swipe 600 1500 600 500 300; wait 1200"
//       --run "open sheet: tap 600 420; wait 900"
//
// A run is a name and steps separated by `;`:
//   swipe x1 y1 x2 y2 ms    a finger drag, in device pixels
//   tap x y
//   key NAME                KEYCODE_BACK, say
//   wait ms
//
// Frames are grouped into bursts (the app draws only when something
// changes): a gap of more than a quarter of a second ends one. For each run
// the report gives, over its bursts, the frames shown, the rate, the share
// of display refreshes that got no new frame while the app was drawing
// ("missed"), and how long the longest and the 95th-percentile frame stayed
// on screen. A smooth 60 Hz animation shows 60 fps, 0% missed and 16.7 ms.
// `moved` is whether the screen looked different after the run than before
// it: frames can be drawn without anything moving (a pressed state, say),
// and a gesture that did nothing is not a measurement of it.
//
// Up to Android 11 `input swipe` sends touchscreen events with no tool type.
// An app must treat those as touches for a swipe to scroll (Blitz does).

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const args = process.argv.slice(2);
const options = { runs: [], repeat: 1 };
for (let i = 0; i < args.length; i++) {
    const value = () => args[++i] ?? fail(`${args[i - 1]} needs a value`);
    switch (args[i]) {
        case "--package": options.package = value(); break;
        case "--serial": options.serial = value(); break;
        case "--json": options.json = value(); break;
        case "--video": options.video = value(); break;
        case "--repeat": options.repeat = Number(value()); break;
        case "--run": options.runs.push(value()); break;
        case "--layer": options.layer = value(); break;
        default: fail(`unknown argument ${args[i]}`);
    }
}
if (!options.package && !options.layer) fail("--package is required");
if (!options.runs.length) fail("at least one --run is required");

function fail(message) {
    console.error(message);
    process.exit(2);
}

const adbArgs = (rest) => (options.serial ? ["-s", options.serial, ...rest] : rest);
const adb = (...rest) =>
    execFileSync("adb", adbArgs(rest), { encoding: "utf8", maxBuffer: 64 << 20, env: { ...process.env, MSYS_NO_PATHCONV: "1" } });
const shell = (command) => adb("shell", command);
// What is on the screen now, as a digest of a screenshot.
const screen = () =>
    createHash("sha1")
        .update(execFileSync("adb", adbArgs(["exec-out", "screencap", "-p"]), { maxBuffer: 64 << 20 }))
        .digest("hex");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// The compositor's layers that belong to the app. The one that gets frames
// is found by asking each for its log.
function layers() {
    if (options.layer) return [options.layer];
    return shell("dumpsys SurfaceFlinger --list")
        .split(/\r?\n/)
        .map((line) => line.trim())
        // Android 15 lists `RequestedLayerState{<id> <name> parentId=...}`; `--latency`
        // wants the name alone.
        .map((line) => {
            const wrapped = line.match(/^RequestedLayerState\{(?:[0-9a-f]+ )?(.*?)(?: parentId=.*)?\}$/);
            return wrapped ? wrapped[1] : line;
        })
        .filter((line) => line.includes(options.package));
}

// The log of one layer: the display's refresh period, then for each of its
// last frames when it was shown, all in nanoseconds on the device's clock.
function latency(layer) {
    const lines = shell(`dumpsys SurfaceFlinger --latency '${layer}'`).trim().split(/\r?\n/);
    const period = Number(lines[0]);
    const frames = [];
    for (const line of lines.slice(1)) {
        const [, shown] = line.trim().split(/\s+/).map(Number);
        // 0 is an empty slot, and the largest value a frame not shown yet.
        if (shown > 0 && shown < 9e18) frames.push(shown);
    }
    return { period, frames };
}

function parseRun(text) {
    const colon = text.indexOf(":");
    if (colon < 0) fail(`a run is "name: steps", got "${text}"`);
    const steps = text
        .slice(colon + 1)
        .split(";")
        .map((step) => step.trim().split(/\s+/))
        .filter((step) => step[0]);
    return { name: text.slice(0, colon).trim(), steps };
}

// Whether the app under test has the screen. If it has crashed or been left,
// the next tap would land in whatever is behind it.
function inFront() {
    if (!options.package) return true;
    return shell("dumpsys window | grep mCurrentFocus").includes(options.package);
}

async function perform(step) {
    const [verb, ...rest] = step;
    if (verb !== "wait" && !inFront()) {
        fail(`${options.package} is not in front any more (did it crash?): stopping before "${step.join(" ")}"`);
    }
    switch (verb) {
        case "swipe": shell(`input swipe ${rest.join(" ")}`); break;
        case "tap": shell(`input tap ${rest.join(" ")}`); break;
        case "key": shell(`input keyevent ${rest[0]}`); break;
        case "wait": await sleep(Number(rest[0])); break;
        default: fail(`unknown step ${verb}`);
    }
}

const percentile = (sorted, fraction) =>
    sorted.length ? sorted[Math.round((sorted.length - 1) * fraction)] : 0;

// Bursts of frames, and what the gaps between frames inside them say.
function analyse(shown, period) {
    const times = [...new Set(shown)].sort((a, b) => a - b);
    const bursts = [];
    let current = [];
    for (const time of times) {
        if (current.length && time - current[current.length - 1] > 250e6) {
            bursts.push(current);
            current = [];
        }
        current.push(time);
    }
    if (current.length) bursts.push(current);

    const intervals = [];
    let duration = 0;
    let missed = 0;
    for (const burst of bursts) {
        for (let i = 1; i < burst.length; i++) {
            const interval = burst[i] - burst[i - 1];
            intervals.push(interval / 1e6);
            missed += Math.max(0, Math.round(interval / period) - 1);
        }
        duration += burst[burst.length - 1] - burst[0];
    }
    const sorted = [...intervals].sort((a, b) => a - b);
    const drawn = intervals.length;
    return {
        frames: times.length,
        bursts: bursts.length,
        seconds: duration / 1e9,
        fps: duration ? drawn / (duration / 1e9) : 0,
        missed,
        missedShare: drawn + missed ? missed / (drawn + missed) : 0,
        median: percentile(sorted, 0.5),
        p95: percentile(sorted, 0.95),
        longest: sorted[sorted.length - 1] ?? 0,
        intervals,
    };
}

async function record(run, layer, index) {
    const before = screen();
    shell(`dumpsys SurfaceFlinger --latency-clear '${layer}'`);
    let video;
    if (options.video) {
        mkdirSync(options.video, { recursive: true });
        const remote = `/sdcard/g3-smoothness-${index}.mp4`;
        video = { remote, child: spawn("adb", adbArgs(["shell", `screenrecord --bit-rate 12000000 ${remote}`])) };
        await sleep(700);
    }
    // The log keeps about two seconds of frames: read it while the steps
    // run so that a longer run loses none.
    const shown = [];
    let period = 0;
    let reading = true;
    const reader = (async () => {
        while (reading) {
            const log = latency(layer);
            period = log.period || period;
            shown.push(...log.frames);
            await sleep(500);
        }
    })();
    for (const step of run.steps) await perform(step);
    await sleep(400);
    reading = false;
    await reader;
    const log = latency(layer);
    shown.push(...log.frames);
    period = log.period || period;

    if (video) {
        shell("pkill -INT screenrecord || true");
        await sleep(1200);
        const local = join(options.video, `${run.name.replace(/[^a-z0-9]+/gi, "-")}-${index}.mp4`);
        try {
            adb("pull", video.remote, local);
            shell(`rm ${video.remote}`);
        } catch (error) {
            console.error(`no video for ${run.name}: ${error.message.split("\n")[0]}`);
        }
    }
    return { period, moved: screen() !== before, ...analyse(shown, period) };
}

const found = layers();
if (!found.length) fail(`no layer of ${options.package} is on screen: is the app in front?`);
// The layer the app draws into is the one with frames in its log.
let layer = found[0];
let most = -1;
for (const candidate of found) {
    const count = latency(candidate).frames.length;
    if (count > most) [most, layer] = [count, candidate];
}

const device = shell("getprop ro.product.model").trim();
const android = shell("getprop ro.build.version.release").trim();
const hz = 1e9 / (latency(layer).period || 16666667);
console.log(`${device}, Android ${android}, ${hz.toFixed(0)} Hz. Layer: ${layer}`);
console.log(
    ["run".padEnd(28), "moved", "frames", "   fps", "missed", "median", "   p95", "longest"].join("  "),
);

const results = [];
let index = 0;
for (const text of options.runs) {
    const run = parseRun(text);
    for (let pass = 0; pass < options.repeat; pass++) {
        const result = await record(run, layer, index++);
        results.push({ run: run.name, pass, ...result });
        console.log(
            [
                run.name.padEnd(28),
                (result.moved ? "yes" : "NO").padStart(5),
                String(result.frames).padStart(6),
                result.fps.toFixed(1).padStart(6),
                `${(result.missedShare * 100).toFixed(0)}%`.padStart(6),
                `${result.median.toFixed(1)}`.padStart(6),
                `${result.p95.toFixed(1)}`.padStart(6),
                `${result.longest.toFixed(1)}`.padStart(7),
            ].join("  "),
        );
        await sleep(500);
    }
}
if (options.json) {
    writeFileSync(options.json, JSON.stringify({ device, android, hz, layer, results }, null, 1));
    console.log(`written to ${options.json}`);
}

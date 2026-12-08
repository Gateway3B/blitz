#!/usr/bin/env node
// How long an app takes to answer a tap on an Android device: from the moment
// the touch is handed to the input system to the frames that show the answer,
// as the compositor presented them. That spans everything between finger and
// glass in the app: for a Dioxus web view, the browser's event, the message to
// Rust, the handler, the edits sent back and applied, and the browser's frame;
// for Dioxus Native, the event, the handler and Blitz's frame.
//
//   node g3/tools/latency.mjs --package com.example.App [--serial ID]
//       --tap "600 420" [--undo "600 420"] [--repeat 10] [--hold 60] [--json out.json]
//
// The tap comes from `latency/Tap.java`, built into a dex here (javac and d8
// from the Android SDK, found through ANDROID_HOME/ANDROID_SDK_ROOT or the
// default SDK folder, and JAVA_HOME), which prints when it injected the press
// and the release on CLOCK_MONOTONIC, the clock SurfaceFlinger stamps frames
// with. `--undo` taps again after each measurement (a toggle back off), not
// measured.
//
// The screen must be still before each tap: an app drawing an animation gives
// frames that are not answers. A run that finds the app drawing waits for it
// to stop, and is skipped if it never does.
//
// For each tap: `press` is the first frame after the press (pressed styles),
// `first` the first frame after the release (where a click handler runs), and
// `settled` the last frame of the burst that follows (frames less than 250 ms
// apart), when the screen has finished answering.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const options = { repeat: 10, hold: 60 };
for (let i = 0; i < args.length; i++) {
    const value = () => args[++i] ?? fail(`${args[i - 1]} needs a value`);
    switch (args[i]) {
        case "--package": options.package = value(); break;
        case "--serial": options.serial = value(); break;
        case "--tap": options.tap = value().split(/\s+/).map(Number); break;
        case "--undo": options.undo = value().split(/\s+/).map(Number); break;
        case "--repeat": options.repeat = Number(value()); break;
        case "--hold": options.hold = Number(value()); break;
        case "--json": options.json = value(); break;
        default: fail(`unknown argument ${args[i]}`);
    }
}
if (!options.package) fail("--package is required");
if (!options.tap || options.tap.length !== 2) fail('--tap "X Y" is required');

function fail(message) {
    console.error(message);
    process.exit(2);
}

const env = { ...process.env, MSYS_NO_PATHCONV: "1" };
const adbArgs = (rest) => (options.serial ? ["-s", options.serial, ...rest] : rest);
const adb = (...rest) => execFileSync("adb", adbArgs(rest), { encoding: "utf8", maxBuffer: 64 << 20, env });
const shell = (command) => adb("shell", command);
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const screen = () =>
    createHash("sha1")
        .update(execFileSync("adb", adbArgs(["exec-out", "screencap", "-p"]), { maxBuffer: 64 << 20 }))
        .digest("hex");

// --- The injector -------------------------------------------------------------

function sdk() {
    const candidates = [
        process.env.ANDROID_HOME,
        process.env.ANDROID_SDK_ROOT,
        join(homedir(), "AppData", "Local", "Android", "Sdk"),
        join(homedir(), "Library", "Android", "sdk"),
        join(homedir(), "Android", "Sdk"),
    ];
    return candidates.find((path) => path && existsSync(path)) ?? fail("no Android SDK found");
}

function newest(dir) {
    const names = readdirSync(dir).sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
    return join(dir, names.at(-1));
}

function buildDex() {
    const here = dirname(fileURLToPath(import.meta.url));
    const out = join(tmpdir(), "g3-latency");
    mkdirSync(out, { recursive: true });
    const dex = join(out, "classes.dex");
    const root = sdk();
    const androidJar = join(newestPlatform(root), "android.jar");
    const buildTools = newest(join(root, "build-tools"));
    const windows = process.platform === "win32";
    const javac = process.env.JAVA_HOME ? join(process.env.JAVA_HOME, "bin", "javac") : "javac";
    execFileSync(javac, ["--release", "11", "-cp", androidJar, "-d", out, join(here, "latency", "Tap.java")], {
        stdio: "inherit",
    });
    const d8 = ["--lib", androidJar, "--output", out, join(out, "Tap.class")];
    // A .bat runs only through cmd.
    if (windows) execFileSync("cmd", ["/c", join(buildTools, "d8.bat"), ...d8], { stdio: "inherit" });
    else execFileSync(join(buildTools, "d8"), d8, { stdio: "inherit" });
    return dex;
}

function newestPlatform(root) {
    const dir = join(root, "platforms");
    const names = readdirSync(dir).filter((name) => /^android-\d+$/.test(name));
    names.sort((a, b) => Number(a.split("-")[1]) - Number(b.split("-")[1]));
    return join(dir, names.at(-1));
}

const REMOTE_DEX = "/data/local/tmp/g3-tap.dex";
adb("push", buildDex(), REMOTE_DEX);

// Whether the app has the input focus: a tap with anything else in front (the lock
// screen, another app) would land there.
function inFront() {
    const focus = shell("dumpsys window").match(/mCurrentFocus=.*/)?.[0] ?? "";
    return focus.includes(options.package);
}

function tap([x, y]) {
    if (!inFront()) fail(`${options.package} is not in front (locked, or another app?): not tapping`);
    const out = shell(`app_process -Djava.class.path=${REMOTE_DEX} / Tap ${x} ${y} ${options.hold}`);
    const match = out.match(/down (\d+) up (\d+)/) ?? fail(`the injector said: ${out}`);
    return { down: Number(match[1]), up: Number(match[2]) };
}

// --- The compositor -----------------------------------------------------------

function layers() {
    return shell("dumpsys SurfaceFlinger --list")
        .split(/\r?\n/)
        .map((line) => line.trim())
        .map((line) => {
            const wrapped = line.match(/^RequestedLayerState\{(?:[0-9a-f]+ )?(.*?)(?: parentId=.*)?\}$/);
            return wrapped ? wrapped[1] : line;
        })
        .filter((line) => line.includes(options.package) && !line.startsWith("ActivityRecord"));
}

function frames(layer) {
    const lines = shell(`dumpsys SurfaceFlinger --latency '${layer}'`).trim().split(/\r?\n/);
    const shown = [];
    for (const line of lines.slice(1)) {
        const [, at] = line.trim().split(/\s+/).map(Number);
        if (at > 0 && at < 9e18) shown.push(at);
    }
    return shown;
}

// The layer the app draws into: the one that presents a frame when tapped.
function pickLayer(candidates, before) {
    let best = candidates[0];
    let most = -1;
    for (const candidate of candidates) {
        const count = frames(candidate).filter((at) => at > before).length;
        if (count > most) [most, best] = [count, candidate];
    }
    return best;
}

// Wait until the app has drawn nothing for half a second (up to 5 s).
async function still(layer) {
    for (let tries = 0; tries < 10; tries++) {
        shell(`dumpsys SurfaceFlinger --latency-clear '${layer}'`);
        await sleep(500);
        if (frames(layer).length === 0) return true;
    }
    return false;
}

// --- Measuring ----------------------------------------------------------------

const candidates = layers();
if (!candidates.length) fail(`no layer of ${options.package} is on screen: is the app in front?`);
const ms = (ns) => ns / 1e6;
const median = (values) => {
    const sorted = [...values].sort((a, b) => a - b);
    return sorted.length ? sorted[Math.floor(sorted.length / 2)] : NaN;
};

let layer;
const results = [];
for (let run = 0; run < options.repeat; run++) {
    if (layer && !(await still(layer))) {
        console.log(`run ${run + 1}: the app never stopped drawing; skipped`);
        continue;
    }
    const before = screen();
    for (const candidate of layer ? [layer] : candidates) {
        shell(`dumpsys SurfaceFlinger --latency-clear '${candidate}'`);
    }
    const { down, up } = tap(options.tap);
    await sleep(1500);
    layer ??= pickLayer(candidates, down);
    const shown = frames(layer).filter((at) => at > down).sort((a, b) => a - b);
    const afterUp = shown.filter((at) => at > up);
    const press = shown.find((at) => at < up);
    let settled = afterUp[0];
    for (const at of afterUp) {
        if (at - settled > 250e6) break;
        settled = at;
    }
    const moved = screen() !== before;
    const result = {
        press: press ? ms(press - down) : null,
        first: afterUp.length ? ms(afterUp[0] - up) : null,
        settled: settled ? ms(settled - up) : null,
        frames: afterUp.length,
        moved,
    };
    results.push(result);
    const show = (v) => (v == null ? "   -" : v.toFixed(0).padStart(4));
    console.log(
        `run ${String(run + 1).padStart(2)}: press ${show(result.press)} ms, first ${show(result.first)} ms, ` +
            `settled ${show(result.settled)} ms over ${result.frames} frames${moved ? "" : " (screen unchanged!)"}`,
    );
    if (options.undo) {
        tap(options.undo);
        await sleep(800);
    }
}

const device = shell("getprop ro.product.model").trim();
const android = shell("getprop ro.build.version.release").trim();
const pick = (key) => results.map((r) => r[key]).filter((v) => v != null);
const summary = {
    device,
    android,
    package: options.package,
    layer,
    runs: results.length,
    press: median(pick("press")),
    first: median(pick("first")),
    settled: median(pick("settled")),
};
console.log(
    `${device}, Android ${android}, ${options.package}: medians over ${results.length} taps: ` +
        `press ${summary.press.toFixed(0)} ms, first ${summary.first.toFixed(0)} ms, settled ${summary.settled.toFixed(0)} ms`,
);
if (options.json) writeFileSync(options.json, JSON.stringify({ summary, results }, null, 2));

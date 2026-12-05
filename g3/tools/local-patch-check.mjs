#!/usr/bin/env node
// Lists the crates a workspace takes from crates.io that also exist in sibling
// checkouts (the Dioxus fork, this Blitz fork), and whether
// Projects/.cargo/config.toml already patches them to the local copy. A crate
// that is in the graph both ways gives "multiple different versions" errors.
//   node g3/tools/local-patch-check.mjs <path/to/Cargo.lock> [--toml]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const projects = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const lockPath = path.resolve(process.argv[2] ?? "Cargo.lock");
const local = {};
function walk(dir, depth) {
  if (depth > 5) return;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!["target", ".git", "node_modules", "wpt", "sites"].includes(entry.name)) walk(full, depth + 1);
    } else if (entry.name === "Cargo.toml") {
      const name = fs.readFileSync(full, "utf8").match(/\[package\][^[]*?\bname\s*=\s*"([^"]+)"/s)?.[1];
      if (name) local[name] ??= path.dirname(full).split(path.sep).join("/");
    }
  }
}
for (const root of ["dioxus/packages", "blitz/packages"]) walk(path.join(projects, root), 0);

const lock = fs.readFileSync(lockPath, "utf8");
const packages = [...lock.matchAll(/\[\[package\]\]\r?\nname = "([^"]+)"\r?\nversion = "([^"]+)"\r?\n(?:source = "([^"]+)")?/g)]
  .map((m) => ({ name: m[1], version: m[2], source: m[3] ?? "path" }));
const config = fs.readFileSync(path.join(projects, ".cargo/config.toml"), "utf8");
const patched = new Set([...config.matchAll(/^([A-Za-z0-9_-]+)\s*=\s*\{\s*path/gm)].map((m) => m[1]));
const fromRegistry = packages.filter((p) => local[p.name] && p.source.startsWith("registry"));
const missing = fromRegistry.filter((p) => !patched.has(p.name));
if (process.argv.includes("--toml")) {
  for (const p of missing) console.log(`${p.name} = { path = "${local[p.name]}" }`);
} else {
  for (const p of fromRegistry) console.log(`${patched.has(p.name) ? "patched" : "MISSING"}  ${p.name} ${p.version}`);
  console.log(`${missing.length} missing of ${fromRegistry.length}`);
}

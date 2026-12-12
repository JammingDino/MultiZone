#!/usr/bin/env node
// Make or refresh index.json for a MultiZone library repo (docs/PACKS.md → Library).
//
//   node scripts/library-index.mjs <repo-folder> [--name "My library"] [--bump id] [--set id=1.2.0]
//
// Reads packs/*.mzpack.json (packs saved from Settings → Data → Packs), keeps
// the versions already in index.json, gives a new pack 1.0.0, and writes each
// pack's sha256 so a changed file is noticed. `--bump id` raises that pack's
// patch number; `--set id=1.2.0` sets it. Commit and push the folder yourself.

import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "pack";

/** The index for `files` ({file: text}), keeping versions from `old` (a parsed index or null). */
export function buildIndex(files, old, { name, bump = [], set = {} } = {}) {
  const had = new Map((old?.packs ?? []).map((p) => [p.id, p]));
  const packs = Object.keys(files).sort().map((file) => {
    const pack = JSON.parse(files[file]);
    if (pack.kind !== "multizone.pack") throw new Error(`${file} is not a MultiZone pack`);
    const id = slug(file.replace(/\.mzpack\.json$|\.json$/, ""));
    let version = set[id] ?? had.get(id)?.version ?? "1.0.0";
    if (bump.includes(id) && !set[id]) {
      const [a = 1, b = 0, c = 0] = version.split(".").map((n) => parseInt(n, 10) || 0);
      version = `${a}.${b}.${c + 1}`;
    }
    return {
      id,
      name: pack.name || id,
      ...(pack.description ? { description: pack.description } : {}),
      version,
      path: `packs/${file}`,
      sha256: createHash("sha256").update(files[file]).digest("hex"),
    };
  });
  return { kind: "multizone.library", version: 1, name: name ?? old?.name ?? "My library", packs };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [dir, ...rest] = process.argv.slice(2);
  if (!dir) { console.error("usage: library-index.mjs <repo-folder> [--name N] [--bump id] [--set id=1.2.0]"); process.exit(2); }
  const opts = { bump: [], set: {} };
  for (let i = 0; i < rest.length; i++) {
    if (rest[i] === "--name") opts.name = rest[++i];
    else if (rest[i] === "--bump") opts.bump.push(rest[++i]);
    else if (rest[i] === "--set") { const [k, v] = rest[++i].split("="); opts.set[k] = v; }
  }
  const packs = path.join(dir, "packs");
  const files = Object.fromEntries(readdirSync(packs).filter((f) => f.endsWith(".json")).map((f) => [f, readFileSync(path.join(packs, f), "utf8")]));
  const idx = path.join(dir, "index.json");
  const index = buildIndex(files, existsSync(idx) ? JSON.parse(readFileSync(idx, "utf8")) : null, opts);
  writeFileSync(idx, JSON.stringify(index, null, 2) + "\n");
  console.log(`wrote ${idx}: ${index.packs.map((p) => `${p.id} ${p.version}`).join(", ") || "no packs"}`);
}

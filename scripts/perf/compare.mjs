#!/usr/bin/env node
// Before and after, taken in turns (A B A B) so a busy spell on the Mac falls on both.
//   node scripts/perf/compare.mjs <dir> <before binary> <after binary> [--rounds 2] [--lock <file>] -- <perf.mjs options>
//   node scripts/perf/compare.mjs <dir>      prints the tables of what is there
// --lock: the file other timing on this Mac waits for, held for one round at a time, never for the whole comparison.
// Per measure: the median over everything, and the span of the rounds' own medians. A round taken beside a compiler is run again at
// the end (up to three times), and marked if it never got a quiet turn.
import { spawnSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
const argv = process.argv.slice(2), cut = argv.indexOf("--"), own = cut < 0 ? argv : argv.slice(0, cut), rest = cut < 0 ? [] : argv.slice(cut + 1);
const [dir, before, after] = own, rounds = +(own[own.indexOf("--rounds") + 1] || 2), lock = own.includes("--lock") ? own[own.indexOf("--lock") + 1] : "";
const HERE = new URL(".", import.meta.url).pathname;
mkdirSync(dir, { recursive: true });
const read = (f) => JSON.parse(readFileSync(join(dir, f), "utf8")), busy = (d) => d.raw.builders + d.raw.buildersAfter > 0;
if (after) {
  const name = (side, r) => `${side}${r}`, one = (bin, label) => {
    const run = ["node", join(HERE, "perf.mjs"), bin, "--label", label, "--out", dir, ...rest], [cmd, ...args] = lock ? ["lockf", "-k", lock, ...run] : run;
    spawnSync(cmd, args, { stdio: ["ignore", "ignore", "inherit"] });
    if (lock) spawnSync("sleep", ["8"]); // lockf has no queue: whoever else waits gets in here
    const f = readdirSync(dir).filter((x) => x.startsWith(label + "-") && x.endsWith(".json")).map((x) => [x, read(x)]).sort((a, b) => b[1].raw.at.localeCompare(a[1].raw.at))[0];
    if (f) console.log(`${f[0]}: load ${f[1].raw.load[0].toFixed(1)} to ${f[1].raw.loadAfter[0].toFixed(1)}${busy(f[1]) ? ", BUSY" : ""}`);
    return !f || busy(f[1]);
  };
  let todo = []; for (let r = 1; r <= rounds; r++) todo.push([before, name("before", r)], [after, name("after", r)]);
  for (let go = 0; go < 3 && todo.length; go++) todo = todo.filter(([bin, label]) => one(bin, label));
} else {
  const mid = (v) => { const s = [...v].sort((a, b) => a - b); const h = s.length >> 1; return s.length ? +(s.length % 2 ? s[h] : (s[h - 1] + s[h]) / 2).toFixed(1) : NaN; };
  const sets = {};
  for (const f of readdirSync(dir).filter((x) => x.endsWith(".json"))) { const m = /^(before|after)\d+-(.+)\.json$/.exec(f); if (m) ((sets[m[2]] ??= {})[m[1]] ??= []).push(read(f)); }
  for (const [set, s] of Object.entries(sets)) {
    const loads = Object.values(s).flat().flatMap((d) => [d.raw.load[0], d.raw.loadAfter[0]]);
    console.log(`\n### ${set}\n\n${s.before?.length ?? 0} before and ${s.after?.length ?? 0} after, in turns; load ${Math.min(...loads).toFixed(1)} to ${Math.max(...loads).toFixed(1)}; ${Object.values(s).flat().filter(busy).length} of them beside a compiler.\n\n| | before: median (rounds) | p95 | after: median (rounds) | p95 | |\n|---|---|---|---|---|---|`);
    const names = [...new Set(Object.values(s).flat().flatMap((d) => d.rows.map((r) => r.name)))];
    const cell = (list, n) => { const r = (list ?? []).map((d) => d.rows.find((x) => x.name === n)).filter(Boolean); return r.length ? { m: mid(r.map((x) => x.median)), lo: Math.min(...r.map((x) => x.median)), hi: Math.max(...r.map((x) => x.median)), p: mid(r.map((x) => x.p95)) } : null; };
    for (const n of names) { const b = cell(s.before, n), a = cell(s.after, n), t = (c) => (c ? `${c.m} (${c.lo}–${c.hi}) | ${c.p}` : "– | –"); console.log(`| ${n} | ${t(b)} | ${t(a)} | ${a && b && a.m ? (b.m / a.m >= 1 ? `${(b.m / a.m).toFixed(1)}x faster` : `${(a.m / b.m).toFixed(1)}x slower`) : ""} |`); }
    for (const side of ["before", "after"]) { const w = s[side]?.at(-1)?.raw.frameWork; if (w) console.log(`\nWork a frame, ${side} [median, p95 ms]: ` + Object.entries(w).filter(([, x]) => x.frames > 5).map(([n, x]) => `${n} ${JSON.stringify(x.total)}`).join("; ")); }
  }
}

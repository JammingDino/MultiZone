#!/usr/bin/env node
// What MultiZone uses while it is open, one state at a time (docs/PERFORMANCE_IDLE.md): processor time of the page and of the
// process that draws, frames really drawn, timers and network reads, memory. Fails when a state goes over its budget.
//
//   node scripts/perf/idle.mjs <env.json> [--dist <folder>] [--only "long chat;effect stars"] [--secs 15] [--screen laptop] [--out file.json]
//                              [--unlimited] [--sites] [--no-budget]
//
// <env.json> is { api, token } of a running test instance whose first zone answers from scripts/mock-provider.mjs (never the
// user's own): the chats, the board and the theme it needs are put there over the API. The page is shown in Chromium, which is
// what WebView2 is, at 60 Hz and this Mac's full speed.
//   --dist       a built page to show instead of the instance's own, so one instance can time two versions of it
//   --unlimited  a screen with no refresh limit, and the frames a 240 Hz one would have shown: what follows the screen draws all
//                240, what is limited draws as many as at 60. The processor numbers mean nothing here: what can, runs flat out
//   --sites      say which code set the timers
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { BOARDS } from "./board.mjs";
import { browser, SCREENS } from "./chromium.mjs";

const argv = process.argv.slice(2), opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const ENV = JSON.parse(readFileSync(argv[0], "utf8")), DIST = opt("dist"), SECS = +opt("secs", 15), ONLY = opt("only")?.split(";"), UNLIMITED = argv.includes("--unlimited");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const api = async (path, method = "GET", body) => {
  const r = await fetch(`${ENV.api}/api${path}`, { method, headers: { Authorization: `Bearer ${ENV.token}`, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${await r.text()}`);
  return r.json().catch(() => null);
};

// ── What is there to look at ──
const zone = (await api("/zones"))[0], named = async (title) => (await api("/chats")).find((c) => c.title === title) ?? (await api("/chats", "POST", { title, zoneId: zone.id }));
const long = await named("Idle long chat"), other = await named("Idle other chat"), live = await named("Idle live chat"), away = await named("Idle away chat");
for (const c of [long, other]) for (let n = (await api(`/chats/${c.id}/messages`)).length; n < (c === long ? 60 : 4); n += 2) await api(`/chats/${c.id}/messages?wait=true`, "POST", { text: `mix=${n + 1} question ${n}` });
const board = (await api("/boards")).find((b) => b.title === "Idle full board") ?? (await api("/boards", "POST", { title: "Idle full board", items: BOARDS.full.items() }));
const show = (tab) => api("/layout/show", "POST", { tab, show: "tab" });
const theme = (t = {}) => api("/settings/theme", "PUT", { value: JSON.stringify(t) });
const talk = (c) => { void api(`/chats/${c.id}/messages?wait=true`, "POST", { text: "mix=12 maths=1 tokens=20000 delay=25 go" }).catch(() => {}); };
const hush = async () => { for (const c of [live, away]) { await api(`/chats/${c.id}/cancel`, "POST").catch(() => {}); } };

const EFFECTS = ["particles", "orbs", "aurora", "grid", "stars", "shooting", "waves", "fireflies", "boids", "matrix", "topography", "puzzle", "mountains", "fish"];
const DRIFT = { backdrop: "dusk", backdropMotion: true };
/** The most a state may use: page and drawing together in % of one core, frames a second, timers and reads a minute. Frames, timers
 *  and reads come out the same each time, so they sit just above what was measured; the processor's share moves with the machine's
 *  clock and whatever else runs, so it has room for twice as much and only catches something running flat out. */
const BUDGET = {
  still: [10, 4, 20, 2], live: [75, 62, 2600, 40], away: [20, 2, 250, 12], drift: [20, 17, 30, 2], effect: [60, 34, 1900, 2], lively: [80, 62, 1900, 2],
  behindLive: [60, 52, 1200, 40], behindDrift: [15, 7, 30, 2], behindEffect: [35, 16, 750, 2], unseen: [30, 6, 300, 6],
};
const budget = (name) => BUDGET[/^(covered|hidden)/.test(name) ? "unseen" : /elsewhere/.test(name) ? "away"
  : /^behind.*(stars|grid|boids)/.test(name) ? "behindEffect" : /^behind.*drift/.test(name) ? "behindDrift" : /^behind.*streaming/.test(name) ? "behindLive"
  : /streaming/.test(name) ? "live" : /shooting|boids|fish/.test(name) ? "lively" : /^effect/.test(name) ? "effect" : /drift/.test(name) ? "drift" : "still"];

/** name, how it looks, what to do first, and where the window is: "front", "behind" another, "covered" by it
 *  (as Windows does it: the app is told, and the browser would draw on), or "hidden". */
const STATES = [
  ["nothing open", {}, null, "front"],
  ["long chat", {}, () => show(`chat:${long.id}`), "front"],
  ["full board", {}, () => show(`board:${board.id}`), "front"],
  ["streaming in view", {}, async () => { await show(`chat:${live.id}`); talk(live); }, "front"],
  ["streaming elsewhere", {}, async () => { await show(`chat:${long.id}`); talk(away); }, "front"],
  ["backdrop drift", DRIFT, () => show(`chat:${long.id}`), "front"],
  ["backdrop drift, glass", { ...DRIFT, glassEnabled: true }, () => show(`chat:${long.id}`), "front"],
  ...EFFECTS.map((e) => [`effect ${e}`, { backgroundEffect: e }, () => show(`chat:${long.id}`), "front"]),
  ["effect stars, glass", { backgroundEffect: "stars", glassEnabled: true }, () => show(`chat:${long.id}`), "front"],
  ["behind: long chat", {}, () => show(`chat:${long.id}`), "behind"],
  ["behind: streaming in view", {}, async () => { await show(`chat:${live.id}`); talk(live); }, "behind"],
  ["behind: streaming elsewhere", {}, async () => { await show(`chat:${long.id}`); talk(away); }, "behind"],
  ["behind: backdrop drift, glass", { ...DRIFT, glassEnabled: true }, () => show(`chat:${long.id}`), "behind"],
  ...["stars", "grid", "boids"].map((e) => [`behind: effect ${e}`, { backgroundEffect: e }, () => show(`chat:${long.id}`), "behind"]),
  ["covered: streaming in view", {}, async () => { await show(`chat:${live.id}`); talk(live); }, "covered"],
  ["covered: streaming, stars, drift", { ...DRIFT, backgroundEffect: "stars" }, async () => { await show(`chat:${live.id}`); talk(live); }, "covered"],
  ["hidden: streaming, stars, drift", { ...DRIFT, backgroundEffect: "stars" }, async () => { await show(`chat:${live.id}`); talk(live); }, "hidden"],
];

// ── The page ──
/** Put in before the app's own code: callbacks counted by kind, and by the place that asked for them. */
const COUNT = `(() => { const c = (window.__idle = { timers: 0, frames: 0, sites: {} });
  for (const [name, kind] of [["setTimeout","timers"],["setInterval","timers"],["requestAnimationFrame","frames"]]) { const real = window[name];
    window[name] = function (fn, ...rest) { const at = window.__idleSites ? name + " " + (new Error().stack ?? "").split("\\n").slice(2, 4).map((s) => s.trim().replace(/^at /, "").replace(/https?:..[^/]*/, "")).join(" < ").slice(0, 170) : name;
      return real.call(this, typeof fn === "function" ? function (...a) { c[kind]++; c.sites[at] = (c.sites[at] ?? 0) + 1; return fn.apply(this, a); } : fn, ...rest); }; } })();`;
const b = await browser({ ...SCREENS[opt("screen", "laptop")], cpu: 1, capped: !UNLIMITED });
await b.cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try{localStorage.setItem("multizone.local.session",${JSON.stringify(JSON.stringify({ baseUrl: ENV.api, token: ENV.token }))})}catch{};window.__idleSites=${argv.includes("--sites")};${COUNT}` });
if (DIST) {
  const types = { html: "text/html", js: "text/javascript", css: "text/css", woff2: "font/woff2", png: "image/png", json: "application/json", mjs: "text/javascript" };
  b.on("Fetch.requestPaused", (e) => {
    const path = new URL(e.request.url).pathname, file = join(DIST, path === "/" ? "index.html" : decodeURIComponent(path));
    if (!existsSync(file)) return void b.cdp("Fetch.continueRequest", { requestId: e.requestId });
    void b.cdp("Fetch.fulfillRequest", { requestId: e.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: types[file.split(".").pop()] ?? "application/octet-stream" }], body: readFileSync(file).toString("base64") }).catch(() => {});
  });
  await b.cdp("Fetch.enable", { patterns: [{ urlPattern: `${ENV.api}/` }, { urlPattern: `${ENV.api}/assets/*` }] });
}
let reads = 0, asked = {}; b.on("Network.requestWillBeSent", (e) => { const u = new URL(e.request.url); if (u.pathname.startsWith("/api/")) { reads++; const k = u.pathname.replace(/[0-9a-f-]{30,}/g, ":id") + (e.request.postData ? " " + e.request.postData.slice(0, 60) : ""); asked[k] = (asked[k] ?? 0) + 1; } });
await b.cdp("Network.enable"); await b.cdp("Performance.enable");
const gpu = await b.gpu();

/** Processor seconds so far of the page and of the process that draws it. */
const cpu = async () => { const l = (await b.root("SystemInfo.getProcessInfo")).processInfo, of = (t) => l.filter((p) => p.type === t).reduce((n, p) => n + p.cpuTime, 0); return { page: of("renderer"), gpu: of("GPU"), pids: l.filter((p) => p.type === "renderer" || p.type === "GPU").map((p) => p.id), at: performance.now() }; };
const footprint = (pid) => { try { const m = /Footprint: ([\d.]+) (KB|MB|GB)/.exec(execFileSync("footprint", ["-p", String(pid)], { stdio: ["ignore", "pipe", "ignore"] }).toString()); return m ? +m[1] * { KB: 1 / 1024, MB: 1, GB: 1024 }[m[2]] : 0; } catch { return 0; } };
const metric = async (n) => (await b.cdp("Performance.getMetrics")).metrics.find((m) => m.name === n)?.value ?? 0;

const rows = [];
for (const [name, look, setup, where] of STATES) {
  if (ONLY && !ONLY.includes(name)) continue;
  await hush(); await theme({ mode: "dark", ...look });
  await b.cdp("Emulation.setFocusEmulationEnabled", { enabled: true });
  await b.cdp("Page.navigate", { url: ENV.api + "/" }); await sleep(2500);
  if (setup) await setup(); else for (const t of [`board:${board.id}`, ...[long, other, live, away].map((c) => `chat:${c.id}`)]) await api("/layout/show", "POST", { tab: t, show: "close" }).catch(() => {});
  await sleep(5000); // past the launch, the first paint and anything that only runs once
  let cover;
  if (where !== "front") await b.cdp("Emulation.setFocusEmulationEnabled", { enabled: false });
  if (where === "hidden") { cover = (await b.root("Target.createTarget", { url: "about:blank" })).targetId; }
  if (where === "covered") await b.evaluate(`Object.defineProperty(document, "visibilityState", { get: () => "hidden" }); document.dispatchEvent(new Event("visibilitychange"))`);
  await b.evaluate(`window.dispatchEvent(new Event(${JSON.stringify(where === "front" ? "focus" : "blur")}))`); await sleep(1500);
  const seen = await b.evaluate("document.visibilityState + (document.hasFocus() ? ' focused' : '')");
  await b.evaluate("Object.assign(window.__idle, { timers: 0, frames: 0, sites: {} })"); reads = 0; asked = {};
  const c0 = await cpu(), t0 = await metric("TaskDuration");
  await sleep(SECS * 1000);
  const c1 = await cpu(), t1 = await metric("TaskDuration"), n = reads, askedNow = Object.entries(asked).sort((x, y) => y[1] - x[1]).slice(0, 6), k = await b.evaluate("window.__idle"), s = (c1.at - c0.at) / 1000;
  const anims = await b.evaluate("document.getAnimations().filter((a) => a.playState === 'running').map((a) => a.animationName || a.transitionProperty)");
  // Frames come from a trace of their own: recording one would be in the processor's numbers.
  const stop = await b.trace(false, ["disabled-by-default-devtools.timeline.frame", "devtools.timeline.frame"]); await sleep(4000);
  const ev = await stop(), at = ev.filter((e) => e.name === "DrawFrame").map((e) => e.ts);
  // With no limit, many draws can fall inside one refresh of a real screen: count the refreshes of a 240 Hz one that had something new.
  const drawn = (UNLIMITED ? new Set(at.map((t) => Math.floor(t / (1e6 / 240)))).size : at.length) / 4;
  const row = { name, seen, page: +(100 * (c1.page - c0.page) / s).toFixed(1), gpu: +(100 * (c1.gpu - c0.gpu) / s).toFixed(1), main: +(100 * (t1 - t0) / s).toFixed(1), fps: +drawn.toFixed(1), timers: Math.round(k.timers * 60 / s), raf: Math.round(k.frames / s), reads: Math.round(n * 60 / s), memory: Math.round(c1.pids.reduce((m, p) => m + footprint(p), 0)), anims: [...new Set(anims)].slice(0, 6) };
  rows.push(row);
  console.log(`${name.padEnd(32)} page ${String(row.page).padStart(5)}%  drawing ${String(row.gpu).padStart(5)}%  frames/s ${String(row.fps).padStart(6)}  timers/min ${String(row.timers).padStart(5)}  reads/min ${String(row.reads).padStart(4)}  ${String(row.memory).padStart(4)} MB  ${seen}${row.anims.length ? "  moving: " + row.anims.join(", ") : ""}`);
  if (argv.includes("--sites")) { for (const [at, c] of Object.entries(k.sites).sort((x, y) => y[1] - x[1]).slice(0, 10)) console.log(`      ${String(c).padStart(5)} ${at}`); for (const [at, c] of askedNow) console.log(`      read ${String(c).padStart(3)} ${at}`); }
  if (cover) await b.root("Target.closeTarget", { targetId: cover });
}
await hush(); await theme();
const over = UNLIMITED || argv.includes("--no-budget") ? [] : rows.flatMap((r) => [["processor %", r.page + r.gpu], ["frames/s", r.fps], ["timers/min", r.timers], ["reads/min", r.reads]]
  .map(([what, n], i) => [r.name, what, n, budget(r.name)[i]]).filter(([, , n, most]) => n > most));
for (const [name, what, n, most] of over) console.log(`OVER BUDGET  ${name}: ${what} ${+n.toFixed(1)}, at most ${most}`);
if (over.length) process.exitCode = 1;
console.log(`pixels by ${gpu}; ${opt("screen", "laptop")}, ${UNLIMITED ? "no refresh limit" : "60 Hz"}`);
if (opt("out")) writeFileSync(opt("out"), JSON.stringify(rows, null, 1));
await b.close();

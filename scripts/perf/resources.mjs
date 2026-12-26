#!/usr/bin/env node
// What MultiZone uses while it is open, state by state and process by process (docs/RESOURCE_USAGE.md, "State by state"): processor time,
// instructions, wake-ups, energy and footprint of the Rust app, the page and the process that draws, and what still runs a minute in the page.
//
//   node scripts/perf/resources.mjs <app-binary> [--chromium | --unlimited] [--dist <folder>] [--only "home;long chat"] [--secs 60] [--settle 12]
//                                   [--lock ~/.local/share/multizone/heavy.lock] [--queries] [--sites] [--set '{"streamUnit":"word"}'] [--out f.json] [--shots <folder>] [--prof 10]
//
// Runs the binary on a profile of its own ("resperf", seeded once: 300 chats, 10 boards, 3 goals, 6 automations; never the user's), API on
// 8799, the mock provider on 8796. The app's own window (WebKit on macOS) is measured; --chromium shows the page in Chromium, the engine
// WebView2 is, at 60 Hz instead (--dist: a built page in place of the binary's own, so one binary can time two pages).
// --unlimited: Chromium with no refresh limit, to count the frames a 240 Hz screen would show; its processor numbers mean nothing.
// --lock is held for each state, not for the whole run. --queries counts the app's database statements (its log is then written, so
// the other numbers of that run are too high). Percentages are of one core.
// "Instructions" is the number to compare on a busy machine: processor time stretches with the clock and the core, they hardly do.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { BOARDS } from "./board.mjs";
import { browser, SCREENS } from "./chromium.mjs";
import { mixedAnswer, userTurn } from "../seed-content.mjs";

const argv = process.argv.slice(2), opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const UNLIMITED = argv.includes("--unlimited"), BIN = argv[0], CHROMIUM = UNLIMITED || argv.includes("--chromium"), DIST = opt("dist"), ONLY = opt("only")?.split(";"), SECS = +opt("secs", 60), SETTLE = +opt("settle", 12), LOCK = opt("lock"), QUERIES = argv.includes("--queries"), SITES = argv.includes("--sites"), SHOTS = opt("shots"), PROF_S = +opt("prof", 0);
if (!BIN || !existsSync(BIN)) throw new Error("usage: resources.mjs <app-binary> [options]");
// A home folder of its own too: the app's checks look through every profile on the computer, and one that tests a lot has a hundred.
const PROF = "resperf", W = join(tmpdir(), "perf-resources"), HOME = join(W, "home"), DB = join(HOME, "Library/Application Support/com.multizone.desktop/profiles", PROF, "multizone.db"), PORT = 8799, MOCK = 8796, TOKEN = "resperf";
for (const d of ["work", "home"]) mkdirSync(join(W, d), { recursive: true }); writeFileSync(join(W, "fake-tailscale"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
// The app opens its page in "the browser" by this: only the address is kept, no browser of the user's opens.
writeFileSync(join(W, "browser.sh"), `#!/bin/sh\necho "$1" > "${join(W, "login-url")}"\n`, { mode: 0o755 });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sql = (s) => execFileSync("sqlite3", [DB], { input: ".timeout 5000\n" + s, maxBuffer: 1 << 30, stdio: ["pipe", "pipe", "ignore"] }).toString().trim();
const LOG = join(W, "multizone.log"), size = () => { try { return statSync(LOG).size; } catch { return 0; } };

// ── In the page, before the app's own code: callbacks and calls to the app, counted; handed out every 5 s, by a timer that is not ──
const COUNT = `(() => { if (window.top !== window || window.__res) return; const c = (window.__res = { timers: 0, frames: 0, calls: 0, asked: {}, sites: {} }), real = window.setInterval;
  for (const [name, kind] of [["setTimeout","timers"],["setInterval","timers"],["requestAnimationFrame","frames"]]) { const real = window[name];
    window[name] = function (fn, ...rest) { const at = ${SITES} ? name + " " + (new Error().stack ?? "").split("\\n").slice(1, 5).map((s) => s.trim().replace(/https?:..[^/]*|tauri:..[^/]*/, "")).join(" < ").slice(0, 200) : "";
      return real.call(this, typeof fn === "function" ? function (...a) { c[kind]++; if (at) c.sites[at] = (c.sites[at] ?? 0) + 1; return fn.apply(this, a); } : fn, ...rest); }; }
  const get = window.fetch; window.fetch = function (u, ...rest) { const s = String(u?.url ?? u); if (!s.includes("mzperf")) { c.calls++; const k = decodeURIComponent(s).replace(/^[a-z]+:..[^/]*/, "").replace(/[0-9a-f-]{30,}/g, ":id").slice(0, 60) + (typeof rest[0]?.body === "string" && s.includes("/local/invoke") ? " " + rest[0].body.slice(0, 50) : ""); c.asked[k] = (c.asked[k] ?? 0) + 1; } return get.call(this, u, ...rest); };
  window.__resNow = () => ({ ...c, at: performance.now(), seen: document.visibilityState + (document.hasFocus() ? " focused" : ""), moving: [...new Set(document.getAnimations().filter((a) => a.playState === "running").map((a) => a.animationName || a.transitionProperty || "script"))], nodes: document.getElementsByTagName("*").length });
  ${CHROMIUM ? "" : `real(() => { void get("mzperf://localhost/" + encodeURIComponent(JSON.stringify(window.__resNow()))).catch(() => {}); }, 5000);`} })();`;
writeFileSync(join(W, "count.js"), COUNT);

const ENV = { ...process.env, HOME, MULTIZONE_PROFILE: PROF, BROWSER: join(W, "browser.sh"), MULTIZONE_SECRETS: "db", MULTIZONE_TAILSCALE: join(W, "fake-tailscale"), MULTIZONE_FIND_PORTS: "", TMPDIR: W + "/", ...(CHROMIUM ? {} : { MULTIZONE_PERF_SCRIPT: join(W, "count.js") }), ...(QUERIES ? { RUST_LOG: "sqlx=debug" } : {}) };
const api = async (path, method = "GET", body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}/api${path}`, { method, headers: { Authorization: `Bearer ${TOKEN}`, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${await r.text()}`);
  return r.json().catch(() => null);
};
const upTo = async (test, ms = 30000) => { for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) if (await test()) return; throw new Error("timed out: " + test); };
const settings = () => sql(`INSERT OR IGNORE INTO settings(key,value) VALUES('app_settings','{}');
UPDATE settings SET value=json_set(value,'$.openIn','${CHROMIUM ? "browser" : "window"}','$.apiEnabled',json('true'),'$.apiPort',${PORT},'$.apiToken','${TOKEN}','$.autoTitle',json('false'),'$.defaultDirectory','${join(W, "work")}','$.onboardingSkipped',json('true'),'$.whatsNewSeenVersion','${JSON.parse(readFileSync(join(import.meta.dirname, "../../package.json"), "utf8")).version}') WHERE key='app_settings';`);

let last = null; // the page's latest count, in the window
const kids = new Set();
process.on("exit", () => kids.forEach((p) => p.kill()));
for (const s of ["SIGINT", "SIGTERM"]) process.once(s, () => process.exit(1));
const launch = () => {
  const p = spawn(BIN, ["-ApplePersistenceIgnoreState", "YES"], { env: ENV, stdio: ["ignore", "pipe", "ignore"] }); kids.add(p);
  createInterface({ input: p.stdout }).on("line", (l) => { if (l.startsWith("[mzperf] ") && !l.startsWith("[mzperf] rust:")) last = JSON.parse(decodeURIComponent(l.slice(9))); });
  return p;
};
const quit = async (p) => { p.kill(); await new Promise((r) => (p.exitCode !== null || p.signalCode ? r() : p.on("exit", r))); kids.delete(p); await sleep(500); };

// ── The profile: made by the app once, then filled ──
const mock = spawn("node", [join(import.meta.dirname, "../mock-provider.mjs"), "--port", String(MOCK)], { stdio: "ignore" }); kids.add(mock);
if (!existsSync(DB)) { const p = launch(); await upTo(() => { try { return sql("select count(*) from settings") !== ""; } catch { return false; } }); await sleep(3000); await quit(p); }
settings();
if (sql("select count(*) from chats where id like 'rp-%'") === "0") {
  const q = (s) => `'${String(s).replaceAll("'", "''")}'`, out = ["PRAGMA trusted_schema=ON;", "BEGIN;"], T = Date.now() - 400 * 3600e3;
  out.push(`INSERT INTO providers(id,name,base_url,default_model,created_at) VALUES('rp-mock','Mock (resources)','http://127.0.0.1:${MOCK}/v1','mock-stream',${T});`,
    `INSERT INTO zones(id,name,provider_id,model,tools_enabled,created_at,updated_at) VALUES('rp-zone','Everyday','rp-mock','mock-stream','["date_time","ask_user","memory","skills","plan","context_usage","read","write","shell","web_fetch"]',${T},${T});`);
  for (let c = 1; c <= 300; c++) {
    const n = c === 1 ? 600 : 20, rows = [], at = T + c * 3600e3;
    out.push(`INSERT INTO chats(id,title,zone_id,created_at,updated_at) VALUES('rp-${c}',${q(c === 1 ? "Long chat" : `Chat ${c}`)},'rp-zone',${at},${at});`);
    for (let i = 0; i < n; i++) rows.push(`('rp-${c}-${i}','rp-${c}',${q(i % 2 ? "assistant" : "user")},${q(JSON.stringify([{ type: "text", text: i % 2 ? mixedAnswer(c * 7919 + i) : userTurn(c * 7919 + i) }]))},${at + i},${i % 2 ? "'rp-zone'" : "NULL"})`);
    out.push(`INSERT INTO messages(id,chat_id,role,content,created_at,active_zone_id) VALUES ${rows.join(",")};`);
  }
  for (let b = 1; b <= 8; b++) out.push(`INSERT INTO boards(id,title,items,paper,created_at,updated_at) VALUES('rp-b-${b}','Board ${b}',${q(JSON.stringify(BOARDS.page.items()))},'dots',${T + b},${T + b});`);
  const cards = Array.from({ length: 24 }, (_, i) => ({ t: "chat", id: `c${i}`, chat: `rp-${100 + i}`, x: (i % 6) * 500, y: Math.floor(i / 6) * 380, w: 440, h: 320 }));
  out.push(`INSERT INTO boards(id,title,items,paper,created_at,updated_at) VALUES('rp-b-full','Full board',${q(JSON.stringify(BOARDS.full.items()))},'dots',${T},${T}),('rp-b-grid','Grid of 24',${q(JSON.stringify(cards))},'dots',${T},${T});`);
  for (const [i, s] of ["paused", "done", "done"].entries()) {
    out.push(`INSERT INTO goals(id,title,description,folder,base_branch,goal_branch,kind,status,created_at,updated_at) VALUES('rp-g-${i}','Goal ${i}','Tidy part ${i}',${q(join(W, "work"))},'','','general','${s}',${T + i},${T + i});`);
    for (let k = 0; k < 5; k++) out.push(`INSERT INTO goal_items(id,goal_id,position,title,status,chat_id,created_at,updated_at) VALUES('rp-gi-${i}-${k}','rp-g-${i}',${k},'Step ${k}','${s === "done" || k < 2 ? "merged" : "pending"}','rp-${200 + i * 5 + k}',${T},${T});`);
  }
  sql([...out, "COMMIT;"].join("\n"));
  const p = launch(); await upTo(() => api("/zones").then(() => true, () => false));
  for (let i = 0; i < 5; i++) await api("/triggers", "POST", { name: `Morning digest ${i}`, kind: "schedule", zoneId: "rp-zone", prompt: "mix=3 tokens=60 delay=0 Digest", config: { repeat: "weekly", timeOfDay: "03:00", weekdays: [i] } });
  await api("/triggers", "POST", { name: "Long run", kind: "webhook", zoneId: "rp-zone", prompt: "mix=12 tokens=20000 delay=25 go", config: {} });
  await quit(p);
}

// ── Run it ──
/** Of each process: ns of processor, wake-ups, instructions, nJ, footprint (proc_pid_rusage: no root for our own processes). */
const PY = `import ctypes,json,sys
l=ctypes.CDLL("/usr/lib/libproc.dylib");t=(ctypes.c_uint32*2)();ctypes.CDLL(None).mach_timebase_info(t);o={}
for p in sys.argv[1:]:
  b=(ctypes.c_uint64*80)()
  if l.proc_pid_rusage(int(p),6,b)==0:
    v=b[2:];o[p]=[(v[0]+v[1])*t[0]/t[1],v[2]+v[3],v[29],v[40],v[7]]
print(json.dumps(o))`;
const usage = (pids) => { const u = JSON.parse(execFileSync("python3", ["-c", PY, ...pids.map(String)]).toString()); if (Object.keys(u).length < pids.length) throw new Error("a process went away: " + pids); return u; };
const webkit = () => { try { return execFileSync("pgrep", ["-f", "WebKit.framework/Versions/A/XPCServices"]).toString().trim().split("\n").filter(Boolean); } catch { return []; } };
const kind = (p) => { try { return execFileSync("ps", ["-o", "comm=", "-p", p]).toString(); } catch { return ""; } };
rmSync(join(W, "login-url"), { force: true });
const before = new Set(webkit()), app = launch();
await upTo(() => api("/zones").then(() => true, () => false));

const mounted = () => upTo(async () => { const { layout } = await api("/layout").catch(() => ({})); return layout && api("/layout", "PUT", { layout }).then(() => true, () => false); });
let b, pids;
if (CHROMIUM) {
  await upTo(() => existsSync(join(W, "login-url")) && readFileSync(join(W, "login-url"), "utf8").trim());
  const url = readFileSync(join(W, "login-url"), "utf8").trim(), at = /[?#&]api=([^&]+)/.exec(url)?.[1] ?? url.split("/#")[0], code = /mzlogin=([^&]+)/.exec(url)[1];
  const { token } = await (await fetch(`${at}/api/local/login`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code }) })).json();
  b = await browser({ ...SCREENS.laptop, cpu: 1, capped: !UNLIMITED });
  await b.cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try{localStorage.setItem("multizone.local.session",${JSON.stringify(JSON.stringify({ baseUrl: at, token }))})}catch{};${COUNT}` });
  if (DIST) {
    const types = { html: "text/html", js: "text/javascript", css: "text/css", woff2: "font/woff2", png: "image/png", json: "application/json", mjs: "text/javascript" };
    b.on("Fetch.requestPaused", (e) => {
      const path = new URL(e.request.url).pathname, file = join(DIST, path === "/" ? "index.html" : decodeURIComponent(path));
      if (!existsSync(file)) return void b.cdp("Fetch.continueRequest", { requestId: e.requestId });
      void b.cdp("Fetch.fulfillRequest", { requestId: e.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: types[file.split(".").pop()] ?? "application/octet-stream" }], body: readFileSync(file).toString("base64") }).catch(() => {});
    });
    await b.cdp("Fetch.enable", { patterns: [{ urlPattern: `${at}/` }, { urlPattern: `${at}/assets/*` }] });
  }
  await b.cdp("Page.navigate", { url: at + "/" });
  await mounted(); await sleep(2000);
  pids = async () => { const l = (await b.root("SystemInfo.getProcessInfo")).processInfo, of = (t) => l.filter((p) => p.type === t).map((p) => p.id); return { rust: [app.pid], page: of("renderer"), gpu: of("GPU") }; };
} else {
  await mounted(); await sleep(2000); await api("/window", "PATCH", { width: 1600, height: 1000 }).catch(() => {});
  // Another copy of the app may open its own while this one runs: ours are the first after the app, and stay the same ones.
  const mine = webkit().filter((p) => !before.has(p) && +p > app.pid).sort((x, y) => x - y), of = (re) => [mine.find((p) => re.test(kind(p)))], who = { rust: [app.pid], page: of(/WebContent/), gpu: of(/GPU/) };
  if (!who.page[0] || !who.gpu[0]) throw new Error("the window's own processes were not found");
  pids = async () => who;
}

const SET = JSON.parse(opt("set", "{}")), was = JSON.parse((await api("/settings/app_settings"))?.value ?? "{}"); // app settings for this run only, e.g. {"streamUnit":"word"}
const setAll = (v) => Object.keys(v).length ? api("/settings/app_settings", "PATCH", v) : null;
await setAll(SET);
const show = (tab, how = "tab") => api("/layout/show", "POST", { tab, show: how });
/** These tabs, rows of panes, beside the sidebar. */
const open = (...rows) => { const at = rows.map((r, y) => split("row", `s${y}`, r.map((t, x) => group(t, y * r.length + x)))); return api("/layout", "PUT", { layout: { focused: "g0", root: { ...split("row", "root", [group("@sidebar", "side"), at.length > 1 ? split("col", "r", at) : at[0]]), sizes: [0.17, 0.83] } } }); };
const split = (dir, id, children) => children.length > 1 ? { kind: "split", id, dir, sizes: children.map(() => 1 / children.length), children } : children[0];
const group = (tab, n) => ({ kind: "group", id: `g${n}`, tabs: [tab], active: tab });
const talking = new Set();
const talk = (...ids) => ids.forEach((id) => { talking.add(id); void api(`/chats/${id}/messages?wait=true`, "POST", { text: "mix=12 maths=1 tokens=20000 delay=25 go" }).catch(() => {}); });
/** Everything that writes stops, and what it wrote goes, so each state starts from the same chats. */
let beat, goal; // an automation set off again and again; the goal that works
const hush = async () => {
  clearInterval(beat); beat = undefined;
  if (goal) { talking.add(...(await api(`/goals/${goal}/items`)).map((i) => i.chatId).filter(Boolean)); await api(`/goals/${goal}/cancel`, "POST"); await api(`/goals/${goal}`, "DELETE"); goal = undefined; }
  for (const r of await api("/trigger-runs").catch(() => [])) if (r.chatId && r.status === "running") talking.add(r.chatId);
  for (const id of talking) await api(`/chats/${id}/cancel`, "POST").catch(() => {});
  if (talking.size) await sleep(1500);
  for (const id of talking) { const m = await api(`/chats/${id}/messages`).catch(() => []), from = m.find((x) => !x.id.startsWith("rp-")); if (from) await api(`/chats/${id}/messages/from`, "DELETE", { messageId: from.id }).catch(() => {}); }
  talking.clear();
};
let side; // the chat two models answer
const sideChat = async () => { side ??= (await api("/chats")).find((c) => c.title === "Two answers")?.id; if (side) return side; side = (await api("/chats", "POST", { title: "Two answers", zoneId: "rp-zone" })).id; await api(`/chats/${side}/models`, "POST", { models: [{ providerId: "rp-mock", model: "mock-stream" }, { providerId: "rp-mock", model: "mock-plain" }] }); return side; };
const draw = async () => { // 60 pen strokes: by hand in Chromium, over the API in the window (nothing may click there)
  if (b) for (let i = 0; i < 60; i++) { const x = 500 + (i % 12) * 60, y = 350 + Math.floor(i / 12) * 70, at = (type, dx) => b.cdp("Input.dispatchMouseEvent", { type, x: x + dx, y: y + (dx % 9), button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 }); if (!i) for (const type of ["keyDown", "keyUp"]) await b.cdp("Input.dispatchKeyEvent", { type, key: "p", code: "KeyP", windowsVirtualKeyCode: 80 }); await at("mousePressed", 0); for (let k = 1; k < 8; k++) await at("mouseMoved", k * 5); await at("mouseReleased", 40); }
  else { const { items } = await api("/boards/rp-b-1"); await api("/boards/rp-b-1", "PATCH", { items: [...items.slice(0, 200), ...BOARDS.page.items().slice(0, 60)] }); }
};
/** A goal of one step that writes for as long as the state lasts. */
const work = async () => { const id = `rp-g-${Date.now()}`, now = Date.now(); sql(`INSERT INTO goals(id,title,description,folder,base_branch,goal_branch,kind,status,worker_zone_id,created_at,updated_at) VALUES('${id}','At work','','${join(W, "work")}','','','general','paused','rp-zone',${now},${now}); INSERT INTO goal_items(id,goal_id,position,title,status,created_at,updated_at) VALUES('${id}-0','${id}',0,'mix=12 maths=1 tokens=20000 delay=25 go','pending',${now},${now});`); goal = id; await api(`/goals/${id}/resume`, "POST"); };
/** An automation that answers in a second, set off every ten. */
const often = async () => { const t = (await api("/triggers")).find((x) => x.name === "Short run") ?? await api("/triggers", "POST", { name: "Short run", kind: "webhook", zoneId: "rp-zone", prompt: "tokens=60 delay=2 go", config: {} }); const fire = () => void api(`/triggers/${t.id}/fire`, "POST", {}).catch((e) => console.error("not set off:", String(e).slice(0, 200))); fire(); beat = setInterval(fire, 10_000); };
/** name, then what to do first. `hidden`: the window is put away for it. */
const STATES = [
  ["home", () => open(["@home"])],
  ["long chat", () => open(["chat:rp-1"])],
  ["chat streaming", async () => { await open(["chat:rp-2"]); talk("rp-2"); }],
  ["long chat streaming", async () => { await open(["chat:rp-1"]); talk("rp-1"); }],
  ["four panes, two streaming", async () => { await open(["chat:rp-2", "chat:rp-3"], ["chat:rp-4", "chat:rp-5"]); talk("rp-2", "rp-4"); }],
  ["side by side streaming", async () => { const id = await sideChat(); await open([`chat:${id}`]); talk(id); }],
  ["grid, still", () => open(["board:rp-b-grid"])],
  ["grid, six writing", async () => { await open(["board:rp-b-grid"]); talk("rp-101", "rp-104", "rp-108", "rp-111", "rp-115", "rp-118"); }],
  ["board, after drawing", async () => { await open(["board:rp-b-1"]); await sleep(2500); await draw(); }],
  ["automation in the background", async () => { await open(["chat:rp-1"]); const t = (await api("/triggers")).find((x) => x.name === "Long run"); await api(`/triggers/${t.id}/fire`, "POST", {}); }],
  ["a goal at work, its page closed", async () => { await open(["chat:rp-1"]); await work(); }],
  ["home, an automation every 10 s", async () => { await open(["@home"]); await often(); }],
  ["hidden, still", () => open(["chat:rp-1"]), "hidden"],
  ["hidden, streaming", async () => { await open(["chat:rp-2"]); talk("rp-2"); }, "hidden"],
  ["hidden, an automation every 10 s", async () => { await open(["@home"]); await often(); }, "hidden"],
  ["goal page", () => open(["goal:rp-g-0"])],
  ["settings", () => open(["@settings"])],
];
/** The lock, held for one state. */
const hold = async () => { if (!LOCK) return () => {}; const p = spawn("lockf", ["-k", LOCK, "sh", "-c", "echo got; read x"], { stdio: ["pipe", "pipe", "ignore"] }); kids.add(p); await new Promise((r) => p.stdout.once("data", r)); return () => { p.stdin.end(); kids.delete(p); }; };

const counted = async () => b ? b.evaluate("window.__resNow()") : last, rows = [];
for (const [name, setup, where] of STATES) {
  if (ONLY && !ONLY.includes(name)) continue;
  await hush();
  const free = await hold(); let cover;
  try {
    await setup();
    if (where === "hidden") { await sleep(2000); if (b) { await b.cdp("Emulation.setFocusEmulationEnabled", { enabled: false }); cover = (await b.root("Target.createTarget", { url: "about:blank" })).targetId; } else await api("/window", "PATCH", { visible: false }); }
    await sleep(SETTLE * 1000); // past the first paint and anything that runs once
    const who = await pids(), all = Object.values(who).flat(), c0 = await counted(), l0 = size(), t0 = performance.now(), u0 = usage(all);
    await sleep(SECS * 1000);
    const u1 = usage(all), s = (performance.now() - t0) / 1000, c1 = await counted(), l1 = size(), min = (k) => Math.round(((c1[k] - c0[k]) * 60000) / Math.max(1, c1.at - c0.at));
    const of = (l) => { const d = (i) => l.reduce((n, p) => n + (u1[p]?.[i] ?? 0) - (u0[p]?.[i] ?? 0), 0); return { cpu: +((100 * d(0)) / 1e9 / s).toFixed(2), wakes: +(d(1) / s).toFixed(1), minstr: +(d(2) / 1e6 / s).toFixed(1), mW: +(d(3) / 1e6 / s).toFixed(1), mb: Math.round(l.reduce((n, p) => n + (u1[p]?.[4] ?? 0), 0) / 1048576) }; };
    let fps; // frames that showed something new, from a trace of their own; with no limit, how many refreshes of a 240 Hz screen would have
    if (b) { const stop = await b.trace(false, ["disabled-by-default-devtools.timeline.frame", "devtools.timeline.frame"]); await sleep(5000); const at = (await stop()).filter((e) => e.name === "DrawFrame").map((e) => e.ts); fps = +((UNLIMITED ? new Set(at.map((t) => Math.floor(t / (1e6 / 240)))).size : at.length) / 5).toFixed(1); }
    const row = { name, rust: of(who.rust), page: of(who.page), gpu: of(who.gpu), timers: min("timers"), fps, frames: min("frames"), calls: min("calls"), seen: c1.seen, moving: c1.moving, nodes: c1.nodes };
    const top = (k) => Object.entries(c1[k]).map(([at, n]) => [n - (c0[k][at] ?? 0), at]).filter(([n]) => n > 0).sort((x, y) => y[0] - x[0]).slice(0, 8);
    row.asked = top("asked"); if (SITES) row.sites = top("sites");
    if (QUERIES) { const seen = new Map(); for (const l of readFileSync(LOG).subarray(l0, l1).toString().split("\n")) { const m = /summary="((?:[^"\\]|\\.)*)"/.exec(l); if (m) seen.set(m[1], (seen.get(m[1]) ?? 0) + 1); } row.queries = Math.round(([...seen.values()].reduce((n, x) => n + x, 0) * 60) / s); row.asks = [...seen].sort((x, y) => y[1] - x[1]).slice(0, 8); }
    rows.push(row);
    const cell = (p) => `${p.cpu.toFixed(1).padStart(5)}% ${String(p.wakes).padStart(5)}w ${String(p.minstr).padStart(6)}Mi ${String(p.mW).padStart(6)}mW ${String(p.mb).padStart(4)}MB`;
    console.log(`${name.padEnd(29)} rust ${cell(row.rust)} | page ${cell(row.page)} | drawing ${cell(row.gpu)} |${b ? ` ${fps} frames/s |` : ""} a minute: ${row.timers} timers, ${row.frames} frames, ${row.calls} calls${QUERIES ? `, ${row.queries} queries` : ""}  ${row.seen}${row.moving.length ? "  moving: " + row.moving.join(", ") : ""}`);
    for (const [n, at] of row.asked) if (n > 1) console.log(`      call  ${String(n).padStart(5)} ${at}`);
    for (const [n, at] of row.sites ?? []) console.log(`      timer ${String(n).padStart(5)} ${at}`);
    for (const [at, n] of row.asks ?? []) console.log(`      query ${String(n).padStart(5)} ${at}`);
    if (PROF_S && b) { // where the page's own time goes: self time by function, and what of it is under the app's own (Chromium; name them with an unminified --dist)
      await b.cdp("Profiler.enable"); await b.cdp("Profiler.start"); await sleep(PROF_S * 1000); const { profile } = await b.cdp("Profiler.stop"), at = new Map(profile.nodes.map((n) => [n.id, { ...n, self: 0 }])), self = new Map(), under = new Map();
      profile.samples.forEach((id, i) => (at.get(id).self += profile.timeDeltas[i] / 1000));
      const name = (n) => `${n.callFrame.functionName || "(anonymous)"} ${n.callFrame.url.split("/").pop()}:${n.callFrame.lineNumber + 1}`, add = (m, k, v) => m.set(k, (m.get(k) ?? 0) + v);
      const walk = (n, seen) => { const k = name(n), fresh = !seen.has(k), inside = fresh ? new Set(seen).add(k) : seen; let all = n.self; for (const c of n.children ?? []) all += walk(at.get(c), inside); add(self, k, n.self); if (fresh) add(under, k, all); return all; };
      walk(at.get(profile.nodes[0].id), new Set());
      for (const [what, m] of [["self", self], ["total", under]]) for (const [k, v] of [...m].sort((x, y) => y[1] - x[1]).slice(0, 45)) console.log(`      ${what} ${(v / PROF_S).toFixed(1).padStart(7)} ms/s ${k}`);
    }
    if (SHOTS && b) writeFileSync(join(SHOTS, name.replace(/\W+/g, "-") + ".png"), await b.shot());
  } finally { free(); }
  if (cover) { await b.root("Target.closeTarget", { targetId: cover }); await b.cdp("Emulation.setFocusEmulationEnabled", { enabled: true }); } else if (where === "hidden") await api("/window", "PATCH", { visible: true });
}
await hush(); await setAll(Object.fromEntries(Object.keys(SET).map((k) => [k, was[k] ?? null])));
if (opt("out")) writeFileSync(opt("out"), JSON.stringify({ bin: BIN, chromium: CHROMIUM, secs: SECS, rows }, null, 1));
if (b) await b.close();
await quit(app); process.exit(0);

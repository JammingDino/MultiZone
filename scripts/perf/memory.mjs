#!/usr/bin/env node
// What MultiZone holds in memory while it is open, state by state (docs/PERFORMANCE_IDLE.md, "Memory, state by state"): the
// Rust process and the page, on a heavy profile (3,000 chats, 300 boards, a 2,000-message chat, a 10,000-stroke board).
//
//   node scripts/perf/memory.mjs <app-binary> [--profile memperf] [--dist <folder>] [--window] [--chats 120] [--hidden 360] [--out f.json]
//
// Runs the binary on a profile of its own (seeded once, straight into its database; never the user's), API on 127.0.0.1:8797,
// mock provider (scripts/mock-provider.mjs) on 8798 for the few answers it streams. The page is shown in Chromium, the engine
// WebView2 is (--dist: a built page instead of the binary's own), or with --window in the app's own window (WebKit on macOS).
// For each state it prints footprint in MB (what Activity Monitor and Task Manager call memory) of the Rust app, the page and
// the process that draws, and in Chromium the page's JS heap before and after a forced collection and its DOM nodes.
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { BOARDS } from "./board.mjs";
import { browser, SCREENS } from "./chromium.mjs";
import { mixedAnswer, userTurn } from "../seed-content.mjs";

const argv = process.argv.slice(2), opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const BIN = argv[0], PROF = opt("profile", "memperf"), DIST = opt("dist"), WINDOW = argv.includes("--window"), CHATS = +opt("chats", 120), HIDDEN = +opt("hidden", 360);
if (!BIN || !existsSync(BIN)) throw new Error("usage: memory.mjs <app-binary> [options]");
const DATA = join(homedir(), "Library/Application Support/com.multizone.desktop/profiles", PROF), DB = join(DATA, "multizone.db");
const W = join(tmpdir(), `perf-memory-${PROF}`), PORT = 8797, MOCK = 8798, TOKEN = "permem";
mkdirSync(join(W, "work"), { recursive: true }); writeFileSync(join(W, "fake-tailscale"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
// The app opens its page in "the browser" by this: only the address is kept, no browser of the user's opens.
writeFileSync(join(W, "browser.sh"), `#!/bin/sh\necho "$1" > "${join(W, "login-url")}"\n`, { mode: 0o755 }); rmSync(join(W, "login-url"), { force: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sql = (s) => execFileSync("sqlite3", [DB], { input: s, maxBuffer: 1 << 30 }).toString().trim();
const ENV = { ...process.env, MULTIZONE_PROFILE: PROF, BROWSER: join(W, "browser.sh"), MULTIZONE_SECRETS: "db", MULTIZONE_TAILSCALE: join(W, "fake-tailscale") };

// ── The profile: made by the app once, then filled ──
if (!existsSync(DB)) {
  const p = spawn(BIN, ["-ApplePersistenceIgnoreState", "YES"], { env: ENV, stdio: "ignore" });
  for (let i = 0; i < 200; i++) { await sleep(300); try { if (existsSync(DB) && sql("select count(*) from settings") !== "") break; } catch { /* not yet */ } }
  await sleep(3000); p.kill(); await sleep(1000);
}
sql(`INSERT OR IGNORE INTO settings(key,value) VALUES('app_settings','{}');
UPDATE settings SET value=json_set(value,'$.openIn','${WINDOW ? "window" : "browser"}','$.apiEnabled',json('true'),'$.apiPort',${PORT},'$.apiToken','${TOKEN}','$.defaultDirectory','${join(W, "work")}','$.onboardingSkipped',json('true'),'$.whatsNewSeenVersion','${JSON.parse(readFileSync(join(import.meta.dirname, "../../package.json"), "utf8")).version}') WHERE key='app_settings';`);
if (sql("select count(*) from chats where id like 'mm-%'") === "0") {
  const q = (s) => `'${String(s).replaceAll("'", "''")}'`, out = ["PRAGMA trusted_schema=ON;", "BEGIN;"], T = 1700000000000;
  out.push(`INSERT OR IGNORE INTO providers(id,name,base_url,default_model,created_at) VALUES('mm-mock','Mock (memory)','http://127.0.0.1:${MOCK}/v1','mock',${T});`,
    `INSERT OR IGNORE INTO zones(id,name,provider_id,model,created_at,updated_at) VALUES('mm-zone','Memory zone','mm-mock','mock',${T},${T});`);
  const msg = (id, chat, i, text) => `(${q(id)},${q(chat)},${q(i % 2 ? "assistant" : "user")},${q(JSON.stringify([{ type: "text", text }]))},${T + i},${i % 2 ? "'mm-zone'" : "NULL"})`;
  // 3,000 chats of 20 messages; mm-1 is the long one, 2,000 messages of the stated mix (prose, code, tables, diagrams) and maths.
  for (let c = 1; c <= 3000; c++) out.push(`INSERT INTO chats(id,title,zone_id,created_at,updated_at) VALUES('mm-${c}',${q(c === 1 ? "Memory long chat" : `Memory chat ${c}`)},'mm-zone',${T + c * 60000},${T + c * 60000});`);
  for (let c = 1; c <= 3000; c++) {
    const n = c === 1 ? 2000 : 20, rows = [];
    for (let i = 0; i < n; i++) rows.push(msg(`mm-${c}-${i}`, `mm-${c}`, i, i % 2 ? mixedAnswer(c * 7919 + i) + (i % 10 === 1 ? "\n\nSo $\\bar x = \\frac{1}{n}\\sum_i x_i$ and\n\n$$\\sigma^2 = \\frac{1}{n}\\sum_{i=1}^{n}(x_i - \\bar x)^2$$" : "") : userTurn(c * 7919 + i)));
    out.push(`INSERT INTO messages(id,chat_id,role,content,created_at,active_zone_id) VALUES ${rows.join(",")};`);
  }
  // 300 boards of notes and boxes; mm-b-huge has 10,000 written words, mm-b-full the usual full page.
  const page = JSON.stringify(BOARDS.page.items());
  for (let b = 1; b <= 300; b++) out.push(`INSERT INTO boards(id,title,items,paper,created_at,updated_at) VALUES('mm-b-${b}','Memory board ${b}',${q(page)},'dots',${T + b},${T + b});`);
  out.push(`INSERT INTO boards(id,title,items,paper,created_at,updated_at) VALUES('mm-b-huge','Memory huge board',${q(JSON.stringify(BOARDS.huge.items()))},'dots',${T},${T});`,
    `INSERT INTO boards(id,title,items,paper,created_at,updated_at) VALUES('mm-b-full','Memory full board',${q(JSON.stringify(BOARDS.full.items()))},'dots',${T},${T});`, "COMMIT;");
  sql(out.join("\n"));
}

// ── Run it ──
const footprint = (pid) => { try { const m = /Footprint: ([\d.]+) (KB|MB|GB)/.exec(execFileSync("footprint", ["-p", String(pid)], { stdio: ["ignore", "pipe", "ignore"] }).toString()); return m ? +m[1] * { KB: 1 / 1024, MB: 1, GB: 1024 }[m[2]] : 0; } catch { return 0; } };
const webkit = () => { try { return execFileSync("pgrep", ["-f", "WebKit.framework/Versions/A/XPCServices"]).toString().trim().split("\n").filter(Boolean); } catch { return []; } };
const api = async (path, method = "GET", body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}/api${path}`, { method, headers: { Authorization: `Bearer ${TOKEN}`, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${await r.text()}`);
  return r.json().catch(() => null);
};
const mock = spawn("node", [join(import.meta.dirname, "../mock-provider.mjs"), "--port", String(MOCK)], { stdio: "ignore" });
const before = new Set(webkit());
const app = spawn(BIN, ["-ApplePersistenceIgnoreState", "YES"], { env: ENV, stdio: "ignore" });
process.on("exit", () => { app.kill(); mock.kill(); });
for (const s of ["SIGINT", "SIGTERM"]) process.once(s, () => process.exit(1));
for (let i = 0; i < 300; i++) { await sleep(100); if (await api("/zones").then(() => true, () => false)) break; }

let b, pagePids = () => [], gpuPids = () => [];
if (WINDOW) {
  for (let i = 0; i < 300; i++) { await sleep(100); if (JSON.stringify(await api("/layout").catch(() => ({}))).includes('"layout":{')) break; }
  const kind = (p) => { try { return execFileSync("ps", ["-o", "comm=", "-p", p]).toString(); } catch { return ""; } };
  const mine = () => webkit().filter((p) => !before.has(p));
  pagePids = () => mine().filter((p) => !/GPU/.test(kind(p))); gpuPids = () => mine().filter((p) => /GPU/.test(kind(p)));
} else {
  for (let i = 0; i < 300 && !existsSync(join(W, "login-url")); i++) await sleep(100);
  const url = readFileSync(join(W, "login-url"), "utf8").trim(), at = /[?#&]api=([^&]+)/.exec(url)?.[1] ?? url.split("/#")[0], code = /mzlogin=([^&]+)/.exec(url)[1];
  const { token } = await (await fetch(`${at}/api/local/login`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code }) })).json();
  b = await browser({ ...SCREENS.laptop, cpu: 1, capped: true });
  await b.cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try{localStorage.setItem("multizone.local.session",${JSON.stringify(JSON.stringify({ baseUrl: at, token }))})}catch{}` });
  if (DIST) {
    const types = { html: "text/html", js: "text/javascript", css: "text/css", woff2: "font/woff2", png: "image/png", json: "application/json", mjs: "text/javascript", wasm: "application/wasm" };
    b.on("Fetch.requestPaused", (e) => {
      const path = new URL(e.request.url).pathname, file = join(DIST, path === "/" ? "index.html" : decodeURIComponent(path));
      if (!existsSync(file)) return void b.cdp("Fetch.continueRequest", { requestId: e.requestId });
      void b.cdp("Fetch.fulfillRequest", { requestId: e.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: types[file.split(".").pop()] ?? "application/octet-stream" }], body: readFileSync(file).toString("base64") }).catch(() => {});
    });
    await b.cdp("Fetch.enable", { patterns: [{ urlPattern: `${at}/` }, { urlPattern: `${at}/assets/*` }] });
  }
  await b.cdp("Page.navigate", { url: at + "/" });
  const procs = async (t) => (await b.root("SystemInfo.getProcessInfo")).processInfo.filter((p) => p.type === t).map((p) => p.id);
  let pp = [], gp = []; pagePids = () => pp; gpuPids = () => gp;
  await sleep(4000); pp = await procs("renderer"); gp = await procs("GPU");
}
await sleep(4000);

const show = (tab, how = "tab") => api("/layout/show", "POST", { tab, show: how }).catch(() => {});
const closeAll = async () => { for (const t of (JSON.stringify(await api("/layout").catch(() => ({}))).match(/(chat|board):[\w-]+/g) ?? [])) await show(t, "close"); };
const rows = [];
async function measure(name, settle = 8000) {
  await sleep(settle);
  const sum = (l) => Math.round(l.reduce((n, p) => n + footprint(p), 0));
  const row = { name, rust: Math.round(footprint(app.pid)), page: sum(pagePids()), gpu: sum(gpuPids()) };
  if (b) {
    const heap = async () => Math.round((await b.cdp("Runtime.getHeapUsage")).usedSize / 1048576);
    row.heap = await heap();
    await b.cdp("HeapProfiler.collectGarbage"); await sleep(500);
    row.heapGc = await heap(); const n = await b.cdp("Memory.getDOMCounters"); row.nodes = n.nodes; row.listeners = n.jsEventListeners;
  }
  row.total = row.rust + row.page + row.gpu;
  rows.push(row);
  console.log(`${name.padEnd(34)} rust ${String(row.rust).padStart(4)}  page ${String(row.page).padStart(4)}  drawing ${String(row.gpu).padStart(4)}  total ${String(row.total).padStart(5)} MB` + (b ? `   heap ${row.heap} → ${row.heapGc} MB after GC, ${row.listeners} listeners, ${row.nodes} nodes` : ""));
}
const answer = (chat, n) => api(`/chats/${chat}/messages?wait=true`, "POST", { text: `mix=${n} maths=1 tokens=1500 delay=2 go` }).catch(() => {});

await closeAll();
await measure("fresh, nothing open");
await show("chat:mm-1"); await measure("long chat open (2,000 messages)");
await show("chat:mm-1", "close"); await show("board:mm-b-huge"); await measure("10,000-stroke board open");
await show("board:mm-b-huge", "close"); await measure("both closed again");
// An hour's use, compressed: many chats and boards opened, read and closed, and a few answers streamed with maths and diagrams.
const t0 = Date.now();
for (let i = 0; i < CHATS; i++) {
  const id = `mm-${2 + i * 7}`; await show(`chat:${id}`); await sleep(500);
  if (i % 15 === 0) await answer(id, i + 1);
  await show(`chat:${id}`, "close");
}
for (let i = 1; i <= 30; i++) { await show(`board:mm-b-${i}`); await sleep(800); await show(`board:mm-b-${i}`, "close"); }
for (const id of ["mm-b-full", "mm-b-huge", "mm-b-full"]) { await show(`board:${id}`); await sleep(2500); await show(`board:${id}`, "close"); }
for (let i = 0; i < 40; i++) { await show(`@settings:${["appearance", "chat", "usage", "automations", "providers", "memory", "boards", "data"][i % 8]}`); await sleep(400); await show("@settings:x", "close"); }
console.log(`   (${CHATS} chats, ${Math.ceil(CHATS / 15)} answers 33 boards and Settings 40 times in ${Math.round((Date.now() - t0) / 1000)} s)`);
await closeAll(); await measure("after use, all closed");
await show("chat:mm-1"); await measure("after use, long chat open");
await show("board:mm-b-huge"); await measure("after use, long chat + board open");
// Hidden for a while: the window put away (or minimised), or in Chromium a tab in front of it.
let cover;
if (WINDOW) await api("/window", "PATCH", { visible: false });
else { cover = (await b.root("Target.createTarget", { url: "about:blank" })).targetId; }
await sleep(HIDDEN * 1000); await measure(`hidden ${Math.round(HIDDEN / 60)} min`, 0);
if (WINDOW) await api("/window", "PATCH", { visible: true }); else await b.root("Target.closeTarget", { targetId: cover });
await measure("shown again");
if (opt("out")) writeFileSync(opt("out"), JSON.stringify({ bin: BIN, window: WINDOW, rows }, null, 1));
await closeAll();
if (b) await b.close();
app.kill(); mock.kill(); process.exit(0);

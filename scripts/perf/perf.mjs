#!/usr/bin/env node
// How fast MultiZone is, measured the same way every time (docs/PERFORMANCE.md).
//
//   node scripts/perf/perf.mjs <release binary> [--seed small|heavy] [--runs 12] [--use 3] [--label before]
//                              [--screen 4k|laptop|4k-150] [--cpu 3] [--panes 4] [--glass] [--profile]
//
// Without --screen it runs the binary in its real window on a test profile of its own (never the user's), seeded with 200 chats and
// 20 boards (small) or 10,000 chats and one of 2,000 messages (heavy), against the mock provider on 127.0.0.1.
//   --screen  the main measurement: the same page in Chromium (what WebView2 is) as the user's screens show it. 4k is the
//             monitor, 3840x2160 at 100% and 4.17 ms a frame; laptop the Surface's own, 1600x1067 at 150% and 8.3 ms.
//             Frames are not capped at 60 Hz, so a frame's gap is its cost. The traced round says where each frame's time went.
//   --cpu     how many times slower the page's CPU is (3, and 6 for the slow case). Only the page: the backend, raster
//             threads and GPU run at this Mac's speed, so process start, SQLite, disk and pixels are better than the real thing.
//   --panes   chats open side by side, plus a board at 4 (default 1)
//   --rep     how many times each in-use step is repeated in a round (5)
//   --runs    how many launches to time (after two unmeasured ones that warm the disk cache and set the last screen)
//   --anim    the start-up animation (none: the numbers are the app's own); without --screen
//   --use     how many times to play the in-use steps (driver.js)
//   --dist    a built page (a dist folder) to show instead of the binary's own: one binary can then time many versions of the
//             page. Only with --screen, and only for the steps in use: its start-up is slowed by being handed over.
//   --board   the steps inside a board instead (board.mjs), on these: full,huge (or empty, page, mixed, pictures, book, busy, crowded); --use copies
//             of each, --only "a step;another" for some of the steps, --prof "a step" prints where that step's time goes,
//             --soak <minutes> goes on for that long and says what memory it left
//             Resizing, turning and moving everything on a board of much ink fails over BOARD_BUDGET (--no-budget to only look)
//   --glass   with the frosted glass look on, over a gradient: what blurring behind every pane costs
//   --as      the test profile's name, and --port its port: runs by two people at once each need their own
//   --steps   switch: only the steps that open and switch chats (quicker, for trying changes)
//             long: the steps a speed report showed frames over 50 ms in (R28): start-up on three panes with tabs behind and two
//             boards of 1,500 strokes, pictures and PDF pages, opening chats and boards, switching tabs, home, Settings, palette.
//             Each step's row says its frames over 50 ms; run it at --screen laptop --cpu 4 and --screen 4k, with --capped
//             move: from the press to the right thing on screen, to the last change, the longest stretch of work and what jumped, for short, long,
//             code, table, picture and maths chats, boards, Settings, a project and home, each new and seen (T203)
//   --capped  frames at the screen's pace (vsync), as a person sees them, instead of flat out: a frame's length is then what
//             the speed report counts. Flat out, frames that only wait for the compositor are counted long too
//   --profile adds a CPU profile to the traced round (slower; for finding causes, not for numbers)
//             MZ_TRACE_MORE=1 adds to the traces what forced each style and layout, with its stack, and why (far slower again)
// Prints median / p95 per measure and writes everything to <out>/<label>-<seed>….json (--out, default $TMPDIR/mz-perf).
// Run it on an otherwise idle Mac; without --screen the window must stay visible, as a covered one gets no frames.
import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync, chmodSync, rmSync, openSync, writeSync } from "node:fs";
import { homedir, tmpdir, loadavg } from "node:os";
import { basename, join } from "node:path";
import { createInterface } from "node:readline";
import { crc32, deflateSync } from "node:zlib";
import { mixedAnswer, prose, rng, userTurn } from "../seed-content.mjs";
import { BOARDS, CANVASES, playBoard, seedBoards } from "./board.mjs";
import { breakdown, browser, perFrame, SCREENS } from "./chromium.mjs";

const argv = process.argv.slice(2);
const opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const BIN = argv[0], SEED = opt("seed", "small"), RUNS = +opt("runs", 12), USE = +opt("use", 3), BOARD = opt("board", "").split(",").filter((n) => BOARDS[n]), SCREEN = opt("screen", BOARD.length ? "4k" : ""), CPU = +opt("cpu", 3), PANES = +opt("panes", 1), PROFILE_JS = argv.includes("--profile"), GLASS = argv.includes("--glass"), DIST = opt("dist", ""), LABEL = opt("label", basename(BIN ?? ""));
if (!BIN || !existsSync(BIN) || !/^[a-zA-Z0-9-]+$/.test(LABEL)) { console.error("usage: perf.mjs <release binary> [--seed small|heavy] [--runs n] [--use n] [--label letters-digits]"); process.exit(2); }
const OUT = opt("out", join(tmpdir(), "mz-perf")), WORK = join(OUT, "work");
mkdirSync(WORK, { recursive: true });
const PROFILE = opt("as", `pf-${SEED}`), NAME = `${LABEL}-${SEED}${SCREEN ? `-${SCREEN}-${CPU}x${PANES > 1 ? `-${PANES}panes` : ""}` : ""}${GLASS ? "-glass" : ""}${BOARD.length ? `-board-${BOARD.join("-")}` : ""}`;
const LOGIN = join(OUT, "login-url"), CATCH = join(OUT, "catch-url"); writeFileSync(CATCH, `#!/bin/sh\necho "$1" > "${LOGIN}"\n`); chmodSync(CATCH, 0o755);
const DATA = join(homedir(), "Library/Application Support/com.multizone.desktop/profiles", PROFILE), DB = join(DATA, "multizone.db");
const PORT = +opt("port", 8797), MOCK = PORT + 1, TOKEN = "perfperf", HERE = new URL(".", import.meta.url).pathname;
const fake = join(OUT, "fake-tailscale"); writeFileSync(fake, "#!/bin/sh\nexit 0\n"); chmodSync(fake, 0o755);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sql = (q) => execFileSync("sqlite3", [DB], { input: q, maxBuffer: 1 << 28 }).toString();
const wall = () => performance.timeOrigin + performance.now();

const children = new Set();
process.on("exit", () => children.forEach((c) => { try { c.kill("SIGTERM"); } catch { /* gone */ } }));

/** AppKit looks for windows to reopen in a folder macOS guards: started from a background shell, the app waits 5 s to be refused. */
const NO_REOPEN = ["-ApplePersistenceIgnoreState", "YES"];
/** Start the app; resolves the lines it reports as they come through `on`. */
function launch(cfg, on = () => {}) {
  const env = { ...process.env, MULTIZONE_PROFILE: PROFILE, BROWSER: CATCH, MULTIZONE_SECRETS: "db", MULTIZONE_TAILSCALE: fake };
  if (cfg) {
    const f = join(OUT, "driver.js");
    writeFileSync(f, `window.__MZ_PERF = ${JSON.stringify(cfg)};\n` + readFileSync(join(HERE, "driver.js"), "utf8"));
    env.MULTIZONE_PERF_SCRIPT = f;
  }
  const t0 = wall();
  const p = spawn(BIN, NO_REOPEN, { env, stdio: ["ignore", "pipe", "pipe"] });
  children.add(p);
  const exited = new Promise((r) => p.on("exit", (code) => { children.delete(p); r(code); }));
  let err = ""; p.stderr.on("data", (d) => (err = (err + d).slice(-2000)));
  createInterface({ input: p.stdout }).on("line", (l) => {
    if (!l.startsWith("[mzperf] ")) return;
    const body = l.slice(9);
    if (body.startsWith("rust:")) { const [, name, at] = body.split(":"); on({ k: "rust", name, at: +at - t0 }); }
    else on(JSON.parse(decodeURIComponent(body)));
  });
  return { p, t0, exited, err: () => err, stop: async () => { p.kill("SIGTERM"); await Promise.race([exited, sleep(8000).then(() => p.kill("SIGKILL"))]); await exited; } };
}
const api = async (path, method = "GET", body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}/api${path}`, { method, headers: { Authorization: `Bearer ${TOKEN}`, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${await r.text()}`);
  return r.json().catch(() => null);
};
const apiUp = async () => { for (let i = 0; i < 300; i++) { try { await api("/zones"); return; } catch { await sleep(100); } } throw new Error("the API never came up"); };

// ── Seed ──
const q = (s) => `'${s.replaceAll("'", "''")}'`;
const text = (s) => q(JSON.stringify([{ type: "text", text: s }]));
const MATHS = "\n\nThe mean is $\\bar x = \\frac{1}{n}\\sum_{i=1}^{n} x_i$, so\n\n$$\\sigma^2 = \\frac{1}{n}\\sum_{i=1}^{n}(x_i - \\bar x)^2$$\n";
const CHATS = SEED === "heavy" ? 10000 : 200, PER = SEED === "heavy" ? 4 : 20, BIG = SEED === "heavy" ? 2000 : 0, T0 = 1790000000000;
const title = (i) => `Perf chat ${String(i).padStart(5, "0")} ${["notes", "invoices", "refactor", "banana", "plans"][i % 5]}`;
async function seed() {
  const { p, stop } = launch(null);
  for (let i = 0; i < 200 && !(existsSync(DB) && (() => { try { return sql("select count(*) from settings") !== ""; } catch { return false; } })()); i++) await sleep(200);
  await sleep(3000); await stop();
  void p;
  sql(`INSERT OR IGNORE INTO settings(key,value) VALUES('app_settings','{}');
UPDATE settings SET value=json_set(value,'$.openIn','window','$.apiEnabled',json('true'),'$.apiPort',${PORT},'$.apiToken','${TOKEN}','$.defaultDirectory',${q(WORK)},'$.onboardingSkipped',json('true'),'$.whatsNewSeenVersion',${q(JSON.parse(readFileSync(join(HERE, "../../package.json"), "utf8")).version)}) WHERE key='app_settings';`);
  const a = launch(null); await apiUp();
  const prov = await api("/providers", "POST", { name: "Perf mock", baseUrl: `http://127.0.0.1:${MOCK}/v1`, defaultModel: "mock-stream" });
  const zone = await api("/zones", "POST", { name: "Perf zone", providerId: prov.id, model: "mock-stream", toolsEnabled: "[]" });
  await sleep(1500); await a.stop();
  const out = ["PRAGMA trusted_schema=ON;", "BEGIN;"];
  for (let i = 1; i <= CHATS; i++) out.push(`INSERT INTO chats(id,title,zone_id,created_at,updated_at) VALUES('pc-${i}',${q(title(i))},${q(zone.id)},${T0 + i * 60000},${T0 + i * 60000});`);
  if (BIG) out.push(`INSERT INTO chats(id,title,zone_id,created_at,updated_at) VALUES('pc-big','Perf large chat',${q(zone.id)},${T0},${T0 + (CHATS + 5) * 60000});`);
  const msg = (chat, id, i, at) => out.push(`INSERT INTO messages(id,chat_id,role,content,created_at) VALUES('${id}','${chat}','${i % 2 ? "user" : "assistant"}',${text(i % 2 ? userTurn(i) : mixedAnswer(i) + (i % 6 === 0 ? MATHS : ""))},${at});`);
  for (let i = 1; i <= CHATS; i++) for (let m = 1; m <= PER; m++) msg(`pc-${i}`, `pm-${i}-${m}`, SEED === "heavy" && i < CHATS - 50 ? m % 2 : (i * PER + m), T0 + i * 60000 + m);
  for (let m = 1; m <= BIG; m++) msg("pc-big", `pm-big-${m}`, m, T0 + m);
  for (let b = 1; b <= 20; b++) out.push(`INSERT INTO boards(id,title,items,created_at,updated_at) VALUES('pb-${b}','Perf board ${b}',${q(JSON.stringify(Array.from({ length: 30 }, (_, k) => ({ t: "note", id: `it${k}`, x: (k % 6) * 180, y: Math.floor(k / 6) * 110, w: 160, h: 80, s: `Note ${k}`, bg: "#fde68a" }))))},${T0 + b},${T0 + b});`);
  out.push("COMMIT;");
  sql(out.join("\n"));
}

// ── Run ──
const LONG = opt("steps", "") === "long", MOVE = opt("steps", "") === "move", CAPPED = argv.includes("--capped");
/** A small PDF of `n` pages, so the busy boards' PDF pages have a file behind them to sharpen from. */
const pdfFile = (n) => {
  const objs = ["<< /Type /Catalog /Pages 2 0 R >>", `<< /Type /Pages /Kids [${Array.from({ length: n }, (_, i) => `${3 + 2 * i} 0 R`).join(" ")}] /Count ${n} >>`];
  for (let i = 0; i < n; i++) {
    const st = `BT /F1 28 Tf 72 700 Td (Page ${i + 1} of the handout) Tj ET`;
    objs.push(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents ${4 + 2 * i} 0 R /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>`, `<< /Length ${st.length} >>\nstream\n${st}\nendstream`);
  }
  let out = "%PDF-1.4\n";
  const at = objs.map((o, i) => { const k = out.length; out += `${i + 1} 0 obj\n${o}\nendobj\n`; return k; });
  const x = out.length;
  return out + `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((k) => `${String(k).padStart(10, "0")} 00000 n \n`).join("")}trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${x}\n%%EOF\n`;
};
/** Three boards as a person's get: 1,500 written words, highlighter, notes, tied boxes, type, maths, 12 pictures and 8 PDF pages. */
function seedBusy() {
  const pdf = join(WORK, "handout.pdf"); writeFileSync(pdf, pdfFile(8));
  const pic = "data:image/png;base64," + readFileSync(join(HERE, "../../src-tauri/icons/128x128@2x.png")).toString("base64");
  const items = [...BOARDS.busy.items(), ...Array.from({ length: 8 }, (_, i) => ({ t: "image", x: 3600 + (i % 4) * 620, y: Math.floor(i / 4) * 880, w: 595, h: 842, src: pic, pdf, pn: i + 1 }))];
  const v = q(JSON.stringify(items).replaceAll("PICTURE", pic));
  sql(["PRAGMA trusted_schema=ON;", "BEGIN;", ...[1, 2, 3].map((i) => `INSERT OR REPLACE INTO boards(id,title,items,paper,pages,created_at,updated_at) VALUES('pb-busy-${i}','Busy board ${i}',${v},'dots','[]',${T0 + 100 + i},${T0 + 100 + i});`), "COMMIT;"].join("\n"));
}
/** A photo-like picture as the app sends one (1280 px on its long side, about 360 KB), so it costs what one does to read, decode and draw. */
const photo = (seed) => {
  const w = 1280, h = 960, raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const i = y * (w * 3 + 1) + 1 + x * 3, n = x % 8 || y % 8 ? 0 : ((x * 7 + y * 13 + seed * 31) ^ (x * y)) & 15; raw[i] = (x >> 3) + n; raw[i + 1] = (y >> 3) + n + seed * 9; raw[i + 2] = ((x + y) >> 4) + n; }
  const chunk = (type, data) => { const b = Buffer.concat([Buffer.from(type), data]), len = Buffer.alloc(4), crc = Buffer.alloc(4); len.writeUInt32BE(data.length); crc.writeUInt32BE(crc32(b)); return Buffer.concat([len, b, crc]); };
  const head = Buffer.alloc(13); head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head.set([8, 2, 0, 0, 0], 8);
  return "data:image/png;base64," + Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", head), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]).toString("base64");
};
/** What each kind of chat for `--steps move` holds, as [user, answer] for turn i. */
const KINDS = {
  short: { turns: 2, of: (i) => [userTurn(i), prose(rng(i), 40)] },
  long: { turns: 200, of: (i) => [userTurn(i), mixedAnswer(i) + (i % 6 === 0 ? MATHS : "")] },
  code: { turns: 8, of: (i) => [userTurn(i), `${prose(rng(i), 30)}\n\n\`\`\`${i % 2 ? "ts" : "python"}\n${Array.from({ length: 50 }, (_, k) => (i % 2 ? `export const step${k} = async (input: string[], limit = ${k}) => input.filter((s) => s.length > limit).map((s) => \`\${s}-${k}\`); // ${prose(rng(i * k), 4)}` : `def step_${k}(rows: list[str], limit: int = ${k}) -> dict:\n    return {"n": len(rows), "s": [r for r in rows if len(r) > limit]}  # ${prose(rng(i * k), 4)}`)).join("\n")}\n\`\`\`\n\n${prose(rng(i + 9), 25)}`] },
  table: { turns: 8, of: (i) => [userTurn(i), `${prose(rng(i), 30)}\n\n| Item | Count | Share | Owner | Note |\n| --- | ---: | ---: | --- | --- |\n${Array.from({ length: 20 }, (_, k) => `| row ${k} | ${(k * 7919 * i) % 1000} | ${(k * 31) % 100}% | team ${k % 5} | ${prose(rng(i * 100 + k), 6)} |`).join("\n")}\n`] },
  picture: { turns: 6, of: (i) => [userTurn(i), prose(rng(i), 60)], pics: true },
  maths: { turns: 8, of: (i) => [userTurn(i), Array.from({ length: 5 }, (_, k) => `${prose(rng(i * 10 + k), 12)} With $x_{${k}} = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}$ and $\\lambda_{${i}} \\in \\mathbb{R}$:\n\n$$\\int_0^{\\infty} \\frac{x^{${k + 2}} e^{-x}}{1 + \\sum_{j=1}^{n} \\alpha_j x^j}\\,dx = \\begin{pmatrix} a_{11} & a_{12} \\\\ a_{21} & a_{22} \\end{pmatrix} \\prod_{k=1}^{${i + 2}} \\Gamma(k)$$`).join("\n\n")] },
};
const EACH = 3, MOVE_PROJECT = "Move project";
/** Chats of each kind, newest in the list, and a project with chats of its own. */
function seedMoves() {
  const zone = sql("select id from zones where name='Perf zone'").trim(), at0 = T0 + (CHATS + 50) * 60000;
  const out = ["PRAGMA trusted_schema=ON;", "BEGIN;", "DELETE FROM messages WHERE chat_id LIKE 'mv-%';", "DELETE FROM chats WHERE id LIKE 'mv-%';", `INSERT OR IGNORE INTO projects(id,name,created_at,updated_at) VALUES('mv-project','${MOVE_PROJECT}',${T0},${T0});`];
  let c = 0;
  const chat = (id, name, k, project) => {
    const at = at0 + ++c * 60000;
    out.push(`INSERT INTO chats(id,title,zone_id,project_id,created_at,updated_at) VALUES('${id}',${q(name)},${q(zone)},${project ? q(project) : "NULL"},${at},${at});`);
    for (let i = 1; i <= k.turns; i++) {
      const [u, a] = k.of(i + c * 211);
      const ask = JSON.stringify([{ type: "text", text: u }, ...(k.pics ? [{ type: "image_url", image_url: { url: photo(i + c * 7) } }] : [])]);
      out.push(`INSERT INTO messages(id,chat_id,role,content,created_at) VALUES('${id}-${2 * i - 1}','${id}','user',${q(ask)},${at + 2 * i - 1}),('${id}-${2 * i}','${id}','assistant',${text(a)},${at + 2 * i});`);
    }
  };
  for (const [name, k] of Object.entries(KINDS)) for (let n = 1; n <= EACH; n++) chat(`mv-${name}-${n}`, `Move ${name} chat ${n}`, k);
  for (let n = 1; n <= 12; n++) chat(`mv-in-${n}`, `Project chat ${n}`, KINDS.short, "mv-project");
  chat("mv-base", "Move base chat", KINDS.short); // last, so the newest: at the top of the list
  sql([...out, "COMMIT;"].join("\n"));
}
const recent = (n) => title(CHATS - n);
const CFG = {
  rep: +opt("rep", 5), panes: PANES,
  wantChat: true,
  small: [1, 2, 3, 4].map((n) => ({ title: recent(n), last: `pm-${CHATS - n}-${PER}` })),
  // Shuffled, so each round finds chats it has not opened yet (heavy's full chats are its latest 50).
  fresh: Array.from({ length: SEED === "heavy" ? 40 : 150 }, (_, k) => k + 10).sort(() => Math.random() - 0.5).map((n) => ({ title: recent(n), last: `pm-${CHATS - n}-${PER}` })),
  steps: opt("steps", ""),
  large: BIG ? { title: "Perf large chat", last: `pm-big-${BIG}` } : null,
  boards: ["Perf board 20", "Perf board 19", "Perf board 18"],
  busy: ["Busy board 1", "Busy board 3"],
  queries: ["quick", "lazy", "panel"],
  move: { base: { title: "Move base chat", last: `mv-base-${2 * KINDS.short.turns}` }, project: MOVE_PROJECT, boards: ["Busy board 1", "Busy board 3", "Perf board 20"],
    kinds: Object.fromEntries(Object.entries(KINDS).map(([name, k]) => [name, Array.from({ length: EACH }, (_, n) => ({ title: `Move ${name} chat ${n + 1}`, last: `mv-${name}-${n + 1}-${2 * k.turns}` }))])) },
  stream: "mix=12 maths=1 tokens=1500 delay=8 go",
};
const webkit = () => { try { return execFileSync("pgrep", ["-f", "WebKit.framework/Versions/A/XPCServices"]).toString().trim().split("\n"); } catch { return []; } };
const footprint = (pid) => { try { const m = /Footprint: ([\d.]+) (KB|MB|GB)/.exec(execFileSync("footprint", ["-p", pid], { stdio: ["ignore", "pipe", "ignore"] }).toString()); return m ? +m[1] * { KB: 1 / 1024, MB: 1, GB: 1024 }[m[2]] : 0; } catch { return 0; } };

async function run(cfg, after) {
  const got = []; let end; const done = new Promise((r) => (end = r));
  const before = new Set(webkit());
  const a = launch(cfg, (o) => { got.push(o); if (o.k === "end") end(); });
  const limit = cfg.what === "use" ? 600000 : 30000;
  const how = await Promise.race([done, a.exited.then(() => "exited"), sleep(limit).then(() => "timeout")]);
  if (how) console.error(`  run ended early: ${how}\n${a.err()}`);
  if (after) got.push(await after(a, before));
  await a.stop(); await sleep(600);
  for (const s of got.filter((o) => o.k === "startup")) { s.page = s.origin - a.t0; for (const k of Object.keys(s.at)) s.at[k] += s.page; }
  return got;
}
/** The app, and a Chromium signed in to the page it serves; `js` runs before the app's own code. */
async function openPage(js) {
  rmSync(LOGIN, { force: true });
  const a = launch(null); await apiUp();
  for (let i = 0; i < 100 && !existsSync(LOGIN); i++) await sleep(100);
  await sleep(200);
  const url = readFileSync(LOGIN, "utf8").trim(), origin = url.split("/#")[0], code = /mzlogin=([^&]+)/.exec(url)[1];
  const { token } = await (await fetch(`${origin}/api/local/login`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code }) })).json();
  const b = await browser({ ...SCREENS[SCREEN], cpu: CPU, capped: CAPPED });
  const signIn = `try{localStorage.setItem("multizone.local.session",${JSON.stringify(JSON.stringify({ baseUrl: origin, token }))})}catch{};`;
  const before = async (source) => (await b.cdp("Page.addScriptToEvaluateOnNewDocument", { source: signIn + source })).identifier;
  const ident = await before(js);
  if (DIST) {
    const types = { html: "text/html", js: "text/javascript", css: "text/css", woff2: "font/woff2", png: "image/png", json: "application/json", mjs: "text/javascript" };
    b.on("Fetch.requestPaused", (e) => {
      const path = new URL(e.request.url).pathname, file = join(DIST, path === "/" ? "index.html" : decodeURIComponent(path));
      if (!existsSync(file)) return void b.cdp("Fetch.continueRequest", { requestId: e.requestId });
      void b.cdp("Fetch.fulfillRequest", { requestId: e.requestId, responseCode: 200, responseHeaders: [{ name: "content-type", value: types[file.split(".").pop()] ?? "application/octet-stream" }], body: readFileSync(file).toString("base64") }).catch(() => {}); // the page has moved on
    });
    await b.cdp("Fetch.enable", { patterns: [{ urlPattern: `${origin}/` }, { urlPattern: `${origin}/assets/*` }] });
  }
  return { a, b, origin, before, ident };
}
/** The same steps in the stand-in for WebView2: the app serves its page to a Chromium of ours. */
async function surface(cfg) {
  const got = [], js = `window.__MZ_PERF=${JSON.stringify({ ...cfg, sink: "console" })};\n` + readFileSync(join(HERE, "driver.js"), "utf8");
  const { a, b, origin, before, ident } = await openPage(js.replace(`"what":"${cfg.what}"`, '"what":"startup"'));
  let end; b.on("Runtime.consoleAPICalled", (e) => { const t = String(e.args[0]?.value ?? ""); if (t.startsWith("[mzperf] ")) { const o = JSON.parse(decodeURIComponent(t.slice(9))); got.push(o); if (o.k === "fail" || process.env.MZ_PERF_SAY) console.log(`  ${JSON.stringify(o).slice(0, 300)}`); if (o.k === "end") end?.(); } });
  const visit = async (trace) => {
    const done = new Promise((r) => (end = r)), stop = trace ? await b.trace(PROFILE_JS) : null;
    await b.cdp("Page.navigate", { url: origin + "/" });
    const how = await Promise.race([done, sleep(cfg.what === "use" ? 900000 : 60000).then(() => "timeout")]);
    if (how) console.error("  chromium run ended early: " + how);
    return stop ? stop() : null;
  };
  raw.gpu = await b.gpu(); console.log("  pixels by " + raw.gpu);
  const starts = [];
  await visit(false); // the layout is stored, the HTTP cache filled
  const show = (tab, how) => api("/layout/show", "POST", { tab, show: how }).catch((e) => console.error("  " + e.message)); // a prototype has no layout to ask for
  await show(BIG ? "chat:pc-big" : `chat:pc-${CHATS - 1}`, "tab");
  if (LONG) { // pane one: the long chat in front of a busy board and a chat; beside it a chat, then a busy board
    for (const t of ["board:pb-busy-1", `chat:pc-${CHATS - 2}`, BIG ? "chat:pc-big" : `chat:pc-${CHATS - 1}`]) await show(t, "tab");
    await show(`chat:pc-${CHATS - 3}`, "beside"); await show("board:pb-busy-2", "beside");
  } else for (let i = 1; i < PANES; i++) await show(i === 3 ? "board:pb-20" : `chat:pc-${CHATS - 10 - i}`, "beside");
  await sleep(1500);
  const reload = cfg.what; cfg.what = "startup";
  got.length = 0;
  for (let i = 0; i < RUNS; i++) { await visit(false); starts.push(got.find((o) => o.k === "startup")); got.length = 0; await sleep(400); }
  const startTrace = await visit(true); got.length = 0;
  writeFileSync(join(OUT, `${NAME}-start.png`), await b.shot());
  await b.cdp("Page.removeScriptToEvaluateOnNewDocument", { identifier: ident });
  await before(js);
  cfg.what = reload;
  let uses = [], useTrace = null;
  for (let i = 0; i < USE; i++) { got.length = 0; useTrace = await visit(i === USE - 1); uses.push([...got]); writeFileSync(join(OUT, `${NAME}-use.png`), await b.shot()); }
  // The window dragged to the other screen and back: another size and scale at once.
  const moves = [];
  for (let i = 0; i < 6; i++) {
    await b.evaluate("window.__gaps=[];(()=>{let l=performance.now();const f=()=>{const n=performance.now();__gaps.push(n-l);l=n;if(window.__gaps)requestAnimationFrame(f)};requestAnimationFrame(f)})()");
    await sleep(100); await b.screen(SCREENS[i % 2 ? SCREEN : SCREEN === "laptop" ? "4k" : "laptop"]); await sleep(700);
    moves.push({ k: "frames", name: "move to the other screen", gaps: [await b.evaluate("(()=>{const m=Math.max(...__gaps);window.__gaps=null;return m})()")], nodes: 0 });
  }
  uses.push(moves);
  await b.close(); await a.stop();
  return { starts, uses, startTrace, useTrace };
}
const pct = (v, p) => { const s = [...v].sort((a, b) => a - b); return s.length ? s[Math.min(s.length - 1, Math.ceil((p / 100) * s.length) - 1)] : NaN; };
const rows = [];
const row = (name, v, extra = "") => { if (v.length) { const r = { name, n: v.length, median: +pct(v, 50).toFixed(1), p95: +pct(v, 95).toFixed(1), worst: +Math.max(...v).toFixed(1), extra }; rows.push(r); console.log(`${name.padEnd(34)} n ${String(r.n).padStart(4)}  median ${String(r.median).padStart(7)}  p95 ${String(r.p95).padStart(7)}  worst ${String(r.worst).padStart(7)}  ${extra}`); } };

function report(all) {
  const by = (k) => [...new Set(all.filter((o) => o.k === k).map((o) => o.name))];
  for (const n of by("step")) { const s = all.filter((o) => o.k === "step" && o.name === n), lf = s.flatMap((o) => o.loafs ?? []); row(n, s.map((o) => o.ms), `blocked ${pct(s.map((o) => o.blocked), 50)}${lf.length ? `, ${lf.length} frames over 50 ms, longest ${Math.max(...lf.map(([d]) => d))}` : ""}`); }
  const over = all.filter((o) => o.k === "step").flatMap((o) => (o.loafs ?? []).map(([d, w]) => [d, o.name, w])).sort((x, y) => y[0] - x[0]);
  if (over.length) console.log(`frames over 50 ms in the steps: ${over.length}, longest:\n${over.slice(0, 8).map(([d, n, w]) => `  ${d} ms  ${n}  (${w})`).join("\n")}`);
  for (const n of by("keys")) { const s = all.filter((o) => o.k === "keys" && o.name === n); row(`${n}: work`, s.flatMap((o) => o.work)); row(`${n}: to paint`, s.flatMap((o) => o.paint)); }
  for (const n of by("move")) {
    const s = all.filter((o) => o.k === "move" && o.name === n);
    for (const [k, what] of [["seen", "press to shown"], ["full", "press to full strength"], ["settled", "press to settled"], ["busy", "longest stretch of work"], ["ready", "press to typing"]]) row(`${n}: ${what}`, s.map((o) => o[k]).filter(Number.isFinite), k === "settled" ? `jumps ${pct(s.map((o) => o.shift), 50)}, worst ${Math.max(...s.map((o) => o.shift))}` : "");
  }
  const budget = SCREENS[SCREEN]?.budget ?? 17.5;
  for (const n of by("frames")) { const s = all.filter((o) => o.k === "frames" && o.name === n), g = s.flatMap((o) => o.gaps); row(`${n}: frame`, g, `over budget ${Math.round(100 * g.filter((x) => x > budget).length / g.length)}%, ${s[0].nodes} nodes`); }
  row("memory after use, MB", all.filter((o) => o.k === "memory").map((o) => o.total));
}
function finish() {
  for (const f of [...raw.startup.flat(), ...raw.use.flat()].filter((o) => o?.k === "fail")) console.log(`FAILED ${f.name}: ${f.why}`);
  raw.loadAfter = loadavg(); raw.buildersAfter = builders();
  console.log(`load ${raw.load[0].toFixed(1)} before, ${raw.loadAfter[0].toFixed(1)} after; compilers running: ${raw.builders} before, ${raw.buildersAfter} after`);
  writeFileSync(join(OUT, `${NAME}.json`), JSON.stringify({ rows, raw }, null, 1));
  children.forEach((c) => c.kill("SIGTERM"));
  process.exit(0);
}

const mock = spawn("node", [join(HERE, "../mock-provider.mjs"), "--port", String(MOCK)], { stdio: "ignore" }); children.add(mock);
if (opt("fresh") !== undefined || argv.includes("--fresh")) rmSync(DATA, { recursive: true, force: true });
if (!existsSync(DB) || sql("select count(*) from chats where id like 'pc-%'").trim() === "0") { console.log(`seeding ${PROFILE}…`); await seed(); }
if (LONG || MOVE) seedBusy();
if (MOVE) seedMoves();

// What the last run's streamed answers added, so every run times the same chats.
sql("PRAGMA trusted_schema=ON; DELETE FROM messages WHERE chat_id LIKE 'pc-%' AND id NOT LIKE 'pm-%';");

sql(`DELETE FROM settings WHERE key='theme'; INSERT INTO settings(key,value) VALUES('theme','${JSON.stringify(GLASS ? { glassEnabled: true, backdrop: "dusk" } : {})}');`);

/** Compilers at work: a number taken beside one is not worth quoting. */
const builders = () => { try { return execFileSync("pgrep", ["-f", "bin/rustc |bin/cargo |vite(\\.js)? build"]).toString().trim().split("\n").length; } catch { return 0; } };
const raw = { label: LABEL, seed: SEED, load: loadavg(), builders: builders(), at: new Date().toISOString(), screen: SCREEN, cpu: CPU, panes: PANES, startup: [], use: [] };
/** Much ink changed at once (lift.ts), p95 of a frame and the longest stop on letting go, in ms: about twice what was measured after
 *  (docs/PERFORMANCE.md, Boards), and well under what it was before. Full speed is held to the 4K screen, slowed to the Surface's. */
const BOARD_BUDGET = { fast: { "resize everything": [10, 50], "turn everything": [8, 45], "move everything in view": [6, 35] }, slow: { "resize everything": [20, 100], "turn everything": [18, 80], "move everything in view": [18, 80] } };
/** An agent's change and a picture for one, on a full board: the longest frame while an agent adds things as you draw, and how long
 *  a picture takes to come back, in ms. Measured after: 280 and 400 at 4K full speed, 29 and 380 on the Surface slowed 3x (docs/PERFORMANCE.md, Boards); before, 730 to 1,020 and 690 to 880. */
const BOARD_MOST = { fast: { "an agent adds things while you draw": ["worst", 400], "a picture of it": ["first", 550] }, slow: { "an agent adds things while you draw": ["worst", 400], "a picture of it": ["first", 700] } };
const budgetOf = (board, step) => (argv.includes("--no-budget") || !/^(full|huge|busy|crowded)$/.test(board) ? null : BOARD_BUDGET[CPU > 1 ? "slow" : "fast"][step]);
const mostOf = (board, step) => (argv.includes("--no-budget") || !/^(huge|crowded)$/.test(board) ? null : BOARD_MOST[CPU > 1 ? "slow" : "fast"][step]);
if (BOARD.length) {
  sql("UPDATE settings SET value=json_set(value,'$.openIn','browser') WHERE key='app_settings';");
  sql(seedBoards(BOARD, USE, "data:image/png;base64," + readFileSync(join(HERE, "../../src-tauri/icons/128x128@2x.png")).toString("base64")));
  raw.board = {};
  for (const name of BOARD) {
    const rounds = [];
    for (let i = 1; i <= USE; i++) { // a fresh copy, app and browser each round
      const { a, b, origin } = await openPage(CANVASES);
      raw.gpu = await b.gpu();
      await b.cdp("Page.navigate", { url: origin + "/" }); await sleep(4000);
      rounds.push(...await playBoard(b, { id: `bb-${name}-${i}`, api, screen: SCREEN, prof: opt("prof"), only: opt("only"), soak: +opt("soak", 0) }));
      writeFileSync(join(OUT, `${NAME}-${name}.png`), await b.shot());
      await b.close(); await a.stop();
    }
    console.log(`\n${LABEL}, board "${name}", ${SCREEN}, CPU slowed ${CPU}x, pixels by ${raw.gpu}, load ${loadavg()[0].toFixed(1)}\n${"ms".padEnd(36)} ${["frames", "median", "p95", "worst", ">4.17", ">8.33", "ink med", "ink p95", "first", "grab", "drop", "sharp"].map((h) => h.padStart(8)).join("")}`);
    raw.board[name] = [...new Set(rounds.filter((r) => r.k === "board").map((r) => r.name))].map((n) => {
      const s = rounds.filter((r) => r.name === n), f = s.flatMap((r) => r.frames), ink = s.flatMap((r) => r.ink), first = s.map((r) => r.first).filter((x) => x), over = (ms) => Math.round((1000 * f.filter((x) => x > ms).length) / (f.length || 1)) / 10;
      const r = { name: n, frames: f.length, median: pct(f, 50), p95: pct(f, 95), worst: f.length ? Math.max(...f) : NaN, over4: over(1000 / 240), over8: over(1000 / 120), ink: pct(ink, 50), ink95: pct(ink, 95), first: pct(first, 50), ...Object.fromEntries(["grab", "drop", "sharp"].map((k) => [k, Math.max(...s.map((r) => r[k] ?? NaN))])) };
      console.log(n.padEnd(36) + " " + Object.values(r).slice(1).map((v, k) => (Number.isNaN(v) ? "-" : k === 4 || k === 5 ? v + "%" : k ? v.toFixed(1) : String(v)).padStart(8)).join(""));
      return r;
    });
    for (const r of raw.board[name]) { const m = mostOf(name, r.name); if (m && r[m[0]] > m[1]) { console.log(`OVER BUDGET  ${name}, ${r.name}: ${m[0]} ${r[m[0]].toFixed(1)} ms, at most ${m[1]}`); process.exitCode = 1; } }
    for (const r of raw.board[name]) { const most = budgetOf(name, r.name); if (most) for (const [what, n, limit] of [["p95", r.p95, most[0]], ["drop", r.drop, most[1]]]) if (n > limit) { console.log(`OVER BUDGET  ${name}, ${r.name}: ${what} ${n.toFixed(1)} ms, at most ${limit}`); process.exitCode = 1; } }
    for (const m of rounds.filter((r) => r.k === "memory")) console.log(`memory ${m.name}: ${Math.round(m.heap)} MB of the page's own, ${Math.round(m.canvas)} MB of pictures`);
    raw.use.push(rounds);
  }
  finish();
}
if (SCREEN) {
  sql("UPDATE settings SET value=json_set(value,'$.openIn','browser') WHERE key='app_settings';");
  const scr = SCREENS[SCREEN];
  console.log(`${NAME}, ${scr.width}x${scr.height} at ${scr.scale}x, CPU slowed ${CPU}x, ${scr.budget.toFixed(2)} ms a frame, load ${loadavg()[0].toFixed(1)}`);
  const r = await surface({ ...CFG, budget: scr.budget, what: "use" });
  raw.startup = r.starts; raw.use = r.uses;
  for (const m of ["fcp", "shell", "shell seen", "sidebar", "sidebar seen", "type", "type seen", "chat", "chat seen"]) row(`page: ${m}`, r.starts.map((s) => s?.at[m]).filter(Number.isFinite));
  row("page: main thread busy", r.starts.map((s) => s?.long.reduce((n, [, d]) => n + d, 0)).filter(Number.isFinite));
  const sl = r.starts.map((s) => s?.loafs ?? []);
  row("page: frames over 50 ms", sl.map((l) => l.length)); row("page: longest frame", sl.map((l) => Math.max(0, ...l.map(([, d]) => d))));
  console.log("start-up's frames over 50 ms, last launch: " + JSON.stringify(sl.at(-1)));
  raw.startWhere = breakdown(r.startTrace); console.log("start, ms by kind: " + JSON.stringify(raw.startWhere));
  if (PROFILE_JS && r.startTrace) { const f = openSync(join(OUT, `${NAME}-start-trace.jsonl`), "w"); r.startTrace.forEach((e) => writeSync(f, JSON.stringify(e) + "\n")); }
  report(r.uses.flat());
  if (r.useTrace) {
    raw.useWhere = {}; raw.frameWork = {};
    if (PROFILE_JS) { const f = openSync(join(OUT, `${NAME}-trace.jsonl`), "w"); r.useTrace.forEach((e) => writeSync(f, JSON.stringify(e) + "\n")); } // too long for one string
    const marks = r.useTrace.filter((e) => e.cat?.includes("blink.user_timing") && e.name.startsWith("mz:"));
    for (const n of new Set(marks.filter((m) => m.name.endsWith(":start")).map((m) => m.name.slice(3, -6)))) {
      const s = marks.filter((m) => m.name === `mz:${n}:start`).at(-1), e = marks.filter((m) => m.name === `mz:${n}:end`).at(-1);
      if (s && e && e.ts > s.ts) { raw.useWhere[n] = breakdown(r.useTrace, s.ts, e.ts); raw.frameWork[n] = perFrame(r.useTrace, s.ts, e.ts); }
    }
    console.log("ms by kind, whole step:"); for (const [n, w] of Object.entries(raw.useWhere)) console.log(`  ${n}: ${JSON.stringify(w)}`);
    console.log("ms per frame [median, p95]:"); for (const [n, w] of Object.entries(raw.frameWork)) if (w.frames > 5) console.log(`  ${n}: ${JSON.stringify(w)}`);
  }
  finish();
}

// The last screen: the chat the next launch opens on. The window keeps its layout in its own storage.
sql("UPDATE settings SET value=json_set(value,'$.openIn','window') WHERE key='app_settings';");
sql(`INSERT INTO settings(key,value) VALUES('theme',json_object('startupAnimation',${q(opt("anim", "none"))})) ON CONFLICT(key) DO UPDATE SET value=json_set(value,'$.startupAnimation',${q(opt("anim", "none"))});`);
{
  const a = launch(null); await apiUp(); await sleep(2500);
  await api("/layout/show", "POST", { tab: BIG ? "chat:pc-big" : `chat:pc-${CHATS - 1}`, show: "tab" });
  await sleep(3000); await a.stop();
}
await run({ ...CFG, what: "startup" });
console.log(`${LABEL} (${SEED}), load ${loadavg()[0].toFixed(1)}`);
for (let i = 0; i < RUNS; i++) raw.startup.push(await run({ ...CFG, what: "startup" }));
const col = (f) => raw.startup.map(f).filter(Number.isFinite);
for (const m of ["main", "setup", "state", "opened", "shown", "setup done"]) row(`start: rust ${m}`, col((g) => g.find((o) => o.k === "rust" && o.name === m)?.at));
row("start: page created", col((g) => g.find((o) => o.k === "startup")?.page));
for (const m of ["fcp", "shell", "shell seen", "sidebar", "sidebar seen", "type", "type seen", "chat", "chat seen"]) row(`start: ${m}`, col((g) => g.find((o) => o.k === "startup")?.at[m]));

for (let i = 0; i < USE; i++) raw.use.push(await run({ ...CFG, what: "use" }, async (a, before) => {
  const parts = webkit().filter((p) => p && !before.has(p)).map(footprint), app = footprint(String(a.p.pid));
  return { k: "memory", app, web: parts, total: app + parts.reduce((x, y) => x + y, 0) };
}));
report(raw.use.flat());
finish();

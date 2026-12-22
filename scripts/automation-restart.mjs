#!/usr/bin/env node
// Do automations survive the app being killed? (docs/TRIGGERS.md, "If MultiZone closes")
//
//   node scripts/automation-restart.mjs <repo or binary> [--kills 60] [--seed 1] [--profile restart] [--port 8851]
//
// Needs the harness (`mzh`) and, for mail and GitHub, the test binary: it serves the fakes. Nothing real is reached.
// It runs automations with every setting on, against a small mock of its own, and ends the app (kill -9, or a plain
// quit) at chosen moments: a request under way, an answer streaming, a command half done, between steps, waiting to
// retry, an approval open, a file just landed, right after the last start. Meanwhile files land (one of them written
// slowly), mail and issues arrive. Every command writes a token to a ledger before and after its work, so "ran
// twice" and "lost" are counts. It only ever signals the pids it started.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir } from "node:os";

const argv = process.argv.slice(2);
const opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const TARGET = argv[0], KILLS = +opt("kills", 60), PORT = +opt("port", 8851), NAME = opt("profile", "restart");
let seed = +opt("seed", 1);
const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
if (!/^[a-z0-9]{2,20}$/.test(NAME) || ["main", "perf"].includes(NAME)) throw new Error("a throwaway profile name, please");

const H = `${homedir()}/.claude/skills/multizone-harness/`, INST = `${H}instances/${NAME}/`;
const DATA = `${homedir()}/Library/Application Support/com.multizone.desktop/profiles/${NAME}/`;
const W = `/private/tmp/mz-restart-${NAME}/`, LEDGER = W + "ledger", INBOX = W + "inbox/";
rmSync(W, { recursive: true, force: true });
for (const d of [W, INBOX, W + "project", W + "bin"]) mkdirSync(d, { recursive: true });
writeFileSync(LEDGER, "");
writeFileSync(W + "bin/tailscale", "#!/bin/sh\nexit 1\n", { mode: 0o755 });
const T0 = Date.now();
const log = (...a) => { const s = `${((Date.now() - T0) / 60000).toFixed(1).padStart(6)}m ${a.join(" ")}`; console.log(s); appendFileSync(W + "log.txt", s + "\n"); };
const problems = [];
const bad = (what, x = "") => { problems.push(`${what}: ${x}`); log("PROBLEM", what, x); };
const ledger = () => { const c = {}; for (const l of readFileSync(LEDGER, "utf8").split("\n")) if (l) c[l] = (c[l] ?? 0) + 1; return c; };

// ── The model ───────────────────────────────────────────────────────────────
const effect = (t, secs = 0.8) => ({ bash: `echo ${t} >> ${LEDGER}; sleep ${secs}; echo ${t}-end >> ${LEDGER}` });
const refused = new Set();
/** What the model does for `play=<key>`: one entry a round. */
function script(key) {
  const [what, t] = key.split(/-(.*)/);
  if (what === "one") return [effect(`${t}-a`), effect(`${t}-b`), { text: `one ${t} ` + "word ".repeat(12), pace: 40 }];
  // The first try of every other second step is refused by the provider, so that it retries.
  if (what === "two") return [{ refuse: +t.slice(1) % 2 === 0 && !refused.has(t) && refused.add(t) }, effect(`${t}-c`), { text: `two ${t}` }].filter((s) => s.refuse !== false);
  if (what === "last") return [effect(`${t}-d`), { text: `last ${t}` }];
  if (what === "file") return [{ bash: `echo ${t}-x >> ${LEDGER}; tail -n 1 ${INBOX}${t}.txt >> ${LEDGER}; sleep 0.3; echo ${t}-x-end >> ${LEDGER}` }, { text: `filed ${t}` }];
  return [effect(`${t}-x`, 0.3), { text: `done ${t}` }];
}
let open = 0, most = 0, requests = 0, streaming = 0;
createServer((req, res) => {
  const chunks = [];
  req.on("data", (c) => chunks.push(c)).on("end", async () => {
    if (!req.url.includes("chat/completions")) return res.setHeader("content-type", "application/json").end('{"data":[{"id":"mock"}]}');
    const b = JSON.parse(Buffer.concat(chunks)), said = (m) => (typeof m.content === "string" ? m.content : (m.content ?? []).map((p) => p.text ?? "").join("\n"));
    const at = b.messages.findLastIndex((m) => m.role === "user" && /^play=/m.test(said(m)));
    const steps = at >= 0 && b.tools?.length ? script(said(b.messages[at]).match(/^play=([\w-]+)/m)[1]) : [{ text: "Title" }];
    const round = b.messages.slice(at + 1).filter((m) => m.role === "assistant").length;
    const step = steps[Math.min(round, steps.length - 1)];
    requests++;
    open++;
    most = Math.max(most, open);
    let gone = false;
    // Answered in full counts as over: the app's next request can be here before this one's socket says "close".
    const over = () => { if (!gone) open--; gone = true; };
    res.on("close", over);
    await sleep(250 + (requests % 5) * 120);
    if (gone) return;
    if (step.refuse) return res.writeHead(403, { "content-type": "application/json" }).end('{"error":{"message":"mock: refused this once"}}');
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = (delta, finish = null, more = {}) => res.write(`data: ${JSON.stringify({ id: "m", object: "chat.completion.chunk", choices: [{ index: 0, delta, finish_reason: finish }], ...more })}\n\n`);
    if (step.bash) send({ role: "assistant", tool_calls: [{ index: 0, id: `call_${requests}`, type: "function", function: { name: "bash", arguments: JSON.stringify({ command: step.bash }) } }] });
    else {
      streaming++;
      for (const w of step.text.split(" ")) { send({ content: w + " " }); if (step.pace) await sleep(step.pace); }
      streaming--;
    }
    send({}, step.bash ? "tool_calls" : "stop", { usage: { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15, cost: 0.001 } });
    over();
    res.end("data: [DONE]\n\n");
  });
}).listen(PORT, "127.0.0.1");

// ── The app and the fakes ───────────────────────────────────────────────────
// The newest test binary, wherever this cargo puts it.
const target = `${existsSync(TARGET + "/src-tauri") ? TARGET : new URL("..", import.meta.url).pathname}/src-tauri/target/debug/`;
const fakesBin = opt("fakes", "") || execFileSync("sh", ["-c", `find "${target}deps" "${target}build/multizone" -type f -perm +111 -name 'multizone_lib-*' ! -name '*.*' 2>/dev/null | xargs ls -t | head -1`], { encoding: "utf8" }).trim();
const fakes = spawn(fakesBin, ["serve_fakes_for_a_live_check", "--ignored"], { stdio: "ignore", env: { ...process.env, FAKE_IMAP_PORT: PORT + 1, FAKE_GOOGLE_PORT: PORT + 2, FAKE_GITHUB_PORT: PORT + 3, FAKE_MINUTES: "240" } });
const fake = (what, body) => fetch(`http://127.0.0.1:${what === "issue" ? PORT + 3 : PORT + 2}/fake/${what}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
const ENV = { ...process.env, MULTIZONE_SECRETS: "db", MULTIZONE_TAILSCALE: W + "bin/tailscale", MULTIZONE_GITHUB_BASE: `http://127.0.0.1:${PORT + 3}`, MULTIZONE_GOOGLE_BASE: `http://127.0.0.1:${PORT + 2}` };
let env = null, pid = 0, up = false;
function start(fresh) {
  rmSync(INST + "pid", { force: true });
  execFileSync(H + "bin/mzh", [fresh ? "fresh" : "start", NAME, TARGET], { env: ENV, encoding: "utf8", timeout: 120000 });
  env = JSON.parse(readFileSync(INST + "env.json", "utf8"));
  pid = +readFileSync(INST + "pid", "utf8");
  up = true;
}
async function api(path, method = "GET", body, raw) {
  if (!up) return null;
  try {
    const r = await fetch(env.api + (raw ? "" : "/api") + path, { method, headers: { Authorization: "Bearer " + env.token, "Content-Type": "application/json" }, body: body && JSON.stringify(body), signal: AbortSignal.timeout(20000) });
    const t = await r.text();
    if (!r.ok) { log(`  ${method} ${path.slice(0, 60)} → ${r.status} ${t.slice(0, 200)}`); return null; }
    return t ? JSON.parse(t) : {};
  } catch { return null; }
}
const sql = (q, write) => { const r = spawnSync("sqlite3", [...(write ? [] : ["-readonly"]), "-cmd", ".timeout 4000", "-json", DATA + "multizone.db", q], { encoding: "utf8" }); if (r.status) log("sql", r.stderr.slice(0, 200)); return r.stdout.trim() ? JSON.parse(r.stdout) : []; };

const T = {};
async function setup() {
  const must = async (...a) => (await api(...a)) ?? (() => { throw new Error("setup: " + a[0]); })();
  // The window of a new profile writes its first settings a moment after the start, the default folder (~/Downloads) among them.
  await sleep(4000);
  await must("/settings/app_settings", "PATCH", { defaultDirectory: W + "project", autoApproveLevel: "all" });
  await sleep(1500);
  if (JSON.parse((await must("/settings/app_settings")).value).defaultDirectory !== W + "project") throw new Error("setup: the default folder is not the scratch one");
  const p = await must("/providers", "POST", { name: "Mock", baseUrl: `http://127.0.0.1:${PORT}/v1`, apiKey: null, defaultModel: "mock", createdAt: 0, maxParallel: 2 });
  const zone = async (name, extra = {}) => (await must("/zones", "POST", { name, providerId: p.id, model: "mock", toolsEnabled: JSON.stringify(["file_system", "shell_exec"]), toolConfig: "{}", ...extra })).id;
  const work = await zone("Worker"), asks = await zone("Asks", { approvals: JSON.stringify({ categories: { shell: false } }) });
  const auto = async (key, kind, config, prompt, more = {}) => (T[key] = await must("/triggers", "POST", { name: key, kind, zoneId: work, config, prompt: `Go.\nplay=${prompt}`, maxPerHour: 100000, carryOn: true, catchUp: 5, ...more }));
  await auto("chain", "webhook", {}, "one-{{json.token}}", { retries: 2, backoffSeconds: 2, steps: [{ type: "run", prompt: "Next.\nplay=two-{{json.token}}" }, { type: "approval", message: "Carry on with {{json.token}}?" }, { type: "run", prompt: "Last.\nplay=last-{{json.token}}" }] });
  await auto("asks", "webhook", {}, "ask-{{json.token}}", { zoneId: asks });
  await auto("files", "folder", { path: INBOX, globs: ["*.txt"], events: ["created"], debounceMs: 400 }, "file-{{name}}");
  await auto("mail", "imap", { host: "127.0.0.1", port: PORT + 1, tls: false, username: "me@example.com", pollMinutes: 1 }, "mail-{{subject}}", { password: "secret" });
  await auto("issues", "github", { repo: "o/r", event: "issue", pollMinutes: 1 }, "issue-{{title}}", { password: "ghtoken" });
  await auto("clock", "schedule", { repeat: "interval", intervalMinutes: 1 }, "clock-K{{scheduledFor}}");
}

// ── Work, and the person ────────────────────────────────────────────────────
let n = 0;
const taken = new Map(); // token → { kind, sure }
const again = {}, allowed = new Set(), answers = { again: 0, without: 0, on: 0, approve: 0, allow: 0 };
async function hook(key) {
  const t = `${key === "chain" ? "T" : "Q"}${++n}`;
  if (await api(T[key].hookPath, "POST", { token: t }, true)) taken.set(t, { kind: key });
}
function file() { const t = `F${++n}`; writeFileSync(`${INBOX}${t}.txt`, `${t}-whole\n`); taken.set(t, { kind: "files" }); return t; }
/** Written over four seconds: whoever reads it early finds no last line. */
async function slowFile() {
  const t = `F${++n}`; taken.set(t, { kind: "files" });
  for (let i = 0; i < 14; i++) { appendFileSync(`${INBOX}${t}.txt`, `${t}-part${i}\n`); await sleep(300); }
  appendFileSync(`${INBOX}${t}.txt`, `${t}-whole\n`);
}
async function mail() { const t = `M${++n}`; if ((await fake("mail", { from: "A <a@example.com>", subject: t, body: "x" })).ok) taken.set(t, { kind: "mail" }); }
async function issue() { const t = `I${++n}`; if ((await fake("issue", { title: t, body: "x" })).ok) taken.set(t, { kind: "issues" }); }

/** Answers what waits, truthfully: it looks whether the command had finished. */
async function person(all) {
  for (const r of (await api("/trigger-runs?status=waiting&limit=200")) ?? []) {
    const last = r.steps.at(-1);
    if (!all && rnd() < 0.5) continue;
    if (last.status !== "cut_off") {
      const t = r.event.json.token;
      if (ledger()[`${t}-d`]) bad("a step ran before its approval", t);
      if (await api(`/trigger-runs/${r.id}/answer`, "POST", { approve: true })) answers.approve++;
      continue;
    }
    const t = r.waitingFor.match(/echo (\w+-\w) /)?.[1];
    const redo = last.canRepeat && t && !ledger()[t + "-end"];
    if (await api(`/trigger-runs/${r.id}/answer`, "POST", { approve: true, again: !!redo })) {
      answers[!last.canRepeat ? "on" : redo ? "again" : "without"]++;
      if (redo) again[t] = (again[t] ?? 0) + 1;
    }
  }
  for (const a of (await api("/approvals")) ?? []) {
    const t = JSON.stringify(a).match(/echo (Q\d+-x) /)?.[1], chat = a.chatId ?? a.chat_id;
    if (!t || (!all && rnd() < 0.5)) continue;
    if (ledger()[t] && !allowed.has(t)) bad("a command ran before it was allowed", t);
    allowed.add(t);
    if (await api(`/chats/${chat}/approval`, "POST", { approved: true })) answers.allow++;
  }
}

// ── The moments ─────────────────────────────────────────────────────────────
const halfDone = () => { const l = ledger(); return Object.keys(l).some((t) => /^[TFMI]\d+-\w$/.test(t) && l[t] > (l[t + "-end"] ?? 0) && fresh(t)); };
const seenAt = {}; const fresh = (t) => { const k = `${t}×${ledger()[t]}`; seenAt[k] ??= Date.now(); return Date.now() - seenAt[k] < 600; };
let lastStep = 1e9;
const MOMENTS = {
  request: () => open > 0 && streaming === 0,
  streaming: () => streaming > 0,
  command: halfDone,
  between: () => { const at = sql("SELECT SUM(step) s FROM trigger_runs")[0].s, moved = at > lastStep; lastStep = at; return moved; },
  retry: () => sql("SELECT 1 x FROM trigger_runs WHERE status='running' AND steps_log LIKE '%\"retrying\"%'").length > 0,
  approval: () => sql("SELECT 1 x FROM trigger_runs WHERE status='waiting'").length > 0,
  asking: async () => JSON.stringify((await api("/approvals")) ?? []).includes("echo Q"),
  landed: async () => { file(); await sleep(rnd() * 900); return true; },
  poll: async () => { await mail(); await issue(); sql("UPDATE triggers SET state = json_set(state, '$.nextPollAt', 0) WHERE kind IN ('imap','github')", true); const was = open; for (let i = 0; i < 400 && open <= was; i++) await sleep(50); await sleep(rnd() * 600); return true; },
  restart: async () => true, // twice in a row: the start that picks up is cut off too
  random: async () => { await sleep(rnd() * 3000); return true; },
};
const kills = {};
let quits = 0;
async function end(kind) {
  const until = Date.now() + 25000;
  while (!(await MOMENTS[kind]())) { if (Date.now() > until) { log("no", kind, "moment came"); return false; } await sleep(25); }
  const gently = rnd() < 0.2;
  up = false;
  process.kill(pid, gently ? "SIGTERM" : "SIGKILL");
  quits += gently;
  for (let i = 0; i < 400; i++) { try { process.kill(pid, 0); await sleep(25); } catch { break; } }
  try { process.kill(pid, 0); bad("a quit took more than ten seconds", pid); process.kill(pid, "SIGKILL"); await sleep(300); } catch { /* gone */ }
  kills[kind] = (kills[kind] ?? 0) + 1;
  return true;
}

start(true);
await setup();
await sleep(3000);
// The first look at the mailbox and the repository only notes what is there.
sql("UPDATE triggers SET state = json_set(state, '$.nextPollAt', 0) WHERE kind IN ('imap','github')", true);
await sleep(25000);
log("up;", Object.keys(T).length, "automations");
const kinds = Object.keys(MOMENTS);
for (let i = 0; i < KILLS; i++) {
  const kind = kinds[i % kinds.length];
  await hook("chain");
  if (rnd() < 0.6) await hook("chain");
  if (kind === "asking" || rnd() < 0.3) await hook("asks");
  if (kind === "command" || rnd() < 0.3) await hook("chain");
  if (!(await end(kind))) { await person(true); continue; }
  // While it is closed.
  const down = [];
  for (let k = Math.floor(rnd() * 3); k > 0; k--) down.push(file());
  if (rnd() < 0.5) await mail();
  if (rnd() < 0.5) await issue();
  if (rnd() < 0.3) sql("UPDATE triggers SET state = json_set(state, '$.lastPollAt', json_extract(state, '$.lastPollAt') - 3600000, '$.nextPollAt', 0) WHERE kind IN ('imap','github') AND json_extract(state, '$.lastPollAt') IS NOT NULL", true);
  const slow = rnd() < 0.4 ? slowFile() : null;
  await sleep(rnd() * 1500);
  start(false);
  if (kind === "restart") { await sleep(rnd() * 2500); up = false; process.kill(pid, "SIGKILL"); await sleep(400); kills[kind]++; start(false); }
  await sleep(1000 + rnd() * 3000);
  await person();
  await slow;
  if (i % 10 === 9) log(`${i + 1} ends; runs`, JSON.stringify(sql("SELECT status, COUNT(*) n FROM trigger_runs GROUP BY status").map((r) => `${r.status} ${r.n}`)), "problems", problems.length);
}

// ── A long absence: more than it catches up on ──────────────────────────────
log("letting it finish");
async function settle() {
  for (let quiet = 0, i = 0; quiet < 4 && i < 120; i++) {
    await sleep(2500);
    await person(true);
    quiet = sql("SELECT 1 x FROM trigger_runs WHERE status IN ('running','waiting')").length ? 0 : quiet + 1;
  }
}
await settle();
process.kill(pid, "SIGKILL"); up = false;
await sleep(22000); // what lands within 20 s of a close counts as landed while it was up, all of it
const flood = []; for (let i = 0; i < 12; i++) { flood.push(file()); await sleep(30); }
for (let i = 0; i < 8; i++) await mail();
sql("UPDATE triggers SET state = json_set(state, '$.lastPollAt', json_extract(state, '$.lastPollAt') - 3600000, '$.nextPollAt', 0) WHERE kind = 'imap'", true);
const before = sql("SELECT COUNT(*) n FROM trigger_runs WHERE status != 'skipped' AND trigger_id = '" + T.files.id + "'")[0].n;
start(false);
await sleep(30000);
await settle();
const after = sql("SELECT COUNT(*) n FROM trigger_runs WHERE status != 'skipped' AND trigger_id = '" + T.files.id + "'")[0].n;
if (after - before !== 5) bad("catching up on 12 files ran", after - before);
// Nothing new happened: one more start must run nothing but the clock.
await sleep(2000); process.kill(pid, "SIGKILL"); up = false; await sleep(500);
const quiet = sql("SELECT COUNT(*) n FROM trigger_runs WHERE trigger_id != '" + T.clock.id + "'")[0].n;
start(false); await sleep(30000); await settle();
const still = sql("SELECT COUNT(*) n FROM trigger_runs WHERE trigger_id != '" + T.clock.id + "'")[0].n;
if (still !== quiet) bad("a start with nothing new made runs", still - quiet);

// ── The count ───────────────────────────────────────────────────────────────
const l = ledger(), runs = sql("SELECT r.*, t.name FROM trigger_runs r JOIN triggers t ON t.id = r.trigger_id");
let lost = 0, twice = 0, effects = 0, listed = 0;
for (const [t, w] of taken) {
  const mine = runs.filter((r) => r.name === w.kind && r.status !== "skipped" && new RegExp(`\\b${t}\\b`).test(r.event));
  const said = runs.some((r) => r.status === "skipped" && r.name === w.kind && new RegExp(`\\b${t}\\b`).test(r.event + r.error));
  if (mine.length > 1) { twice++; bad("one event, more than one run", `${t} ×${mine.length}`); }
  if (!mine.length) { if (said) listed++; else { lost++; bad("an event without a trace", `${t} (${w.kind})`); } continue; }
  if (mine[0].status !== "done") { bad("a run that did not finish", `${t} ${mine[0].status} ${mine[0].error}`); continue; }
  for (const e of w.kind === "chain" ? ["a", "b", "c", "d"] : ["x"]) {
    const k = `${t}-${e}`; effects++;
    if (!l[k + "-end"]) { lost++; bad("a command that never finished", k); }
    if ((l[k] ?? 0) > 1 + (again[k] ?? 0) || l[k + "-end"] > 1) { twice++; bad("a command ran twice unasked", `${k} ×${l[k]}, finished ×${l[k + "-end"]}, asked to repeat ${again[k] ?? 0}`); }
  }
  if (w.kind === "files" && !l[`${t}-whole`]) bad("a file was read before it was whole", t);
}
const clocks = runs.filter((r) => r.name === "clock"), dues = clocks.map((r) => JSON.parse(r.event).scheduledFor);
if (new Set(dues).size !== dues.length) bad("a scheduled time ran twice", dues.length - new Set(dues).size);
for (const t of Object.keys(l).filter((k) => /^K\d+-x$/.test(k))) if (l[t] > 1 + (again[t] ?? 0)) bad("a scheduled run's command ran twice", t);
if (most > 2) bad("more requests at once than the provider allows", most);
const report = { ends: Object.values(kills).reduce((a, b) => a + b, 0), ofThemQuits: quits, kills, events: taken.size, runs: runs.length, effects, lost, twice, listedAsSkipped: listed, answers, clockRuns: clocks.length, missedMerged: clocks.reduce((a, r) => a + (JSON.parse(r.event).missed ?? 0), 0), requestsAtOnce: most, requests, carriedOn: runs.filter((r) => r.steps_log.includes('"carried":') && /"carried":[1-9]/.test(r.steps_log)).length, floodRan: after - before, problems };
writeFileSync(W + "report.json", JSON.stringify(report, null, 1));
console.log(JSON.stringify(report, null, 1));
process.kill(pid, "SIGKILL"); fakes.kill("SIGKILL");
rmSync(INST + "pid", { force: true });
process.exit(problems.length ? 1 : 0);

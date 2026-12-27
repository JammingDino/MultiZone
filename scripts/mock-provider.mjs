#!/usr/bin/env node
// An OpenAI-compatible provider that streams a sequence you can check.
//
// Add it in Settings → Providers as an ordinary provider with base URL
// `http://127.0.0.1:8799/v1` and no key. Every completion streams numbered
// tokens (`0001 0002 …`), so the stored message can be diffed against what was
// sent — see token-sequence.mjs. Nothing here needs a key, a real provider, or
// the network, which is what lets the streaming scenarios run on any machine.
//
//   node scripts/mock-provider.mjs [--port 8799] [--tokens 2000] [--delay 2]
//   MOCK_DUMP=requests.jsonl appends every request body, one per line
//   MOCK_AUTH=auth.log appends each completion's Authorization header, one per line (a guest's own key, live sharing)
//   MOCK_EMBED_DIMS=128 embeds with 128 dimensions instead of 256
//   MOCK_EMBED_DELAY=5000 holds each embeddings reply that long
//   MOCK_VISION='[{"label":"Voltage","value":12.31,"unit":"V"}, …]' what the notebook's photo
//                  reader answers, one per photo in turn (cycling); the default is three Voltage readings
//   MOCK_SPEAKERS="Ann,Bob,Cy" the transcriber labels speakers: segment i of an upload gets name i % n (the
//                  names as a segment's `speaker`), as a provider that tells speakers apart does. Unset: no labels
//   MOCK_REASONING=1 lists the model with OpenRouter's supported_parameters
//                  ("reasoning"), plus a "mock-plain" model without it
//
// Per-request overrides ride in the prompt, so scenarios can be driven from the
// app's own composer without restarting the server:
//
//   tokens=50000   how many tokens to stream
//   delay=0        milliseconds between tokens. Values under ~15 cannot be
//                  honoured on Windows (setTimeout floor) and cost far more
//                  wall-clock than they ask for — use `pause` for a stall.
//   pause=250      a one-off stall (ms) halfway through, for buffer behaviour
//   fail=8000      abort the connection after this token, for recovery paths
//   tool=1         emit a tool call before the text, for the pending-args path
//   mix=<n>        stream a synthetic answer (prose/code/table/diagram) seeded
//                  by n, for the performance seeder rather than the drop check
//   maths=1        with mix and delay: formulas between the parts
//   script=[...]   an agentic turn, one step per round: a JSON list, last in
//                  the message, of {"tool": name, "args": {...}} and
//                  {"text": "..."} steps (a step may have both: text, then the
//                  call). The round is the number of assistant messages since
//                  the scripted one, so each tool result moves it on. A last
//                  step with "repeat": true runs forever (a stuck loop); past
//                  the end it answers "script finished". Only requests that
//                  offer tools follow it, so titling and the like answer
//                  normally; once a scripted turn's tools are withdrawn (the
//                  loop guard), it answers "mock: tools withdrawn…". A
//                  {"tools": true} step answers with the tool names offered;
//                  an {"anyway": true} step calls its tool even with none offered.
//                  A step's "rawArgs": "..." is sent as the arguments verbatim
//                  (a malformed call); "delay": ms waits before answering (time
//                  to kill the app mid-turn); "status": 503 answers that HTTP
//                  error (Retry-After: 0) for the step's first "count" requests
//                  (default: every one), then plays the step — an outage.
//                  "message": "..." is that error's text (e.g. a usage limit
//                  that "resets at 5pm", for the auto-resume card).
//                  "pace": ms streams the step's text a word at a time.
//                  "cost": dollars reports that request's cost (usage.cost).
//                  "times": n streams the text n times over, one copy per
//                  delta ("pace" ms apart, default 5): a reply that loops on
//                  itself. Logs how many copies went out before a hang-up.
//                  "also": [{"tool","args"},...] adds more calls to the same round (parallel tool calls).
//                  e.g. script=[{"tool":"read_file","args":{"path":"a.txt"}},{"text":"done"}]
//   A model named gemini-3… or later answers as Google's endpoint does: the first tool call of a step carries a
//                  thought signature, and a request whose current turn has a step without it gets Google's 400.
//   A model named gpt-…-codex or gpt-…-pro is only on /responses, as at OpenAI: chat/completions answers 404 and says so.
//                  There a tool call comes with an encrypted reasoning item, and a request whose current turn has a
//                  call without it, that would be stored, or that sets a temperature gets OpenAI's 400.
//   judge=yes|no   in a trigger's model-judged condition (docs/TRIGGERS.md): the
//                  one-word answer it gets back
//   review={...}   what the app's reviewer (0.24) replies about this message,
//                  one line of JSON put before any script=: a request whose
//                  system prompt is the reviewer's answers with it, else with
//                  {"verdict":"ok","findings":[]}
//
// e.g. sending "tokens=100000 delay=0" streams 100k tokens as fast as the
// socket takes them.

import { createServer } from "node:http";
import { appendFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { deltas, expectedText } from "./token-sequence.mjs";
import { mixedAnswer } from "./seed-content.mjs";

const argv = process.argv.slice(2);
function flag(name, fallback) {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 && argv[i + 1] !== undefined ? Number(argv[i + 1]) : fallback;
}

const PORT = flag("port", 8799);
const DEFAULT_TOKENS = flag("tokens", 2000);
const DEFAULT_DELAY = flag("delay", 2);

const MODEL_ID = "mock-stream";

const textOf = (m) =>
  typeof m?.content === "string" ? m.content : Array.isArray(m?.content) ? m.content.map((p) => p?.text ?? "").join(" ") : "";

/** This round's step of a `script=` turn, or null when the request is not scripted. */
export function scriptStep(body) {
  const offered = Array.isArray(body?.tools) && body.tools.length > 0;
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  for (let i = messages.length - 1; i >= 0; i--) {
    if (messages[i]?.role !== "user") continue;
    const m = textOf(messages[i]).match(/\bscript=(\[[\s\S]*\])/);
    if (!m) continue;
    if (!offered && !messages.slice(i + 1).some((x) => x?.role === "assistant")) return null;
    let steps;
    try { steps = JSON.parse(m[1]); } catch (e) { return { text: `mock: script= is not valid JSON (${e.message})` }; }
    // Tools withdrawn mid-script (the loop guard, a spent research budget) —
    // a {"final": "..."} step is the answer then; otherwise say so briefly.
    if (!offered) {
      // {"anyway": true}: a model that names its tool although this round offered none.
      const now = steps[messages.slice(i + 1).filter((x) => x?.role === "assistant").length];
      if (now?.anyway) return { ...now, round: -1 };
      const fin = steps.find((s) => typeof s?.final === "string");
      return { text: fin ? fin.final : "mock: tools withdrawn, so the script stops here.", round: -1 };
    }
    const round = messages.slice(i + 1).filter((x) => x?.role === "assistant").length;
    const last = steps[steps.length - 1];
    const step = steps[round] ?? (last?.repeat ? last : { text: "script finished" });
    // {"tools": true} reports what this round was offered, so a test can watch tools come and go.
    // It can ride along with a "tool" step, as text before the call.
    if (step.tools) return { ...step, text: `tools: ${body.tools.map((t) => t?.function?.name).sort().join(",")}`, round };
    // Reached with the tools still offered, a final step is simply the answer.
    if (typeof step.final === "string" && !step.text) return { ...step, text: step.final, round };
    return { ...step, round };
  }
  return null;
}

/** The reviewer's reply (0.24), when this request is the app's reviewer. */
export function reviewStep(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  if (!messages.some((m) => m?.role === "system" && textOf(m).includes("You are a code reviewer"))) return null;
  const said = messages.filter((m) => m?.role === "user").map(textOf).join("\n").match(/\breview=(\{.*?\})(?:\s+script=|\s*$)/m);
  return { text: said ? said[1] : '{"verdict":"ok","findings":[]}', round: 0 };
}

/**
 * Everything's background readers (src-tauri/src/brain.rs): a request whose system prompt carries
 * `[brain-extract]` gets a decision for each numbered message saying "decided"/"decision" and a to-do
 * for each saying "todo"/"to-do"/"remember to"; `[brain-ask]` gets an answer citing source [1].
 */
export function brainReply(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  const sys = messages.filter((m) => m?.role === "system").map(textOf).join("\n");
  const user = messages.filter((m) => m?.role === "user").map(textOf).join("\n");
  if (sys.includes("[brain-extract]")) {
    const facts = [];
    for (const m of user.matchAll(/^\[(\d+)\] [^:]+: (.*)$/gm)) {
      const [, n, text] = m;
      if (/\bdecid|\bdecision/i.test(text)) facts.push({ kind: "decision", text: text.trim(), ref: Number(n) });
      if (/\btodo\b|\bto-do\b|remember to/i.test(text)) facts.push({ kind: "todo", text: text.trim(), ref: Number(n) });
    }
    // People: a capitalised word after with/told/asked/and/from/ask/tell; topics: the word after "about the".
    const people = [];
    const topics = [];
    for (const m of user.matchAll(/^\[(\d+)\] [^:]+: (.*)$/gm)) {
      const [, n, text] = m;
      for (const p of text.matchAll(/\b(?:with|told|asked|and|from|ask|tell|call) ([A-Z][a-z]+(?: [A-Z][a-z]+)?)/g)) people.push({ name: p[1], ref: Number(n) });
      for (const t of text.matchAll(/\babout (?:the )?([a-z]{3,})/gi)) topics.push({ name: t[1].toLowerCase(), ref: Number(n) });
    }
    return JSON.stringify({ facts, people, topics });
  }
  if (sys.includes("[brain-ask]")) {
    const first = user.match(/^\[1\] \([^)]*\) (.*)$/m);
    return first ? `From your sources: ${first[1].slice(0, 200)} [1]` : "The sources do not say.";
  }
  return null;
}

/**
 * The meeting notebook's write-up (docs/NOTEBOOK.md), when this request is the notebook's
 * note-taker: decisions are lines that decide or agree, to-dos are lines that say someone
 * will do something (due Friday or tomorrow when the line says so).
 */
export function notebookReply(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  const text = messages.map(textOf).join("\n");
  if (!text.includes("You are the meeting notebook's note-taker")) return null;
  const lines = [...text.matchAll(/^\[(\d+:\d+)\] (.+?): (.+)$/gm)].map((m) => ({ who: m[2], said: m[3] }));
  const day = (add) => { const d = new Date(); d.setDate(d.getDate() + add); return d.toISOString().slice(0, 10); };
  const due = (s) => (/\bfriday\b/i.test(s) ? day((5 - new Date().getDay() + 7) % 7 || 7) : /\btomorrow\b/i.test(s) ? day(1) : null);
  const speakers = [...new Set(lines.map((l) => l.who))];
  const readings = (text.split("\nReadings (")[1] ?? "").split("\n").slice(1).map((l) => l.match(/^\[([^\]]+)\] (.+)$/)).filter(Boolean).map((m) => `${m[2]} at ${m[1]}`);
  return JSON.stringify({
    summary: `A meeting between ${speakers.join(" and ")} (${lines.length} turns). It opened with: "${lines[0]?.said ?? ""}"${readings.length ? ` Readings taken: ${readings.join(", ")}.` : ""}`,
    decisions: lines.filter((l) => /\b(decide|decided|agree|agreed|go with)\b/i.test(l.said)).map((l) => l.said),
    todos: lines.filter((l) => /\b(i will|i'll|will you|can you|please)\b/i.test(l.said)).map((l) => ({ text: l.said, who: l.who, due: due(l.said) })),
  });
}

let visionTurn = 0;
/**
 * The notebook's photo reader (bench mode, docs/NOTEBOOK.md): a request whose system prompt carries
 * `[notebook-vision]` and that sends a picture gets the next scripted reading (MOCK_VISION), as JSON.
 */
export function visionReply(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  if (!messages.some((m) => m?.role === "system" && textOf(m).includes("[notebook-vision]"))) return null;
  const sawImage = messages.some((m) => Array.isArray(m?.content) && m.content.some((p) => p?.type === "image_url" && String(p.image_url?.url ?? "").startsWith("data:image/")));
  if (!sawImage) return JSON.stringify({ value: null });
  let script = [{ label: "Voltage", value: 12.31, unit: "V" }, { label: "Voltage", value: 12.47, unit: "V" }, { label: "Voltage", value: 12.62, unit: "V" }];
  try { if (process.env.MOCK_VISION) script = JSON.parse(process.env.MOCK_VISION); } catch { /* keep the default */ }
  const r = script[visionTurn++ % script.length];
  return typeof r === "string" ? r : JSON.stringify(r);
}

/** Does this model sign its tool calls (Gemini from 3 on)? */
const signs = (model) => /^gemini-(?![12])/.test(model ?? "");
let signed = 0;
/**
 * Why Google would refuse `body`: a step of the current turn whose first call lacks the signature it was given with, or
 * has another's. Its documented stand-in for calls from elsewhere passes. Null when it wouldn't.
 */
export function signatureRefusal(body) {
  if (!signs(body?.model)) return null;
  const messages = body.messages ?? [];
  const turn = messages.slice(messages.findLastIndex((m) => m?.role === "user") + 1);
  for (const [i, m] of turn.entries()) {
    const call = m?.tool_calls?.[0];
    if (!call) continue;
    const sig = call.extra_content?.google?.thought_signature;
    if (!sig) return `Function call \`${call.function?.name}\` in the \`${i + messages.length - turn.length}\` content block is missing a \`thought_signature\`.`;
    if (sig !== "skip_thought_signature_validator" && !sig.startsWith(`sig:${body.model}:${call.function?.name}:`)) return "Thought signature is not valid.";
  }
  return null;
}

/** Is this model only on /responses? */
const responsesOnly = (model) => /^gpt-.*-(codex|pro)\b/.test(model ?? "");

/** A /responses body as the chat/completions one the scripts read; each step keeps its reasoning items in `thought`. */
export function chatShape(body) {
  const messages = body.instructions ? [{ role: "system", content: body.instructions }] : [];
  let step = null;
  for (const item of body.input ?? []) {
    if (item.type === "function_call_output") {
      messages.push({ role: "tool", tool_call_id: item.call_id, content: typeof item.output === "string" ? item.output : item.output.map((p) => ({ ...p, type: "text" })) });
      step = null;
    } else if (item.type === "reasoning" || item.type === "function_call" || item.role === "assistant") {
      if (!step) messages.push((step = { role: "assistant", thought: [] }));
      if (item.type === "reasoning") step.thought.push(item);
      else if (item.type === "function_call") (step.tool_calls ??= []).push({ id: item.call_id, function: { name: item.name, arguments: item.arguments } });
      else step.content = item.content;
    } else {
      messages.push({ role: item.role, content: item.content });
      step = null;
    }
  }
  return { model: body.model, messages, tools: body.tools?.map((t) => ({ type: "function", function: t })), stream: body.stream };
}

/** Why OpenAI would refuse this /responses body, or null. `chat`: its [`chatShape`]. */
export function responsesRefusal(body, chat) {
  if (body.store !== false) return "mock: this conversation would be stored";
  if ("temperature" in body) return "Unsupported parameter: 'temperature' is not supported with this model.";
  const turn = chat.messages.slice(chat.messages.findLastIndex((m) => m.role === "user") + 1);
  for (const m of turn) {
    if (!m.tool_calls) continue;
    const name = m.tool_calls[0].function.name;
    if (!m.thought.some((t) => t.encrypted_content === `enc:${body.model}:${name}`)) return `Item '${m.tool_calls[0].id}' of type 'function_call' was provided without its required 'reasoning' item.`;
  }
  return null;
}

/** One scripted step as /responses streams it. */
async function streamResponse(res, step, model) {
  if (step.delay) await sleep(step.delay);
  res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
  const send = (type, more) => res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...more })}\n\n`);
  send("response.created", { response: { status: "in_progress" } });
  const calls = step.tool ? [step, ...(step.also ?? [])] : [];
  if (calls.length) send("response.output_item.done", { item: { id: `rs_${step.round}`, type: "reasoning", summary: [], encrypted_content: `enc:${model}:${step.tool}` } });
  if (step.text) send("response.output_text.delta", { delta: step.text });
  calls.forEach((c, i) => {
    const args = JSON.stringify(c.args ?? {});
    const id = `fc_${step.round}_${i}`;
    send("response.output_item.added", { item: { id, type: "function_call", call_id: `call_mock_${step.round}_${i}`, name: c.tool, arguments: "" } });
    send("response.function_call_arguments.delta", { item_id: id, delta: args });
    send("response.function_call_arguments.done", { item_id: id, arguments: args });
  });
  send("response.completed", { response: { status: "completed", usage: { input_tokens: 100, input_tokens_details: { cached_tokens: 40, cache_write_tokens: 10 }, output_tokens: 20, output_tokens_details: { reasoning_tokens: 5 }, total_tokens: 120 } } });
  res.end();
}

/** Requests already failed per scripted step, for `status` + `count`. */
const failedSoFar = new Map();

/** Whether this request for `step` should get its HTTP error instead (counts it). */
export function stepFails(step, key) {
  if (!step?.status) return false;
  const n = failedSoFar.get(key) ?? 0;
  if (step.count !== undefined && n >= step.count) return false;
  failedSoFar.set(key, n + 1);
  return true;
}

async function streamStep(res, step, key = "", model = "") {
  if (step.delay) await sleep(step.delay);
  if (stepFails(step, key)) {
    res.writeHead(step.status, { "Content-Type": "application/json", "Retry-After": "0" });
    res.end(JSON.stringify({ error: { message: step.message ?? `mock: scripted ${step.status}` } }));
    return;
  }
  res.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache", Connection: "keep-alive" });
  sse(res, chunk({ role: "assistant", content: "" }));
  // "pace": ms streams the text a word at a time, for watching a scripted answer render as it arrives.
  if (step.text && step.times) {
    for (let i = 0; i < step.times; i++) {
      if (res.destroyed) return console.log(`mock: client hung up after ${i} of ${step.times} copies`);
      sse(res, chunk({ content: step.text }));
      await sleep(step.pace ?? 5);
    }
  } else if (step.text && step.pace) for (const w of step.text.split(/(?<=\s)/)) { sse(res, chunk({ content: w })); await sleep(step.pace); }
  else if (step.text) sse(res, chunk({ content: step.text }));
  if (step.tool) {
    // Arguments split across two deltas, as real providers split them.
    const args = step.rawArgs ?? JSON.stringify(step.args ?? {});
    const cut = Math.floor(args.length / 2);
    const id = `call_mock_${step.round}`;
    const signature = signs(model) ? { extra_content: { google: { thought_signature: `sig:${model}:${step.tool}:${++signed}` } } } : {};
    sse(res, chunk({ tool_calls: [{ index: 0, id, type: "function", function: { name: step.tool, arguments: args.slice(0, cut) }, ...signature }] }));
    sse(res, chunk({ tool_calls: [{ index: 0, function: { arguments: args.slice(cut) } }] }));
  }
  // "also": [{tool,args},...] — more calls in the same round, for a model that fans out in one step.
  (step.also ?? []).forEach((a, i) => sse(res, chunk({ tool_calls: [{ index: i + 1, id: `call_mock_${step.round}_${i + 1}`, type: "function", function: { name: a.tool, arguments: JSON.stringify(a.args ?? {}) } }] })));
  sse(res, chunk({}, step.tool ? "tool_calls" : "stop"));
  // "cost": dollars — the request's reported cost (OpenRouter's usage.cost), for spending caps.
  if (typeof step.cost === "number") sse(res, { id: "chatcmpl-mock", object: "chat.completion.chunk", created: Math.floor(Date.now() / 1000), model: MODEL_ID, choices: [], usage: { prompt_tokens: 8, completion_tokens: 20, total_tokens: 28, cost: step.cost } });
  res.write("data: [DONE]\n\n");
  res.end();
}

/** Read `key=value` knobs out of whatever the user last said. */
function optionsFromPrompt(body) {
  const messages = Array.isArray(body?.messages) ? body.messages : [];
  const text = textOf([...messages].reverse().find((m) => m?.role === "user"));
  const num = (name, fallback) => {
    const m = text.match(new RegExp(`\\b${name}\\s*=\\s*(\\d+)`, "i"));
    return m ? Number(m[1]) : fallback;
  };
  return {
    tokens: Math.max(1, num("tokens", DEFAULT_TOKENS)),
    delay: Math.max(0, num("delay", DEFAULT_DELAY)),
    pause: num("pause", 0),
    fail: num("fail", 0),
    tool: num("tool", 0) > 0,
    mix: num("mix", 0),
    maths: num("maths", 0) > 0,
    // `mix=` with an explicit `delay=` streams the answer instead of sending it whole.
    paced: /\bdelay\s*=/i.test(text),
  };
}

/**
 * A synthetic answer of at least `words` words, as one delta per word: for
 * timing the renderer on real markdown (prose, code, tables, diagrams) while it
 * streams. Further seeded answers are appended until it is long enough.
 */
export function pacedMix(seed, words, maths = false) {
  let text = mixedAnswer(seed);
  for (let i = 1; text.split(/\s+/).length < words; i++) text += "\n\n" + (maths && i % 2 ? "So $\\bar x = \\frac{1}{n}\\sum_{i} x_i$ and\n\n$$\\sigma^2 = \\frac{1}{n}\\sum_{i=1}^{n}(x_i - \\bar x)^2$$\n\n" : "") + mixedAnswer(seed + i);
  return text.split(/(?<=\s)/);
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Below this, a setTimeout costs more than it sleeps — see the debt loop. */
const MIN_SLEEP_MS = 15;

function sse(res, payload) {
  return res.write(`data: ${JSON.stringify(payload)}\n\n`);
}

function chunk(delta, finish = null) {
  return {
    id: "chatcmpl-mock",
    object: "chat.completion.chunk",
    created: Math.floor(Date.now() / 1000),
    model: MODEL_ID,
    choices: [{ index: 0, delta, finish_reason: finish }],
  };
}

async function streamCompletion(res, opts) {
  res.writeHead(200, {
    "Content-Type": "text/event-stream",
    "Cache-Control": "no-cache",
    Connection: "keep-alive",
    // Nagle would coalesce the per-token writes into buffer-sized ones, which
    // is the opposite of what this server exists to exercise.
    "X-Accel-Buffering": "no",
  });
  res.socket?.setNoDelay?.(true);

  sse(res, chunk({ role: "assistant", content: "" }));

  if (opts.tool) {
    // One tool call, split across deltas the way a real provider splits them —
    // the pending-argument renderer has its own accumulation path and this is
    // the only way to exercise it without a provider.
    sse(res, chunk({ tool_calls: [{ index: 0, id: "call_mock", type: "function", function: { name: "date_time", arguments: "" } }] }));
    sse(res, chunk({ tool_calls: [{ index: 0, function: { arguments: '{"time' } }] }));
    sse(res, chunk({ tool_calls: [{ index: 0, function: { arguments: 'zone":"UTC"}' } }] }));
    sse(res, chunk({}, "tool_calls"));
    res.write("data: [DONE]\n\n");
    res.end();
    return;
  }

  // The seeder wants a realistic answer rather than a checkable one, so `mix`
  // replaces the sequence with synthetic content and streams it in one go —
  // seeding 2000 messages token by token would take longer than it is worth.
  if (opts.mix && !opts.paced) {
    sse(res, chunk({ content: mixedAnswer(opts.mix) }));
    sse(res, chunk({}, "stop"));
    res.write("data: [DONE]\n\n");
    res.end();
    return;
  }

  const parts = opts.mix ? pacedMix(opts.mix, opts.tokens, opts.maths) : deltas(opts.tokens);
  const halfway = Math.floor(parts.length / 2);
  let debt = 0;

  for (let i = 0; i < parts.length; i++) {
    if (opts.fail && i + 1 >= opts.fail) {
      // A hard socket close mid-stream: no finish_reason, no [DONE]. What the
      // app does next is the thing being tested.
      res.destroy();
      return;
    }
    if (opts.pause && i === halfway) await sleep(opts.pause);

    const ok = sse(res, chunk({ content: parts[i] }));
    // Respect backpressure rather than queueing the whole stream in memory —
    // otherwise a 100k-token run measures Node's buffer, not the app.
    if (!ok) await new Promise((r) => res.once("drain", r));

    // Pay the delay in arrears rather than per token. `setTimeout(fn, 1)` does
    // not sleep 1ms — Windows' timer granularity is ~15.6ms, so a per-token
    // sleep turned `delay=1` over 20k tokens into 178 seconds instead of 20,
    // and the run looked like the app was slow when it was the harness. Debt is
    // accumulated and discharged in one sleep once it is worth sleeping for,
    // which makes the *average* rate honest even though individual gaps are not.
    if (opts.delay) {
      debt += opts.delay;
      if (debt >= MIN_SLEEP_MS) {
        const owed = debt;
        debt = 0;
        await sleep(owed);
      }
    }
  }

  sse(res, chunk({}, "stop"));
  // A usage-carrying final chunk with no choices, which is the shape the
  // streaming parser documents as the end of a well-behaved stream.
  sse(res, {
    id: "chatcmpl-mock",
    object: "chat.completion.chunk",
    created: Math.floor(Date.now() / 1000),
    model: MODEL_ID,
    choices: [],
    usage: { prompt_tokens: 8, completion_tokens: opts.tokens, total_tokens: opts.tokens + 8 },
  });
  res.write("data: [DONE]\n\n");
  res.end();
}

function json(res, code, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(code, { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(body) });
  res.end(body);
}

/** A unit vector of hashed word counts: texts sharing words point the same way. */
export function hashEmbedding(text, dims = 256) {
  const v = new Array(dims).fill(0);
  for (const w of text.toLowerCase().match(/[a-z0-9]{3,}/g) ?? []) {
    let h = 2166136261;
    for (const c of w) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
    v[h % dims] += 1;
  }
  const n = Math.hypot(...v) || 1;
  return v.map((x) => x / n);
}

/** 16 floats from a hash of the text: deterministic, and meaningless. */
export function meaninglessVector(text) {
  let h = 2166136261;
  const out = [];
  for (let i = 0; i < 16; i++) {
    for (const ch of `${i}:${text}`) h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0;
    out.push((h % 2000) / 1000 - 1);
  }
  return out;
}

const SAID = ["Starting the bench test on the power supply.", "Taking a photo of the meter now.", "The voltage is coming up slowly.",
  "I will note the reading in the table.", "That looks steady, 12.5 volts and the pH is 7.2.", "Let's stop there and write it up."];
/** A verbose_json transcript for a multipart upload holding a WAV: one scripted line per 5 s of audio. */
export function transcriptFor(body, speakers = process.env.MOCK_SPEAKERS) {
  const at = body.indexOf("RIFF");
  let secs = 5;
  if (at >= 0) {
    const rate = body.readUInt32LE(at + 28); // byte rate
    const data = body.indexOf("data", at + 12);
    if (rate > 0 && data > 0) secs = body.readUInt32LE(data + 4) / rate;
  }
  const segments = [];
  const names = (speakers ?? "").split(",").map((n) => n.trim()).filter(Boolean);
  for (let t = 0, i = 0; t + 1 < secs; t += 5, i++) {
    segments.push({ start: t, end: Math.min(t + 2.5, secs), text: ` ${SAID[i % SAID.length]}`, ...(names.length ? { speaker: names[i % names.length] } : {}) });
  }
  return { text: segments.map((s) => s.text).join(""), segments };
}

export function createMockProvider() {
  return createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://localhost");

    if (url.pathname.endsWith("/models")) {
      const data = process.env.MOCK_REASONING
        ? [
            { id: MODEL_ID, object: "model", owned_by: "mock", supported_parameters: ["tools", "reasoning"] },
            { id: "mock-plain", object: "model", owned_by: "mock", supported_parameters: ["tools"] },
          ]
        : [{ id: MODEL_ID, object: "model", owned_by: "mock" }];
      return json(res, 200, { object: "list", data });
    }

    // A stand-in web for the research run (MULTIZONE_SEARCH_STUB=<this>/search):
    // `/search?q=` answers three hits on this server, and `/page/<name>` is a
    // page titled <name> that mentions the query it was found by.
    if (url.pathname === "/search") {
      const q = url.searchParams.get("q") ?? "";
      const slug = q.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "page";
      const origin = `http://${req.headers.host}`;
      return json(res, 200, {
        results: [1, 2, 3].map((k) => ({ title: `${q} (${k})`, url: `${origin}/page/${slug}-${k}`, snippet: `Result ${k} for ${q}.` })),
      });
    }
    if (url.pathname.startsWith("/page/")) {
      const name = decodeURIComponent(url.pathname.slice(6));
      const body = `<p>${name}: the mock page's finding about ${name.replace(/-/g, " ")}.</p>`.repeat(60);
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      return void res.end(`<html><head><title>${name}</title></head><body><article>${body}</article></body></html>`);
    }

    // Speech to text (OpenAI's /audio/transcriptions, verbose_json), so a notebook can be transcribed with no
    // whisper: the WAV's length is read from the upload and a scripted line is said every 5 s of it.
    if (url.pathname.endsWith("/audio/transcriptions")) {
      const chunks = [];
      req.on("data", (d) => chunks.push(d));
      req.on("end", () => json(res, 200, transcriptFor(Buffer.concat(chunks))));
      return;
    }

    // Embeddings, so a project's sources can be indexed and searched with no
    // real embedding model. By default words are hashed into a fixed-size
    // vector, so texts that share words come out close: lexical, not semantic,
    // enough to test retrieval end to end. A model named "*meaningless*" gets a
    // hash of the whole text instead, so nothing is near anything: what the
    // knowledge base's keyword half has to rescue a rare term from (0.22.x).
    if (url.pathname.endsWith("/embeddings")) {
      let raw = "";
      req.on("data", (d) => { raw += d; });
      req.on("end", () => {
        let body;
        try { body = JSON.parse(raw || "{}"); } catch { return json(res, 400, { error: "bad json" }); }
        const inputs = Array.isArray(body.input) ? body.input : [body.input ?? ""];
        // MOCK_EMBED_DIMS changes the vector size under the same model name, as a swapped local model would.
        const dims = Number(process.env.MOCK_EMBED_DIMS) || 256;
        const embed = /meaningless/i.test(String(body.model ?? "")) ? meaninglessVector : (t) => hashEmbedding(t, dims);
        const reply = () => json(res, 200, { object: "list", model: body.model ?? "mock-embed", data: inputs.map((t, index) => ({ object: "embedding", index, embedding: embed(String(t)) })) });
        // MOCK_EMBED_DELAY=<ms> holds each embeddings reply, so an index run takes long enough to race.
        setTimeout(reply, Number(process.env.MOCK_EMBED_DELAY) || 0);
      });
      return;
    }

    if (url.pathname.endsWith("/responses")) {
      let raw = "";
      req.on("data", (d) => { raw += d; });
      req.on("end", () => {
        const body = JSON.parse(raw || "{}");
        if (process.env.MOCK_DUMP) appendFileSync(process.env.MOCK_DUMP, JSON.stringify(body) + "\n");
        const chat = chatShape(body);
        const refusal = responsesRefusal(body, chat);
        if (refusal) return json(res, 400, { error: { message: refusal, type: "invalid_request_error" } });
        const step = scriptStep(chat) ?? { text: "mock answer", round: 0 };
        if (body.stream === false) return json(res, 200, { status: "completed", output: [{ type: "message", role: "assistant", content: [{ type: "output_text", text: step.text ?? "" }] }] });
        streamResponse(res, step, body.model).catch(() => res.destroy());
      });
      return;
    }
    if (!url.pathname.endsWith("/chat/completions")) return json(res, 404, { error: "not found" });

    let raw = "";
    req.on("data", (d) => { raw += d; });
    req.on("end", () => {
      let body = {};
      try { body = JSON.parse(raw || "{}"); } catch { /* an unparsable body still gets a stream */ }
      const opts = optionsFromPrompt(body);

      // Agentic turns stream, so the scripted mode is streaming-only.
      // MOCK_DUMP=<file> appends each request body as a line, to see what the app sent.
      if (process.env.MOCK_DUMP) appendFileSync(process.env.MOCK_DUMP, JSON.stringify(body) + "\n");
      if (process.env.MOCK_AUTH) appendFileSync(process.env.MOCK_AUTH, (req.headers.authorization ?? "") + "\n");
      // `echo-auth=1`: refuse like a careless provider that quotes the key it was sent back in its error.
      if (/\becho-auth=1\b/.test(textOf([...(body.messages ?? [])].reverse().find((m) => m?.role === "user")))) {
        return json(res, 401, { error: { message: `Incorrect API key provided: ${(req.headers.authorization ?? "").replace(/^Bearer /, "")}` } });
      }
      if (responsesOnly(body.model)) return json(res, 404, { error: { message: "This model is only supported in v1/responses and not in v1/chat/completions.", type: "invalid_request_error" } });
      const unsigned = signatureRefusal(body);
      if (unsigned) return json(res, 400, { error: { code: 400, message: unsigned, status: "INVALID_ARGUMENT" } });
      const step = body.stream !== false && (reviewStep(body) || scriptStep(body));
      if (step) return void streamStep(res, step, `${step.round}:${JSON.stringify(step)}`, body.model).catch(() => { try { res.destroy(); } catch { /* already gone */ } });

      if (body.stream === false) {
        // A trigger's model-judged condition: answers what the text says, `judge=yes` or `judge=no`.
        const asked = textOf([...(body.messages ?? [])].reverse().find((m) => m?.role === "user"));
        const judge = asked.includes("[trigger-condition]") && asked.match(/\bjudge=(yes|no)\b/i);
        if (judge) return json(res, 200, { id: "chatcmpl-mock", object: "chat.completion", created: Math.floor(Date.now() / 1000), model: MODEL_ID, choices: [{ index: 0, message: { role: "assistant", content: judge[1] }, finish_reason: "stop" }], usage: { prompt_tokens: 8, completion_tokens: 1, total_tokens: 9 } });
        const brain = brainReply(body);
        if (brain !== null) {
          return json(res, 200, {
            id: "chatcmpl-mock", object: "chat.completion", created: Math.floor(Date.now() / 1000), model: MODEL_ID,
            choices: [{ index: 0, message: { role: "assistant", content: brain }, finish_reason: "stop" }],
            usage: { prompt_tokens: 8, completion_tokens: 20, total_tokens: 28 },
          });
        }
        const seen = visionReply(body);
        if (seen) return json(res, 200, { id: "chatcmpl-mock", object: "chat.completion", created: Math.floor(Date.now() / 1000), model: MODEL_ID, choices: [{ index: 0, message: { role: "assistant", content: seen }, finish_reason: "stop" }], usage: { prompt_tokens: 8, completion_tokens: 12, total_tokens: 20 } });
        const notes = notebookReply(body);
        if (notes) return json(res, 200, { id: "chatcmpl-mock", object: "chat.completion", created: Math.floor(Date.now() / 1000), model: MODEL_ID, choices: [{ index: 0, message: { role: "assistant", content: notes }, finish_reason: "stop" }], usage: { prompt_tokens: 8, completion_tokens: 50, total_tokens: 58 } });
        if (opts.mix) {
          return json(res, 200, {
            id: "chatcmpl-mock",
            object: "chat.completion",
            created: Math.floor(Date.now() / 1000),
            model: MODEL_ID,
            choices: [{ index: 0, message: { role: "assistant", content: mixedAnswer(opts.mix) }, finish_reason: "stop" }],
            usage: { prompt_tokens: 8, completion_tokens: 200, total_tokens: 208 },
          });
        }
        return json(res, 200, {
          id: "chatcmpl-mock",
          object: "chat.completion",
          created: Math.floor(Date.now() / 1000),
          model: MODEL_ID,
          choices: [{ index: 0, message: { role: "assistant", content: expectedText(opts.tokens) }, finish_reason: "stop" }],
          usage: { prompt_tokens: 8, completion_tokens: opts.tokens, total_tokens: opts.tokens + 8 },
        });
      }

      streamCompletion(res, opts).catch(() => { try { res.destroy(); } catch { /* already gone */ } });
    });
  });
}

// Run directly (`node scripts/mock-provider.mjs`) rather than imported by a test.
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const server = createMockProvider();
  server.listen(PORT, "127.0.0.1", () => {
    console.log(`mock provider on http://127.0.0.1:${PORT}/v1`);
    console.log(`  model:    ${MODEL_ID}`);
    console.log(`  defaults: ${DEFAULT_TOKENS} tokens, ${DEFAULT_DELAY}ms apart`);
    console.log(`  override per message, e.g. "tokens=100000 delay=0" or "fail=500"`);
  });
}

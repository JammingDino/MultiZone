// A Chromium driven over its debugging protocol, set up to stand in for WebView2 on the user's Surface Laptop Studio
// and its 4K monitor, with the CPU slowed. No dependency: Node has fetch and WebSocket.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

export const CHROMIUM = process.env.CHROMIUM ?? join(homedir(), "Library/Caches/ms-playwright/chromium-1148/chrome-mac/Chromium.app/Contents/MacOS/Chromium");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** CSS pixels, device scale and the time one frame may take. The monitor runs at 100% scaling, the laptop's own screen at 150%. */
export const SCREENS = {
  "4k": { width: 3840, height: 2160, scale: 1, budget: 1000 / 240 },
  laptop: { width: 1600, height: 1067, scale: 1.5, budget: 1000 / 120 },
  "4k-150": { width: 2560, height: 1440, scale: 1.5, budget: 1000 / 240 },
};

/** `capped`: a 60 Hz screen, as it would really be shown, for what the page uses rather than how fast it could go. */
export async function browser({ width, height, scale, cpu = 3, capped = false }) {
  const dir = mkdtempSync(join(tmpdir(), "mz-perf-chromium-"));
  const p = spawn(CHROMIUM, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${dir}`, `--window-size=${width},${height}`, "--no-first-run", "--no-default-browser-check", "--hide-scrollbars=false", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows",
    // No 60 Hz cap: a frame starts as soon as the last one is done, so the gap between two frames is what a frame costs.
    ...(capped ? [] : ["--disable-frame-rate-limit", "--disable-gpu-vsync"]), "--enable-gpu-rasterization", "about:blank"], { stdio: "ignore" });
  process.on("exit", () => p.kill()); // a run that fails must not leave one going flat out
  for (const s of ["SIGINT", "SIGTERM"]) process.once(s, () => process.exit(1));
  const portFile = join(dir, "DevToolsActivePort");
  for (let i = 0; i < 200 && !existsSync(portFile); i++) await sleep(50);
  await sleep(100);
  const port = readFileSync(portFile, "utf8").split("\n")[0];
  const tab = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page");
  const ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
  let id = 0; const waiting = new Map(), handlers = new Map();
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id) { const w = waiting.get(d.id); waiting.delete(d.id); d.error ? w.j(new Error(d.error.message)) : w.r(d.result); }
    else (handlers.get(d.method) ?? []).forEach((f) => f(d.params));
  };
  const cdp = (method, params = {}) => new Promise((r, j) => { waiting.set(++id, { r, j }); ws.send(JSON.stringify({ id, method, params })); });
  const on = (method, f) => handlers.set(method, [...(handlers.get(method) ?? []), f]);
  /** One command to the browser itself rather than the page. */
  const root = async (method, params = {}) => {
    const v = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json(), w = new WebSocket(v.webSocketDebuggerUrl);
    await new Promise((r) => (w.onopen = r));
    const got = new Promise((r) => (w.onmessage = (m) => r(JSON.parse(m.data)))); w.send(JSON.stringify({ id: 1, method, params }));
    const { result } = await got; w.close(); return result ?? {};
  };
  await cdp("Page.enable"); await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await cdp("Emulation.setCPUThrottlingRate", { rate: cpu });
  await cdp("Emulation.setFocusEmulationEnabled", { enabled: true }); // a headless page is never the focused one otherwise
  return {
    cdp, on,
    screen: (s) => cdp("Emulation.setDeviceMetricsOverride", { width: s.width, height: s.height, deviceScaleFactor: s.scale, mobile: false }),
    /** The renderer behind the pixels, e.g. "ANGLE Metal Renderer: Apple M4 Pro": a software one makes raster numbers meaningless. */
    gpu: async () => { const i = (await root("SystemInfo.getInfo")).gpu; return `${i?.auxAttributes?.glRenderer ?? "?"}; rasterization ${i?.featureStatus?.rasterization ?? i?.featureStatus?.gpu_rasterization ?? "?"}`; },
    root,
    evaluate: async (expression) => (await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result?.value,
    shot: async () => Buffer.from((await cdp("Page.captureScreenshot", { format: "png" })).data, "base64"),
    /** Record a trace until the returned function is called; resolves its events. */
    trace: async (profile = false, categories = ["devtools.timeline", "blink.user_timing", "v8.execute", "viz", "disabled-by-default-devtools.timeline", ...(profile ? ["disabled-by-default-v8.cpu_profiler"] : []), ...(process.env.MZ_TRACE_MORE ? ["disabled-by-default-devtools.timeline.stack", "disabled-by-default-devtools.timeline.invalidationTracking"] : []), ...(process.env.MZ_TRACE_SELECTORS ? ["disabled-by-default-blink.debug"] : [])]) => {
      const events = []; let recording = true; on("Tracing.dataCollected", (d) => { if (recording) events.push(...d.value); });
      // Room for the whole round: the default buffer fills after the first few steps and drops the rest without a word.
      await cdp("Tracing.start", { transferMode: "ReportEvents", traceConfig: { traceBufferSizeInKb: 800000, includedCategories: categories } });
      return async () => { const end = new Promise((r) => on("Tracing.tracingComplete", r)); await cdp("Tracing.end"); await end; recording = false; return events; };
    },
    close: async () => { const gone = new Promise((r) => p.on("exit", r)); p.kill("SIGTERM"); await gone; rmSync(dir, { recursive: true, force: true }); },
  };
}

// Main-thread time by what it was spent on, from a trace: self time, so a script that forces layout is charged for its own part only.
const KIND = {
  EvaluateScript: "script load", "v8.compile": "script parse", "v8.compileModule": "script parse", "v8.evaluateModule": "script load", FunctionCall: "script", FireAnimationFrame: "script", TimerFire: "script", RunMicrotasks: "script", EventDispatch: "script", "v8.run": "script", "v8.callFunction": "script",
  MinorGC: "gc", MajorGC: "gc", "V8.GC_SCAVENGER": "gc", UpdateLayoutTree: "style", RecalculateStyles: "style", Layout: "layout", ParseHTML: "html", ParseAuthorStyleSheet: "css parse",
  PrePaint: "paint", Paint: "paint", PaintImage: "paint", Layerize: "layers", UpdateLayer: "layers", UpdateLayerTree: "layers", Commit: "layers", CompositeLayers: "layers", IntersectionObserverController: "observers",
};
export function breakdown(events, from = -Infinity, to = Infinity) {
  const key = mainThread(events);
  const out = {}, stack = [];
  const list = events.filter((e) => e.pid + ":" + e.tid === key && e.ph === "X" && e.ts >= from && e.ts <= to).sort((a, b) => a.ts - b.ts || b.dur - a.dur);
  const add = (k, us) => (out[k] = (out[k] ?? 0) + us / 1000);
  for (const e of list) {
    while (stack.length && stack.at(-1).end <= e.ts) stack.pop();
    const kind = KIND[e.name] ?? stack.at(-1)?.kind ?? "other";
    if (stack.length) add(stack.at(-1).kind, -e.dur);
    add(kind, e.dur); stack.push({ end: e.ts + e.dur, kind });
  }
  // Raster and drawing happen off the main thread: their busy time is what pixels cost.
  const off = { raster: ["RasterTask", "ImageDecodeTask"], "gpu draw": ["Graphics.Pipeline.DrawAndSwap", "DirectRenderer::DrawFrame", "SkiaRenderer::FinishDrawingFrame"] };
  for (const [k, names] of Object.entries(off)) { const n = events.filter((e) => names.includes(e.name) && e.ph === "X" && e.ts >= from && e.ts <= to).reduce((s, e) => s + e.dur, 0) / 1000; if (n) out[k] = n; }
  return Object.fromEntries(Object.entries(out).map(([k, v]) => [k, +v.toFixed(1)]).sort((a, b) => b[1] - a[1]));
}

const mainThread = (events) => {
  const n = new Map();
  for (const e of events) if (e.name === "FunctionCall" || e.name === "UpdateLayoutTree" || e.name === "Layout") n.set(e.pid + ":" + e.tid, (n.get(e.pid + ":" + e.tid) ?? 0) + 1);
  return [...n].sort((a, b) => b[1] - a[1])[0]?.[0];
};
/** Work per frame in a window of a trace: for each frame, main-thread ms by kind, and the raster and GPU ms spent meanwhile. */
export function perFrame(events, from, to) {
  const key = mainThread(events), inWin = (e) => e.ts >= from && e.ts <= to;
  const main = events.filter((e) => e.ph === "X" && e.dur && e.pid + ":" + e.tid === key && inWin(e)).sort((a, b) => a.ts - b.ts || b.dur - a.dur);
  // A frame ends when the main thread has handed it over.
  const ends = events.filter((e) => e.pid + ":" + e.tid === key && e.name === "Commit" && inWin(e)).map((e) => e.ts + (e.dur ?? 0)).sort((a, b) => a - b);
  const frames = ends.map(() => ({ total: 0, raster: 0, gpu: 0 }));
  const at = (ts) => { let lo = 0, hi = ends.length; while (lo < hi) { const m = (lo + hi) >> 1; if (ends[m] < ts) lo = m + 1; else hi = m; } return frames[lo]; };
  const stack = [];
  for (const e of main) {
    while (stack.length && stack.at(-1).end <= e.ts) stack.pop();
    const kind = KIND[e.name] ?? stack.at(-1)?.kind ?? "other", f = at(e.ts);
    if (f) {
      if (stack.length) f[stack.at(-1).kind] = (f[stack.at(-1).kind] ?? 0) - e.dur / 1000; else f.total += e.dur / 1000;
      f[kind] = (f[kind] ?? 0) + e.dur / 1000;
    }
    stack.push({ end: e.ts + e.dur, kind });
  }
  for (const e of events) if (e.ph === "X" && e.dur && inWin(e)) {
    const f = at(e.ts); if (!f) continue;
    if (e.name === "RasterTask" || e.name === "ImageDecodeTask") f.raster += e.dur / 1000;
    else if (e.name === "Graphics.Pipeline.DrawAndSwap" || e.name === "DirectRenderer::DrawFrame") f.gpu += e.dur / 1000;
  }
  const kinds = [...new Set(frames.flatMap(Object.keys))];
  const pct = (v, p) => v.sort((a, b) => a - b)[Math.max(0, Math.ceil(p * v.length) - 1)] ?? 0;
  return { frames: frames.length, ...Object.fromEntries(kinds.map((k) => [k, [0.5, 0.95].map((p) => +pct(frames.map((f) => f[k] ?? 0), p).toFixed(2))]).filter(([k, v]) => k === "total" || v[1] >= 0.05).sort((a, b) => b[1][1] - a[1][1])) };
}

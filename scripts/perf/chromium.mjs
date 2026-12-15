// A Chromium driven over its debugging protocol, set up to stand in for a Surface Studio's WebView2: a 4500x3000
// screen at 200% (a 2250x1500 page at scale 2) with the CPU slowed. No dependency: Node has fetch and WebSocket.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

export const CHROMIUM = process.env.CHROMIUM ?? join(homedir(), "Library/Caches/ms-playwright/chromium-1148/chrome-mac/Chromium.app/Contents/MacOS/Chromium");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function browser({ width = 2250, height = 1500, scale = 2, cpu = 4 } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "mz-perf-chromium-"));
  const p = spawn(CHROMIUM, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${dir}`, `--window-size=${width},${height}`, "--no-first-run", "--no-default-browser-check", "--hide-scrollbars=false", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows", "about:blank"], { stdio: "ignore" });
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
  await cdp("Page.enable"); await cdp("Runtime.enable");
  await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await cdp("Emulation.setCPUThrottlingRate", { rate: cpu });
  return {
    cdp, on,
    evaluate: async (expression) => (await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result?.value,
    shot: async () => Buffer.from((await cdp("Page.captureScreenshot", { format: "png" })).data, "base64"),
    /** Record a trace until the returned function is called; resolves its events. */
    trace: async () => {
      const events = []; on("Tracing.dataCollected", (d) => events.push(...d.value));
      await cdp("Tracing.start", { transferMode: "ReportEvents", categories: "devtools.timeline,blink.user_timing,v8.execute,disabled-by-default-devtools.timeline,disabled-by-default-v8.cpu_profiler,cc,gpu,viz" });
      return async () => { const end = new Promise((r) => on("Tracing.tracingComplete", r)); await cdp("Tracing.end"); await end; return events; };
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
  const main = events.find((e) => e.name === "thread_name" && e.args?.name === "CrRendererMain" && events.some((x) => x.pid === e.pid && x.tid === e.tid && x.name === "FunctionCall")) ?? events.find((e) => e.name === "FunctionCall");
  const out = {}, stack = [];
  const list = events.filter((e) => e.pid === main.pid && e.tid === main.tid && e.ph === "X" && e.ts >= from && e.ts <= to).sort((a, b) => a.ts - b.ts || b.dur - a.dur);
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

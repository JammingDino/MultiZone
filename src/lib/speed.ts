/**
 * What the window knows for the speed report (docs/PERFORMANCE.md, `GET /api/speed-report`, Settings → Data): how long
 * launches and common actions took, and how frames go on this screen. Watching is left to the browser's own observers,
 * which only speak up about something slow, so a fast app pays nothing for it. Nothing here names a chat, a file or a
 * person: actions are labelled by kind.
 */
import * as api from "@/lib/tauri";
import { asked, isLocalBrowser } from "@/lib/remote/transport";
import { appActivity, onAppActivity } from "@/lib/appActivity";
import { idleUse } from "@/lib/idleUse";

const now = () => performance.now();
/** Once the frame holding the current state has been drawn. */
const painted = () => new Promise<number>((r) => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => r(now()); c.port2.postMessage(0); }));

const KEEP = 50;
const taken = new Map<string, number[]>();
const begun = new Map<string, number>();

/** An action starts; `finish` with the same name once its result is in the page. One begun and never finished counts for nothing. */
export const begin = (name: string) => void begun.set(name, now());
export function finish(name: string) {
  const t0 = begun.get(name);
  if (t0 === undefined) return;
  begun.delete(name);
  void painted().then((t) => {
    const list = taken.get(name) ?? [];
    taken.set(name, [...list.slice(1 - KEEP), t - t0]);
  });
}

export function quantile(list: number[], q: number): number {
  const s = [...list].sort((a, b) => a - b);
  return s.length ? s[Math.min(s.length - 1, Math.floor(q * s.length))] : 0;
}

/** What boards felt like, by what was going on: the last thousand times of each, and how many there were. */
const RING = 1000;
const boards = new Map<string, { ms: number[]; n: number; worst: number }>();
/** `kind`: "Drawing", "Panning" or "Zooming", from one frame to the next; or "Pen to ink", from the pen's report to its line being painted. */
export function boardTime(kind: "Drawing" | "Panning" | "Zooming" | "Pen to ink", ms: number) {
  let b = boards.get(kind);
  if (!b) boards.set(kind, (b = { ms: [], n: 0, worst: 0 }));
  b.ms[b.n++ % RING] = ms;
  if (ms > b.worst) b.worst = ms;
}
/** "Drawing: 8.3 ms a frame median, 8.4 ms 95th percentile, 21 ms worst, 1200 frames", one a line. */
export const boardLines = (): string[] => [...boards].map(([kind, b]) => { const pen = kind === "Pen to ink"; return `${kind}: ${ms(quantile(b.ms, 0.5))}${pen ? "" : " a frame"} median, ${ms(quantile(b.ms, 0.95))} 95th percentile, ${ms(b.worst)} worst, ${b.n} ${pen ? "reports" : "frames"}`; });

type Slow = { n: number; worst: number };
const slow = { frames: { n: 0, worst: 0 } as Slow, keydown: { n: 0, worst: 0 } as Slow, click: { n: 0, worst: 0 } as Slow };
/** Which script ran in slow frames, by file and place (the app's own code), and for how long in all. */
const scripts = new Map<string, number>();
const add = (s: Slow, ms: number) => { s.n++; s.worst = Math.max(s.worst, ms); };

type LongFrame = PerformanceEntry & { scripts?: { sourceURL?: string; sourceCharPosition?: number; duration: number }[] };
function observe(type: string, opts: object, each: (e: PerformanceEntry) => void) {
  if (PerformanceObserver.supportedEntryTypes?.includes(type)) new PerformanceObserver((l) => l.getEntries().forEach(each)).observe({ type, buffered: true, ...opts } as PerformanceObserverInit);
}

/** Called once, from App. */
export function watchSpeed() {
  if (typeof PerformanceObserver === "undefined") return;
  observe("long-animation-frame", {}, (e) => {
    add(slow.frames, e.duration);
    for (const s of (e as LongFrame).scripts ?? []) {
      const key = `${(s.sourceURL ?? "").split("/").pop()?.split("?")[0] || "?"}:${s.sourceCharPosition ?? 0}`;
      if (scripts.size < 200 || scripts.has(key)) scripts.set(key, (scripts.get(key) ?? 0) + s.duration);
    }
  });
  observe("event", { durationThreshold: 16 }, (e) => { if (e.name === "keydown" || e.name === "click") add(slow[e.name], e.duration); });
}

const inShell = () => "__TAURI_INTERNALS__" in window && !isLocalBrowser();
/** What endless motion is called in the report, by its keyframes. */
const MOTION: Record<string, string> = { spin: "a spinner", "mz-pulse": "a pulse", "mz-backdrop-drift": "the backdrop's drift", "mz-grid": "effect grid", "mz-sweep": "effect grid", "mz-indeterminate": "a progress bar" };
function moving(): string[] {
  const css = document.getAnimations().filter((a) => a.playState === "running" && a.effect?.getTiming().iterations === Infinity).map((a) => (a as CSSAnimation).animationName);
  const effect = appActivity().hidden ? undefined : document.querySelector<HTMLElement>("canvas[data-effect]")?.dataset.effect;
  return [...new Set([...css.map((n) => MOTION[n] ?? n ?? "an animation"), ...(effect ? [`effect ${effect}`] : [])])];
}
let answering = () => false;
const use = idleUse({
  state: () => { const a = appActivity(); return `${document.hidden ? "Hidden" : a.hidden ? "Covered by other windows" : a.focused ? "In front" : "Behind another window"}${answering() ? ", answering" : ""}`; },
  processes: () => (inShell() ? api.appUsage() : Promise.resolve([])),
  asked: () => asked,
  moving,
});
/** Adds up what each state uses from here on; `live` says whether an answer is streaming, and `onLive` tells when that changes. */
export function watchUse(live: () => boolean, onLive: (changed: () => void) => () => void): () => void {
  answering = live;
  const look = () => void use.look();
  look();
  const offs = [onAppActivity(look), onLive(look)], timer = window.setInterval(look, 60_000);
  return () => { offs.forEach((off) => off()); window.clearInterval(timer); };
}

let told = false;
/** The app is on screen and usable: this launch's times are kept, after everything else has had its turn. */
export function launched() {
  if (told || !inShell() || api.WINDOW !== "main") return;
  told = true;
  void painted().then((ready) => {
    const origin = performance.timeOrigin;
    const paint = performance.getEntriesByType("paint").find((e) => e.name === "first-contentful-paint")?.startTime;
    const at: Record<string, number> = { "page started": origin, "app ready": origin + ready };
    if (paint) at["first paint"] = origin + paint;
    window.setTimeout(() => void api.speedLaunch(at).catch(() => {}), 5000);
  });
}

async function gaps(n: number, each?: (i: number) => void): Promise<number[]> {
  const out: number[] = [];
  let last = await new Promise<number>((r) => requestAnimationFrame(r));
  for (let i = 0; i < n; i++) {
    each?.(i);
    const t = await new Promise<number>((r) => requestAnimationFrame(r));
    out.push(t - last);
    last = t;
  }
  return out;
}

/** The card drawing the page: WebGL runs on the same one as everything else here. */
export function graphics(): string {
  const gl = document.createElement("canvas").getContext("webgl");
  if (!gl) return "no graphics card (drawn by the processor)";
  const info = gl.getExtension("WEBGL_debug_renderer_info");
  const name = String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER));
  gl.getExtension("WEBGL_lose_context")?.loseContext();
  return name;
}

/** Scrolls the open chat up and back for two seconds, and puts it back where it was. */
async function scrollCheck(hz: number): Promise<string> {
  const el = [...document.querySelectorAll<HTMLElement>(".mz-thread")].find((e) => e.checkVisibility?.({ visibilityProperty: true }) ?? e.clientHeight > 0);
  if (!el || el.scrollHeight < el.clientHeight * 2) return "no long chat open to scroll";
  const top = el.scrollTop, n = Math.round(hz);
  const g = await gaps(2 * n, (i) => { el.scrollTop += i < n ? -20 : 20; });
  el.scrollTop = top;
  const late = g.filter((x) => x > 1500 / hz).length;
  return `${ms(quantile(g, 0.5))} median, ${ms(quantile(g, 0.95))} 95th percentile, ${ms(Math.max(...g))} worst; ${late} of ${g.length} frames late`;
}

const ms = (x: number) => `${x < 10 ? x.toFixed(1) : Math.round(x)} ms`;

/** "Open a chat: 12 ms median, 48 ms slowest, 9 times", one a line. */
export function actionLines(all: Iterable<[string, number[]]>): string[] {
  return [...all].map(([name, l]) => `${name}: ${ms(quantile(l, 0.5))} median, ${ms(Math.max(...l))} slowest, ${l.length} time${l.length === 1 ? "" : "s"}`);
}

/** The window's half of the report. */
export async function windowReport(check: boolean): Promise<string> {
  await use.look();
  const g = await gaps(60);
  // A window the system isn't drawing gives frames at no interval, or seconds apart: neither is a refresh rate.
  const mid = quantile(g, 0.5), hz = mid > 0 && mid <= 1000 ? 1000 / mid : null;
  const root = document.documentElement;
  const looks = ["glass", "translucent", "see-through", "backdrop-motion", "shadows"].filter((c) => root.classList.contains(c));
  const count = (type: "keydown" | "click") => (performance as Performance & { eventCounts?: Map<string, number> }).eventCounts?.get(type);
  const inputs = (type: "keydown" | "click", what: string) => {
    const n = count(type);
    return n === undefined ? [] : [`${what}: ${n}, ${slow[type].n} took over 16 ms to show${slow[type].n ? `, worst ${ms(slow[type].worst)}` : ""}`];
  };
  const places = [...scripts].sort((a, b) => b[1] - a[1]).slice(0, 6).map(([k, t]) => `${k} ${ms(t)}`);
  return [
    "Window",
    ...[
      `Page: ${innerWidth}x${innerHeight} at ${Math.round(devicePixelRatio * 100)}%, ${document.querySelectorAll("*").length} elements, open for ${Math.round(now() / 60000)} minutes`,
      hz ? `Screen refresh, measured: ${Math.round(hz)} Hz (${ms(1000 / hz)} a frame, ${ms(quantile(g, 0.95))} at the 95th percentile)` : "Screen refresh: could not be measured",
      `Drawn by: ${graphics()}`,
      `Engine: ${navigator.userAgent.match(/(Edg|Chrome|Version)\/[\d.]+/g)?.join(" ") ?? "unknown"}, ${navigator.hardwareConcurrency} threads`,
      `Effects on: ${looks.join(", ") || "none"}`,
      ...(check ? [`Scrolling the open chat: ${hz ? await scrollCheck(hz) : "not checked"}`] : []),
      `Frames over 50 ms since the page opened: ${slow.frames.n}${slow.frames.n ? `, worst ${ms(slow.frames.worst)}` : ""}`,
      ...(places.length ? [`Code in them: ${places.join(", ")}`] : []),
      ...inputs("keydown", "Keys pressed"),
      ...inputs("click", "Clicks"),
    ].map((l) => `  ${l}`),
    "",
    `While open, by state (processor: a share of all of it${inShell() && /Windows/.test(navigator.userAgent) ? ", as Task Manager has it" : "; only Windows can say"})`,
    ...use.lines(navigator.hardwareConcurrency || 1).map((l) => `  ${l}`),
    "",
    "Actions since the page opened",
    ...(taken.size ? actionLines(taken) : ["none yet"]).map((l) => `  ${l}`),
    ...(boards.size ? ["", "Boards since the page opened", ...boardLines().map((l) => `  ${l}`)] : []),
    "",
  ].join("\n");
}

/** Answers the backend when it makes a report. The hidden page behind a browser tab leaves it to the one on screen. */
export function serveSpeedReports(): () => void {
  const off = api.onSpeedReportRequest(({ id, check }) => {
    if (document.hidden || api.WINDOW !== "main") return;
    void windowReport(check).catch((e) => `Window\n  could not measure: ${String(e)}\n`).then((text) => api.resolveSpeedReport(id, text)).catch(() => {});
  });
  return () => void off.then((f) => f());
}

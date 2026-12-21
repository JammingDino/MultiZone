// Design page: going into focus on one card or window of a board, and back out. Three ways beside what the app does today,
// on the app's own cards and real chat thread, with made-up content. All of them run on one number (motion.ts).
import "../../styles.css";
import "./focus.css";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { drawChip, drawFace, el, makeFace, mark, type FaceWords } from "../../components/Board/cardFace";
import { threadIn } from "../../components/Board/CardThread";
import { paletteOf, wearTheme } from "../../lib/gridTheme";
import { THEME_PRESETS, presetPrefs } from "../../lib/themes";
import { paintTheme } from "../../lib/themeDom";
import type { Message, Zone } from "../../lib/types";
import { useApp, type ThemePrefs } from "../../store/app";
import { Run, between, mix, seen, type Box, type View } from "./motion";

useApp.setState({ zones: [{ id: "z-work", name: "Work", accentColor: "#5b8def", model: "a cloud model" }, { id: "z-home", name: "Home", accentColor: "#3fb68b", model: "a local model" }] as unknown as Zone[] });
const now = Date.now(), min = 60_000;
let n = 0;
const msg = (chatId: string, role: Message["role"], text: string): Message => ({
  id: `m${++n}`, chatId, role, content: JSON.stringify([{ type: "text", text }]), toolCalls: null, toolCallId: null, reasoning: null,
  zoneId: null, activeZoneId: role === "assistant" ? "z-home" : null, edited: false, createdAt: now - 90 * min + n * min,
} as Message);
type Item = Box & { id: string; name: string } & ({ kind: "chat"; face: FaceWords; rows: Message[] } | { kind: "term" | "files" });
const chat = (id: string, x: number, y: number, face: FaceWords, ...say: string[]): Item => ({ id, name: face.title, x, y, w: 380, h: 400, kind: "chat", face, rows: say.map((t, i) => msg(id, i % 2 ? "assistant" : "user", t)) });
const ITEMS: Item[] = [
  chat("c0", 0, 0, { title: "Tidy the notes folder", state: "needs", word: "Needs you", zone: "#3fb68b", at: now }, "Sort the notes folder by topic and drop the duplicates.", "I've grouped the **48 notes** into 6 topics:\n\n- Trip planning (12)\n- Thesis (9)\n- House (8)\n- Recipes, Bench, Misc\n\n4 are duplicates. To move them I need to write to `notes/`. Shall I go ahead?"),
  chat("c1", 430, 0, { title: "Timeline to March", state: "working", word: "Working", zone: "#5b8def", at: now - 2 * min }, "Lay out every booking deadline before the trip in March.", "Found 5 so far:\n\n| What | By |\n|---|---|\n| Flights | 12 Jan |\n| Lodge deposit | 20 Jan |\n| Car | 1 Feb |\n\nChecking the venue emails for the rest."),
  { id: "w0", name: "Terminal", kind: "term", x: 860, y: 0, w: 560, h: 400 },
  chat("c2", 0, 450, { title: "Literature review", state: "done", word: "Done", zone: "#c77dff", at: now - 8 * min }, "Summarise the 12 papers in a table.", "All 12 are in. The short version:\n\n1. **Eight** agree the effect is real\n2. Three found nothing, with small samples\n3. One can't be repeated from what it gives\n\nWant the full table, or only the three that disagree?"),
  { id: "w1", name: "Files: notes", kind: "files", x: 430, y: 450, w: 380, h: 400 },
  chat("c3", 860, 450, { title: "Stats for the method chapter", state: "failed", word: "Stopped", zone: "#c77dff", at: now - 20 * min }, "Run the script and check the numbers.", "The script stopped at line 40: `column 'weight' not found`.\n\nThe file calls it `weight_g`. I can rename it in the script and run it again."),
];
const TERM = "<i>~/project $</i> npm test\n\n  board\n    ok  keeps every stroke\n    ok  opens where you left it\n  cards\n    ok  a chat in its card\n    ok  Esc gives the keys back\n\n  842 passing (11 s)\n\n<i>~/project $</i> git status\nOn branch main\nnothing to commit, working tree clean\n\n<i>~/project $</i> ";
const FILES = [["Trip planning", "12 notes"], ["Thesis", "9 notes"], ["House", "8 notes"], ["Recipes", "7 notes"], ["Bench", "6 notes"], ["Misc", "6 notes"], ["packing-list.md", "2 KB"], ["budget.csv", "4 KB"]];

const WAYS = [
  { v: "fly", name: "Fly in", says: "The board moves in on it. The others slide out past the edges, so you always know where you are." },
  { v: "lift", name: "Lift up", says: "The board stays still and dims. The card comes up to you, and drops back in its place." },
  { v: "fill", name: "Fill", says: "The card grows until it is the whole screen. The most room, and nothing else in sight." },
  { v: "today", name: "Today", says: "What the app does now: a slide to reading size and nothing fades. On a phone, a cut." },
] as const;
type Way = (typeof WAYS)[number]["v"];
const PACE = { quick: 0.26, calm: 0.42 };
const set = { way: "fly" as Way, pace: "quick" as keyof typeof PACE };

/** What is inside a card or window: `full` is the one in focus, laid out for its own size. */
function inside(it: Item, w: number, h: number, full: boolean): { node: HTMLElement; drop: () => void } {
  if (it.kind === "chat") {
    const f = makeFace(); Object.assign(f.el.dataset, { lv: 2, room: "2", state: it.face.state, tone: it.face.state, deep: "1" });
    f.el.style.cssText = `width:${w}px;height:${h}px;border-radius:12px`; drawFace(f, 2, it.face);
    const body = document.createElement("div"); body.className = "mz-gc-thread"; f.head.after(body);
    const t = threadIn(body); t.draw({ chatId: it.id, rows: it.rows, w, h: full ? h : h - 34, at: now });
    return { node: f.el, drop: () => setTimeout(t.drop) };
  }
  const win = el("div", full ? "" : "fm-win");
  if (!full) win.append(el("header", "", it.name));
  if (it.kind === "term") { const p = el("pre", "fm-term"); p.innerHTML = TERM; win.append(p); } // our own fixed text
  else { const u = el("ul", "fm-files"); FILES.forEach(([a, b]) => { const l = el("li", ""); l.append(el("span", "", a), el("span", "", b)); u.append(l); }); win.append(u); }
  return { node: win, drop: () => {} };
}

function Board({ tell }: { tell: (on: boolean) => void }) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const box = host.current!, dots = el("div", "fm-dots"), world = el("div", "fm-world"), veil = el("div", "fm-veil");
    box.append(dots, world, veil);
    const calm = matchMedia("(prefers-reduced-motion: reduce)"), phone = () => box.clientWidth <= 640;
    const drops: (() => void)[] = [], cards = new Map<string, HTMLElement>();
    let view: View = { x: 0, y: 0, z: 1 }, raf = 0, last = 0;
    /** The one in focus: its box in focus, where the board goes behind it, and what is drawn. */
    let on: { it: Item; way: Way; to: Box; there: View; from: View | null; lift: HTMLElement; full: HTMLElement; face: HTMLElement; drop: () => void } | null = null;
    const run = new Run(), hop = new Run();
    for (const it of ITEMS) {
      const c = el("div", "fm-card"); c.style.cssText = `left:${it.x}px;top:${it.y}px;width:${it.w}px;height:${it.h}px`; c.tabIndex = 0; c.setAttribute("role", "button"); c.setAttribute("aria-label", `Focus on ${it.name}`);
      const s = inside(it, it.w, it.h, false); s.node.inert = true; c.append(s.node); drops.push(s.drop); world.append(c); cards.set(it.id, c);
      c.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); go(it); } };
    }
    const fit = () => { const W = box.clientWidth, H = box.clientHeight, wide = phone() ? 810 : 1420, z = Math.min((W - (phone() ? 24 : 40)) / wide, (H - 80) / 850, 1); view = { z, x: (W - wide * z) / 2, y: (H - 850 * z) / 2 }; };
    const mid = (b: Box) => ({ x: b.x + b.w / 2, y: b.y + b.h / 2 });

    const paint = () => {
      const moves = on && (on.way === "fly" || on.way === "today") && !(on.way === "today" && phone());
      const p = run.p, there = on && (on.from && hop.p < 1 ? between(on.from, on.there, mid(on.it), hop.p) : on.there);
      const v = moves ? between(view, there!, mid(on!.it), p) : view;
      world.style.transform = `translate(${v.x}px,${v.y}px) scale(${v.z})`;
      dots.style.backgroundPosition = `${v.x}px ${v.y}px`; dots.style.backgroundSize = `${24 * v.z * (v.z < 0.5 ? 2 : 1)}px ${24 * v.z * (v.z < 0.5 ? 2 : 1)}px`;
      veil.style.opacity = String(on ? { fly: 0.8, lift: 0.66, fill: 0, today: 0 }[on.way] * Math.max(0, Math.min(1, p)) : 0);
      if (!on) return;
      const a = seen(on.it, view), t = Math.max(0, p), w = a.w * Math.pow(on.to.w / a.w, t), h = a.h * Math.pow(on.to.h / a.h, t);
      const c = mix(a.x + a.w / 2, on.to.x + on.to.w / 2, t), m = mix(a.y + a.h / 2, on.to.y + on.to.h / 2, t);
      const edge = on.way === "fill" || (on.way === "today" && phone()), s = on.lift.style;
      s.transform = `translate(${c - w / 2}px,${m - h / 2}px)`; s.width = `${w}px`; s.height = `${h}px`;
      s.borderRadius = `${mix(12 * view.z, edge ? 0 : 14, t)}px`; s.boxShadow = on.way === "today" ? "none" : `0 ${24 * t}px ${70 * t}px rgb(0 0 0 / ${0.34 * t})`;
      on.full.style.transform = `scale(${w / on.to.w})`;
      on.face.style.transform = `scale(${w / on.it.w})`; on.face.style.opacity = String(Math.max(0, 1 - t / 0.45));
    };
    const tick = (at: number) => {
      const dt = Math.min(0.04, last ? (at - last) / 1000 : 0.008); last = at;
      const more = run.step(dt), more2 = !!on?.from && hop.step(dt); if (on?.from && !more2) on.from = null;
      paint();
      if (more || more2) { raf = requestAnimationFrame(tick); return; }
      raf = last = 0;
      if (on && run.goal === 0) end();
      else if (on && !phone()) on.lift.querySelector<HTMLElement>("textarea")?.focus({ preventScroll: true });
    };
    const start = () => { if (!raf) raf = requestAnimationFrame(tick); };
    const clear = () => { if (!on) return; on.lift.remove(); on.drop(); cards.get(on.it.id)!.dataset.out = "0"; on = null; };
    const end = () => { const c = cards.get(on!.it.id)!, had = on!.lift.contains(document.activeElement); clear(); paint(); c.dataset.back = "0"; void c.offsetWidth; c.dataset.back = "1"; if (had || document.activeElement === document.body) c.focus({ preventScroll: true }); tell(false); };

    /** Where it goes, and where the board goes behind it. */
    const aim = (it: Item, way: Way): { to: Box; there: View } => {
      const W = box.clientWidth, H = box.clientHeight, m = phone() ? 10 : 28;
      if (way === "fill" || (way === "today" && phone())) return { to: { x: 0, y: 0, w: W, h: H }, there: view };
      if (way === "today") { const z = Math.max(1, view.z), w = it.w * z, h = Math.min(it.h * z, H - 16), there = { z, x: W / 2 - mid(it).x * z, y: H / 2 - mid(it).y * z }; return { to: { x: (W - w) / 2, y: (H - h) / 2, w, h }, there }; }
      const w = Math.min(W - 2 * m, it.kind === "chat" ? 860 : 1080), h = H - 2 * m, to = { x: (W - w) / 2, y: m, w, h }, z = Math.min(w / it.w, h / it.h);
      return { to, there: { z, x: W / 2 - mid(it).x * z, y: H / 2 - mid(it).y * z } };
    };
    const raise = (it: Item, way: Way) => {
      const { to, there } = aim(it, way), lift = el("div", "fm-lift"), full = el("div", "fm-in"), bar = el("div", "fm-bar"), body = el("div", "fm-body"), page = el("div", "fm-page");
      full.style.width = `${to.w}px`; full.style.height = `${to.h}px`;
      const btn = (label: string, d: string, f: () => void) => { const b = el("button", ""); b.type = "button"; b.title = label; b.setAttribute("aria-label", label); b.innerHTML = mark(`<path d="${d}"/>`, 18); b.onclick = f; return b; };
      bar.append(el("b", "", it.name));
      if (it.kind === "chat") { const c = el("span", "mz-gc-chip"); drawChip(c, it.face.state, it.face.word); bar.append(c); }
      bar.append(btn("Previous (Alt + Left)", "M10 3 5 8l5 5", () => step(-1)), btn("Next (Alt + Right)", "M6 3l5 5-5 5", () => step(1)), btn("Back to the board (Esc)", "M4 4l8 8M12 4l-8 8", back));
      const s = inside(it, Math.min(to.w, 820), to.h - 48 - (it.kind === "chat" ? 60 : 0), true); page.append(s.node); body.append(page); full.append(bar, body);
      if (it.kind === "chat") { const t = el("textarea", "fm-say"); t.rows = 1; t.placeholder = "Ask anything"; t.setAttribute("aria-label", "Message"); full.append(t); } else page.style.maxWidth = "none";
      const face = el("div", "fm-face"); face.style.width = `${it.w}px`; face.style.height = `${it.h}px`; face.append(cards.get(it.id)!.firstElementChild!.cloneNode(true)); face.setAttribute("aria-hidden", "true"); face.inert = true;
      lift.append(full, face); lift.setAttribute("role", "dialog"); lift.setAttribute("aria-label", it.name); box.append(lift); cards.get(it.id)!.dataset.out = "1";
      pull(bar);
      on = { it, way, to, there, from: null, lift, full, face, drop: s.drop };
    };
    const pace = () => { for (const r of [run, hop]) { r.kind = calm.matches || (on?.way === "today" && phone()) ? "cut" : on?.way === "today" ? "decay" : "spring"; r.seconds = PACE[set.pace]; } };
    const go = (it: Item) => {
      if (on?.it === it) { run.goal = 1; start(); tell(true); return; } // caught on its way back: turns round where it is
      clear(); run.p = run.v = 0; raise(it, set.way); pace(); run.goal = 1; veil.dataset.on = "1"; paint(); start(); tell(true);
      if (calm.matches) on!.lift.animate([{ opacity: 0 }, { opacity: 1 }], 120);
    };
    const back = () => { if (!on) return; pace(); run.goal = 0; veil.dataset.on = "0"; start(); };
    /** To the next one without going back out: the board travels, or one slides off as the other slides on. */
    const step = (d: 1 | -1) => {
      if (!on || run.goal === 0) return;
      const old = on, it = ITEMS[(ITEMS.indexOf(old.it) + d + ITEMS.length) % ITEMS.length]!, ghost = old.lift, by = old.way === "fill" ? box.clientWidth : 90;
      cards.get(old.it.id)!.dataset.out = "0"; ghost.inert = true;
      const at = ghost.style.transform, ms = calm.matches ? 1 : set.pace === "quick" ? 200 : 320, ease = "cubic-bezier(.2,.8,.2,1)";
      ghost.animate([{ transform: at, opacity: 1 }, { transform: `translateX(${-d * by}px) ${at}`, opacity: old.way === "fill" ? 1 : 0 }], { duration: ms, easing: ease, fill: "forwards" }).onfinish = () => { ghost.remove(); old.drop(); };
      raise(it, old.way); run.p = run.goal = 1; run.v = 0; on!.from = old.there; hop.p = hop.v = 0; hop.goal = 1; pace(); paint(); start();
      const to = on!.lift.style.transform; on!.lift.animate([{ transform: `translateX(${d * by}px) ${to}`, opacity: old.way === "fill" ? 1 : 0 }, { transform: to, opacity: 1 }], { duration: ms, easing: ease });
    };
    /** The bar pulled down lets go of it: it follows the hand, and goes home or springs back when let go. */
    const pull = (bar: HTMLElement) => {
      let y0 = 0, id = -1, y = 0, t = 0, v = 0;
      bar.onpointerdown = (e) => { if ((e.target as Element).closest("button")) return; id = e.pointerId; bar.setPointerCapture(id); y0 = y = e.clientY; t = e.timeStamp; v = 0; };
      bar.onpointermove = (e) => { if (e.pointerId !== id) return; const far = box.clientHeight * 0.7, dt = Math.max(1, e.timeStamp - t); v = mix(v, (e.clientY - y) / dt / far * 1000, 0.5); y = e.clientY; t = e.timeStamp; cancelAnimationFrame(raf); raf = last = 0; run.p = Math.max(0.1, Math.min(1, 1 - (y - y0) / far)); run.goal = 1; paint(); };
      bar.onpointerup = bar.onpointercancel = (e) => { if (e.pointerId !== id) return; id = -1; if (y - y0 < 4) return; pace(); run.v = -v; if (/* a flick, or more than a quarter of the way */ (v > 1.2 && y - y0 > 60) || run.p < 0.72) back(); else start(); };
    };

    // The board itself: drag, wheel and pinch. A press that doesn't move is a tap on what is under it.
    const fingers = new Map<number, { x: number; y: number }>(); let moved = 0;
    const at = (e: { clientX: number; clientY: number }) => { const r = box.getBoundingClientRect(); return { x: e.clientX - r.x, y: e.clientY - r.y }; };
    const zoom = (x: number, y: number, f: number) => { const z = Math.min(2, Math.max(0.15, view.z * f)), k = z / view.z; view = { z, x: x - (x - view.x) * k, y: y - (y - view.y) * k }; paint(); };
    const down = (e: PointerEvent) => { if (on?.lift.contains(e.target as Node)) return; if (on && run.goal === 1) { back(); return; } fingers.set(e.pointerId, at(e)); if (fingers.size === 1) moved = 0; box.setPointerCapture(e.pointerId); };
    const move = (e: PointerEvent) => {
      const was = fingers.get(e.pointerId); if (!was) return; const p = at(e), other = [...fingers].find(([k]) => k !== e.pointerId)?.[1]; fingers.set(e.pointerId, p); moved += Math.hypot(p.x - was.x, p.y - was.y);
      if (on || moved < 5) return;
      if (other) zoom(other.x, other.y, Math.hypot(p.x - other.x, p.y - other.y) / Math.max(1, Math.hypot(was.x - other.x, was.y - other.y))); else { view = { ...view, x: view.x + p.x - was.x, y: view.y + p.y - was.y }; paint(); }
    };
    const up = (e: PointerEvent) => {
      const p = fingers.get(e.pointerId); fingers.delete(e.pointerId); if (!p || moved >= 5 || e.type === "pointercancel") return;
      const it = ITEMS.find((i) => { const b = seen(i, view); return p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h; }); if (it) go(it);
    };
    const wheel = (e: WheelEvent) => { if (on) return; e.preventDefault(); const p = at(e); zoom(p.x, p.y, Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015))); };
    const keys = (e: KeyboardEvent) => { if (!on) return; if (e.key === "Escape") { e.preventDefault(); back(); } else if (e.altKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) { e.preventDefault(); step(e.key === "ArrowLeft" ? -1 : 1); } };
    const size = () => { const it = on?.it, way = on?.way; clear(); fit(); if (it && run.goal === 1) { raise(it, way!); run.p = 1; run.v = 0; } paint(); };
    box.addEventListener("pointerdown", down); box.addEventListener("pointermove", move); box.addEventListener("pointerup", up); box.addEventListener("pointercancel", up);
    box.addEventListener("wheel", wheel, { passive: false }); addEventListener("keydown", keys);
    const wide = new ResizeObserver(size); wide.observe(box);
    return () => { wide.disconnect(); removeEventListener("keydown", keys); cancelAnimationFrame(raf); clear(); drops.forEach((d) => d()); box.replaceChildren(); };
  }, [tell]);
  return <div ref={host} className="fm-board" tabIndex={-1} />;
}

function Page() {
  const [way, setWay] = useState<Way>("fly"), [pace, setPace] = useState<keyof typeof PACE>("quick"), [on, setOn] = useState(false);
  const [theme, setTheme] = useState(() => (matchMedia("(prefers-color-scheme: light)").matches ? "daylight" : "default"));
  set.way = way; set.pace = pace;
  useEffect(() => { const t = presetPrefs(THEME_PRESETS.find((x) => x.id === theme)!) as unknown as ThemePrefs; paintTheme(t); wearTheme(paletteOf(t)); }, [theme]);
  return (
    <div className="fm">
      <nav className="fm-top" aria-label="Design page">
        <h1>Focus mode</h1>
        <div className="fm-ways" role="group" aria-label="Which way">{WAYS.map((w) => <button key={w.v} type="button" aria-pressed={way === w.v} onClick={() => setWay(w.v)}>{w.name}</button>)}</div>
        <div className="fm-ways" role="group" aria-label="Speed">{(["quick", "calm"] as const).map((p) => <button key={p} type="button" aria-pressed={pace === p} onClick={() => setPace(p)}>{p === "quick" ? "Quick" : "Calm"}</button>)}</div>
        <select aria-label="Theme" value={theme} onChange={(e) => setTheme(e.target.value)}>{THEME_PRESETS.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</select>
        <p className="fm-says">{WAYS.find((w) => w.v === way)!.says}</p>
      </nav>
      <div className="relative flex min-h-0 flex-1 flex-col"><Board tell={setOn} />{!on && <div className="fm-tip">Tap a card to focus on it</div>}</div>
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<Page />);

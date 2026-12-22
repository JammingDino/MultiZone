// Design page: the Grid's cards and widgets in every built-in theme, with made-up chats. Everything drawn is the app's own
// (components/Board/cardFace.ts and CardThread.tsx, lib/gridTheme.ts, styles.css), so it shows what a board shows.
import "../../styles.css";
import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { drawFace, drawWidgetFace, makeFace, makeWidgetFace, type FaceWords, type WidgetWords } from "../../components/Board/cardFace";
import { threadIn } from "../../components/Board/CardThread";
import { paletteOf, wearTheme } from "../../lib/gridTheme";
import { THEME_PRESETS, presetPalette, presetPrefs } from "../../lib/themes";
import { paintTheme } from "../../lib/themeDom";
import type { Message, Zone } from "../../lib/types";
import { useApp, type ThemePrefs } from "../../store/app";

useApp.setState({ zones: [{ id: "z-work", name: "Work", accentColor: "#5b8def", model: "a cloud model" }, { id: "z-home", name: "Home", accentColor: "#3fb68b", model: "a local model" }] as unknown as Zone[] });
const WORK = "#5b8def", HOME = "#3fb68b", STUDY = "#c77dff", now = Date.now(), min = 60_000;
const CHATS: FaceWords[] = [
  { title: "Tidy the notes folder", state: "needs", word: "Needs you: Write", line: "Wants to write 14 files into notes/", zone: HOME, at: now },
  { title: "Timeline to March", state: "working", word: "Working", line: "Reading the venue emails", zone: WORK, at: now - 2 * min },
  { title: "Literature review for the thesis", state: "done", word: "Done: new answer", line: "Summarised 12 papers in a table", zone: STUDY, at: now - 8 * min },
  { title: "Trip budget", state: "idle", word: "Idle", line: "A spreadsheet of costs", zone: HOME, at: now - 60 * min },
  { title: "Stats for the method chapter", state: "failed", word: "Stopped: an error", line: "The R script failed at line 40", zone: STUDY, at: now - 20 * min },
  { title: "Pick a chart style", state: "finished", word: "Finished", line: "Chose the slate theme", zone: WORK, at: now - 26 * 60 * min },
];
const rows = CHATS.map((c) => ({ title: c.title, word: c.word, state: c.state, when: "" }));
const WIDGETS: WidgetWords[] = [
  { kind: "chats", title: "Chats", count: "11", tone: "done", rows: rows.slice(0, 4), more: 7, lines: [], empty: "" },
  { kind: "needs", title: "Needs you", count: "1", tone: "needs", rows: [{ ...rows[0]!, word: "Wants to write 14 files" }], more: 0, lines: [], empty: "" },
  { kind: "spend", title: "Today's spend", count: "", tone: "done", rows: [], more: 0, big: "$2.18", sub: "$0.41 more than yesterday", lines: [], days: [0.4, 0.9, 0.6, 1.4, 1.1, 1.77, 2.18].map((v, i) => ({ v, money: `$${v.toFixed(2)}`, name: "MTWTFSS"[i]! })), empty: "" },
  { kind: "goal", title: "Trip plan for March", count: "", chip: { state: "working", word: "3 working" }, big: "3", of: "of 7 done", tone: "working", rows: [], more: 0, lines: [], steps: { done: 3, working: 3, of: 7 }, empty: "" },
];

let n = 0;
const msg = (chatId: string, role: Message["role"], text: string, extra: Partial<Message> = {}): Message => ({
  id: `m${++n}`, chatId, role, content: JSON.stringify([{ type: "text", text }]), toolCalls: null, toolCallId: null, reasoning: null,
  zoneId: null, activeZoneId: role === "assistant" ? "z-home" : null, edited: false, createdAt: 1_766_200_000_000 + n * 60_000, ...extra,
} as Message);
const call = (name: string, args: object) => ({ toolCalls: JSON.stringify([{ id: name, type: "function", function: { name, arguments: JSON.stringify(args) } }]) });
const THREADS: Message[][] = [[
  msg("c0", "user", "Sort the notes folder by topic and drop the duplicates."),
  msg("c0", "assistant", "", call("list_dir", { path: "notes/" })),
  msg("c0", "tool", "48 files", { toolCallId: "list_dir", activeZoneId: null }),
  msg("c0", "assistant", "I've grouped the **48 notes** into 6 topics:\n\n- Trip planning (12)\n- Thesis (9)\n- House (8)\n- Recipes, Bench, Misc\n\n4 are duplicates. To move them I need to write to `notes/`. Shall I go ahead?"),
], [
  msg("c1", "user", "Lay out every booking deadline before the trip in March."),
  msg("c1", "assistant", "", { activeZoneId: "z-work", ...call("web_search", { query: "Queenstown lodge deposit deadline" }) }),
  msg("c1", "tool", "3 results", { toolCallId: "web_search", activeZoneId: null }),
  msg("c1", "assistant", "Found 5 so far:\n\n| What | By |\n|---|---|\n| Flights | 12 Jan |\n| Lodge deposit | 20 Jan |\n| Car | 1 Feb |\n\nChecking the venue emails for the rest.", { activeZoneId: "z-work" }),
]];

const SIZE = [[104, 76], [230, 130], [380, 400]] as const;
/** Chat card `i` as a board draws it at level `lv`. */
function Card({ i, lv }: { i: number; lv: 0 | 1 | 2 }) {
  const at = useRef<HTMLDivElement>(null), [w, h] = SIZE[lv];
  useEffect(() => {
    const f = makeFace(), c = CHATS[i]!;
    Object.assign(f.el.dataset, { lv, room: "2", state: c.state, tone: c.state });
    f.el.style.cssText = `width:${w}px;height:${h}px;border-radius:12px`;
    drawFace(f, lv, c); at.current!.replaceChildren(f.el);
    if (lv < 2) return;
    f.el.dataset.deep = "1"; const body = document.createElement("div"); body.className = "mz-gc-thread"; f.head.after(body);
    const t = threadIn(body); t.draw({ chatId: `c${i}`, rows: THREADS[i]!, w, h: h - 34, at: now });
    return t.drop;
  }, [i, lv, w, h]);
  return <div ref={at} className="relative" style={{ width: w, height: h }} />;
}
function Widget({ i }: { i: number }) {
  const at = useRef<HTMLDivElement>(null);
  useEffect(() => { const f = makeWidgetFace(); f.el.dataset.lv = "2"; f.el.style.cssText = "width:250px;height:180px;border-radius:12px"; drawWidgetFace(f, 2, WIDGETS[i]!); at.current!.replaceChildren(f.el); }, [i]);
  return <div ref={at} className="relative" style={{ width: 250, height: 180 }} />;
}

function Page() {
  const [id, setId] = useState(() => (matchMedia("(prefers-color-scheme: light)").matches ? "daylight" : "default"));
  useEffect(() => { const t = presetPrefs(THEME_PRESETS.find((x) => x.id === id)!) as unknown as ThemePrefs; paintTheme(t); wearTheme(paletteOf(t)); }, [id]);
  const label = "px-1 text-[11px] font-medium text-[var(--color-text-muted)]", line = "flex flex-wrap items-start gap-4";

  return (
    <div className="min-h-dvh bg-[var(--color-bg)] text-[var(--color-text)]">
      <header className="flex flex-col gap-2 border-b border-[var(--color-border)] px-4 py-3">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h1 className="text-base font-semibold">Grid cards and widgets</h1>
          <span className="text-xs text-[var(--color-text-muted)]">Pick a theme: the cards take its colours.</span>
        </div>
        <div role="radiogroup" aria-label="Theme" className="flex gap-1 overflow-x-auto pb-1">
          {THEME_PRESETS.map((t) => { const pp = presetPalette(t); return (
            <button key={t.id} role="radio" type="button" aria-checked={id === t.id} onClick={() => setId(t.id)}
              className={`flex shrink-0 items-center gap-1.5 rounded-full py-1 pl-1 pr-2.5 text-xs ${id === t.id ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-panel)] hover:bg-[var(--color-panel-hover)]"}`}>
              <span aria-hidden className="h-5 w-5 rounded-full" style={{ background: `linear-gradient(135deg, ${pp.panel} 50%, ${pp.accent} 50%)`, boxShadow: `inset 0 0 0 1px ${pp.border}` }} />{t.name}
            </button>); })}
        </div>
      </header>
      <main className="flex flex-col gap-4 p-4" style={{ backgroundImage: "radial-gradient(color-mix(in srgb, var(--color-text) 14%, transparent) 1px, transparent 1px)", backgroundSize: "22px 22px" }}>
        <span className={label}>Close up: the real chat</span><div className={line}><Card i={0} lv={2} /><Card i={1} lv={2} /></div>
        <span className={label}>Middle</span><div className={line}>{CHATS.map((c, i) => <Card key={c.title} i={i} lv={1} />)}</div>
        <span className={label}>Far out</span><div className={line}>{CHATS.map((c, i) => <Card key={c.title} i={i} lv={0} />)}</div>
        <span className={label}>Widgets</span><div className={line}>{WIDGETS.map((w, i) => <Widget key={w.kind} i={i} />)}</div>
      </main>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Page />);

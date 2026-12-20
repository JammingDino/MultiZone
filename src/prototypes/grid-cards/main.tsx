// Design page: the Grid's cards and widgets today (fixed colours) beside the theme-coloured redesign, in every built-in theme.
import "../../styles.css";
import "./cards.css";
import { useEffect, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { Bell, CircleDollarSign, Flag, List } from "lucide-react";
import { cardTone } from "../../lib/gridCards";
import type { ThemePrefs } from "../../store/app";
import { THEME_PRESETS, presetPalette, presetPrefs } from "../../lib/themes";
import { paintTheme } from "../../lib/themeDom";
import type { GridPalette } from "../../lib/gridTheme";
import { ChatCard, Widgets, type SampleChat } from "./Cards";
import { RealChatCard } from "./RealChat";

const Z = { work: { name: "Work", colour: "#5b8def" }, home: { name: "Home", colour: "#3fb68b" }, study: { name: "Study", colour: "#c77dff" } };
const CHATS: SampleChat[] = [
  { title: "Tidy the notes folder", state: "needs", word: "Needs you: Write", doing: "Wants to write 14 files into notes/", zone: Z.home, ago: "now",
    tail: [{ who: "You", text: "Sort these by topic and drop the duplicates." }, { who: "Claude", text: "I've grouped them into 6 topics. To move them I need to write to notes/, okay?" }] },
  { title: "Timeline to March", state: "working", word: "Working", doing: "Reading the venue emails", zone: Z.work, ago: "2m",
    tail: [{ who: "You", text: "Lay out every booking deadline before the trip." }, { who: "Claude", text: "Found 5 so far. Checking the venue emails for the deposit dates…" }] },
  { title: "Literature review for the thesis", state: "done", word: "Done: new answer", doing: "Summarised 12 papers in a table", zone: Z.study, ago: "8m",
    tail: [{ who: "Claude", text: "Here's the table of all 12, with the 3 that disagree marked." }] },
  { title: "Trip budget", state: "idle", word: "Idle", doing: "Last: a spreadsheet of costs", zone: Z.home, ago: "1h" },
  { title: "Stats for the method chapter", state: "failed", word: "Stopped: an error", doing: "The R script failed at line 40", zone: Z.study, ago: "20m" },
  { title: "Pick a chart style", state: "finished", word: "Finished", doing: "Chose the slate theme", zone: Z.work, ago: "yesterday" },
];

/** Today's card, as chatCards.ts draws it: cardTone's fixed colours, a one-line clipped name and a dot. */
function TodayCard({ c, light, level }: { c: SampleChat; light: boolean; level: 0 | 1 | 2 }) {
  const t = cardTone(c.word, light), w = [132, 220, 300][level];
  return (
    <div className="flex flex-col gap-1 rounded-[12px] p-3" style={{ width: w, background: t.fill, boxShadow: `inset 0 0 0 ${t.edgeW}px ${t.edge}`, color: t.text }}>
      <div className="flex min-w-0 items-center gap-1.5 text-[13px] font-semibold"><span className="h-2 w-2 shrink-0 rounded-full" style={{ background: c.state === "idle" || c.state === "finished" ? "transparent" : t.word, boxShadow: `inset 0 0 0 1.5px ${t.word}` }} /><span className="truncate">{c.title}</span></div>
      {level > 0 && <span className="truncate text-[12px]" style={{ color: t.word }}>{c.word}</span>}
      {level === 2 && c.tail && <p className="line-clamp-3 text-[11.5px]" style={{ color: t.word }}>{c.tail[c.tail.length - 1]!.text}</p>}
    </div>
  );
}
function TodayWidgets({ light }: { light: boolean }) {
  const plain = cardTone("idle", light), needs = cardTone("needs", light), work = cardTone("working", light);
  const box = (t: typeof plain) => ({ background: t.fill, boxShadow: `inset 0 0 0 ${t.edgeW}px ${t.edge}`, color: t.text });
  return (<>
    <div className="flex w-[200px] flex-col gap-2 rounded-[12px] p-3 text-[12px]" style={box(cardTone("done", light))}><div className="flex items-center gap-1.5 font-semibold"><List size={14} />Chats<span className="ml-auto">11</span></div>{CHATS.slice(0, 3).map((c) => <span key={c.title} className="truncate">• {c.title}</span>)}<span>8 more</span></div>
    <div className="flex w-[200px] flex-col gap-2 rounded-[12px] p-3 text-[12px]" style={box(needs)}><div className="flex items-center gap-1.5 font-semibold"><Bell size={14} />Needs you<span className="ml-auto" style={{ color: needs.word }}>1</span></div><span className="truncate">• Tidy the notes folder</span></div>
    <div className="flex w-[180px] flex-col gap-1 rounded-[12px] p-3 text-[12px]" style={box(cardTone("done", light))}><div className="flex items-center gap-1.5 truncate font-semibold"><CircleDollarSign size={14} />Today's s…</div><span className="text-[22px] font-semibold">$0.00</span></div>
    <div className="flex w-[200px] flex-col gap-2 rounded-[12px] p-3 text-[12px]" style={box(work)}><div className="flex items-center gap-1.5 font-semibold"><Flag size={14} /><span className="truncate">Trip pla…</span><span className="ml-auto" style={{ color: work.word }}>3 of 7</span></div><span className="h-1.5 rounded-full" style={{ background: `linear-gradient(90deg, ${work.edge} 43%, ${work.fill} 43%)` }} /><span style={{ color: work.word }}>3 working</span></div>
  </>);
}

function Page() {
  const [id, setId] = useState(() => (matchMedia("(prefers-color-scheme: light)").matches ? "daylight" : "default"));
  const [view, setView] = useState<"new" | "today" | "both">("both");
  const preset = THEME_PRESETS.find((x) => x.id === id)!;
  const prefs = presetPrefs(preset);
  useEffect(() => { paintTheme(prefs as unknown as ThemePrefs); }, [id]); // eslint-disable-line react-hooks/exhaustive-deps
  const p: GridPalette = useMemo(() => ({ ...presetPalette(preset), mode: prefs.mode === "light" ? "light" : "dark", accent: prefs.accent }), [id]); // eslint-disable-line react-hooks/exhaustive-deps
  const light = p.mode === "light";
  const label = "px-1 text-[11px] font-medium uppercase tracking-wide text-[var(--color-text-muted)]";
  const dots = { backgroundImage: "radial-gradient(color-mix(in srgb, var(--color-text) 14%, transparent) 1px, transparent 1px)", backgroundSize: "22px 22px" };

  const side = (which: "today" | "new") => (
    <section className="flex min-w-0 flex-1 flex-col gap-4 rounded-2xl p-4" style={dots}>
      <h2 className="text-sm font-semibold">{which === "today" ? "Today" : "New: coloured by the theme"}</h2>
      {([2, 1, 0] as const).map((lv) => (
        <div key={lv} className="flex flex-col gap-2">
          <span className={label}>{["Far out", "Middle", which === "new" ? "Close up: the real chat" : "Close up"][lv]}</span>
          <div className="flex flex-wrap items-start gap-3">
            {(lv === 2 ? CHATS.slice(0, which === "new" ? 2 : 3) : CHATS).map((c, i) => which === "today" ? <TodayCard key={c.title} c={c} light={light} level={lv} />
              : lv === 2 ? <RealChatCard key={c.title} chatId={`c${i}`} title={c.title} state={c.state} word={c.word} zone={c.zone} p={p} /> : <ChatCard key={c.title} c={c} level={lv} p={p} />)}
          </div>
        </div>
      ))}
      <span className={label}>Widgets</span>
      <div className="flex flex-wrap items-start gap-3">{which === "today" ? <TodayWidgets light={light} /> : <Widgets chats={CHATS} p={p} />}</div>
    </section>
  );

  return (
    <div className="min-h-dvh bg-[var(--color-bg)] text-[var(--color-text)]">
      <header className="flex flex-col gap-2 border-b border-[var(--color-border)] px-4 py-3">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h1 className="text-base font-semibold">Grid cards and widgets</h1>
          <span className="text-xs text-[var(--color-text-muted)]">Pick a theme: the new cards take its colours, today's stay the same.</span>
        </div>
        <div role="radiogroup" aria-label="Theme" className="flex gap-1 overflow-x-auto pb-1">
          {THEME_PRESETS.map((t) => { const pp = presetPalette(t); return (
            <button key={t.id} role="radio" type="button" aria-checked={id === t.id} onClick={() => setId(t.id)}
              className={`flex shrink-0 items-center gap-1.5 rounded-full py-1 pl-1 pr-2.5 text-xs ${id === t.id ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-panel)] hover:bg-[var(--color-panel-hover)]"}`}>
              <span aria-hidden className="h-5 w-5 rounded-full" style={{ background: `linear-gradient(135deg, ${pp.panel} 50%, ${pp.accent} 50%)`, boxShadow: `inset 0 0 0 1px ${pp.border}` }} />{t.name}
            </button>); })}
        </div>
        <div role="tablist" aria-label="Show" className="flex gap-1 text-xs narrow:flex">
          {(["both", "new", "today"] as const).map((v) => <button key={v} role="tab" type="button" aria-selected={view === v} onClick={() => setView(v)} className={`rounded-full px-3 py-1 ${view === v ? "bg-[var(--color-panel-hover)] font-medium" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel)]"}`}>{{ both: "Side by side", new: "New only", today: "Today only" }[v]}</button>)}
        </div>
      </header>
      <main className="flex flex-wrap gap-4 p-4 narrow:flex-col">
        {view !== "today" && side("new")}
        {view !== "new" && side("today")}
      </main>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<Page />);

// The Grid's cards and widgets restyled from the theme (lib/gridTheme.ts). These are the markup and classes the board's
// DOM cards (chatCards.ts) take on; the far-out canvas cards paint with the same gridTone numbers.
import type { LucideIcon } from "lucide-react";
import { AlertTriangle, Bell, Check, CircleDollarSign, Flag, Hand, List, Lock, Zap } from "lucide-react";
import type { CardState } from "../../lib/gridCards";
import { gridTone, type GridPalette } from "../../lib/gridTheme";

export interface SampleChat { title: string; state: CardState; word: string; doing?: string; zone: { name: string; colour: string }; tail?: { who: string; text: string }[]; ago: string }

const ICON: Partial<Record<CardState, LucideIcon>> = { needs: Hand, done: Check, failed: AlertTriangle, locked: Lock };

/** A card's state as a chip: colour plus a word and an icon, never colour alone. Working shows three dots that breathe. */
function StateChip({ state, word, p }: { state: CardState; word: string; p: GridPalette }) {
  const t = gridTone(state, p), Icon = ICON[state];
  return (
    <span className="inline-flex max-w-full items-center gap-1 rounded-full px-1.5 py-0.5 text-[10.5px] font-medium leading-none" style={{ background: t.chip, color: t.word }}>
      {state === "working" ? <span aria-hidden className="mz-gcard-dots inline-flex gap-[2px]"><i /><i /><i /></span> : Icon ? <Icon size={11} strokeWidth={2.25} aria-hidden /> : <span aria-hidden className="h-1.5 w-1.5 rounded-full" style={{ background: t.word }} />}
      <span className="truncate">{word}</span>
    </span>
  );
}

/** A card's shell: the state's fill and edge, a soft ring for needs and working, a lift on light themes. */
function shell(state: CardState, p: GridPalette): React.CSSProperties {
  const t = gridTone(state, p), light = p.mode === "light";
  const lift = light ? "0 1px 2px rgb(0 0 0 / 0.06), 0 6px 16px -6px rgb(0 0 0 / 0.12)" : "0 8px 24px -12px rgb(0 0 0 / 0.6)";
  return { background: t.fill, color: t.text, boxShadow: `inset 0 0 0 ${t.edgeW}px ${t.edge}, ${t.glow ? `0 0 0 4px color-mix(in srgb, ${t.glow} 45%, transparent), ` : ""}${lift}`, ["--gc-glow" as string]: t.glow ?? "transparent", ["--gc-accent" as string]: t.edge };
}

/** One chat card at one of the three distances: far (name and state), middle (+ what it is doing), near (+ its last words). */
export function ChatCard({ c, level, p }: { c: SampleChat; level: 0 | 1 | 2; p: GridPalette }) {
  const t = gridTone(c.state, p), w = [132, 220, 300][level];
  return (
    <div className={`mz-gcard relative flex flex-col overflow-hidden rounded-[14px] ${c.state === "needs" ? "mz-gcard-needs" : ""}`} style={{ ...shell(c.state, p), width: w, padding: level ? 12 : 9, gap: level ? 8 : 6 }}>
      <div className="flex min-w-0 items-start gap-1.5">
        <span aria-hidden className="mt-[5px] h-2 w-2 shrink-0 rounded-full" style={{ background: c.zone.colour }} title={c.zone.name} />
        <span className={`min-w-0 flex-1 font-semibold leading-snug ${level ? "line-clamp-2 text-[13px]" : "line-clamp-2 text-[12px]"}`}>{c.title}</span>
      </div>
      <div className="flex min-w-0 items-center gap-1.5"><StateChip state={c.state} word={level ? c.word : c.word.split(":")[0]!} p={p} />{level > 0 && <span className="ml-auto shrink-0 text-[10.5px]" style={{ color: gridTone("idle", p).word }}>{c.ago}</span>}</div>
      {level > 0 && c.doing && <p className="line-clamp-2 text-[11.5px] leading-snug" style={{ color: t.word === t.text ? undefined : gridTone("idle", p).word }}>{c.doing}</p>}
      {level === 2 && c.tail && (
        <div className="flex flex-col gap-1.5 border-t pt-2" style={{ borderColor: `color-mix(in srgb, ${t.edge} 40%, transparent)` }}>
          {c.tail.map((m, i) => (
            <p key={i} className="line-clamp-3 text-[11.5px] leading-snug"><span className="mr-1 font-medium" style={{ color: m.who === "You" ? gridTone("idle", p).word : p.accent }}>{m.who}</span>{m.text}</p>
          ))}
          <p className="text-[10.5px]" style={{ color: gridTone("idle", p).word }}>{c.zone.name}</p>
        </div>
      )}
      {c.state === "working" && <span aria-hidden className="mz-gcard-run absolute inset-x-0 bottom-0 h-[2px]" />}
    </div>
  );
}

function WidgetHead({ Icon, title, count, p, tone = "done" }: { Icon: LucideIcon; title: string; count?: string; p: GridPalette; tone?: CardState }) {
  const t = gridTone(tone, p);
  return (
    <div className="flex min-w-0 items-center gap-2">
      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md" style={{ background: t.chip, color: t.word }}><Icon size={14} strokeWidth={2} /></span>
      <span className="min-w-0 flex-1 truncate text-[13px] font-semibold">{title}</span>
      {count && <span className="shrink-0 rounded-full px-1.5 py-0.5 text-[10.5px] font-semibold tabular-nums" style={{ background: t.chip, color: t.word }}>{count}</span>}
    </div>
  );
}

export function Widgets({ chats, p }: { chats: SampleChat[]; p: GridPalette }) {
  const box = "mz-gcard flex w-[230px] flex-col gap-2.5 rounded-[14px] p-3";
  const needs = chats.filter((c) => c.state === "needs"), muted = gridTone("idle", p).word;
  const spend = [0.4, 0.9, 0.6, 1.4, 1.1, 2.2, 1.7], max = Math.max(...spend);
  return (<>
    <div className={box} style={shell("done", p)}>
      <WidgetHead Icon={List} title="Chats" count={String(chats.length)} p={p} />
      <ul className="flex flex-col gap-1">{chats.slice(0, 4).map((c) => (
        <li key={c.title} className="flex min-w-0 items-center gap-2 rounded-md px-1 py-0.5 text-[12px]">
          <span aria-hidden className="h-2 w-2 shrink-0 rounded-full" style={{ background: gridTone(c.state, p).edge }} />
          <span className="min-w-0 flex-1 truncate">{c.title}</span><span className="shrink-0 text-[10.5px]" style={{ color: gridTone(c.state, p).word }}>{c.word.split(":")[0]}</span>
        </li>))}</ul>
      <span className="text-[11px]" style={{ color: muted }}>{chats.length - 4} more</span>
    </div>
    <div className={`${box} ${needs.length ? "mz-gcard-needs" : ""}`} style={shell(needs.length ? "needs" : "idle", p)}>
      <WidgetHead Icon={Bell} title="Needs you" count={String(needs.length)} p={p} tone={needs.length ? "needs" : "idle"} />
      {needs.map((c) => <div key={c.title} className="flex flex-col gap-0.5 text-[12px]"><span className="truncate font-medium">{c.title}</span><span className="text-[11px]" style={{ color: gridTone("needs", p).word }}>{c.doing}</span></div>)}
    </div>
    <div className={box} style={shell("done", p)}>
      <WidgetHead Icon={CircleDollarSign} title="Today's spend" p={p} />
      <div className="flex items-end justify-between gap-2">
        <span className="text-[26px] font-semibold leading-none tabular-nums">$2.18</span>
        <svg width="84" height="28" viewBox="0 0 84 28" aria-hidden><polyline fill="none" stroke={p.accent} strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" points={spend.map((v, i) => `${i * 14},${26 - (v / max) * 24}`).join(" ")} /></svg>
      </div>
      <span className="text-[11px]" style={{ color: muted }}>$0.41 more than yesterday · 9 chats</span>
    </div>
    <div className={box} style={shell("working", p)}>
      <WidgetHead Icon={Flag} title="Trip plan for March" count="3 of 7" p={p} tone="working" />
      <div className="flex gap-[3px]" aria-label="3 of 7 done, 3 working">{Array.from({ length: 7 }, (_, i) => <span key={i} className={`h-1.5 flex-1 rounded-full ${i >= 3 && i < 6 ? "mz-gcard-seg" : ""}`} style={{ background: i < 3 ? p.accent : i < 6 ? `color-mix(in srgb, ${p.accent} 45%, transparent)` : `color-mix(in srgb, ${p.text} 14%, transparent)` }} />)}</div>
      <span className="text-[11px]" style={{ color: gridTone("working", p).word }}>3 working · 1 left to start</span>
    </div>
    <div className={box} style={shell("idle", p)}>
      <WidgetHead Icon={Zap} title="Morning summary" count="On" p={p} />
      <div className="flex items-center gap-[3px]" aria-label="Last 10 runs, 9 fine, 1 failed">{[1, 1, 1, 1, 0, 1, 1, 1, 1, 1].map((ok, i) => <span key={i} className="h-3 flex-1 rounded-sm" style={{ background: ok ? `color-mix(in srgb, ${p.accent} 70%, transparent)` : gridTone("failed", p).edge }} />)}</div>
      <span className="text-[11px]" style={{ color: muted }}>Next at 7:30 tomorrow · last ran 7:30 today</span>
    </div>
  </>);
}

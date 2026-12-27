import { rovingKeyDown } from "@/lib/keyboard";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Brain,
  ChevronLeft,
  ChevronRight,
  ClipboardList,
  Ban,
  BookOpen,
  CheckCircle2,
  FileText,
  Flag,
  MessageSquare,
  Pause,
  Play,
  Search,
  User,
  Wrench,
  Users,
} from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { prettyJson, readJson } from "@/lib/exactJson";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { buildTrace } from "@/lib/exportTrace";
import { CHROME_ACTIVE, CHROME_OUTLINED } from "@/lib/chrome";
import type { Message, SessionEvent } from "@/lib/types";
import { ToolVisual, hasToolVisual } from "@/components/Message/visuals/ToolVisual";
import {
  CATEGORY_LABEL,
  categoryOf,
  foldRemoved,
  REMOVED_KIND,
  matches,
  noMarks,
  place,
  plainLabel,
  runStats,
  toolLine,
  turnSummaries,
  type Category,
  type Placed,
  type ReplayEntry,
} from "@/lib/replayModel";

/**
 * Replay (0.12.2) — stepping through a past session at your own pace.
 *
 * Distinct from re-reading the transcript, which is the answer's account of
 * itself: this is the record of what actually happened and in what order,
 * including the parts the transcript never had — an approval you declined, a
 * zone that switched mid-turn, a tool that failed, a plan you edited before
 * approving. It is also the transcript (0.12.3): what you asked, each answer,
 * and every tool call with its arguments and output sit in the same timeline.
 *
 * 0.22 reads it the way DeepSeek Harness's trajectory view and Kilo Code's task
 * timeline do: the run's numbers on top (duration, turns, calls, problems,
 * files) with a search; a strip of the whole run coloured by what each moment
 * was, to jump anywhere; the list grouped into turns, each tool step one line
 * (`tool (args) → result`); and the selected moment split into Summary,
 * Arguments, Output and Timing.
 *
 * Play is deliberately a fixed cadence rather than the original timings: a
 * faithful replay of a nine-minute turn takes nine minutes. Stepping is what
 * this is for; play is for skimming.
 */
const CATEGORY_COLOR: Record<Category, string> = {
  you: "bg-[var(--color-accent)]",
  answer: "bg-[var(--color-text-muted)]",
  tool: "bg-sky-500",
  file: "bg-emerald-500",
  problem: "bg-[var(--color-danger)]",
  plan: "bg-violet-500",
  context: "bg-amber-400",
  run: "bg-[var(--color-border)]",
};

type Tab = "summary" | "args" | "output" | "timing";

export function ReplayView({ chatId, onClose }: { chatId: string; onClose: () => void }) {
  const [events, setEvents] = useState<SessionEvent[] | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [cats, setCats] = useState<Set<Category>>(new Set());
  const [query, setQuery] = useState("");
  const [folded, setFolded] = useState<Set<number>>(new Set());
  const [tab, setTab] = useState<Tab>("summary");
  // A sub-chat's prompts are its lead's, not the person's.
  const who = useApp((s) => (s.chats.find((c) => c.id === chatId)?.parentChatId ? "Lead" : "You"));
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let alive = true;
    void api
      .listSessionEvents(chatId)
      .then((e) => alive && setEvents(e))
      .catch(() => alive && setEvents([]));
    // The transcript is fetched rather than read from the store so a replay opened
    // on a chat whose messages were never loaded (a subchat, say) is complete.
    void api
      .getMessages(chatId)
      .then((m) => alive && setMessages(m))
      .catch(() => alive && setMessages([]));
    return () => {
      alive = false;
    };
  }, [chatId]);

  const placed = useMemo(() => place(foldRemoved(mergeTimeline(events ?? [], messages, who))), [events, messages, who]);
  const stats = useMemo(() => runStats(placed), [placed]);
  const turns = useMemo(() => turnSummaries(placed), [placed]);
  const filtered = useMemo(
    () => placed.filter((p) => (cats.size === 0 || cats.has(categoryOf(p.entry.kind))) && matches(p.entry, query)),
    [placed, cats, query],
  );
  const filteredSet = useMemo(() => new Set(filtered), [filtered]);
  // What the list shows and the arrows step through: a folded turn keeps only its header.
  const shown = useMemo(() => filtered.filter((p) => !folded.has(p.turn)), [filtered, folded]);
  const places = useMemo(() => new Map(shown.map((p, i) => [p, i])), [shown]);

  // Auto-advance, stopping of its own accord at the end rather than looping —
  // a replay that starts again from the top is indistinguishable from one that
  // never finished.
  useEffect(() => {
    if (!playing) return;
    const t = window.setInterval(() => {
      setIndex((i) => {
        if (i >= shown.length - 1) {
          setPlaying(false);
          return i;
        }
        return i + 1;
      });
    }, 700);
    return () => window.clearInterval(t);
  }, [playing, shown.length]);

  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const start = placed[0]?.entry.at ?? 0;
  const at = Math.min(index, Math.max(0, shown.length - 1));
  const current: Placed | undefined = shown[at];
  const present = useMemo(() => [...new Set(placed.map((p) => categoryOf(p.entry.kind)))], [placed]);

  const jumpTo = (p: Placed) => {
    setPlaying(false);
    setFolded((f) => (f.has(p.turn) ? new Set([...f].filter((t) => t !== p.turn)) : f));
    // The list may change under the unfold; find it by identity after the render.
    window.requestAnimationFrame(() => setIndex((_) => Math.max(0, shownRef.current.indexOf(p))));
  };
  const shownRef = useRef(shown);
  shownRef.current = shown;

  const toggleTurn = (turn: number) =>
    setFolded((f) => {
      const next = new Set(f);
      next.has(turn) ? next.delete(turn) : next.add(turn);
      return next;
    });

  const e = current?.entry;
  const tabs: { id: Tab; label: string }[] = e
    ? [
        { id: "summary", label: "Summary" },
        ...(e.tool || (e.detail && e.detailLabel === "Arguments") ? [{ id: "args" as Tab, label: "Arguments" }] : []),
        ...(e.body || (e.detail && e.detailLabel !== "Arguments") ? [{ id: "output" as Tab, label: e.tool ? "Output" : "Details" }] : []),
        { id: "timing", label: "Timing" },
      ]
    : [];
  const activeTab = tabs.some((t) => t.id === tab) ? tab : "summary";

  return (
    <Modal onClose={onClose} header={<ModalTitle>Replay this chat</ModalTitle>}>
      <div
        className="flex min-h-0 flex-1 flex-col outline-none"
        onKeyDown={(ev) => {
          if ((ev.target as HTMLElement).tagName === "INPUT") return;
          if (ev.key === "ArrowDown" || ev.key === "ArrowRight") setIndex((i) => Math.min(i + 1, shown.length - 1));
          if (ev.key === "ArrowUp" || ev.key === "ArrowLeft") setIndex((i) => Math.max(i - 1, 0));
        }}
        tabIndex={0}
      >
        {/* The run in numbers, as DeepSeek's trajectory header has it. */}
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-[var(--color-border)] px-4 py-2 text-xs" data-replay-stats>
          <Stat label="Took" value={elapsed(stats.durationMs)} />
          <Stat label="Answers" value={stats.turns} />
          <Stat label="Tool calls" value={stats.calls} />
          <Stat label="Problems" value={stats.problems} danger={stats.problems > 0} />
          <Stat label="Files" value={stats.files} />
          <label className="ml-auto flex min-w-[10rem] flex-1 items-center gap-1.5 rounded border border-[var(--color-border)] px-2 py-1 sm:max-w-[16rem]">
            <Search size={11} className="shrink-0 text-[var(--color-text-muted)]" />
            <input
              value={query}
              onChange={(ev) => { setQuery(ev.target.value); setIndex(0); }}
              placeholder="Search the replay"
              aria-label="Search the replay"
              className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-[var(--color-text-muted)]"
            />
          </label>
        </div>

        {/* The whole run as a strip, one mark per moment — after Kilo's task timeline. */}
        {placed.length > 0 && (
          // A long run's marks are narrower than a pixel and its gaps alone wider
          // than the dialog: past a few hundred, no gaps, and the marks may shrink to nothing.
          <div className={`flex h-3 overflow-hidden border-b border-[var(--color-border)] px-4 py-0.5 ${placed.length > 300 ? "" : "gap-px"}`} role="group" aria-label="Timeline" data-replay-strip>
            {placed.map((p) => {
              const cat = categoryOf(p.entry.kind);
              const isCurrent = current?.entry.id === p.entry.id;
              const dim = !filteredSet.has(p);
              return (
                <button
                  key={p.entry.id}
                  onClick={() => jumpTo(p)}
                  title={`${elapsed(p.entry.at - start)} · ${p.entry.label}`}
                  aria-label={p.entry.label}
                  className={`min-w-0 flex-1 rounded-[1px] ${CATEGORY_COLOR[cat]} ${dim ? "opacity-20" : isCurrent ? "" : "opacity-70 hover:opacity-100"} ${isCurrent ? "outline outline-1 outline-offset-1 outline-[var(--color-text)]" : ""}`}
                />
              );
            })}
          </div>
        )}

        <div className="flex flex-wrap items-center gap-2 border-b border-[var(--color-border)] px-4 py-2 text-xs">
          <button
            onClick={() => setPlaying((p) => !p)}
            disabled={shown.length === 0}
            className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-40 coarse:min-h-11 coarse:px-3"
          >
            {playing ? <Pause size={11} /> : <Play size={11} />}
            {playing ? "Pause" : "Play"}
          </button>
          <button
            onClick={() => { setPlaying(false); setIndex((i) => Math.max(0, i - 1)); }}
            className={`rounded p-1 ${CHROME_OUTLINED}`}
            aria-label="Previous event"
          >
            <ChevronLeft size={12} />
          </button>
          <button
            onClick={() => { setPlaying(false); setIndex((i) => Math.min(shown.length - 1, i + 1)); }}
            className={`rounded p-1 ${CHROME_OUTLINED}`}
            aria-label="Next event"
          >
            <ChevronRight size={12} />
          </button>
          <span className="text-[var(--color-text-muted)]">
            {shown.length === 0 ? "nothing to show" : `${at + 1} of ${shown.length}`}
          </span>
          <div className="ml-auto flex flex-wrap items-center gap-1 narrow:basis-full narrow:flex-nowrap narrow:overflow-x-auto">
            {present.map((c) => (
              <button
                key={c}
                aria-pressed={cats.has(c)} onClick={() => {
                  setIndex(0);
                  setCats((s) => {
                    const next = new Set(s);
                    next.has(c) ? next.delete(c) : next.add(c);
                    return next;
                  });
                }}
                className={`flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-2xs ${cats.has(c) ? CHROME_ACTIVE : CHROME_OUTLINED}`}
              >
                <span className={`h-1.5 w-1.5 rounded-full ${CATEGORY_COLOR[c]}`} />
                {CATEGORY_LABEL[c]}
              </button>
            ))}
          </div>
        </div>

        <div className="flex min-h-0 flex-1 flex-col sm:flex-row">
          <div ref={listRef} className="max-h-[40%] overflow-y-auto border-b border-[var(--color-border)] p-2 sm:max-h-none sm:w-[46%] sm:border-b-0 sm:border-r" data-replay-list>
            {events === null ? (
              <div className="p-4 text-xs text-[var(--color-text-muted)]">Loading…</div>
            ) : filtered.length === 0 ? (
              <div className="p-4 text-xs text-[var(--color-text-muted)]">
                {placed.length === 0
                  ? "Nothing recorded yet. It starts with the next answer."
                  : "Nothing here matches."}
              </div>
            ) : (
              filtered.map((p, k) => {
                const header = k === 0 || filtered[k - 1].turn !== p.turn;
                const i = places.get(p) ?? -1;
                const t = turns.get(p.turn);
                return (
                  <div key={p.entry.id}>
                    {header && (
                      <button
                        onClick={() => toggleTurn(p.turn)}
                        aria-expanded={!folded.has(p.turn)}
                        className="mt-1 flex w-full items-center gap-1.5 rounded px-1 py-1 text-left text-2xs font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                        data-replay-turn={p.turn}
                      >
                        <Disclosure open={!folded.has(p.turn)} size={11} />
                        {p.turn === 0 ? "Before the first message" : `Answer ${p.turn}`}
                        {t && (
                          <span className="font-normal normal-case tracking-normal">
                            · {elapsed(t.endAt - t.startAt)}
                            {t.calls ? ` · ${t.calls} call${t.calls === 1 ? "" : "s"}` : ""}
                            {t.problems ? <span className="text-[var(--color-danger-ink)]"> · {t.problems} problem{t.problems === 1 ? "" : "s"}</span> : null}
                          </span>
                        )}
                      </button>
                    )}
                    {i >= 0 && (
                      <button
                        data-idx={i}
                        aria-current={i === at || undefined} onClick={() => { setPlaying(false); setIndex(i); }}
                        className={`flex w-full items-start gap-2 rounded px-2 py-1.5 text-left text-xs ${
                          i === at ? "bg-[var(--color-panel-hover)]" : "hover:bg-[var(--color-panel-hover)]"
                        } ${i > at ? "opacity-45" : ""}`}
                      >
                        <span
                          className="w-9 shrink-0 pt-0.5 text-right text-2xs tabular-nums text-[var(--color-text-muted)]"
                          /* Elapsed is the axis you read a run by; the wall clock is what
                             you cross-reference against anything outside the app. */
                          title={new Date(p.entry.at).toLocaleString()}
                        >
                          {elapsed(p.entry.at - start)}
                        </span>
                        <KindIcon kind={p.entry.kind} />
                        <span className={`min-w-0 flex-1 break-words ${p.entry.kind === REMOVED_KIND ? "italic text-[var(--color-text-muted)]" : "text-[var(--color-text)]"}`}>
                          {p.step !== null && <span className="text-[var(--color-text-muted)]">{p.step}. </span>}
                          {p.entry.label}
                        </span>
                      </button>
                    )}
                  </div>
                );
              })
            )}
          </div>

          <div className="flex min-h-0 min-w-0 flex-1 flex-col">
            {e ? (
              <>
                <div className="border-b border-[var(--color-border)] px-3 pt-2">
                  <div className="mb-1 flex items-center gap-2 text-xs">
                    <KindIcon kind={e.kind} />
                    <span className="min-w-0 break-words font-medium">{e.label}</span>
                  </div>
                  <div className="mb-2 text-2xs text-[var(--color-text-muted)]">
                    {current.turn > 0 ? `Answer ${current.turn}` : "Before the first message"}
                    {current.step !== null ? ` · step ${current.step}` : ""} · {kindLabel(e.kind)}
                    {e.meta ? ` · ${e.meta}` : ""}
                  </div>
                  <div className="flex gap-3 text-2xs" role="tablist" aria-label="This step" onKeyDown={(e) => rovingKeyDown(e, "[role=tab]", { select: true })}>
                    {tabs.map((t) => (
                      <button
                        key={t.id}
                        role="tab"
                        aria-selected={activeTab === t.id}
                        tabIndex={activeTab === t.id ? 0 : -1}
                        onClick={() => setTab(t.id)}
                        className={`-mb-px border-b-2 pb-1.5 ${activeTab === t.id ? "border-[var(--color-accent)] text-[var(--color-text)]" : "border-transparent text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}
                      >
                        {t.label}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="min-h-0 flex-1 overflow-y-auto p-3" role="tabpanel">
                  {activeTab === "summary" && (
                    <>
                      {e.tool && hasToolVisual(e.tool.name, e.tool.parsed, e.tool.isError) ? (
                        <ToolVisual name={e.tool.name} args={e.tool.args} parsed={e.tool.parsed} isError={e.tool.isError} />
                      ) : e.body ? (
                        <Block text={e.body} prose />
                      ) : e.detail ? (
                        <Block text={prettyJson(e.detail)} />
                      ) : (
                        <div className="text-2xs text-[var(--color-text-muted)]">Nothing further recorded for this event.</div>
                      )}
                    </>
                  )}
                  {activeTab === "args" && <Block text={e.tool ? JSON.stringify(e.tool.args ?? {}, null, 2) : prettyJson(e.detail ?? "")} />}
                  {activeTab === "output" && <Block text={e.body ?? prettyJson(e.detail ?? "")} prose={!!e.body} />}
                  {activeTab === "timing" && (
                    <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5 text-2xs">
                      <dt className="text-[var(--color-text-muted)]">Started</dt>
                      <dd className="tabular-nums">{precise(e.at - (e.durationMs ?? 0))}</dd>
                      {e.durationMs != null && (
                        <>
                          <dt className="text-[var(--color-text-muted)]">Took</dt>
                          <dd className="tabular-nums">{secs(e.durationMs)}</dd>
                        </>
                      )}
                      <dt className="text-[var(--color-text-muted)]">Since the start</dt>
                      <dd className="tabular-nums">{elapsed(e.at - start)}</dd>
                      {at > 0 && (
                        <>
                          <dt className="text-[var(--color-text-muted)]">Since the previous</dt>
                          <dd className="tabular-nums">{secs(Math.max(0, e.at - shown[at - 1].entry.at))}</dd>
                        </>
                      )}
                      <dt className="text-[var(--color-text-muted)]">Where</dt>
                      <dd>
                        {current.turn > 0 ? `Answer ${current.turn}` : "Before the first message"}
                        {current.step !== null ? `, step ${current.step}` : ""}
                        {e.turnId ? ` (${e.turnId.slice(0, 8)})` : ""}
                      </dd>
                      <dt className="text-[var(--color-text-muted)]">Source</dt>
                      <dd>{e.id.startsWith("msg-") ? "The saved conversation" : "The recording"}</dd>
                    </dl>
                  )}
                </div>
              </>
            ) : (
              <div className="p-3 text-xs text-[var(--color-text-muted)]">Pick an event to see what is in it.</div>
            )}
          </div>
        </div>
      </div>
    </Modal>
  );
}

function Stat({ label, value, danger }: { label: string; value: string | number; danger?: boolean }) {
  return (
    <span className="flex items-baseline gap-1">
      <span className="text-[var(--color-text-muted)]">{label}</span>
      <span className={`font-medium tabular-nums ${danger ? "text-[var(--color-danger-ink)]" : "text-[var(--color-text)]"}`}>{value}</span>
    </span>
  );
}

function Block({ text, prose }: { text: string; prose?: boolean }) {
  return (
    <pre
      className={`whitespace-pre-wrap break-words rounded border border-[var(--color-border)] bg-[var(--color-bg)]/50 p-2 ${
        prose ? "font-sans text-[0.75rem] leading-relaxed text-[var(--color-text)]" : "text-2xs text-[var(--color-text-muted)]"
      }`}
    >
      {clamp(text)}
    </pre>
  );
}

/** A wall-clock time down to the millisecond, for the Timing tab. */
function precise(ms: number): string {
  const d = new Date(ms);
  return `${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" })}.${String(d.getMilliseconds()).padStart(3, "0")}`;
}

/** How much of a long body/detail is rendered. Past this, a replay pane becomes a
 *  document viewer, and the whole thing is in the transcript and the export. */
const CLAMP_CHARS = 20_000;

function clamp(text: string): string {
  if (text.length <= CLAMP_CHARS) return text;
  return `${text.slice(0, CLAMP_CHARS)}\n\n… ${text.length - CLAMP_CHARS} more characters (see the chat itself, or export it)`;
}

/**
 * The log and the transcript, in one ordered list.
 *
 * Ties go to the log: a `tool_call` row is written when the call is issued and the
 * assistant message carrying it is saved in the same instant, and reading "ran
 * read" before "read → ok" is the order it happened in.
 */
function mergeTimeline(events: SessionEvent[], messages: Message[], who: string): ReplayEntry[] {
  const fromLog: ReplayEntry[] = events.map((e) => ({
    id: e.id,
    at: e.createdAt,
    kind: e.kind,
    label: plainLabel(e.label),
    detail: e.detail,
    turnId: e.turnId,
  }));
  const fromChat = transcriptEntries(messages, who);
  return [...fromLog.map((e, i) => ({ e, rank: [e.at, 0, i] as const })),
          ...fromChat.map((e, i) => ({ e, rank: [e.at, 1, i] as const }))]
    .sort((a, b) =>
      a.rank[0] - b.rank[0] || a.rank[1] - b.rank[1] || a.rank[2] - b.rank[2])
    .map(({ e }) => e);
}

/**
 * The conversation as replay entries.
 *
 * Built on `buildTrace`, the same reduction the PDF export uses — so a tool's
 * arguments, its output and how long it took are already matched up, and this
 * only has to decide how each piece reads as a single line.
 */
function transcriptEntries(messages: Message[], who: string): ReplayEntry[] {
  const out: ReplayEntry[] = [];
  let n = 0;
  const id = () => `msg-${n++}`;

  for (const unit of buildTrace(messages)) {
    for (const item of unit.items) {
      if (item.kind === "text") {
        const you = unit.role === "user";
        out.push({
          id: id(),
          at: item.timestamp,
          kind: you ? "user_message" : "assistant_text",
          label: `${you ? `${who}: ` : ""}${oneLine(noMarks(item.text))}`,
          body: item.text,
        });
      } else if (item.kind === "thinking") {
        out.push({
          id: id(),
          at: item.timestamp,
          kind: "thinking",
          // The reasoning text itself is deliberately not carried through the
          // trace model, so this is a marker with a size, not a transcript of it.
          label: `Thought for ${item.durationMs != null ? secs(item.durationMs) : "a while"}`,
          meta: `${item.characters.toLocaleString()} characters of thinking`,
        });
      } else if (item.kind === "images") {
        out.push({
          id: id(),
          at: item.timestamp,
          kind: "user_message",
          label: `You attached ${item.count} image${item.count === 1 ? "" : "s"}`,
        });
      } else if (item.kind === "attachments") {
        out.push({
          id: id(),
          at: item.timestamp,
          kind: "user_message",
          label: `You attached ${item.files.map((f) => f.fileName).join(", ")}`,
          detail: JSON.stringify(item.files, null, 2),
        });
      } else {
        // A tool. The call is already in the log; what was missing is what came
        // back, so the entry is placed at the moment the result landed.
        // A declined approval is already its own "declined" line in the log
        // (0.22.0); listing its "denied" result too counted it twice, as a failure.
        if (item.status === "declined") continue;
        const name = item.call.function.name;
        const at = item.timestamp + (item.durationMs ?? 0);
        const outcome =
          item.status === "error" ? "failed" : item.status === "no-result" ? "no result" : item.status === "stopped" ? "stopped" : "ok";
        out.push({
          id: id(),
          at,
          kind: item.status === "error" ? "tool_failed" : "tool_result",
          label: toolLine(name, item.args, outcome, item.resultText),
          durationMs: item.durationMs ?? null,
          body: item.resultText,
          detail: item.args ? JSON.stringify(item.args, null, 2) : null,
          detailLabel: "Arguments",
          tool: {
            name,
            args: item.args,
            parsed: parseResult(item.resultText),
            isError: item.status === "error",
          },
          meta: [outcome, item.durationMs != null ? secs(item.durationMs) : null]
            .filter(Boolean)
            .join(" · "),
        });
      }
    }
  }
  return out;
}

/** A single line for the list: no newlines, and short enough not to wrap twice. */
function oneLine(text: string, max = 90): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
}

function secs(ms: number): string {
  return ms < 1000 ? `${ms}ms` : `${(ms / 1000).toFixed(1)}s`;
}

/**
 * A tool result as a value, for the visual. Tools return JSON as a string; one
 * that returns prose (or nothing) has no visual and falls back to the body,
 * which is what was shown before this existed.
 */
function parseResult(text: string | null | undefined): unknown {
  if (!text) return null;
  try {
    return readJson(text);
  } catch {
    return null;
  }
}

/** mm:ss from the first event — the axis that makes a run legible. */
function elapsed(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0:00";
  const total = Math.floor(ms / 1000);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function kindLabel(kind: string): string {
  const map: Record<string, string> = {
    turn_start: "answer started",
    turn_end: "answer finished",
    tool_call: "tool",
    tool_error: "failure",
    denial: "declined",
    approval: "approved",
    zone_switch: "zone",
    file_change: "file",
    files_changed: "files",
    plan_mode: "plan mode",
    plan_filed: "plan",
    plan_approved: "approved plan",
    plan_rejected: "rejected plan",
    plan_edit: "plan edit",
    plan_stop: "stop",
    error: "error",
    cancelled: "cancelled",
    user_message: "you",
    assistant_text: "answer",
    thinking: "thinking",
    tool_result: "tool output",
    tool_failed: "tool failed",
    runaway: "loop stopped",
    zone_fallback: "backup zone",
    instructions: "folder rules",
    checks_passed: "checks passed",
    checks_failed: "checks failed",
    checks_held: "checks not run",
    tool_repair: "tool call fixed",
    tool_invalid: "tool call didn't work",
    nudge: "nudge",
    turn_error: "answer failed",
    cut_off: "answer cut short",
    resumed: "resumed",
    guest_steer: "you added",
  };
  return map[kind] ?? kind;
}

function KindIcon({ kind }: { kind: string }) {
  const cls = "mt-0.5 h-3 w-3 shrink-0";
  if (kind === "tool_error" || kind === "error" || kind === "tool_failed" || kind === "turn_error" || kind === "tool_invalid")
    return <AlertTriangle className={`${cls} text-[var(--color-danger-ink)]`} />;
  if (kind === "denial" || kind === "cancelled" || kind === "runaway" || kind === "nudge" || kind === "tool_repair")
    return <Ban className={`${cls} text-amber-400`} />;
  if (kind === "file_change" || kind === "files_changed") return <FileText className={`${cls} text-[var(--color-accent)]`} />;
  if (kind === "instructions")
    return <BookOpen className={`${cls} text-[var(--color-text-muted)]`} />;
  if (kind === "checks_passed") return <CheckCircle2 className={`${cls} text-green-500`} />;
  if (kind === "checks_failed")
    return <AlertTriangle className={`${cls} text-[var(--color-danger-ink)]`} />;
  if (kind.startsWith("plan")) return <ClipboardList className={`${cls} text-[var(--color-accent)]`} />;
  if (kind === "zone_switch" || kind === "zone_fallback") return <Users className={`${cls} text-[var(--color-text-muted)]`} />;
  if (kind === "turn_start" || kind === "turn_end")
    return <Flag className={`${cls} text-[var(--color-text-muted)]`} />;
  if (kind === "user_message") return <User className={`${cls} text-[var(--color-accent)]`} />;
  if (kind === "assistant_text") return <MessageSquare className={`${cls} text-[var(--color-text)]`} />;
  if (kind === "thinking") return <Brain className={`${cls} text-[var(--color-text-muted)]`} />;
  return <Wrench className={`${cls} text-[var(--color-text-muted)]`} />;
}

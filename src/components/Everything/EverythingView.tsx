import { useCallback, useEffect, useState } from "react";
import { Search, Sparkles, Loader2, MessageSquare, PenLine, Brain, FileText, CheckCircle2, ListTodo, Trash2, RefreshCw, Settings2, Mail, ArrowLeft, Paperclip, Smartphone } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { takePendingQuery, takePendingMail, openMail } from "@/lib/everything";
import { phoneStandalone, setPhoneMode } from "@/lib/remote/phone";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";
import type { BrainAnswer, BrainEntity, BrainFact, BrainMail, BrainHit, BrainKind, BrainStatus } from "@/lib/types";
import { EverythingSettings } from "./EverythingSettings";
import { PeopleTopics } from "./PeopleTopics";
import { Snippet } from "./Snippet";

const KINDS: { id: BrainKind; label: string; icon: React.ReactNode }[] = [
  { id: "chat", label: "Chats", icon: <MessageSquare size={12} /> },
  { id: "board", label: "Boards", icon: <PenLine size={12} /> },
  { id: "memory", label: "Memories", icon: <Brain size={12} /> },
  { id: "file", label: "Files", icon: <FileText size={12} /> },
  { id: "email", label: "Email", icon: <Mail size={12} /> },
];
const RANGES = [
  { id: "any", label: "Any time", days: 0 },
  { id: "week", label: "Past week", days: 7 },
  { id: "month", label: "Past month", days: 31 },
  { id: "year", label: "Past year", days: 365 },
];
const DAY = 86_400_000;

/** Open a source where it lives: a chat at its message, a board, Settings → Memory, a file. */
export function openSource(kind: BrainKind, id: string, ref: string | null, path?: string | null) {
  const s = useApp.getState();
  if (kind === "chat") void (ref ? s.jumpToMessage(id, ref) : s.setActiveChat(id, "tab"));
  else if (kind === "board") openBoard(id);
  else if (kind === "memory") { s.setSettingsTab("memory"); s.openSettings(); }
  else if (kind === "email") openMail(id);
  else if (path) void api.openPath(path).catch(reportError("Couldn't open the file"));
}

const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
/** Monday of the week, for the timeline's headings. */
function weekOf(ms: number) {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d.getTime();
}

function KindIcon({ kind }: { kind: string }) {
  if (kind === "decision") return <CheckCircle2 size={13} className="text-[var(--color-accent)]" />;
  if (kind === "todo") return <ListTodo size={13} className="text-[var(--color-accent)]" />;
  return <span className="text-[var(--color-text-muted)]">{KINDS.find((k) => k.id === kind)?.icon}</span>;
}

/** An indexed email, read in the app (text only; the mailbox itself is never opened). */
function MailView({ id, onBack }: { id: string; onBack: () => void }) {
  const [mail, setMail] = useState<BrainMail | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => { void api.brainMailGet(id).then(setMail).catch(() => setFailed(true)); }, [id]);
  return (
    <div className="flex h-full min-h-0 flex-col" data-testid="everything-mail">
      <div className="border-b border-[var(--color-border)] p-3">
        <button onClick={onBack} className="flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ArrowLeft size={12} /> Back to results</button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        {failed ? <p className="text-xs text-[var(--color-text-muted)]">This email is no longer in Everything.</p>
          : !mail ? <Loader2 size={14} className="animate-spin" />
          : (
            <article className="mx-auto max-w-2xl">
              <h2 className="text-base font-semibold [overflow-wrap:anywhere]">{mail.subject || "(no subject)"}</h2>
              <dl className="mt-2 grid grid-cols-[auto,1fr] gap-x-3 gap-y-0.5 text-xs text-[var(--color-text-muted)]">
                <dt>From</dt><dd className="[overflow-wrap:anywhere]">{mail.from}</dd>
                <dt>To</dt><dd className="[overflow-wrap:anywhere]">{mail.to}</dd>
                <dt>Date</dt><dd>{new Date(mail.at).toLocaleString()}</dd>
                {mail.folder && <><dt>Folder</dt><dd>{mail.folder}</dd></>}
              </dl>
              <p className="mt-4 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{mail.body}</p>
              {mail.attachments.map((a) => (
                <details key={a.name} className="mt-4 rounded border border-[var(--color-border)] p-2 text-xs">
                  <summary className="flex cursor-pointer items-center gap-1"><Paperclip size={12} /> {a.name}</summary>
                  <p className="mt-2 whitespace-pre-wrap [overflow-wrap:anywhere]">{a.text}</p>
                </details>
              ))}
            </article>
          )}
      </div>
    </div>
  );
}

/** A phone on its own has no index to search: the computer has it (docs/SECOND_BRAIN.md). */
function NeedsComputer() {
  return (
    <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center" data-testid="everything-needs-computer">
      <Smartphone size={28} className="text-[var(--color-text-muted)]" />
      <h2 className="text-base font-semibold">Connect to your computer to search everything</h2>
      <p className="max-w-xs text-sm text-[var(--color-text-muted)]">Indexed on your computer; this phone asks it, so it must be connected.</p>
      <button onClick={() => void setPhoneMode("computer")} className={`rounded px-4 py-2 text-sm ${PRIMARY_ACTION}`}>Connect to my computer</button>
    </div>
  );
}

/** Everything (docs/SECOND_BRAIN.md): search and ask across chats, boards, memories and files; decisions, to-dos, a timeline. */
export default function EverythingView() {
  if (phoneStandalone()) return <NeedsComputer />;
  return <EverythingBody />;
}

function EverythingBody() {
  const projects = useApp((s) => s.projects);
  const [query, setQuery] = useState(() => takePendingQuery());
  const [kinds, setKinds] = useState<BrainKind[]>([]);
  const [range, setRange] = useState("any");
  const [sort, setSort] = useState<"relevance" | "date">("relevance");
  const [projectId, setProjectId] = useState("");
  const [tab, setTab] = useState<"results" | "decision" | "todo">("results");
  const [hits, setHits] = useState<BrainHit[]>([]);
  const [facts, setFacts] = useState<BrainFact[]>([]);
  const [answer, setAnswer] = useState<BrainAnswer | null>(null);
  const [asking, setAsking] = useState(false);
  const [status, setStatus] = useState<BrainStatus | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [mailId, setMailId] = useState(() => takePendingMail());
  const [mode, setMode] = useState<"search" | "people">("search");
  // People and topics the search and the question are narrowed to.
  const [who, setWho] = useState<BrainEntity[]>([]);
  const [choices, setChoices] = useState<BrainEntity[]>([]);

  // Browsing, a chat is one row (the first of its parts in the list), not one per indexed piece; a search keeps every matching part.
  const shown = query.trim() ? hits : hits.filter((h, i) => hits.findIndex((x) => x.kind === h.kind && x.sourceId === h.sourceId) === i);

  const search = useCallback(async (q: string) => {
    const days = RANGES.find((r) => r.id === range)?.days ?? 0;
    setHits(await api.brainSearch({
      q: q.trim() || undefined,
      kinds: kinds.join(",") || undefined,
      from: days ? Date.now() - days * DAY : undefined,
      projectId: projectId || undefined,
      sort,
      limit: 60,
      entities: who.map((e) => e.id).join(",") || undefined,
    }));
  }, [kinds, range, sort, projectId, who]);

  const loadFacts = useCallback(async (q: string) => {
    if (tab !== "results") setFacts(await api.brainFacts(tab, q.trim() || undefined));
  }, [tab]);

  const loadStatus = () => void api.brainStatus().then(setStatus).catch(() => {});
  useEffect(loadStatus, []);
  useEffect(() => { void api.brainEntities({}).then(setChoices).catch(() => {}); }, [mode]);
  // Filters apply at once; typing applies after a pause.
  useEffect(() => {
    const t = setTimeout(() => {
      search(query).catch(reportError("Search failed"));
      loadFacts(query).catch(reportError("Couldn't load them"));
    }, query ? 250 : 0);
    return () => clearTimeout(t);
  }, [query, search, loadFacts]);
  useEffect(() => {
    const take = () => { const q = takePendingQuery(); if (q) { setQuery(q); setAnswer(null); } };
    const mail = () => setMailId(takePendingMail());
    window.addEventListener("everything-query", take);
    window.addEventListener("everything-mail", mail);
    return () => { window.removeEventListener("everything-query", take); window.removeEventListener("everything-mail", mail); };
  }, []);

  async function ask() {
    if (!query.trim()) return;
    setAsking(true);
    try {
      setAnswer(await api.brainAsk(query, who.map((e) => e.id)));
    } catch (e) {
      reportError("Couldn't ask")(e);
    } finally {
      setAsking(false);
    }
  }

  async function refresh() {
    try {
      await api.brainRefresh();
      loadStatus();
      await search(query);
    } catch (e) {
      reportError("Couldn't refresh")(e);
    }
  }

  const timeline = sort === "date" || !query.trim();
  const counts = status ? KINDS.map((k) => `${status.sources[k.id]?.documents ?? 0} ${k.label.toLowerCase()}`).join(", ") : "";

  if (mailId) return <MailView id={mailId} onBack={() => setMailId("")} />;
  if (showSettings) return (
    <div className="flex h-full min-h-0 flex-col" data-testid="everything-settings">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] p-3">
        <button onClick={() => setShowSettings(false)} className="flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ArrowLeft size={12} /> Back</button>
        <span className="text-sm font-medium">Everything settings</span>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-4"><EverythingSettings /></div>
    </div>
  );
  const askAbout = (e: BrainEntity) => { setWho([e]); setMode("search"); setAnswer(null); };

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden">
      <div role="tablist" aria-label="Everything" className="flex gap-3 border-b border-[var(--color-border)] px-3 pt-2 text-xs">
        {([["search", "Search"], ["people", "People & Topics"]] as const).map(([id, label]) => (
          <button key={id} role="tab" aria-selected={mode === id} onClick={() => setMode(id)}
            className={`border-b-2 pb-1 ${mode === id ? "border-[var(--color-accent)] text-[var(--color-text)]" : "border-transparent text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
            {label}{id === "people" && status && (status.people || status.topics) ? ` (${(status.people ?? 0) + (status.topics ?? 0)})` : ""}
          </button>
        ))}
      </div>
      {mode === "people" ? (
        <div className="min-h-0 flex-1 overflow-y-auto p-3">
          <PeopleTopics onOpen={openSource} onAsk={askAbout} extracting={status?.extract !== false} />
        </div>
      ) : (<>
      <div className="border-b border-[var(--color-border)] p-3">
        <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); void ask(); }}>
          <div className="relative min-w-0 flex-1">
            <Search size={14} className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--color-text-muted)]" />
            <input
              autoFocus
              value={query}
              onChange={(e) => { setQuery(e.target.value); setAnswer(null); }}
              placeholder="Search or ask Everything"
              aria-label="Search everything"
              className="input h-9 w-full pl-8"
            />
          </div>
          <button type="submit" disabled={!query.trim() || asking} title="Answer from your chats, boards, memories and files, with sources"
            className={`flex shrink-0 items-center gap-1.5 rounded px-3 text-sm ${PRIMARY_ACTION}`}>
            {asking ? <Loader2 size={13} className="animate-spin" /> : <Sparkles size={13} />} Ask
          </button>
        </form>
        <div className="mt-2 flex flex-wrap items-center gap-1.5 text-xs">
          {KINDS.map((k) => {
            const on = kinds.includes(k.id);
            return (
              <button key={k.id} type="button" aria-pressed={on}
                onClick={() => setKinds(on ? kinds.filter((x) => x !== k.id) : [...kinds, k.id])}
                className={`flex items-center gap-1 rounded-full border px-2 py-0.5 ${on ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
                {k.icon} {k.label}
              </button>
            );
          })}
          <select value={range} onChange={(e) => setRange(e.target.value)} aria-label="When" className="input h-6 w-auto py-0 text-xs">
            {RANGES.map((r) => <option key={r.id} value={r.id}>{r.label}</option>)}
          </select>
          <select value={sort} onChange={(e) => setSort(e.target.value as "relevance" | "date")} aria-label="Order" className="input h-6 w-auto py-0 text-xs">
            <option value="relevance">Best match</option>
            <option value="date">Newest first</option>
          </select>
          {who.map((e) => (
            <button key={e.id} type="button" onClick={() => setWho(who.filter((x) => x.id !== e.id))} title="Stop narrowing to this" aria-label={`Remove ${e.name}`}
              className="flex items-center gap-1 rounded-full border border-[var(--color-accent)] px-2 py-0.5 text-[var(--color-accent)]">{e.name} ×</button>
          ))}
          {choices.length > 0 && (
            <select value="" aria-label="Only about a person or topic" className="input h-6 w-auto py-0 text-xs"
              onChange={(ev) => { const c = choices.find((x) => x.id === ev.target.value); if (c) setWho([...who, c]); }}>
              <option value="">Anyone or anything</option>
              {choices.filter((c) => !who.some((w) => w.id === c.id)).map((c) => <option key={c.id} value={c.id}>{c.kind === "person" ? "Person: " : "Topic: "}{c.name}</option>)}
            </select>
          )}
          {projects.length > 0 && (
            <select value={projectId} onChange={(e) => setProjectId(e.target.value)} aria-label="Project" className="input h-6 w-auto py-0 text-xs">
              <option value="">All projects</option>
              {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          )}
        </div>
        <div role="tablist" className="mt-2 flex gap-3 text-xs">
          {([["results", "Results"], ["decision", "Decisions"], ["todo", "To-dos"]] as const).map(([id, label]) => (
            <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}
              className={`border-b-2 pb-0.5 ${tab === id ? "border-[var(--color-accent)] text-[var(--color-text)]" : "border-transparent text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>
              {label}{id !== "results" && status?.facts[id] ? ` (${status.facts[id]})` : ""}
            </button>
          ))}
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-3">
        {answer && tab === "results" && (
          <div className="mb-4 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-3" data-testid="everything-answer">
            {answer.answer ? <p className="whitespace-pre-wrap text-sm">{answer.answer}</p> : <p className="text-xs text-[var(--color-text-muted)]">{answer.note}</p>}
            {answer.sources.length > 0 && (
              <ol className="mt-2 flex flex-col gap-1">
                {answer.sources.map((src) => (
                  <li key={src.n}>
                    <button onClick={() => openSource(src.sourceKind, src.sourceId, src.ref, src.path)} className="flex w-full items-start gap-1.5 rounded px-1 py-0.5 text-left text-xs hover:bg-[var(--color-panel-hover)]">
                      <span className="shrink-0 font-mono text-[var(--color-text-muted)]">[{src.n}]</span>
                      <KindIcon kind={src.kind} />
                      <span className="min-w-0"><span className="font-medium">{src.title}</span> <span className="text-[var(--color-text-muted)]">· {day(src.at)} · {src.text.slice(0, 160)}</span></span>
                    </button>
                  </li>
                ))}
              </ol>
            )}
          </div>
        )}

        {tab === "results" ? (
          shown.length === 0 ? (
            <p className="text-xs text-[var(--color-text-muted)]">{query.trim() ? `Nothing matches “${query.trim()}”.` : "Nothing indexed yet. Chats, boards and memories are added in the background."}</p>
          ) : (
            <ul className="flex flex-col gap-1" data-testid="everything-results">
              {shown.map((h, i) => {
                const heading = timeline && (i === 0 || weekOf(shown[i - 1].at) !== weekOf(h.at));
                return (
                  <li key={`${h.kind}:${h.sourceId}:${h.ref}:${i}`}>
                    {heading && <div className="mb-1 mt-2 text-2xs font-medium uppercase tracking-wide text-[var(--color-text-muted)]">Week of {day(weekOf(h.at))}</div>}
                    <button onClick={() => openSource(h.kind, h.sourceId, h.ref, h.path)} onContextMenu={(e) => { if (h.kind === "board") openBoardMenu(e, h.sourceId); }} className="w-full rounded-md px-2 py-1.5 text-left transition hover:bg-[var(--color-panel-hover)]">
                      <div className="flex items-center gap-1.5 text-sm">
                        <KindIcon kind={h.kind} />
                        <span className="min-w-0 truncate font-medium">{h.title}</span>
                        <span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">{day(h.at)}</span>
                      </div>
                      <Snippet text={h.text} className="mt-0.5" />
                    </button>
                  </li>
                );
              })}
            </ul>
          )
        ) : facts.length === 0 ? (
          <p className="text-xs text-[var(--color-text-muted)]">{status?.extract === false ? "Finding decisions and to-dos is off (see settings)." : "None found yet. Chats are read once they have been quiet a while."}</p>
        ) : (
          <ul className="flex flex-col gap-1" data-testid="everything-facts">
            {facts.map((f) => (
              <li key={f.id} className="group flex items-start gap-1.5 rounded-md px-2 py-1.5 hover:bg-[var(--color-panel-hover)]">
                <KindIcon kind={f.kind} />
                <button onClick={() => f.mailId ? openMail(f.mailId) : openSource("chat", f.chatId, f.messageId)} className="min-w-0 flex-1 text-left">
                  <div className="text-sm">{f.text}</div>
                  <div className="text-2xs text-[var(--color-text-muted)]">{f.chatTitle} · {day(f.at)}</div>
                </button>
                <button title="Delete: it's wrong" aria-label="Delete" onClick={() => void api.brainDeleteFact(f.id).then(() => setFacts(facts.filter((x) => x.id !== f.id))).catch(reportError("Couldn't delete it"))}
                  className="shrink-0 rounded p-1 text-[var(--color-text-muted)] opacity-0 hover:text-[var(--color-danger)] group-hover:opacity-100 focus:opacity-100">
                  <Trash2 size={12} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      </>)}

      <div className="flex items-center gap-2 border-t border-[var(--color-border)] px-3 py-1.5 text-2xs text-[var(--color-text-muted)]">
        <span className="min-w-0 truncate" title={status?.embeddingNote ?? undefined}>
          {status ? `${counts} · searching by ${status.search === "keyword" ? "words" : "words and meaning"}${status.pendingChanges ? ` · ${status.pendingChanges} changes to read` : ""}` : ""}
        </span>
        <button onClick={() => void refresh()} title="Read new changes now" aria-label="Refresh" className="ml-auto rounded p-1 hover:text-[var(--color-text)]"><RefreshCw size={12} /></button>
        <button onClick={() => setShowSettings(!showSettings)} title="Everything settings" aria-label="Everything settings" aria-pressed={showSettings} className="flex items-center gap-1 rounded p-1 hover:text-[var(--color-text)]"><Settings2 size={12} /> Sources &amp; settings</button>
      </div>
    </div>
  );
}

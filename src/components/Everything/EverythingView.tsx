import { usePoll } from "@/lib/usePoll";
import { openMemory } from "@/lib/openSetting";
import { isolated } from "@/lib/scripts";
import { fold } from "@/lib/foldText";
import { useInFront } from "@/lib/paneChat";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Search, Sparkles, Loader2, MessageSquare, PenLine, Brain, FileText, CheckCircle2, ListTodo, Trash2, RefreshCw, Settings2, Mail, ArrowLeft, Paperclip, Smartphone, SlidersHorizontal, Library, X, Archive, ArchiveRestore, Folder, type LucideIcon } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useChatLocks } from "@/lib/chatLock";
import { goneChats, liveProjects } from "@/lib/archive";
import { bringBack, setProjectArchived } from "@/lib/archiveActions";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openSource as openFile } from "@/lib/openSource";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { takePendingQuery, takePendingMail, openMail } from "@/lib/everything";
import { phoneStandalone, setPhoneMode } from "@/lib/remote/phone";
import { reportError } from "@/lib/reportError";
import { errorText } from "@/lib/errors";
import { isNotFound } from "@/lib/goneIsDone";
import { ErrorNote } from "@/components/common/ErrorNote";
import { PRIMARY_ACTION } from "@/lib/chrome";
import type { BrainAnswer, BrainEntity, BrainFact, BrainMail, BrainHit, BrainKind, BrainStatus } from "@/lib/types";
import { EverythingSettings } from "./EverythingSettings";
import { PeopleTopics } from "./PeopleTopics";
import { Marked, Snippet } from "./Snippet";
import { Popover } from "@/components/common/Popover";
import { EmptyState } from "@/components/common/EmptyState";
import { SettingSelect } from "@/components/Settings/controls";
import { Markdown } from "@/components/Renderers/Markdown";
import { relTime, timeGroup } from "@/lib/homeFeed";
import { mailSnippet } from "@/lib/mailSnippet";
import { rovingKeyDown, rovingTab } from "@/lib/keyboard";

const KINDS: { id: BrainKind; label: string; one: string; Icon: LucideIcon }[] = [
  { id: "chat", label: "Chats", one: "Chat", Icon: MessageSquare },
  { id: "board", label: "Boards", one: "Board", Icon: PenLine },
  { id: "memory", label: "Memories", one: "Memory", Icon: Brain },
  { id: "file", label: "Files", one: "File", Icon: FileText },
  { id: "email", label: "Emails", one: "Email", Icon: Mail },
];
const TABS = [["results", "Results"], ["decision", "Decisions"], ["todo", "To-dos"], ["people", "People & topics"]] as const;
const RANGES = [
  { id: "any", label: "Any time", days: 0 },
  { id: "week", label: "Past week", days: 7 },
  { id: "month", label: "Past month", days: 31 },
  { id: "year", label: "Past year", days: 365 },
];
const DAY = 86_400_000;

/** Open a source where it lives: a chat at its message, a board, Settings → Memory, a file beside it. */
export function openSource(kind: BrainKind, id: string, ref: string | null, path?: string | null, words?: string[]) {
  const s = useApp.getState();
  if (kind === "chat") void (ref ? s.jumpToMessage(id, ref) : s.setActiveChat(id, "tab"));
  else if (kind === "board") openBoard(id, ref, words);
  else if (kind === "memory") openMemory(id);
  else if (kind === "email") openMail(id);
  else if (path) openFile(path);
}

/** Where a row's time is said in full. */
const fullTime = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: "full", timeStyle: "short" });

function KindIcon({ kind }: { kind: string }) {
  const Icon = kind === "decision" ? CheckCircle2 : kind === "todo" ? ListTodo : KINDS.find((k) => k.id === kind)?.Icon ?? FileText;
  return <Icon size={15} aria-hidden className="mz-ev-icon" />;
}

/** An indexed email, read in the app (text only; the mailbox itself is never opened). */
function MailView({ id, onBack }: { id: string; onBack: () => void }) {
  const [mail, setMail] = useState<BrainMail | null>(null);
  const [error, setError] = useState<unknown>(null);
  useEffect(() => { void api.brainMailGet(id).then(setMail).catch(setError); }, [id]);
  return (
    <div className="flex h-full min-h-0 flex-col" data-testid="everything-mail">
      <div className="border-b border-[var(--color-border)] p-3">
        <button onClick={onBack} className="flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ArrowLeft size={12} /> Back to results</button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-4">
        {error ? isNotFound(error) ? <p className="text-xs text-[var(--color-text-muted)]">This email is no longer in Everything.</p> : <ErrorNote error={error} context="Couldn't open the email" />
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
                  <summary className="flex cursor-pointer items-center gap-1"><Paperclip size={12} /> {isolated(a.name, true)}</summary>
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
      <p className="max-w-xs text-sm text-[var(--color-text-muted)]">Your computer does the searching, so this phone has to be connected to it.</p>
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
  const chats = useApp((s) => s.chats);
  const gone = useMemo(() => goneChats(chats, projects), [chats, projects]);
  const [onlyArchived, setOnlyArchived] = useState(false);
  const [tab, setTab] = useState<"results" | "decision" | "todo" | "people">("results");
  const [hits, setHits] = useState<BrainHit[]>([]);
  const [facts, setFacts] = useState<BrainFact[]>([]);
  const [answer, setAnswer] = useState<BrainAnswer | null>(null);
  const [asking, setAsking] = useState(false);
  const [status, setStatus] = useState<BrainStatus | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [mailId, setMailId] = useState(() => takePendingMail());
  // People and topics the search and the question are narrowed to.
  const [who, setWho] = useState<BrainEntity[]>([]);
  const [choices, setChoices] = useState<BrainEntity[]>([]);
  const [filtering, setFiltering] = useState(false);
  const [loaded, setLoaded] = useState(false);
  /** Counts the times a chat was locked: People and topics start over, as their lines may be from it. */
  const [locked, setLocked] = useState(0);
  // Results whose other places are shown, for this search.
  const [opened, setOpened] = useState<Set<string>>(new Set());
  const filterBtn = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  // A slow answer to an earlier search or question must not replace what a later one shows.
  const latest = useRef({ search: 0, facts: 0, question: "" });
  latest.current.question = query;
  const [now, setNow] = useState(() => Date.now());

  const search = useCallback(async (q: string, keepOpen = false) => {
    const days = RANGES.find((r) => r.id === range)?.days ?? 0;
    const mine = ++latest.current.search;
    const found = await api.brainSearch({
      q: q.trim() || undefined,
      kinds: kinds.join(",") || undefined,
      from: days ? Date.now() - days * DAY : undefined,
      projectId: projectId || undefined,
      sort,
      limit: 60,
      entities: who.map((e) => e.id).join(",") || undefined,
    });
    if (mine !== latest.current.search) return;
    setHits(found);
    setLoaded(true);
    if (!keepOpen) setOpened(new Set());
  }, [kinds, range, sort, projectId, who]);

  const loadFacts = useCallback(async (q: string) => {
    const mine = ++latest.current.facts;
    if (tab !== "decision" && tab !== "todo") return;
    const found = await api.brainFacts(tab, q.trim() || undefined);
    if (mine === latest.current.facts) setFacts(found);
  }, [tab]);

  const loadStatus = () => void api.brainStatus().then(setStatus).catch(() => {});
  useEffect(loadStatus, []);
  useEffect(() => { void api.brainEntities({}).then(setChoices).catch(() => {}); }, [tab]);
  // Filters apply at once; typing applies after a pause.
  useEffect(() => {
    const t = setTimeout(() => {
      search(query).catch(reportError("Search failed"));
      loadFacts(query).catch(reportError("Couldn't load them"));
    }, query ? 80 : 0);
    return () => clearTimeout(t);
  }, [query, search, loadFacts]);
  // While the page is open: the index reads new changes on its own, so look again, and search again when it moved.
  const inFront = useInFront();
  useEffect(() => setNow(Date.now()), [hits, facts, inFront]);
  usePoll(() => setNow(Date.now()), 60_000, inFront); // "Today" and "5 min" go by the clock
  usePoll(async () => {
    const now = await api.brainStatus().catch(() => null);
    if (!now || JSON.stringify(now) === JSON.stringify(status)) return;
    setStatus(now);
    await Promise.all([search(query, true), loadFacts(query)]).catch(() => {});
  }, 10_000, inFront);
  // A meeting's write-up, its to-dos and a delete say so at once; the poll above is for the index's own reading.
  const reread = useRef(() => {});
  reread.current = () => { loadStatus(); void loadFacts(query).catch(() => {}); };
  useEffect(() => {
    const offs = [api.onRemindersChanged(() => reread.current()), api.onNotebooksChanged(() => reread.current())];
    return () => offs.forEach((o) => void o.then((f) => f()).catch(() => {}));
  }, []);
  // What is deleted leaves the lists at once: the app's own search has no more of it, but is asked again only now and then.
  const had = useRef(chats);
  useEffect(() => {
    const left = new Set(chats.map((c) => c.id)), out = new Set(had.current.map((c) => c.id).filter((id) => !left.has(id)));
    had.current = chats;
    if (!out.size) return;
    loadStatus(); // the counts on the tabs
    setHits((l) => l.filter((h) => h.kind !== "chat" || !out.has(h.sourceId)));
    setFacts((l) => l.filter((f) => !f.chatId || !out.has(f.chatId)));
  }, [chats]);
  // Nor may a chat locked since be read here: what it said goes at once (a memory may be that chat's), then the search is asked again.
  const shut = useChatLocks((s) => s.shut), wasShut = useRef(shut);
  const hidden = (kind: BrainKind, id: string) => kind === "memory" || (kind === "chat" && useChatLocks.getState().shut.has(id));
  useEffect(() => {
    const grew = [...shut].some((id) => !wasShut.current.has(id)), changed = shut !== wasShut.current;
    wasShut.current = shut;
    if (grew) {
      setHits((l) => l.filter((h) => !hidden(h.kind, h.sourceId)));
      setFacts((l) => l.filter((f) => !shut.has(f.chatId)));
      setAnswer((a) => (a?.sources.some((s) => hidden(s.sourceKind, s.sourceId)) ? null : a));
      setLocked((n) => n + 1);
    }
    if (changed) loadStatus();
    if (changed) void Promise.all([search(query, true), loadFacts(query)]).catch(() => {});
  }, [shut]);
  useEffect(() => {
    const un = api.onBoardsChanged((e) => { if (e.deleted) setHits((l) => l.filter((h) => h.kind !== "board" || h.sourceId !== e.id)); });
    return () => void un.then((f) => f()).catch(() => {});
  }, []);
  useEffect(() => {
    const take = () => { const q = takePendingQuery(); if (q) { setQuery(q); setAnswer(null); setTab("results"); setMailId(""); setShowSettings(false); } };
    const mail = () => setMailId(takePendingMail());
    window.addEventListener("everything-query", take);
    window.addEventListener("everything-mail", mail);
    return () => { window.removeEventListener("everything-query", take); window.removeEventListener("everything-mail", mail); };
  }, []);

  async function ask() {
    if (!query.trim()) return;
    setAsking(true);
    setTab("results"); // where the answer is shown
    try {
      const got = await api.brainAsk(query, who.map((e) => e.id));
      if (latest.current.question === query) setAnswer(got.sources.some((s) => s.sourceKind === "chat" && hidden("chat", s.sourceId)) ? null : got);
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
      await Promise.all([search(query), loadFacts(query)]);
    } catch (e) {
      reportError("Couldn't refresh")(e);
    }
  }

  const timeline = sort === "date" || !query.trim();
  const counts = status ? KINDS.filter((k) => status.sources[k.id]?.documents).map((k) => { const n = status.sources[k.id]!.documents; return `${n} ${(n === 1 ? k.one : k.label).toLowerCase()}`; }).join(", ") : "";
  // One row for each chat, board or file; its other places wait behind "more".
  const rows: { hit: BrainHit; more: BrainHit[] }[] = [];
  for (const h of hits) {
    const same = rows.find((r) => r.hit.kind === h.kind && r.hit.sourceId === h.sourceId);
    if (!same) rows.push({ hit: h, more: [] });
    else if (query.trim()) same.more.push(h); // browsing, the newest place says enough
  }
  const project = projects.find((p) => p.id === projectId);
  // The archived list is read from the app's own chats, so it is whole: one not yet read, or left out of Everything, is in it too.
  const words = fold(query).split(/\s+/).filter(Boolean);
  const from = now - (RANGES.find((r) => r.id === range)?.days || Infinity) * DAY;
  const fits = (title: string, at: number, inProject: string | null, found: boolean) =>
    (!projectId || inProject === projectId) && at >= from && (found || words.every((w) => fold(title).includes(w)));
  const said = new Set(query.trim() ? hits.filter((h) => h.kind === "chat").map((h) => h.sourceId) : []);
  const archived = !onlyArchived ? [] : [
    ...(kinds.length ? [] : projects.filter((p) => p.archivedAt && fits(p.name, p.archivedAt, p.id, false))
      .map((p) => ({ id: p.id, kind: "project" as const, title: p.name, at: p.archivedAt!, from: "", own: true }))),
    ...(kinds.length && !kinds.includes("chat") ? [] : chats.filter((c) => gone.has(c.id) && !c.initiatedByZoneId && fits(c.title, c.updatedAt, c.projectId, said.has(c.id)))
      .sort((a, b) => b.updatedAt - a.updatedAt)
      .map((c) => ({ id: c.id, kind: "chat" as const, title: c.title || "Untitled chat", at: c.updatedAt, from: projects.find((p) => p.id === c.projectId)?.name ?? "", own: !!c.archivedAt }))),
  ];
  const restore = (row: (typeof archived)[number]) => {
    const p = projects.find((x) => x.id === row.id);
    void (row.kind === "project" ? setProjectArchived(p!, false) : bringBack(row.id)).catch(reportError("Couldn't bring it back"));
  };
  // What narrows the list, each shown as a chip that takes it off.
  const narrowed: { key: string; label: string; off: () => void }[] = [
    ...KINDS.filter((k) => kinds.includes(k.id)).map((k) => ({ key: k.id, label: k.label, off: () => setKinds(kinds.filter((x) => x !== k.id)) })),
    ...(range !== "any" ? [{ key: "range", label: RANGES.find((r) => r.id === range)!.label, off: () => setRange("any") }] : []),
    ...who.map((e) => ({ key: e.id, label: e.name, off: () => setWho(who.filter((x) => x.id !== e.id)) })),
    ...(onlyArchived ? [{ key: "archived", label: "Archived", off: () => setOnlyArchived(false) }] : []),
    ...(project ? [{ key: "project", label: project.name, off: () => setProjectId("") }] : []),
    ...(sort === "date" && query.trim() ? [{ key: "sort", label: "Newest first", off: () => setSort("relevance") }] : []),
  ];
  const clear = () => { setKinds([]); setRange("any"); setWho([]); setProjectId(""); setSort("relevance"); setOnlyArchived(false); };

  if (mailId) return <MailView key={mailId} id={mailId} onBack={() => setMailId("")} />;
  if (showSettings) return (
    <div className="flex h-full min-h-0 flex-col" data-testid="everything-settings">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] p-3">
        <button onClick={() => setShowSettings(false)} className="flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ArrowLeft size={12} /> Back</button>
        <span className="text-sm font-medium">Everything settings</span>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-4"><EverythingSettings /></div>
    </div>
  );
  const askAbout = (e: BrainEntity) => { setWho([e]); setTab("results"); setAnswer(null); };

  const count = (id: string) => (id === "people" ? (status?.people ?? 0) + (status?.topics ?? 0) : id === "results" ? 0 : status?.facts[id as "decision" | "todo"] ?? 0);

  return (
    <div className="mz-ev flex h-full min-h-0 flex-col overflow-hidden" data-probe>
      <div className="mz-ev-head">
        <form className="mz-ev-ask" onSubmit={(e) => { e.preventDefault(); void ask(); }}>
          <Search size={16} aria-hidden className="shrink-0 text-[var(--color-text-muted)]" />
          <input
            autoFocus={!matchMedia("(pointer: coarse)").matches} // on a phone the keyboard would cover the results
            value={query}
            onChange={(e) => { setQuery(e.target.value); setAnswer(null); if (tab === "people") setTab("results"); }}
            onKeyDown={(e) => { if (e.key === "ArrowDown") { e.preventDefault(); list.current?.querySelector<HTMLElement>("[data-row]")?.focus(); } }}
            placeholder="Search, or ask a question"
            aria-label="Search everything"
          />
          {query && <button type="button" onClick={() => { setQuery(""); setAnswer(null); }} aria-label="Clear the search" title="Clear" className="mz-ev-clear"><X size={14} /></button>}
          <button type="submit" disabled={!query.trim() || asking} title="Answer from your chats, boards, memories and files, with sources" className="mz-ev-go">
            {asking ? <Loader2 size={14} className="animate-spin" /> : <Sparkles size={14} />} Ask
          </button>
        </form>
        <div className="mz-ev-bar">
          <div role="tablist" aria-label="Everything" onKeyDown={(e) => rovingKeyDown(e, "[role=tab]", { orientation: "horizontal", select: true })} className="mz-ev-tabs">
            {TABS.map(([id, label], i) => (
              <button key={id} role="tab" aria-selected={tab === id} tabIndex={rovingTab(tab === id, i, true)} onClick={() => setTab(id)}>
                {label}{count(id) > 0 && <span className="mz-ev-n">{count(id)}</span>}
              </button>
            ))}
          </div>
          {tab === "results" && (
            <button ref={filterBtn} type="button" onClick={() => setFiltering((v) => !v)} aria-haspopup="dialog" aria-expanded={filtering} aria-label="Filter" title="Filter" className="mz-ev-filter">
              <SlidersHorizontal size={14} /> <span>Filter</span>
            </button>
          )}
        </div>
        {tab === "results" && narrowed.length > 0 && (
          <div className="mz-ev-chips" data-testid="everything-narrowed">
            {narrowed.map((n) => (
              <button key={n.key} type="button" onClick={n.off} aria-label={`Remove ${n.label}`}>{n.label} <X size={12} /></button>
            ))}
            {narrowed.length > 1 && <button type="button" onClick={clear} className="all">Clear all</button>}
          </div>
        )}
      </div>
      <Popover open={filtering} onClose={() => setFiltering(false)} anchorRef={filterBtn} align="end" className="mz-ev-pop rounded-lg bg-[var(--color-panel)] shadow-lg ring-1 ring-[var(--color-border)]">
        <div role="dialog" aria-label="Filter" data-testid="everything-filter">
          <h3>Kind</h3>
          <div className="mz-ev-kinds">
            {KINDS.map((k) => {
              const on = kinds.includes(k.id);
              return <button key={k.id} type="button" aria-pressed={on} onClick={() => setKinds(on ? kinds.filter((x) => x !== k.id) : [...kinds, k.id])}><k.Icon size={13} /> {k.label}</button>;
            })}
          </div>
          <label><span>When</span>
            <SettingSelect value={range} onChange={setRange} label="When">{RANGES.map((r) => <option key={r.id} value={r.id}>{r.label}</option>)}</SettingSelect>
          </label>
          <label><span>Order</span>
            <SettingSelect value={sort} onChange={(v) => setSort(v as "relevance" | "date")} label="Order">
              <option value="relevance">Best match</option>
              <option value="date">Newest first</option>
            </SettingSelect>
          </label>
          {(onlyArchived || gone.size > 0 || projects.some((p) => p.archivedAt)) && (
            <label><span>Show</span>
              <SettingSelect value={onlyArchived ? "archived" : ""} onChange={(v) => { setOnlyArchived(v === "archived"); setAnswer(null); }} label="Show">
                <option value="">Everything</option>
                <option value="archived">Archived</option>
              </SettingSelect>
            </label>
          )}
          {projects.length > 0 && (
            <label><span>Project</span>
              <SettingSelect value={projectId} onChange={setProjectId} label="Project">
                <option value="">All projects</option>
                {(onlyArchived ? projects : liveProjects(projects, projectId)).map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
              </SettingSelect>
            </label>
          )}
          {choices.length > 0 && (
            <label><span>About</span>
              <SettingSelect value="" label="Only about a person or topic" onChange={(v) => { const c = choices.find((x) => x.id === v); if (c) setWho([...who, c]); }}>
                <option value="">{who.length ? "Add a person or topic" : "Anyone or anything"}</option>
                {choices.filter((c) => !who.some((w) => w.id === c.id)).map((c) => <option key={c.id} value={c.id}>{c.kind === "person" ? "Person: " : "Topic: "}{c.name}</option>)}
              </SettingSelect>
            </label>
          )}
        </div>
      </Popover>

      <div className="min-h-0 flex-1 overflow-y-auto" data-tall>
       <div ref={list} className="mz-ev-list" onKeyDown={(e) => rovingKeyDown(e, "[data-row]", { orientation: "vertical" })}>
        {tab === "people" ? <PeopleTopics key={locked} onOpen={openSource} onAsk={askAbout} extracting={status?.extract !== false} /> : (<>
        {answer && tab === "results" && (
          <section className="mz-ev-answer" aria-label="Answer" data-testid="everything-answer">
            {answer.answer ? <Markdown source={answer.answer} fontSize="inherit" plainTables /> : <p className="text-[var(--color-text-muted)]">{answer.error ? `${errorText(answer.error)} The sources are below.` : answer.note}</p>}
            {answer.sources.length > 0 && (
              <ol aria-label="Sources">
                {answer.sources.map((src) => (
                  <li key={src.n}>
                    <button onClick={() => openSource(src.sourceKind, src.sourceId, src.ref, src.path)} title={mailSnippet(src.text)?.body ?? src.text}>
                      <span className="n">{src.n}</span>
                      <KindIcon kind={src.kind} />
                      <span className="t">{src.title}</span>
                      <time>{relTime(src.at, now)}</time>
                    </button>
                  </li>
                ))}
              </ol>
            )}
          </section>
        )}

        {tab === "results" && onlyArchived ? (
          archived.length === 0 ? (
            <EmptyState icon={<Archive size={16} />} title={query.trim() ? `Nothing archived matches “${query.trim()}”` : "Nothing archived"} action={<button type="button" onClick={clear} className="rounded-md border border-[var(--color-border)] px-3 py-1.5 text-sm hover:border-[var(--color-accent)] coarse:min-h-11">Clear the filters</button>}>
              Archive a chat or a project from its menu to put it away here.
            </EmptyState>
          ) : (
            <ul data-testid="everything-archived">
              {/* shortcut: the newest 200 are drawn; search and the filters reach the rest. */}
              {archived.length > 200 && <li role="status" className="px-3 py-1.5 text-xs text-[var(--color-text-muted)]">Showing 200 of {archived.length.toLocaleString()}. Search or filter to find the rest.</li>}
              {archived.slice(0, 200).map((r) => (
                <li key={r.id} className="mz-ev-fact">
                  <button data-row onClick={() => (r.kind === "project" ? useApp.getState().openProjectsPanel(r.id) : openSource("chat", r.id, null))} className="mz-ev-row">
                    {r.kind === "project" ? <Folder size={15} aria-hidden className="mz-ev-icon" /> : <KindIcon kind="chat" />}
                    <span className="mz-ev-title">{r.title}</span>
                    <span className="mz-ev-meta" title={fullTime(r.at)}>{r.from && <span className="from">{r.from}</span>}<span className="kind">{r.kind === "project" ? "Project" : "Chat"}</span><time>{relTime(r.at, now)}</time></span>
                  </button>
                  {r.own && (
                    <button title="Bring back" aria-label={`Bring back ${r.title}`} onClick={() => restore(r)} className="mz-ev-del">
                      <ArchiveRestore size={14} />
                    </button>
                  )}
                </li>
              ))}
            </ul>
          )
        ) : tab === "results" ? (
          rows.length === 0 ? (!loaded ? null
            : query.trim() || narrowed.length ? (
              <EmptyState icon={<Search size={16} />} title={query.trim() ? `Nothing matches “${query.trim()}”` : "Nothing here"} action={narrowed.length > 0 && <button type="button" onClick={clear} className="rounded-md border border-[var(--color-border)] px-3 py-1.5 text-sm hover:border-[var(--color-accent)] coarse:min-h-11">Clear the filters</button>}>
                {narrowed.length ? "Only looking where the filters say." : "Try fewer or other words."}
              </EmptyState>
            ) : <EmptyState icon={<Library size={16} />} title="Nothing here yet">Chats, boards and memories are added in the background as you use them.</EmptyState>
          ) : (
            <ul data-testid="everything-results">
              {rows.map(({ hit: h, more }, i) => {
                const group = timeline ? timeGroup(h.at, now) : "";
                const kind = KINDS.find((k) => k.id === h.kind)?.one;
                const from = projects.find((p) => p.id === h.projectId)?.name;
                // A memory with no title is named by its own first words: say it once, whole.
                const whole = h.kind === "memory" && h.text.startsWith(h.title.replace(/…$/, ""));
                const all = opened.has(`${h.kind}:${h.sourceId}`);
                return (
                  <li key={`${h.kind}:${h.sourceId}`}>
                    {group && (i === 0 || timeGroup(rows[i - 1].hit.at, now) !== group) && <h3>{group}</h3>}
                    <button data-row onClick={() => openSource(h.kind, h.sourceId, h.ref, h.path, h.marks)} onContextMenu={(e) => { if (h.kind === "board") openBoardMenu(e, h.sourceId); }} className="mz-ev-row">
                      <KindIcon kind={h.kind} />
                      <span className="mz-ev-title"><Marked text={whole ? h.text : h.title} marks={h.marks} /></span>
                      <span className="mz-ev-meta" title={fullTime(h.at)}>{from && <span className="from">{from}</span>}<span className="kind">{kind}</span>{h.kind === "chat" && gone.has(h.sourceId) && <span>Archived</span>}<time>{relTime(h.at, now)}</time></span>
                      {!whole && <Snippet text={h.text} marks={h.marks} className="mz-ev-text" />}
                    </button>
                    {more.length > 0 && !all && (
                      <button type="button" data-row className="mz-ev-more" onClick={() => setOpened(new Set(opened).add(`${h.kind}:${h.sourceId}`))}>{more.length} more {more.length === 1 ? "place" : "places"} in this {kind?.toLowerCase()}</button>
                    )}
                    {all && more.map((m) => (
                      <button key={`${m.ref}:${m.text}`} data-row onClick={() => openSource(m.kind, m.sourceId, m.ref, m.path, m.marks)} className="mz-ev-row also">
                        <Snippet text={m.text} marks={m.marks} className="mz-ev-text" />
                      </button>
                    ))}
                  </li>
                );
              })}
            </ul>
          )
        ) : facts.length === 0 ? (
          <EmptyState icon={tab === "todo" ? <ListTodo size={16} /> : <CheckCircle2 size={16} />} title={query.trim() ? `Nothing matches “${query.trim()}”` : tab === "todo" ? "No to-dos yet" : "No decisions yet"}>
            {status?.extract === false ? "Finding decisions and to-dos in chats is off. Turn it on in Sources & settings." : "They are picked out of chats that have been quiet a while, and out of meeting notebooks."}
          </EmptyState>
        ) : (
          <ul data-testid="everything-facts">
            {facts.map((f) => (
              <li key={f.id} className="mz-ev-fact">
                <button data-row onClick={() => f.mailId ? openMail(f.mailId) : f.boardId ? openSource("board", f.boardId, f.messageId) : openSource("chat", f.chatId, f.messageId)} className="mz-ev-row">
                  <KindIcon kind={f.kind} />
                  <span className="mz-ev-title">{f.text}</span>
                  <span className="mz-ev-meta" title={fullTime(f.at)}><time>{relTime(f.at, now)}</time></span>
                  <span className="mz-ev-text text-[var(--color-text-muted)]">{f.chatTitle}</span>
                </button>
                <button title="Delete: it's wrong" aria-label={`Delete: ${f.text}`} onClick={() => void api.brainDeleteFact(f.id).then(() => { setFacts((now) => now.filter((x) => x.id !== f.id)); loadStatus(); }).catch(reportError("Couldn't delete it"))} className="mz-ev-del">
                  <Trash2 size={14} />
                </button>
              </li>
            ))}
          </ul>
        )}
        </>)}
       </div>
      </div>

      <div className="mz-ev-foot">
        <span className="line-clamp-2 min-w-0" title={status?.embeddingNote ?? undefined}>
          {status ? `${counts || "Nothing read yet"}${status.pendingChanges ? ` · ${status.pendingChanges} ${status.pendingChanges === 1 ? "change" : "changes"} to read` : ""}${status.search === "keyword" ? "" : " · by words and meaning"}` : ""}
        </span>
        <button onClick={() => void refresh()} title="Read new changes now" aria-label="Refresh" className="ml-auto"><RefreshCw size={13} /></button>
        <button onClick={() => setShowSettings(!showSettings)} title="Everything settings" aria-label="Everything settings" aria-pressed={showSettings}><Settings2 size={13} /> <span>Sources &amp; settings</span></button>
      </div>
    </div>
  );
}

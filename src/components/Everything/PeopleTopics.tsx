import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, CheckCircle2, ListTodo, Loader2, Eye, EyeOff, Merge, Pencil, Sparkles, User, Hash, MessageSquare, PenLine, Mail, Mic, FileText, Search } from "lucide-react";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { isNotFound } from "@/lib/goneIsDone";
import { EmptyState } from "@/components/common/EmptyState";
import { ErrorNote } from "@/components/common/ErrorNote";
import { openBoard } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { Snippet } from "./Snippet";
import { openMail } from "@/lib/everything";
import type { BrainEntity, BrainEntityItem, BrainEntityPage, BrainKind } from "@/lib/types";

const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { day: "numeric", month: "short", year: new Date(ms).getFullYear() === new Date().getFullYear() ? undefined : "numeric" });

type Open = (kind: BrainKind, id: string, ref: string | null, path?: string | null) => void;

function Section({ title, icon, count, children }: { title: string; icon: React.ReactNode; count: number; children: React.ReactNode }) {
  if (!count) return null;
  return (
    <section data-testid={`entity-${title.toLowerCase().replace(/[^a-z]+/g, "-")}`}>
      <h3 className="flex px-0! items-center gap-1.5 text-2xs font-medium text-[var(--color-text-muted)]">{icon} {title} ({count})</h3>
      <ul className="-mx-2 flex flex-col gap-0.5">{children}</ul>
    </section>
  );
}

function Items({ items, onOpen }: { items: BrainEntityItem[]; onOpen: Open }) {
  return (
    <>
      {items.map((it, i) => (
        <li key={`${it.sourceId}:${it.ref}:${i}`}>
          <button onClick={() => onOpen(it.kind, it.sourceId, it.ref)} onContextMenu={(e) => { if (it.kind === "board") openBoardMenu(e, it.sourceId); }} className="w-full rounded-md px-2 py-1 text-left hover:bg-[var(--color-panel-hover)]">
            <div className="flex items-center gap-2 text-sm"><span className="min-w-0 truncate font-medium">{it.title || "(untitled)"}</span><span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">{day(it.at)}</span></div>
            {it.text && <Snippet text={it.text} className="text-xs" />}
          </button>
        </li>
      ))}
    </>
  );
}

/** One person's or topic's page: what they are in, over time, each line openable. */
function EntityPage({ id, all, onBack, onOpen, onAsk, onChanged }: { id: string; all: BrainEntity[]; onBack: () => void; onOpen: Open; onAsk: (e: BrainEntity) => void; onChanged: () => void }) {
  const [page, setPage] = useState<BrainEntityPage | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const load = useCallback(() => { api.brainEntity(id).then(setPage).catch(setError); }, [id]);
  useEffect(load, [load]);
  if (error && !page) return isNotFound(error) ? <p className="text-xs text-[var(--color-text-muted)]">This is gone (everything it was found in was left out or removed).</p> : <ErrorNote error={error} context="Couldn't open it" />;
  if (!page) return <Loader2 size={14} className="animate-spin" />;
  const same = all.filter((e) => e.kind === page.kind && e.id !== id);
  const self = all.find((e) => e.id === id);
  const words = page.name.toLowerCase().split(/\s+/);
  const also = [...page.aliases.filter((a) => a !== page.name.toLowerCase() && !words.includes(a)), ...page.emails]; // "priya" says nothing beside "Priya Shah"
  const save = async () => {
    const name = (editing ?? "").trim();
    setEditing(null);
    if (name && name !== page.name) await api.brainEntityUpdate(id, { name }).catch(reportError("Couldn't rename"));
    load();
    onChanged();
  };
  return (
    <div data-testid="entity-page">
      <button onClick={onBack} className="mb-2 flex items-center gap-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ArrowLeft size={12} /> People &amp; topics</button>
      <div className="flex flex-wrap items-center gap-2">
        {editing === null ? <h2 className="text-base font-semibold [overflow-wrap:anywhere]">{page.name}</h2>
          : <input autoFocus value={editing} onChange={(e) => setEditing(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void save(); if (e.key === "Escape") setEditing(null); }} onBlur={() => void save()} aria-label="Name" className="input h-8 text-base" />}
        <span className="rounded-full border border-[var(--color-border)] px-2 text-2xs text-[var(--color-text-muted)] first-letter:uppercase">{page.kind}</span>
        <div className="ml-auto flex flex-wrap items-center gap-1.5 text-xs">
          {self && <button onClick={() => onAsk(self)} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 coarse:px-3 hover:bg-[var(--color-panel-hover)]"><Sparkles size={12} /> Ask about {page.name}</button>}
          <button onClick={() => setEditing(page.name)} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 coarse:px-3 hover:bg-[var(--color-panel-hover)]"><Pencil size={12} /> Rename</button>
          {same.length > 0 && (
            <label className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:py-0"><Merge size={12} />
              <select aria-label="Merge into" value="" className="bg-transparent text-xs coarse:border-0"
                onChange={(e) => { const into = e.target.value; if (into) void api.brainEntityMerge(id, into).then(() => { onChanged(); onBack(); }).catch(reportError("Couldn't merge")); }}>
                <option value="">Merge into…</option>
                {same.map((e) => <option key={e.id} value={e.id}>{e.name}</option>)}
              </select>
            </label>
          )}
          <button onClick={() => void api.brainEntityUpdate(id, { hidden: !page.hidden }).then(() => { onChanged(); onBack(); }).catch(reportError("Couldn't change it"))} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 coarse:px-3 hover:bg-[var(--color-panel-hover)]">
            {page.hidden ? <><Eye size={12} /> Show</> : <><EyeOff size={12} /> Hide</>}
          </button>
        </div>
      </div>
      {also.length > 0 && <p className="mt-1 text-xs text-[var(--color-text-muted)]">Also: {also.join(", ")}</p>}
      <Section title="Decisions" icon={<CheckCircle2 size={12} />} count={page.facts.filter((f) => f.kind === "decision").length}>
        {page.facts.filter((f) => f.kind === "decision").map((f) => <FactRow key={f.id} f={f} onOpen={onOpen} />)}
      </Section>
      <Section title="To-dos" icon={<ListTodo size={12} />} count={page.facts.filter((f) => f.kind === "todo").length}>
        {page.facts.filter((f) => f.kind === "todo").map((f) => <FactRow key={f.id} f={f} onOpen={onOpen} />)}
      </Section>
      <Section title="Chats" icon={<MessageSquare size={12} />} count={page.chats.length}><Items items={page.chats} onOpen={onOpen} /></Section>
      <Section title="Boards" icon={<PenLine size={12} />} count={page.boards.length}><Items items={page.boards} onOpen={onOpen} /></Section>
      <Section title="Emails" icon={<Mail size={12} />} count={page.emailsList.length}><Items items={page.emailsList} onOpen={onOpen} /></Section>
      <Section title="Notebook lines" icon={<Mic size={12} />} count={page.notebookLines.length}>
        {page.notebookLines.map((l, i) => (
          <li key={`${l.notebookId}:${l.start}:${i}`}>
            <button onClick={() => openBoard(l.boardId, `nb:${l.notebookId}:${l.start}`)} onContextMenu={(e) => openBoardMenu(e, l.boardId)} className="w-full rounded-md px-2 py-1 text-left hover:bg-[var(--color-panel-hover)]">
              <div className="flex items-center gap-2 text-sm"><span className="min-w-0 truncate font-medium">{l.title}</span><span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">{day(l.at)}</span></div>
              <div className="line-clamp-2 text-xs text-[var(--color-text-muted)]"><b>{l.speaker}:</b> {l.text}</div>
            </button>
          </li>
        ))}
      </Section>
      <Section title="Memories and files" icon={<FileText size={12} />} count={page.other.length}><Items items={page.other} onOpen={onOpen} /></Section>
      {!page.facts.length && !page.chats.length && !page.boards.length && !page.emailsList.length && !page.notebookLines.length && <p className="mt-4 text-xs text-[var(--color-text-muted)]">Nothing is linked to this yet.</p>}
    </div>
  );
}

function FactRow({ f, onOpen }: { f: BrainEntityPage["facts"][number]; onOpen: Open }) {
  return (
    <li>
      <button onClick={() => f.mailId ? openMail(f.mailId) : f.boardId ? onOpen("board", f.boardId, f.messageId) : onOpen("chat", f.chatId, f.messageId)} className="w-full rounded-md px-2 py-1 text-left hover:bg-[var(--color-panel-hover)]">
        <div className="text-sm">{f.text}</div>
        <div className="text-2xs text-[var(--color-text-muted)]">{f.chatTitle} · {day(f.at)}</div>
      </button>
    </li>
  );
}

/** Who and what keeps coming up (docs/SECOND_BRAIN.md, phase 4). */
export function PeopleTopics({ onOpen, onAsk, extracting }: { onOpen: Open; onAsk: (e: BrainEntity) => void; extracting: boolean }) {
  const [kind, setKind] = useState<"person" | "topic">("person");
  const [hidden, setHidden] = useState(false);
  const [q, setQ] = useState("");
  const [list, setList] = useState<BrainEntity[] | null>(null);
  const [everyone, setEveryone] = useState<BrainEntity[]>([]);
  const [open, setOpen] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [extra, setExtra] = useState(0); // topics seen in only one source, left out of the list
  const picked = useRef(false);
  // Only topics found so far: open on them rather than on an empty People list.
  useEffect(() => { if (!picked.current && everyone.length > 0 && everyone.every((e) => e.kind === "topic")) setKind("topic"); }, [everyone]);
  const latest = useRef(0); // a slow answer to an earlier choice must not replace a later one's
  const load = useCallback(() => {
    const mine = ++latest.current, now = () => mine === latest.current;
    const o = { kind, q: q.trim() || undefined, hidden };
    api.brainEntities({ ...o, all: showAll }).then((l) => {
      if (!now()) return;
      setList(l);
      if (kind === "topic" && !showAll) void api.brainEntities({ ...o, all: true }).then((a) => now() && setExtra(a.length - l.length)).catch(() => {});
      else setExtra(0);
    }).catch(reportError("Couldn't load them"));
    api.brainEntities({ all: true }).then(setEveryone).catch(() => {});
  }, [kind, q, hidden, showAll]);
  useEffect(() => { const t = setTimeout(load, q ? 200 : 0); return () => clearTimeout(t); }, [load, q]);
  if (open) return <EntityPage id={open} all={everyone} onBack={() => setOpen("")} onOpen={onOpen} onAsk={onAsk} onChanged={load} />;
  return (
    <div data-testid="people-topics">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        {([["person", "People", <User key="p" size={12} />], ["topic", "Topics", <Hash key="t" size={12} />]] as const).map(([k, label, icon]) => (
          <button key={k} aria-pressed={kind === k} onClick={() => { picked.current = true; setKind(k); }}
            className={`flex items-center gap-1 rounded-full border px-2 py-0.5 coarse:min-h-11 coarse:px-3.5 ${kind === k ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>{icon} {label}</button>
        ))}
        {kind === "topic" && (showAll || extra > 0) && (
          <label className="flex items-center gap-1.5 text-[var(--color-text-muted)] coarse:min-h-11"><input type="checkbox" checked={showAll} onChange={(e) => setShowAll(e.target.checked)} /> Show all{extra > 0 ? ` (${extra} more)` : ""}</label>
        )}
        <label className="flex items-center gap-1.5 text-[var(--color-text-muted)] coarse:min-h-11"><input type="checkbox" checked={hidden} onChange={(e) => setHidden(e.target.checked)} /> Hidden</label>
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a name" aria-label="Find a person or topic" className="input ml-auto h-7 w-40 text-xs narrow:ml-0 narrow:w-full" />
      </div>
      {!list ? <Loader2 size={14} className="mt-3 animate-spin" />
        : list.length === 0 && q.trim() ? <EmptyState icon={<Search size={16} />} title={`Nothing matches “${q.trim()}”`} action={<button type="button" onClick={() => setQ("")} className="rounded-md border border-[var(--color-border)] px-3 py-1.5 text-sm hover:border-[var(--color-accent)] coarse:min-h-11">Clear the name</button>} />
        : list.length === 0 ? <p className="mt-3 text-xs text-[var(--color-text-muted)]">{extracting ? (hidden ? "None hidden." : "No one yet. People and topics appear as chats go quiet.") : "Finding people and topics is off (Everything settings)."}</p>
        : (
          <ul className="-mx-2 mt-2 flex flex-col gap-0.5" data-testid="entity-list">
            {list.map((e) => (
              <li key={e.id}>
                <button onClick={() => setOpen(e.id)} className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left coarse:min-h-11 hover:bg-[var(--color-panel-hover)]">
                  <span className="min-w-0 truncate text-sm font-medium">{e.name}</span>
                  {e.emails[0] && <span className="min-w-0 truncate text-2xs text-[var(--color-text-muted)]">{e.emails[0]}</span>}
                  <span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">{e.sources} {e.sources === 1 ? "place" : "places"} · {day(e.lastAt)}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
    </div>
  );
}

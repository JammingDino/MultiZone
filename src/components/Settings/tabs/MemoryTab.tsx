import { useEffect, useMemo, useState } from "react";
import { useEditForm } from "@/lib/useEditForm";
import { useMaker, type Makes } from "@/lib/useMaker";
import { useKept } from "@/lib/kept";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { Brain, FolderPlus, Pin, Plus, PinOff, Trash2 } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { EmptyState } from "@/components/common/EmptyState";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { liveProjects } from "@/lib/archive";
import type { Memory } from "@/lib/types";
import { reportError } from "@/lib/reportError";
import { breadcrumb, canBeFiled, groupMemories, isTopic, moveTargets, scopeKey, scopeLabel, topicOptions, treeOf, type TopicNode } from "@/lib/memoryScopes";
import { More } from "@/components/common/ClampText";
import { ToggleRow } from "@/components/common/Toggle";
import { ChangedNote, GoneNote, NumberField } from "../controls";
import { oneAtATime } from "@/lib/oneAtATime";

const selectCls =
  "min-w-0 max-w-[16rem] truncate rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-1 py-0.5 text-2xs font-medium text-[var(--color-text-muted)] outline-none focus:border-[var(--color-accent)]";
const textBtn = "rounded px-2 py-0.5 text-2xs hover:bg-[var(--color-panel-hover)]";

/** Rows drawn at once; Show more draws as many again. */
const ROWS = 200;

/** A row's list of places or topics, which can be hundreds long: only what is picked, until it is used. */
function PickOne({ picked, options, ...rest }: { picked: { value: string; label: string }; options: () => { value: string; label: string }[] } & React.SelectHTMLAttributes<HTMLSelectElement>) {
  const [used, setUsed] = useState(false);
  return (
    <select {...rest} value={picked.value} onPointerDown={() => setUsed(true)} onFocus={() => setUsed(true)} className={selectCls}>
      {(used ? options() : [picked]).map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
    </select>
  );
}

/** A memory as its form holds it. */
const asInput = (m: Memory) => ({ id: m.id, scope: m.scope, scopeId: m.scopeId, topic: isTopic(m), content: m.content, title: (isTopic(m) ? m.title : m.label) ?? "" });

export function MemoryTab() {
  const [ask, askDialog] = useConfirmDelete();
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const memories = useApp((s) => s.memories);
  const refreshMemories = useApp((s) => s.refreshMemories);
  const projects = useApp((s) => s.projects);
  const chats = useApp((s) => s.chats);
  const { draft, changed, open: setForm, edit, look, gone, save: send } = useEditForm<ReturnType<typeof asInput>>("memory");
  const stored = (l: Memory[], id: string) => { const m = l.find((x) => x.id === id); return m && asInput(m); };
  const now = async (id: string) => stored(await api.listMemories(), id);
  useEffect(() => { look(now).catch(() => {}); }, [memories]); // eslint-disable-line react-hooks/exhaustive-deps
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [query, setQuery] = useState("");
  const [adding, setAdding] = useKept<string | null>("memory.new", null);
  const [makes, keepMakes] = useKept<Makes | null>("memory.new.makes", null);
  // Search runs server-side, with the same word matching recall uses, so what
  // it finds is what a message about those words would bring in.
  const [found, setFound] = useState<Memory[] | null>(null);

  useEffect(() => {
    refreshMemories().catch(reportError("Couldn't load memories"));
    const un = api.onMemoryUpdated(() => refreshMemories().catch(reportError("Couldn't load memories")));
    return () => { un.then((f) => f()).catch(() => {}); };
  }, [refreshMemories]);

  useEffect(() => {
    const q = query.trim();
    if (!q) { setFound(null); return; }
    let live = true;
    const t = setTimeout(() => {
      api.listMemories(q).then((r) => { if (live) setFound(r); }).catch(reportError("Couldn't search memories"));
    }, 150);
    return () => { live = false; clearTimeout(t); };
  }, [query, memories]);

  async function saveEdit() {
    if (!draft || await look(now)) return;
    // A fact's short title: blank clears it, and the list derives one from the text. A topic keeps its old name.
    const title = draft.title.trim();
    const named = draft.topic ? { title: title || (gone ? "New topic" : undefined) } : { label: title };
    await send(({ id }) => api.upsertMemory({ id, scope: draft.scope, scopeId: draft.scopeId, content: draft.content, ...named }));
    setForm(null);
    await refreshMemories();
  }

  async function remove(m: Memory) {
    const topic = isTopic(m);
    if (!(await ask({ name: (topic ? m.title : m.label || m.autoLabel) || "memory", detail: topic ? "What is under it moves up a level." : undefined }))) return;
    const id = m.id;
    await api.deleteMemory(id);
    await refreshMemories();
  }

  async function move(m: Memory, value: string) {
    const t = moveTargets(m, liveProjects(projects, m.scope === "project" ? m.scopeId : null), chats).find((x) => x.value === value);
    if (!t) return;
    await api.moveMemory(m.id, t.scope, t.scopeId);
    await refreshMemories();
  }

  async function file(m: Memory, parentId: string) {
    await api.moveMemory(m.id, m.scope, m.scopeId, parentId || null);
    await refreshMemories();
  }

  async function newTopic(sample: Memory) {
    const t = await api.upsertMemory({ scope: sample.scope, scopeId: sample.scopeId, content: "", title: "New topic" });
    await refreshMemories();
    setForm(asInput(t));
  }

  /** A memory typed in here: for every chat until it is moved. */
  const [one] = useState(oneAtATime);
  const added = async () => {
    setAdding(null);
    keepMakes(null);
    setQuery("");
    await refreshMemories();
  };
  const make = useMaker(adding === null ? null : () => adding.trim(), (content, id) => api.upsertMemory({ id, scope: "global", scopeId: null, content, source: "user" }), [makes, keepMakes], memories, () => void added().catch(() => {}));
  async function add() {
    if (!adding?.trim()) return;
    await make();
    await added();
  }

  async function togglePin(m: Memory) {
    await api.pinMemory(m.id, !m.pinned);
    await refreshMemories();
  }

  const toggle = (id: string) =>
    setCollapsed((c) => { const n = new Set(c); if (n.has(id)) n.delete(id); else n.add(id); return n; });

  const limit = typeof appSettings.memoryScopeLimit === "number" ? appSettings.memoryScopeLimit : 50;
  const budget = typeof appSettings.memoryBudgetTokens === "number" ? appSettings.memoryBudgetTokens : 400;
  const topicLimit = typeof appSettings.memoryTopicLimit === "number" ? appSettings.memoryTopicLimit : 20;
  const shown = found ?? memories;
  const groups = useMemo(() => groupMemories(shown, projects, chats), [shown, projects, chats]);
  const facts = memories.filter((m) => !isTopic(m)).length;
  const [rows, setRows] = useState(ROWS);
  let left = rows, cut = false;
  /** Whether one more row is drawn; the one being edited always is. */
  const room = (id?: string) => (left > 0 ? (left--, true) : ((cut = true), !!id && draft?.id === id));

  const editButtons = (m: Memory) =>
    draft?.id === m.id ? (
      <>
        <button onClick={() => saveEdit().catch(reportError("Couldn't save the memory"))} className={`${textBtn} text-[var(--color-accent)]`}>Save</button>
        <button onClick={() => setForm(null)} className={`${textBtn} text-[var(--color-text-muted)]`}>Cancel</button>
      </>
    ) : (
      <button onClick={() => setForm(asInput(m))} className={`${textBtn} text-[var(--color-text-muted)]`}>{isTopic(m) ? "Rename" : "Edit"}</button>
    );

  const deleteButton = (m: Memory) => (
    <button
      onClick={() => remove(m).catch(reportError("Couldn't delete the memory"))}
      className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)]"
      title={isTopic(m) ? "Delete the topic; what is under it moves up a level" : "Delete"}
      aria-label={isTopic(m) ? "Delete topic" : "Delete memory"}
    >
      <Trash2 size={12} />
    </button>
  );

  const topicSelect = (m: Memory) => {
    if (!canBeFiled(m, memories)) return null;
    const under = m.parentId ? memories.find((t) => t.id === m.parentId && isTopic(t)) : undefined;
    return (
      <PickOne
        picked={under ? { value: under.id, label: [breadcrumb(under, memories), under.title].filter(Boolean).join(" › ") } : { value: "", label: "No topic" }}
        options={() => [{ value: "", label: "No topic" }, ...topicOptions(m, memories).map((o) => ({ value: o.id, label: o.label }))]}
        onChange={(e) => file(m, e.target.value).catch(reportError("Couldn't file the memory"))}
        aria-label="Topic"
        title="File under a topic"
      />
    );
  };

  const factRow = (m: Memory, crumb?: string) => room(m.id) && (
    <div key={m.id} data-memory-id={m.id} className="mz-fold rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
      <div className="mb-1 flex items-center justify-between gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <PickOne
            picked={{ value: scopeKey(m.scope, m.scopeId), label: scopeLabel(m, projects, chats) }}
            options={() => moveTargets(m, liveProjects(projects, m.scope === "project" ? m.scopeId : null), chats)}
            onChange={(e) => move(m, e.target.value).catch(reportError("Couldn't move the memory"))}
            aria-label="Who sees this memory"
            title="Move: who sees this memory"
          />
          {topicSelect(m)}
          {m.pinned && <span className="shrink-0 text-2xs font-medium text-[var(--color-accent)]">Pinned</span>}
          {m.source === "user" && (
            <span className="shrink-0 text-2xs text-[var(--color-text-muted)]" title="You stated this, so it ranks first">
              You said
            </span>
          )}
        </div>
        <div className="mz-fold-acts">
          {editButtons(m)}
          <button
            onClick={() => togglePin(m).catch(reportError("Couldn't pin the memory"))}
            className={`rounded p-1 hover:bg-[var(--color-panel-hover)] ${m.pinned ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}
            title={m.pinned ? "Unpin: send only when a message is about it" : "Pin: send with every message"}
            aria-label={m.pinned ? "Unpin memory" : "Pin memory"}
            aria-pressed={m.pinned}
          >
            {m.pinned ? <PinOff size={12} /> : <Pin size={12} />}
          </button>
          {deleteButton(m)}
        </div>
      </div>
      {crumb && <div className="mb-0.5 text-2xs text-[var(--color-text-muted)]">{crumb}</div>}
      {draft?.id === m.id ? (
        <div className="flex flex-col gap-1">
          <input
            value={draft.title}
            onChange={(e) => edit((d) => ({ ...d, title: e.target.value }))}
            placeholder={m.autoLabel ? `Short title (blank: ${m.autoLabel})` : "Short title, 1–3 words"}
            aria-label="Short title"
            className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
          />
          <textarea
            value={draft.content}
            onChange={(e) => edit((d) => ({ ...d, content: e.target.value }))}
            rows={3}
            aria-label="Memory"
            className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]"
          />
          <ChangedNote show={changed && !gone} />
        </div>
      ) : (
        <>
          {/* A title taken from a short fact is the fact again, one line above it. */}
          {(m.label || m.autoLabel !== m.content.replace(/[.!?\s]+$/, "")) && (
            <div
              className={`text-xs font-medium [overflow-wrap:anywhere] ${m.label ? "text-[var(--color-text)]" : "text-[var(--color-text-muted)]"}`}
              title={m.label ? "Short title: listings show it instead of the whole fact" : "Short title taken from the text; Edit to give one"}
            >
              {m.label || m.autoLabel}
            </div>
          )}
          <div className="text-xs text-[var(--color-text)] [overflow-wrap:anywhere]">{m.content}</div>
        </>
      )}
    </div>
  );

  const topicRow = (n: TopicNode) => {
    const t = n.topic;
    if (!room(t.id)) return null;
    const open = !collapsed.has(t.id);
    return (
      <div key={t.id} data-memory-topic={t.id} className="mz-fold flex flex-col gap-2">
        <div className="mz-fold-line rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5">
          <button
            onClick={() => toggle(t.id)}
            aria-expanded={open}
            aria-label={`${open ? "Collapse" : "Expand"} ${t.title}`}
            className="mt-0.5 shrink-0 rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
          >
            <Disclosure open={open} size={12} />
          </button>
          <div className="min-w-0 flex-1">
            {draft?.id === t.id ? (
              <div className="flex flex-col gap-1">
                <input
                  value={draft.title}
                  onChange={(e) => edit((d) => ({ ...d, title: e.target.value }))}
                  aria-label="Topic name"
                  className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
                />
                <textarea
                  value={draft.content}
                  onChange={(e) => edit((d) => ({ ...d, content: e.target.value }))}
                  rows={2}
                  placeholder="A one-line summary of what is under it"
                  aria-label="Topic summary"
                  className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
                />
                <ChangedNote show={changed && !gone} />
              </div>
            ) : (
              <>
                <div className="flex items-center gap-1.5 text-xs font-medium text-[var(--color-text)]">
                  <span className="truncate">{t.title}</span>
                  <span className="font-normal text-[var(--color-text-muted)]">({n.count})</span>
                  {n.stale && (
                    <span
                      className="inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-[var(--color-accent)]"
                      title="Changed since its summary"
                      aria-label="Summary out of date"
                    />
                  )}
                </div>
                {t.content && <div className="text-2xs text-[var(--color-text-muted)]">{t.content}</div>}
              </>
            )}
          </div>
          <div className="mz-fold-acts">
            {topicSelect(t)}
            {editButtons(t)}
            {deleteButton(t)}
          </div>
        </div>
        {open && (n.topics.length > 0 || n.facts.length > 0) && (
          <div className="ml-3 flex flex-col gap-2 border-l border-[var(--color-border)] pl-3">
            {n.topics.map(topicRow)}
            {n.facts.map((m) => factRow(m))}
          </div>
        )}
      </div>
    );
  };

  return (
    <div className="flex flex-col gap-6">
      {askDialog}
      <section data-search="topic cap|entry cap|pinned|topic map|token budget|max entries|max topics|scope|topic map in prompt|token budget per message|max entries per scope|max topics per scope">
        <h3 className="mb-1 text-sm font-medium">Memory</h3>
        <p className="text-xs text-[var(--color-text-muted)]">
          Facts your zones saved. Pinned ones go with every message, the rest when a message is about them.
        </p>
        <More className="mb-3 mt-1">
          Only zones with the Memory tool save them. Each is kept for the whole app (every chat), a project (its chats)
          or one chat. The model picks; move one to change who sees it. The model can file facts under topics. What a
          locked chat remembered stays hidden until the chat is opened.
        </More>
        <ToggleRow
          label="Model can save memories"
          description="Off, it can still read and forget them, and only you add new ones."
          checked={appSettings.memoryAutoSave !== false}
          onChange={(v) => setAppSettings({ memoryAutoSave: v })}
        />
        <ToggleRow
          label="Show the model your topics"
          description="The main ones, so it can open one and file facts under it."
          checked={appSettings.memoryMap !== false}
          onChange={(v) => setAppSettings({ memoryMap: v })}
        />
        <div className="mt-2 flex flex-col gap-2 text-sm">
          <label className="flex items-center justify-between gap-3">
            <span>Tokens a message may spend on memories</span>
            <NumberField value={budget} min={0} max={20000} onCommit={(v) => setAppSettings({ memoryBudgetTokens: v })} />
          </label>
          <label className="flex items-center justify-between gap-3">
            <span>Most memories in each place</span>
            <NumberField value={limit} min={1} onCommit={(v) => setAppSettings({ memoryScopeLimit: v })} />
          </label>
          <label className="flex items-center justify-between gap-3">
            <span>Most topics in each place</span>
            <NumberField value={topicLimit} min={1} onCommit={(v) => setAppSettings({ memoryTopicLimit: v })} />
          </label>
        </div>
        <p className="mt-1 text-xs text-[var(--color-text-muted)]">
          Pinned memories count first. When a place is full, its oldest unpinned memories are deleted. Topics never are.
        </p>
      </section>

      <section>
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-medium">Stored memories ({found ? `${found.length} of ${facts}` : facts})</h3>
          <div className="flex max-w-full items-center gap-2">
            <button onClick={() => setAdding((a) => a ?? "")} className={`${textBtn} flex shrink-0 items-center gap-1 text-[var(--color-text-muted)] coarse:min-h-11`}><Plus size={12} /> Add a memory</button>
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search memories"
              aria-label="Search memories"
              className="w-48 min-w-0 max-w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
            />
          </div>
        </div>
        {adding !== null && (
          <div data-memory-add className="mb-3 flex flex-col gap-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
            <textarea value={adding} onChange={(e) => setAdding(e.target.value)} rows={2} autoFocus aria-label="New memory" placeholder="e.g. I take my coffee black" className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]" />
            <div className="flex flex-wrap items-center justify-end gap-1">
              <span className="mr-auto text-2xs text-[var(--color-text-muted)]">Every chat sees it, until you move it.</span>
              {!adding.trim() && <span role="status" className="text-2xs text-[var(--color-text-muted)]">Write the memory first.</span>}
              <button onClick={() => one(add).catch(reportError("Couldn't save the memory"))} disabled={!adding.trim()} className={`${textBtn} coarse:min-h-11 text-[var(--color-accent)] disabled:opacity-50`}>Save</button>
              <button onClick={() => { setAdding(null); keepMakes(null); }} className={`${textBtn} coarse:min-h-11 text-[var(--color-text-muted)]`}>Cancel</button>
            </div>
          </div>
        )}
        {/* A deleted memory has no row left to hold its form, so the form gets a place of its own. */}
        {draft && gone && (
          <div data-memory-gone className="mb-3 flex flex-col gap-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
            <input value={draft.title} onChange={(e) => edit((d) => ({ ...d, title: e.target.value }))} aria-label={draft.topic ? "Topic name" : "Short title"} className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]" />
            <textarea value={draft.content} onChange={(e) => edit((d) => ({ ...d, content: e.target.value }))} rows={3} aria-label="Memory" className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]" />
            <GoneNote show />
            <div className="flex justify-end gap-1">
              <button onClick={() => one(saveEdit).catch(reportError("Couldn't save the memory"))} className={`${textBtn} coarse:min-h-11 text-[var(--color-accent)]`}>Save as new</button>
              <button onClick={() => setForm(null)} className={`${textBtn} coarse:min-h-11 text-[var(--color-text-muted)]`}>Cancel</button>
            </div>
          </div>
        )}
        {shown.length === 0 ? (
          <EmptyState icon={<Brain size={16} />} title={found ? "No memory mentions that" : "No memories yet"} className="rounded-lg border border-dashed border-[var(--color-border)]">
            {found ? "Try another word." : "Zones that remember things save them here, for you to read, pin or delete. You can add your own too."}
          </EmptyState>
        ) : (
          <div className="flex flex-col gap-4">
            {groups.map((g) => {
              if (left <= 0) { cut = true; return null; }
              const tree = found ? null : treeOf(g.memories);
              return (
                <div key={g.key} data-memory-scope={g.key} className="flex flex-col gap-2">
                  <div className="flex items-center justify-between gap-2">
                    <h4 className="text-xs font-medium text-[var(--color-text-muted)]">
                      {g.label} <span className="font-normal">({g.memories.filter((m) => !isTopic(m)).length})</span>
                    </h4>
                    {!found && (
                      <button
                        onClick={() => one(() => newTopic(g.memories[0])).catch(reportError("Couldn't add the topic"))}
                        className={`${textBtn} flex items-center gap-1 text-[var(--color-text-muted)]`}
                        title="Add a topic"
                      >
                        <FolderPlus size={12} /> New topic
                      </button>
                    )}
                  </div>
                  {tree
                    ? <>{tree.topics.map(topicRow)}{tree.facts.map((m) => factRow(m))}</>
                    : g.memories.map((m) => factRow(m, breadcrumb(m, memories)))}
                </div>
              );
            })}
            {cut && <button onClick={() => setRows((n) => n + ROWS)} className={`${textBtn} self-start text-[var(--color-text-muted)] coarse:min-h-11`}>Show more</button>}
          </div>
        )}
      </section>
    </div>
  );
}

// The Search tab was removed at 0.12.4. It had held no settings since the
// keyless search tools landed at 1.0 — just prose explaining that there was
// nothing to configure, which is not what a Settings pane is for. The tools are
// enabled per zone in the zone editor, and a paid provider is an MCP server.

// ─── API ──────────────────────────────────────────────────────────────────────

import { useEffect, useState } from "react";
import { Pin, PinOff, Trash2 } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import type { Memory } from "@/lib/types";
import { reportError } from "@/lib/reportError";
import { groupMemories, moveTargets, scopeKey } from "@/lib/memoryScopes";
import { ToggleRow } from "@/components/common/Toggle";
import { NumberField } from "../controls";

export function MemoryTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const memories = useApp((s) => s.memories);
  const refreshMemories = useApp((s) => s.refreshMemories);
  const projects = useApp((s) => s.projects);
  const chats = useApp((s) => s.chats);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [query, setQuery] = useState("");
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

  async function saveEdit(id: string) {
    const m = memories.find((x) => x.id === id);
    if (!m) return;
    await api.upsertMemory({ id, scope: m.scope, scopeId: m.scopeId, content: draft });
    setEditingId(null);
    await refreshMemories();
  }

  async function remove(id: string) {
    await api.deleteMemory(id);
    await refreshMemories();
  }

  async function move(m: Memory, value: string) {
    const t = moveTargets(m, projects, chats).find((x) => x.value === value);
    if (!t) return;
    await api.moveMemory(m.id, t.scope, t.scopeId);
    await refreshMemories();
  }

  async function togglePin(m: Memory) {
    await api.pinMemory(m.id, !m.pinned);
    await refreshMemories();
  }

  const limit = typeof appSettings.memoryScopeLimit === "number" ? appSettings.memoryScopeLimit : 50;
  const budget = typeof appSettings.memoryBudgetTokens === "number" ? appSettings.memoryBudgetTokens : 400;
  const shown = found ?? memories;
  const groups = groupMemories(shown, projects, chats);

  return (
    <div className="flex flex-col gap-6">
      <section>
        <h3 className="mb-1 text-sm font-medium">Memory</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Facts zones with the <span className="font-mono">Memory</span> tool save. Pinned ones go with every
          message; the rest only when a message is about them. Each lives in one place: the app (every chat), a
          project (its chats) or a chat (only that conversation). The model picks; move one to change who sees it.
          What a locked chat remembered stays hidden until the chat is opened.
        </p>
        <ToggleRow
          label="Let the model save memories"
          description="Off, it can still read and forget them, and only you add new ones."
          checked={appSettings.memoryAutoSave !== false}
          onChange={(v) => setAppSettings({ memoryAutoSave: v })}
        />
        <div className="mt-3 flex flex-wrap items-center gap-x-6 gap-y-3 text-sm">
          <div className="flex items-center gap-2">
            <span className="text-[var(--color-text-muted)]">Token budget per message</span>
            <NumberField value={budget} min={0} max={20000} onCommit={(v) => setAppSettings({ memoryBudgetTokens: v })} />
          </div>
          <div className="flex items-center gap-2">
            <span className="text-[var(--color-text-muted)]">Max entries per scope</span>
            <NumberField value={limit} min={1} onCommit={(v) => setAppSettings({ memoryScopeLimit: v })} />
          </div>
        </div>
        <p className="mt-1 text-xs text-[var(--color-text-muted)]">
          Pinned memories count against the budget first. Past the entry cap, the oldest unpinned ones go.
        </p>
      </section>

      <section>
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-medium">Stored memories ({found ? `${found.length} of ${memories.length}` : memories.length})</h3>
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search memories"
            aria-label="Search memories"
            className="w-48 max-w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
          />
        </div>
        {shown.length === 0 ? (
          <div className="rounded border border-dashed border-[var(--color-border)] p-4 text-xs text-[var(--color-text-muted)]">
            {found ? "No memory mentions that." : "No memories yet."}
          </div>
        ) : (
          <div className="flex flex-col gap-4">
            {groups.map((g) => (
              <div key={g.key} data-memory-scope={g.key} className="flex flex-col gap-2">
                <h4 className="text-xs font-medium text-[var(--color-text-muted)]">
                  {g.label} <span className="font-normal">({g.memories.length})</span>
                </h4>
                {g.memories.map((m) => (
                  <div key={m.id} data-memory-id={m.id} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
                    <div className="mb-1 flex items-center justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <select
                          value={scopeKey(m.scope, m.scopeId)}
                          onChange={(e) => move(m, e.target.value).catch(reportError("Couldn't move the memory"))}
                          aria-label="Who sees this memory"
                          title="Move: who sees this memory"
                          className="min-w-0 max-w-[16rem] truncate rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-1 py-0.5 text-[10px] font-medium text-[var(--color-text-muted)] outline-none focus:border-[var(--color-accent)]"
                        >
                          {moveTargets(m, projects, chats).map((t) => (
                            <option key={t.value} value={t.value}>{t.label}</option>
                          ))}
                        </select>
                        {m.pinned && (
                          <span className="shrink-0 text-[10px] font-medium text-[var(--color-accent)]">Pinned</span>
                        )}
                        {m.source === "user" && (
                          <span className="shrink-0 text-[10px] text-[var(--color-text-muted)]" title="You stated this, so it ranks first">
                            You said
                          </span>
                        )}
                      </div>
                      <div className="flex shrink-0 items-center gap-1">
                        {editingId === m.id ? (
                          <>
                            <button onClick={() => saveEdit(m.id).catch(reportError("Couldn't save the memory"))} className="rounded px-2 py-0.5 text-[11px] text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)]">Save</button>
                            <button onClick={() => setEditingId(null)} className="rounded px-2 py-0.5 text-[11px] text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
                          </>
                        ) : (
                          <button onClick={() => { setEditingId(m.id); setDraft(m.content); }} className="rounded px-2 py-0.5 text-[11px] text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Edit</button>
                        )}
                        <button
                          onClick={() => togglePin(m).catch(reportError("Couldn't pin the memory"))}
                          className={`rounded p-1 hover:bg-[var(--color-panel-hover)] ${m.pinned ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}
                          title={m.pinned ? "Unpin: send only when a message is about it" : "Pin: send with every message"}
                          aria-label={m.pinned ? "Unpin memory" : "Pin memory"}
                          aria-pressed={m.pinned}
                        >
                          {m.pinned ? <PinOff size={12} /> : <Pin size={12} />}
                        </button>
                        <button onClick={() => remove(m.id).catch(reportError("Couldn't delete the memory"))} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger)]" title="Delete" aria-label="Delete memory">
                          <Trash2 size={12} />
                        </button>
                      </div>
                    </div>
                    {editingId === m.id ? (
                      <textarea
                        value={draft}
                        onChange={(e) => setDraft(e.target.value)}
                        rows={3}
                        className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-xs outline-none focus:border-[var(--color-accent)]"
                      />
                    ) : (
                      <div className="text-xs text-[var(--color-text)]">{m.content}</div>
                    )}
                  </div>
                ))}
              </div>
            ))}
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

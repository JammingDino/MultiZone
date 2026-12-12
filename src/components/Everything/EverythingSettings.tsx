import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { DEFAULT_APP_SETTINGS, type BrainSetting } from "@/lib/types";
import { optedOut, setOptout, loadOptouts } from "@/lib/everything";
import * as api from "@/lib/tauri";
import type { BrainMailSource } from "@/lib/types";
import { reportError } from "@/lib/reportError";

const dayInput = (ms: number | null) => (ms ? new Date(ms).toISOString().slice(0, 10) : "");

/** Email in Everything: each connected mailbox is off until ticked, with its folder (or Gmail label) and a from date. */
function MailSources() {
  const [list, setList] = useState<BrainMailSource[] | null>(null);
  const load = () => void api.brainMailSources().then(setList).catch(() => setList([]));
  useEffect(load, []);
  const save = (m: BrainMailSource, patch: Partial<BrainMailSource>) => {
    const n = { ...m, ...patch };
    void api.brainMailSetSource({ id: n.id, enabled: n.enabled, folder: n.folder, fromDate: n.fromDate, facts: n.facts }).then(load).catch(reportError("Couldn't change it"));
  };
  return (
    <div data-testid="everything-mail-settings">
      <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Email</div>
      {list?.length === 0 && <p className="text-xs text-[var(--color-text-muted)]">No mailbox is connected. Add one under Automations (New email, or Google), then tick it here. Email is never indexed until you do.</p>}
      {list?.map((m) => (
        <div key={m.id} className="mb-2 rounded border border-[var(--color-border)] p-2">
          <ToggleRow label={`Search ${m.label}`} description={m.enabled ? `${m.indexed} messages in Everything${m.error ? ` · ${m.error}` : ""}` : "Off: nothing from this mailbox is read."} checked={m.enabled} onChange={(v) => save(m, { enabled: v })} />
          {m.enabled && (
            <div className="mt-2 grid grid-cols-2 narrow:grid-cols-1 gap-2">
              <label className="block">
                <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">{m.kind === "gmail" ? "Label (empty: all mail)" : "Folder"}</div>
                <input className="input" defaultValue={m.folder ?? ""} placeholder={m.defaultFolder || "all mail"} onBlur={(e) => e.target.value.trim() !== (m.folder ?? "") && save(m, { folder: e.target.value.trim() || null })} />
              </label>
              <label className="block">
                <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Only mail from</div>
                <input type="date" className="input" defaultValue={dayInput(m.fromDate)} onBlur={(e) => e.target.value !== dayInput(m.fromDate) && save(m, { fromDate: e.target.value ? Date.parse(e.target.value) : null })} />
              </label>
              <div className="col-span-2 narrow:col-span-1">
                <ToggleRow label="Find decisions and to-dos in this mail" description="Sends each new message to the model chosen above, so email needs one set there. Off by default." checked={m.facts} onChange={(v) => save(m, { facts: v })} />
              </div>
            </div>
          )}
        </div>
      ))}
    </div>
  );
}

/** Everything's settings (app_settings `brain`), in Settings → Knowledge and on the Everything tab. */
export function EverythingSettings() {
  const providers = useApp((s) => s.providers);
  const projects = useApp((s) => s.projects);
  const stored = useApp((s) => s.appSettings.brain);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const b: BrainSetting = { ...DEFAULT_APP_SETTINGS.brain, ...stored };
  const save = (patch: Partial<BrainSetting>) => void setAppSettings({ brain: { ...b, ...patch } }).catch(reportError("Couldn't save"));
  const [, redraw] = useState(0);
  const [older, setOlder] = useState<number | null>(null);
  useEffect(() => { void api.brainStatus().then((st) => setOlder(Number((st as unknown as { olderChatsUnread?: number }).olderChatsUnread ?? 0))).catch(() => {}); }, [b.extractOlder]);
  useEffect(() => { void loadOptouts().then(() => redraw((n) => n + 1)); }, []);

  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-sm font-medium">Everything</h3>
      <p className="text-xs text-[var(--color-text-muted)]">
        One search over your chats, boards, memories and files, with the decisions and to-dos in your chats, the people and topics that keep coming up, and email from each mailbox you tick below. Locked chats are never included.
      </p>
      <ToggleRow label="Index chats, boards and memories" description="Off stops indexing; what is indexed stays searchable." checked={b.enabled} onChange={(v) => save({ enabled: v })} />
      <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
        <label className="block">
          <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Local embedding provider</div>
          <select value={b.embedProviderId ?? ""} onChange={(e) => save({ embedProviderId: e.target.value || null })} className="input">
            <option value="">None: search by words</option>
            {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
        <label className="block">
          <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Embedding model</div>
          <input className="input" defaultValue={b.embedModel ?? ""} placeholder="e.g. nomic-embed-text" disabled={!b.embedProviderId}
            onBlur={(e) => e.target.value.trim() !== (b.embedModel ?? "") && save({ embedModel: e.target.value.trim() || null })} />
        </label>
      </div>
      <p className="text-[11px] text-[var(--color-text-muted)]">Only a model on this computer or your network (Ollama, LM Studio) is used, so your chats are never sent to a cloud embedding service. Changing it rebuilds the index.</p>
      <ToggleRow label="Find decisions and to-dos" description={`Reads a chat once it has been quiet for ${b.quietMinutes} minutes, at most ${b.perHour} chats an hour.`} checked={b.extract} onChange={(v) => save({ extract: v })} />
      {b.extract && (
        <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
          <label className="block">
            <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Model provider</div>
            <select value={b.extractProviderId ?? ""} onChange={(e) => save({ extractProviderId: e.target.value || null })} className="input">
              <option value="">Each chat's own (its small model)</option>
              {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label className="block">
            <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Model</div>
            <input className="input" defaultValue={b.extractModel ?? ""} placeholder="The provider's default" disabled={!b.extractProviderId}
              onBlur={(e) => e.target.value.trim() !== (b.extractModel ?? "") && save({ extractModel: e.target.value.trim() || null })} />
          </label>
        </div>
      )}
      {b.extract && !b.extractOlder && (older ?? 0) > 0 && (
        <div className="flex items-center gap-2 text-[11px] text-[var(--color-text-muted)]">
          <span>Only chats from the last 14 days are read for decisions; {older} older chats are searchable but not read.</span>
          <button className="rounded-md border border-[var(--color-border)] px-2 py-0.5 text-xs" onClick={() => save({ extractOlder: true })}>Read older chats too</button>
        </div>
      )}
      {b.extract && b.extractOlder && (
        <p className="text-[11px] text-[var(--color-text-muted)]">Older chats are read too, at {b.perHour} an hour, each by {b.extractProviderId ? "the model chosen above" : "its own provider's small model"}. <button className="underline" onClick={() => save({ extractOlder: false })}>Stop</button></p>
      )}
      <MailSources />
      {projects.length > 0 && (
        <div>
          <div className="mb-1 text-[11px] text-[var(--color-text-muted)]">Projects included</div>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {projects.map((p) => (
              <label key={p.id} className="flex items-center gap-1.5 text-xs">
                <input type="checkbox" checked={!optedOut.projects.has(p.id)}
                  onChange={(e) => void setOptout("project", p.id, !e.target.checked).then(() => redraw((n) => n + 1)).catch(reportError("Couldn't change it"))} />
                {p.name}
              </label>
            ))}
          </div>
          <p className="mt-1 text-[11px] text-[var(--color-text-muted)]">A single chat can be left out from its pane menu (Include in Everything).</p>
        </div>
      )}
    </section>
  );
}

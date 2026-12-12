import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { DEFAULT_APP_SETTINGS, type BrainSetting } from "@/lib/types";
import { optedOut, setOptout, loadOptouts } from "@/lib/everything";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";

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
        One search over your chats, boards, memories and files, with the decisions and to-dos in your chats. Locked chats are never included.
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

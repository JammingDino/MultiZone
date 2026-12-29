import { openConnections } from "@/lib/connections";
import { useEffect, useRef, useState } from "react";
import { useApp } from "@/store/app";
import { LeftInput } from "@/components/common/Typed";
import { ToggleRow } from "@/components/common/Toggle";
import { DEFAULT_APP_SETTINGS, type BrainSetting } from "@/lib/types";
import { optedOut, setOptout, loadOptouts } from "@/lib/everything";
import * as api from "@/lib/tauri";
import type { BrainMailSource } from "@/lib/types";
import { reportError } from "@/lib/reportError";

// The day here, not in UTC: "from the 10th" starts at this computer's midnight.
const dayInput = (ms: number | null) => (ms ? new Date(ms).toLocaleDateString("en-CA") : "");

/** Email in Everything: each connected mailbox is off until ticked, with its folder (or Gmail label) and a from date. */
function MailSources() {
  const [list, setList] = useState<BrainMailSource[] | null>(null);
  const load = () => void api.brainMailSources().then(setList).catch(reportError("Couldn't read the mailboxes"));
  useEffect(load, []);
  const last = useRef<Promise<unknown>>(Promise.resolve());
  const save = (m: BrainMailSource, patch: Partial<BrainMailSource>) => {
    setList((l) => l?.map((x) => (x.id === m.id ? { ...x, ...patch } : x)) ?? l); // shown at once
    // A mailbox is saved whole, so the change goes onto it as stored by then, after the change before it.
    const mine = last.current = last.current.then(async () => {
      const n = { ...((await api.brainMailSources()).find((x) => x.id === m.id) ?? m), ...patch };
      await api.brainMailSetSource({ id: n.id, enabled: n.enabled, folder: n.folder, fromDate: n.fromDate, facts: n.facts });
    }).catch(reportError("Couldn't change it")).then(() => { if (last.current === mine) load(); });
  };
  return (
    <div data-testid="everything-mail-settings">
      <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Email</div>
      {list?.length === 0 && <p className="text-xs text-[var(--color-text-muted)]">No mailbox connected. <button type="button" onClick={() => openConnections()} className="text-[var(--color-accent)] hover:underline">Connect one</button>, then tick it here. Email is never read until you do.</p>}
      {list?.map((m) => (
        <div key={m.id} className="mb-2 rounded border border-[var(--color-border)] p-2">
          <ToggleRow label={`Search ${m.label}`} description={(m.enabled ? `${m.indexed} messages in Everything${m.error ? ` · ${m.error}` : ""}` : "Off: nothing from this mailbox is read.") + (m.kind !== "gmail" ? "" : m.enabled ? ". Only the newest 300 that match the label and date below are covered." : " Only its newest 300 messages are covered.")} checked={m.enabled} onChange={(v) => save(m, { enabled: v })} />
          {m.enabled && (
            <div className="mt-2 grid grid-cols-2 narrow:grid-cols-1 gap-2">
              <label className="block">
                <div className="mb-1 text-2xs text-[var(--color-text-muted)]">{m.kind === "gmail" ? "Label (empty: all mail)" : "Folder"}</div>
                <LeftInput className="input" value={m.folder ?? ""} placeholder={m.defaultFolder || "all mail"} onSave={(folder) => save(m, { folder: folder || null })} />
              </label>
              <label className="block">
                <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Only mail from</div>
                <LeftInput type="date" className="input" value={dayInput(m.fromDate)} onSave={(day) => save(m, { fromDate: day ? Date.parse(`${day}T00:00`) : null })} />
              </label>
              <div className="col-span-2 narrow:col-span-1">
                <ToggleRow label="Find decisions in this mail" description="Off by default. New messages from the last 14 days are sent to the model above, up to the same number an hour as chats." checked={m.facts} onChange={(v) => save(m, { facts: v })} />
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
  const save = (patch: Partial<BrainSetting>) => void setAppSettings((s) => ({ brain: { ...DEFAULT_APP_SETTINGS.brain, ...s.brain, ...patch } }));
  const [, redraw] = useState(0);
  const [older, setOlder] = useState<number | null>(null);
  const [local, setLocal] = useState<string[]>();
  useEffect(() => {
    void api.brainStatus().then((st) => {
      setOlder(Number((st as unknown as { olderChatsUnread?: number }).olderChatsUnread ?? 0));
      setLocal(st.localProviders);
    }).catch(() => {});
  }, [b.extractOlder, providers]);
  const cloud = (id: string) => !!local && !local.includes(id);
  useEffect(() => { void loadOptouts().then(() => redraw((n) => n + 1)); }, []);

  return (
    <section className="flex flex-col gap-2" data-search="mailbox|ollama|lm studio|embedding|decisions|people|topics|index chats and boards|local embedding provider|search by words">
      <h3 className="text-sm font-medium">Everything</h3>
      <p className="text-xs text-[var(--color-text-muted)]">
        One search over chats, boards, memories, files, decisions, people and the mailboxes you tick below. Locked chats are never included.
      </p>
      <ToggleRow label="Read new chats and boards" description="Off: nothing new is added. What it already read can still be found." checked={b.enabled} onChange={(v) => save({ enabled: v })} />
      <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
        <label className="block">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Search by meaning with</div>
          <select value={b.embedProviderId ?? ""} onChange={(e) => save({ embedProviderId: e.target.value || null })} className="input">
            <option value="">Nothing: search by words only</option>
            {providers.map((p) => <option key={p.id} value={p.id} disabled={cloud(p.id)}>{p.name}{cloud(p.id) && " (not on your network)"}</option>)}
          </select>
          {providers.some((p) => p.id === b.embedProviderId && cloud(p.id)) && (
            <p className="mt-1 text-2xs text-[var(--color-text-muted)]">Not used: this one is not on your computer or network, so the search goes by words only.</p>
          )}
        </label>
        <label className="block">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Embedding model</div>
          <LeftInput className="input" value={b.embedModel ?? ""} placeholder="e.g. nomic-embed-text" disabled={!b.embedProviderId}
            onSave={(model) => save({ embedModel: model || null })} />
        </label>
      </div>
      <p className="text-2xs text-[var(--color-text-muted)]">Uses only a model on your computer or your network, never a cloud service. Changing it reads everything again.</p>
      <ToggleRow label="Find decisions and to-dos" description={`Reads a chat once it has been quiet for ${b.quietMinutes} minutes, at most ${b.perHour} chats an hour.`} checked={b.extract} onChange={(v) => save({ extract: v })} />
      {b.extract && (
        <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
          <label className="block">
            <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Model provider</div>
            <select value={b.extractProviderId ?? ""} onChange={(e) => save({ extractProviderId: e.target.value || null })} className="input">
              <option value="">Each chat's own (its small model)</option>
              {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label className="block">
            <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Model</div>
            <LeftInput className="input" value={b.extractModel ?? ""} placeholder="The provider's default" disabled={!b.extractProviderId}
              onSave={(model) => save({ extractModel: model || null })} />
          </label>
        </div>
      )}
      {b.extract && !b.extractOlder && (older ?? 0) > 0 && (
        <div className="flex items-center gap-2 text-2xs text-[var(--color-text-muted)]">
          <span>Only chats from the last 14 days are read for decisions; {older} older chats are searchable but not read.</span>
          <button className="rounded-md border border-[var(--color-border)] px-2 py-0.5 text-xs" onClick={() => save({ extractOlder: true })}>Read older chats too</button>
        </div>
      )}
      {b.extract && b.extractOlder && (
        <p className="text-2xs text-[var(--color-text-muted)]">Older chats are read too, at {b.perHour} an hour, each by {b.extractProviderId ? "the model chosen above" : "its own provider's small model"}. <button className="underline" onClick={() => save({ extractOlder: false })}>Stop</button></p>
      )}
      <MailSources />
      {projects.length > 0 && (
        <div>
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Projects included</div>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            {projects.map((p) => (
              <label key={p.id} className="flex items-center gap-1.5 text-xs coarse:min-h-10">
                <input type="checkbox" checked={!optedOut.projects.has(p.id)}
                  onChange={(e) => void setOptout("project", p.id, !e.target.checked).then(() => redraw((n) => n + 1)).catch(reportError("Couldn't change it"))} />
                {p.name}
              </label>
            ))}
          </div>
          <p className="mt-1 text-2xs text-[var(--color-text-muted)]">Leave one chat out from its pane menu, on a computer.</p>
        </div>
      )}
    </section>
  );
}

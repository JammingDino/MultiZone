import { switchSource, whileClosed } from "../../../lib/triggerSwitch";
import { useEffect, useState } from "react";
import { Check, ExternalLink, History, Pause, Pencil, Play, Plus, RotateCcw, Trash2, X } from "lucide-react";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { ToggleRow } from "@/components/common/Toggle";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import type { GoogleStatus, StepCondition, Trigger, TriggerInput, TriggerKind, TriggerRun, TriggerStep } from "@/lib/types";
import { Field, SettingSelect, radioKeys } from "../controls";
import { usePoll } from "@/lib/usePoll";
import { rovingTab } from "@/lib/keyboard";
import { curatedEntries } from "@/lib/zoneLibrary";
import { REPLY_PROMPT, REPLY_ZONE, curatedId } from "@/lib/defaultZones";
import { installEntry } from "@/lib/zoneLibrary";

const INPUT = "w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]";
const INLINE = INPUT.replace("w-full", "");
const BTN = "flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-1.5 text-sm hover:border-[var(--color-accent)]";
const ICON = "rounded p-1 hover:bg-[var(--color-panel-hover)]";
const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

const CHIP: Record<string, string> = { folder: "File", webhook: "Webhook", schedule: "Schedule", imap: "Email (IMAP)", gmail: "Gmail", github: "GitHub", calendar: "Calendar" };

const KINDS: { id: TriggerKind; label: string; fields: string; example: string }[] = [
  { id: "folder", label: "A file lands in a folder", fields: "{{name}} {{path}} {{change}}", example: "Read {{path}}, OCR it if it is a scan, and file it under Documents by type." },
  { id: "webhook", label: "A webhook is called", fields: "{{body}} {{json.field}}", example: "A form was submitted: {{body}}. Draft a reply." },
  { id: "schedule", label: "On a schedule", fields: "{{time}}", example: "Summarise what changed in the project today." },
  { id: "imap", label: "New email (IMAP)", fields: "{{from}} {{subject}} {{body}} {{date}}", example: "Summarise this email from {{from}} in two lines: {{subject}}\n\n{{body}}" },
  { id: "gmail", label: "New Gmail message", fields: "{{from}} {{subject}} {{body}} {{snippet}}", example: "Summarise this email from {{from}}: {{subject}}\n\n{{body}}" },
  { id: "github", label: "GitHub issue, PR, label or comment", fields: "{{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}}", example: "A GitHub {{kind}} #{{number}} was opened: {{title}}\n\n{{body}}\n\nDraft a plan to fix it." },
  { id: "calendar", label: "Google Calendar event", fields: "{{summary}} {{start}} {{location}} {{description}} {{attendees}}", example: "Brief me for \"{{summary}}\" at {{start}}: who is coming and what to prepare." },
];

function when(ms: number | null | undefined): string {
  return ms ? new Date(ms).toLocaleString(undefined, { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "—";
}

function blank(kind: TriggerKind = "folder"): TriggerInput {
  const config: Record<string, any> =
    kind === "folder" ? { path: "", globs: ["*"], events: ["created"], debounceMs: 2000 }
    : kind === "schedule" ? { repeat: "daily", timeOfDay: "09:00", intervalMinutes: 60, weekdays: [1, 2, 3, 4, 5] }
    : kind === "imap" ? { host: "", port: 993, tls: true, username: "", folder: "INBOX", from: "", subject: "", pollMinutes: 5 }
    : kind === "gmail" ? { query: "", pollMinutes: 5 }
    : kind === "github" ? { repo: "", event: "issue", label: "", word: "", pollMinutes: 5 }
    : kind === "calendar" ? { mode: "soon", minutesBefore: 15, calendarId: "primary", pollMinutes: 5 }
    : { public: false };
  return { name: "", kind, prompt: KINDS.find((k) => k.id === kind)!.example, config, steps: [], enabled: true, maxPerHour: 20 };
}

function describe(t: Trigger): string {
  const c = t.config;
  switch (t.kind) {
    case "folder": return `${(c.events ?? []).join(" or ")} in ${c.path} (${(c.globs ?? []).join(", ")})`;
    case "webhook": return c.public ? "Webhook, public link on" : "Webhook, this computer, network and Tailscale";
    case "schedule": return c.repeat === "interval" ? `Every ${c.intervalMinutes} min` : c.repeat === "weekly" ? `${(c.weekdays ?? []).map((d: number) => DAYS[d]).join(", ")} at ${c.timeOfDay}` : `Daily at ${c.timeOfDay}`;
    case "imap": return `Mail to ${c.username} in ${c.folder || "INBOX"}${c.from ? `, from “${c.from}”` : ""}${c.subject ? `, subject “${c.subject}”` : ""}`;
    case "gmail": return `Gmail matching “${c.query || "anything"}”`;
    case "github": return `GitHub ${c.repo}: ${({ issue: "a new issue", pr: "a new pull request", label: `label “${c.label}” added`, comment: `a comment mentioning “${c.word}”` } as Record<string, string>)[c.event] ?? c.event}`;
    case "calendar": return c.mode === "new" ? "A calendar event is added" : `${c.minutesBefore} min before an event`;
  }
}

/** The address a webhook is reached at: the API's, from Settings → API. */
function hookUrl(t: Trigger, s: { apiPort?: number; apiLan?: boolean; apiBindAddress?: string; apiEnabled?: boolean }): string {
  const host = s.apiLan && s.apiBindAddress ? s.apiBindAddress : "127.0.0.1";
  return `http://${host}:${s.apiPort ?? 8765}${t.hookPath ?? ""}`;
}

/**
 * Automations (docs/TRIGGERS.md): runs that start themselves on a file, a
 * webhook, a clock, new mail or a calendar event, with approval steps and a
 * run history. Google's connection lives here too.
 */
export function AutomationsTab() {
  const [triggers, setTriggers] = useState<Trigger[]>([]);
  const [waiting, setWaiting] = useState<TriggerRun[]>([]);
  const [draft, setDraft] = useState<TriggerInput | null>(null);
  const [askDelete, setAskDelete] = useState<Trigger | null>(null);
  const [history, setHistory] = useState<{ id: string; runs: TriggerRun[] } | null>(null);
  const zones = useApp((s) => s.zones);
  const projects = useApp((s) => s.projects);
  const settings = useApp((s) => s.appSettings);

  useEffect(() => {
    const load = () => {
      api.listTriggers().then(setTriggers).catch(reportError("Couldn't load automations"));
      api.listTriggerRuns({ status: "waiting" }).then(setWaiting).catch(() => {});
      setHistory((h) => {
        if (h) api.listTriggerRuns({ triggerId: h.id, limit: 30 }).then((runs) => setHistory((cur) => (cur?.id === h.id ? { id: h.id, runs } : cur))).catch(() => {});
        return h;
      });
    };
    load();
    const un = api.onTriggersChanged(load);
    return () => { un.then((f) => f()).catch(() => {}); };
  }, []);

  function openChat(id: string | null) {
    if (!id) return;
    useApp.getState().closeSettings();
    void useApp.getState().setActiveChat(id);
  }

  async function save() {
    if (!draft) return;
    try {
      await api.upsertTrigger(draft);
      setDraft(null);
    } catch (e) {
      reportError("Couldn't save the automation")(e);
    }
  }

  async function showHistory(id: string) {
    if (history?.id === id) return setHistory(null);
    const runs = await api.listTriggerRuns({ triggerId: id, limit: 30 }).catch(() => []);
    setHistory({ id, runs });
  }

  // The zone is made once (only memory, Google and the time), then reused.
  async function replyPreset() {
    try {
      let zone = zones.find((z) => z.name === REPLY_ZONE);
      if (!zone) {
        const entry = curatedEntries().find((e) => e.id === curatedId(REPLY_ZONE))!;
        zone = await installEntry(entry, zones.map((z) => z.name));
        await useApp.getState().refreshZones();
      }
      setDraft({ ...blank("gmail"), name: REPLY_ZONE, zoneId: zone.id, prompt: REPLY_PROMPT });
    } catch (e) {
      reportError("Couldn't set up the preset")(e);
    }
  }

  const set = (patch: Partial<TriggerInput>) => setDraft((d) => (d ? { ...d, ...patch } : d));
  const setConfig = (patch: Record<string, any>) => setDraft((d) => (d ? { ...d, config: { ...d.config, ...patch } } : d));
  const kind = draft && KINDS.find((k) => k.id === draft.kind);
  const closed = draft && whileClosed(draft.kind, draft.config);

  return (
    <div className="flex flex-col gap-6">
      {askDelete && (
        <ConfirmDelete
          name={askDelete.name}
          onConfirm={() => { const t = askDelete; setAskDelete(null); void api.deleteTrigger(t.id).catch(reportError("Couldn't delete the automation")); }}
          onCancel={() => setAskDelete(null)}
        />
      )}

      {waiting.length > 0 && (
        <section className="rounded border border-[var(--color-accent)] p-3">
          <h3 className="mb-1 text-sm font-medium">Waiting for you</h3>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">These runs go on when you answer.</p>
          <ul className="flex flex-col gap-2">
            {waiting.map((r) => (
              <li key={r.id} className="rounded border border-[var(--color-border)] p-2">
                <div className="text-sm font-medium">{r.triggerName}</div>
                <div className="text-[11px] text-[var(--color-text-muted)]">{when(r.firedAt)} · {r.source}</div>
                <div className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-xs">{r.waitingFor}</div>
                <div className="mt-2 flex flex-wrap gap-2">
                  {cutOff(r) ? (
                    <>
                      <button className="flex items-center gap-1 rounded bg-[var(--color-accent)] px-3 py-1 text-sm text-white" onClick={() => api.answerTriggerApproval(r.id, true).catch(reportError("Couldn't carry on"))}><Play size={14} /> {cutOff(r)!.canRepeat ? "Carry on without repeating it" : "Carry on"}</button>
                      {cutOff(r)!.canRepeat && <button className={BTN} onClick={() => api.answerTriggerApproval(r.id, true, undefined, true).catch(reportError("Couldn't run it again"))}><RotateCcw size={14} /> Run it again</button>}
                    </>
                  ) : (
                    <button className="flex items-center gap-1 rounded bg-[var(--color-accent)] px-3 py-1 text-sm text-white" onClick={() => api.answerTriggerApproval(r.id, true).catch(reportError("Couldn't approve"))}><Check size={14} /> Approve</button>
                  )}
                  <button className={BTN} onClick={() => api.answerTriggerApproval(r.id, false).catch(reportError("Couldn't stop the run"))}><X size={14} /> Stop here</button>
                  {r.chatId && <button className={BTN} onClick={() => openChat(cutOff(r)?.chatId ?? r.chatId)}><ExternalLink size={14} /> Open the chat</button>}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}

      <section>
        <h3 className="mb-1 text-sm font-medium">Automations</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          Runs that start themselves when a file lands in a folder, a webhook is called, on a schedule, when mail arrives, before a calendar event or when a GitHub issue or pull request turns up. They use the zone's normal tools and approval rules, with the shell sandbox on. They run only while MultiZone is running; each one can be set to carry on and catch up when it starts again.
        </p>
        {!draft && (
          <div className="flex gap-2">
            <button onClick={() => setDraft(blank())} className={BTN}><Plus size={14} /> New automation</button>
            <button onClick={replyPreset} className={BTN} title="A new Gmail message gets a draft reply for you to approve">Reply to emails</button>
          </div>
        )}
      </section>

      {draft && kind && (
        <section className="rounded border border-[var(--color-border)] p-3">
          <Field label="When">
            <div role="radiogroup" aria-label="When" onKeyDown={radioKeys} className="flex flex-wrap gap-1.5">
              {KINDS.map((k, i) => (
                <button
                  key={k.id}
                  type="button"
                  role="radio"
                  aria-checked={draft.kind === k.id}
                  tabIndex={rovingTab(draft.kind === k.id, i, true)}
                  title={k.label}
                  disabled={!!draft.id && draft.kind !== k.id}
                  onClick={() => !draft.id && setDraft(switchSource(draft, blank(k.id), kind.example))}
                  className={`rounded-full border px-3 py-1 text-sm disabled:opacity-40 ${draft.kind === k.id ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10 font-medium text-[var(--color-text)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"}`}
                >
                  {CHIP[k.id]}
                </button>
              ))}
            </div>
            <p className="mt-1 text-xs text-[var(--color-text-muted)]">{kind.label}</p>
          </Field>
          {draft.kind === "folder" && (
            <>
              <Field label="Folder">
                <input className={INPUT} value={draft.config.path ?? ""} onChange={(e) => setConfig({ path: e.target.value })} placeholder="/Users/me/Scans" />
              </Field>
              <Field label="Files (patterns, comma-separated)">
                <input className={INPUT} value={(draft.config.globs ?? []).join(", ")} onChange={(e) => setConfig({ globs: e.target.value.split(",").map((g) => g.trim()).filter(Boolean) })} placeholder="*.pdf, *.png" />
              </Field>
              <Field label="On">
                <SettingSelect value={(draft.config.events ?? []).join(",")} onChange={(v) => setConfig({ events: v.split(",") })}>
                  <option value="created">A new file</option>
                  <option value="changed">A changed file</option>
                  <option value="created,changed">New or changed</option>
                </SettingSelect>
              </Field>
              <Field label="Wait for quiet (ms)">
                <input type="number" min={200} className={INPUT} value={draft.config.debounceMs ?? 2000} onChange={(e) => setConfig({ debounceMs: Number(e.target.value) })} />
              </Field>
              <ToggleRow label="Include subfolders" checked={!!draft.config.recursive} onChange={(v) => setConfig({ recursive: v })} />
            </>
          )}
          {draft.kind === "webhook" && (
            <>
              <p className="mb-2 text-xs text-[var(--color-text-muted)]">After saving, POST anything to the address shown on the automation. It needs the API on (Settings → API).</p>
              <ToggleRow
                label="Public link"
                description="Off: only this computer, your network and Tailscale can call it. On: anyone with the address (it holds a secret token) can, for example through a tunnel."
                checked={!!draft.config.public}
                onChange={(v) => setConfig({ public: v })}
              />
              {draft.id && <ToggleRow label="Make a new address (the old one stops working)" checked={!!draft.newToken} onChange={(v) => set({ newToken: v })} />}
            </>
          )}
          {draft.kind === "schedule" && (
            <>
              <Field label="Repeat">
                <SettingSelect value={draft.config.repeat} onChange={(v) => setConfig({ repeat: v })}>
                  <option value="interval">Every N minutes</option>
                  <option value="daily">Every day</option>
                  <option value="weekly">On certain days</option>
                </SettingSelect>
              </Field>
              {draft.config.repeat === "interval" ? (
                <Field label="Every (minutes)">
                  <input type="number" min={1} className={INPUT} value={draft.config.intervalMinutes ?? 60} onChange={(e) => setConfig({ intervalMinutes: Math.max(1, Number(e.target.value) || 1) })} />
                </Field>
              ) : (
                <Field label="Time">
                  <input type="time" className={INPUT} value={draft.config.timeOfDay ?? "09:00"} onChange={(e) => setConfig({ timeOfDay: e.target.value })} />
                </Field>
              )}
              {draft.config.repeat === "weekly" && (
                <div className="mb-2 flex flex-wrap gap-1">
                  {DAYS.map((d, i) => {
                    const days: number[] = draft.config.weekdays ?? [];
                    const on = days.includes(i);
                    return (
                      <button key={d} onClick={() => setConfig({ weekdays: on ? days.filter((x) => x !== i) : [...days, i] })}
                        className={`rounded border px-2 py-1 text-xs ${on ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)]"}`}>{d}</button>
                    );
                  })}
                </div>
              )}
            </>
          )}
          {draft.kind === "imap" && (
            <>
              <Field label="Mail server (IMAP)">
                <input className={INPUT} value={draft.config.host ?? ""} onChange={(e) => setConfig({ host: e.target.value })} placeholder="imap.gmail.com, imap.mail.me.com, outlook.office365.com" />
              </Field>
              <Field label="Email address">
                <input className={INPUT} value={draft.config.username ?? ""} onChange={(e) => setConfig({ username: e.target.value })} placeholder="me@example.com" />
              </Field>
              <Field label={draft.id ? "App password (leave empty to keep it)" : "App password"}>
                <input type="password" className={INPUT} value={draft.password ?? ""} onChange={(e) => set({ password: e.target.value })} placeholder="Made in your mail account's security settings" />
              </Field>
              <p className="mb-2 text-[11px] text-[var(--color-text-muted)]">Kept in the macOS keychain when this app can use it, otherwise in MultiZone's own database on this device. Use an app password, not your normal one.</p>
              <Field label="Folder">
                <input className={INPUT} value={draft.config.folder ?? "INBOX"} onChange={(e) => setConfig({ folder: e.target.value })} />
              </Field>
              <Field label="Only from (contains)">
                <input className={INPUT} value={draft.config.from ?? ""} onChange={(e) => setConfig({ from: e.target.value })} placeholder="bank.com" />
              </Field>
              <Field label="Only with subject (contains)">
                <input className={INPUT} value={draft.config.subject ?? ""} onChange={(e) => setConfig({ subject: e.target.value })} />
              </Field>
            </>
          )}
          {draft.kind === "gmail" && (
            <Field label="Gmail search">
              <input className={INPUT} value={draft.config.query ?? ""} onChange={(e) => setConfig({ query: e.target.value })} placeholder="from:bank.com is:unread" />
            </Field>
          )}
          {draft.kind === "github" && (
            <>
              <Field label="Repository">
                <input className={INPUT} value={draft.config.repo ?? ""} onChange={(e) => setConfig({ repo: e.target.value })} placeholder="owner/name" />
              </Field>
              <Field label={draft.id ? "Token (leave empty to keep it)" : "Token"}>
                <input type="password" className={INPUT} value={draft.password ?? ""} onChange={(e) => set({ password: e.target.value })} placeholder="A personal access token that can read issues" />
              </Field>
              <p className="mb-2 text-[11px] text-[var(--color-text-muted)]">Kept in the macOS keychain when this app can use it, otherwise in MultiZone's own database on this device. The first check only notes what is already there.</p>
              <Field label="Fire on">
                <SettingSelect value={draft.config.event ?? "issue"} onChange={(v) => setConfig({ event: v })}>
                  <option value="issue">A new issue</option>
                  <option value="pr">A new pull request</option>
                  <option value="label">A label added</option>
                  <option value="comment">A comment mentioning a word</option>
                </SettingSelect>
              </Field>
              {draft.config.event === "label" && (
                <Field label="Label"><input className={INPUT} value={draft.config.label ?? ""} onChange={(e) => setConfig({ label: e.target.value })} placeholder="bug" /></Field>
              )}
              {draft.config.event === "comment" && (
                <Field label="Word"><input className={INPUT} value={draft.config.word ?? ""} onChange={(e) => setConfig({ word: e.target.value })} placeholder="deploy" /></Field>
              )}
            </>
          )}
          {draft.kind === "calendar" && (
            <>
              <Field label="Fire">
                <SettingSelect value={draft.config.mode} onChange={(v) => setConfig({ mode: v })}>
                  <option value="soon">Before an event starts</option>
                  <option value="new">When an event is added</option>
                </SettingSelect>
              </Field>
              {draft.config.mode !== "new" && (
                <Field label="Minutes before">
                  <input type="number" min={1} className={INPUT} value={draft.config.minutesBefore ?? 15} onChange={(e) => setConfig({ minutesBefore: Number(e.target.value) })} />
                </Field>
              )}
            </>
          )}
          {(draft.kind === "imap" || draft.kind === "gmail" || draft.kind === "calendar" || draft.kind === "github") && (
            <Field label="Check every (minutes)">
              <input type="number" min={1} className={INPUT} value={draft.config.pollMinutes ?? 5} onChange={(e) => setConfig({ pollMinutes: Number(e.target.value) })} />
            </Field>
          )}

          <Field label="Name">
            <input className={INPUT} value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder="File new scans" />
          </Field>
          <Field label="Zone">
            <SettingSelect value={draft.zoneId ?? ""} onChange={(v) => set({ zoneId: v || null })}>
              <option value="">— the default —</option>
              {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
            </SettingSelect>
          </Field>
          <Field label="Project">
            <SettingSelect value={draft.projectId ?? ""} onChange={(v) => set({ projectId: v || null })}>
              <option value="">— none —</option>
              {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </SettingSelect>
          </Field>
          <Field label="Prompt">
            <textarea className={`${INPUT} min-h-[90px]`} value={draft.prompt} onChange={(e) => set({ prompt: e.target.value })} />
          </Field>
          <p className="mb-2 text-[11px] text-[var(--color-text-muted)]">Fields you can use: {kind.fields} {"{{time}}"} {"{{event}}"}. The run always sees the whole event too.</p>

          <StepsEditor steps={draft.steps ?? []} onChange={(steps) => set({ steps })} />
          <Field label="Retry a failed step this many times (0 to 5)">
            <input type="number" min={0} max={5} className={INPUT} value={draft.retries ?? 0} onChange={(e) => set({ retries: Math.min(5, Math.max(0, Number(e.target.value) || 0)) })} />
          </Field>
          {(draft.retries ?? 0) > 0 && (
            <Field label="First wait before a retry (seconds, doubling each time)">
              <input type="number" min={1} className={INPUT} value={draft.backoffSeconds ?? 30} onChange={(e) => set({ backoffSeconds: Math.max(1, Number(e.target.value) || 1) })} />
            </Field>
          )}
          <Field label="Spend cap per day (dollars, empty for none)">
            <input type="number" min={0} step={0.1} className={INPUT} value={draft.dailyCapUsd ?? ""} placeholder="no cap" onChange={(e) => set({ dailyCapUsd: e.target.value === "" ? null : Number(e.target.value) })} />
          </Field>
          <p className="mb-2 text-[11px] text-[var(--color-text-muted)]">At the cap the automation is paused and you are told. It counts what its runs' chats cost (a model's price must be known, or the provider must report it).</p>
          <Field label="At most this many runs an hour">
            <input type="number" min={1} className={INPUT} value={draft.maxPerHour ?? 20} onChange={(e) => set({ maxPerHour: Number(e.target.value) })} />
          </Field>
          {closed && (
            <div className="mb-2" data-while-closed>
              <div className="mb-1 text-xs font-medium">If MultiZone closes</div>
              <ToggleRow
                label="Carry on a run that was cut off"
                description="After a quit, a crash or a restart it goes on from its last finished step. If it was in the middle of a command, a file change or anything else that can't simply be repeated, it waits and asks you. Off: the run is marked failed."
                checked={!!draft.carryOn}
                onChange={(v) => set({ carryOn: v })}
              />
              {"catchUp" in closed ? (
                <>
                  <ToggleRow label="Catch up on what it missed" description={closed.catchUp} checked={(draft.catchUp ?? 0) > 0} onChange={(v) => set({ catchUp: v ? 5 : 0 })} />
                  {(draft.catchUp ?? 0) > 0 && (
                    <Field label="Catch up on at most (1 to 50)">
                      <input type="number" min={1} max={50} className={INPUT} value={draft.catchUp} onChange={(e) => set({ catchUp: Math.min(50, Math.max(1, Math.round(Number(e.target.value)) || 1)) })} />
                    </Field>
                  )}
                </>
              ) : (
                <p className="mt-1 text-[11px] text-[var(--color-text-muted)]">{closed.note}</p>
              )}
            </div>
          )}
          <ToggleRow label="On" checked={draft.enabled ?? true} onChange={(v) => set({ enabled: v })} />
          <div className="mt-3 flex gap-2">
            <button onClick={save} disabled={!draft.prompt.trim()} className="rounded bg-[var(--color-accent)] px-3 py-1.5 text-sm text-white disabled:opacity-50">Save</button>
            <button onClick={() => setDraft(null)} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-sm">Cancel</button>
          </div>
        </section>
      )}

      {triggers.length > 0 && (
        <section>
          <ul className="flex flex-col gap-2">
            {triggers.map((t) => (
              <li key={t.id} className="rounded border border-[var(--color-border)] p-2.5">
                <div className="flex items-start gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="text-sm font-medium">{t.name}{!t.enabled && <span className="ml-2 text-[11px] text-[var(--color-text-muted)]">paused</span>}</div>
                    <div className="text-[11px] text-[var(--color-text-muted)]">
                      {describe(t)}{t.nextRunAt ? ` · next ${when(t.nextRunAt)}` : ""}{t.lastFiredAt ? ` · last fired ${when(t.lastFiredAt)}` : ""}{t.dailyCapUsd ? ` · $${t.spentTodayUsd.toFixed(2)} of $${t.dailyCapUsd.toFixed(2)} today` : ""}
                    </div>
                    {t.kind === "webhook" && (
                      <div className="mt-1 break-all font-mono text-[11px]" title="POST here">
                        {hookUrl(t, settings)}{!settings.apiEnabled && <span className="ml-1 font-sans text-amber-500">(turn the API on in Settings → API)</span>}
                      </div>
                    )}
                    <div className="mt-1 line-clamp-2 text-xs text-[var(--color-text-muted)]">{t.prompt}</div>
                    {t.lastError && <div className="mt-1 text-[11px] text-[var(--color-danger)]">{t.lastError}</div>}
                  </div>
                  <button title="Run now" onClick={() => api.fireTrigger(t.id).catch(reportError("Couldn't start the run"))} className={ICON}><Play size={14} /></button>
                  <button title={t.enabled ? "Pause" : "Resume"} onClick={() => api.setTriggerEnabled(t.id, !t.enabled).catch(reportError("Couldn't change it"))} className={ICON}>
                    {t.enabled ? <Pause size={14} /> : <Check size={14} />}
                  </button>
                  <button title="Run history" onClick={() => void showHistory(t.id)} className={ICON}><History size={14} /></button>
                  <button title="Edit" onClick={() => setDraft({ id: t.id, name: t.name, kind: t.kind, zoneId: t.zoneId, projectId: t.projectId, prompt: t.prompt, config: t.config, steps: t.steps, enabled: t.enabled, maxPerHour: t.maxPerHour, retries: t.retries, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp })} className={ICON}><Pencil size={14} /></button>
                  <button title="Delete" onClick={() => setAskDelete(t)} className={ICON}><Trash2 size={14} /></button>
                </div>
                {history?.id === t.id && (
                  <ul className="mt-2 flex flex-col gap-1 border-t border-[var(--color-border)] pt-2">
                    {history.runs.length === 0 && <li className="text-xs text-[var(--color-text-muted)]">It hasn't fired yet.</li>}
                    {history.runs.map((r) => (
                      <li key={r.id} className="flex flex-col gap-0.5 text-xs">
                        <div className="flex items-start gap-2">
                          <span className={`w-16 shrink-0 ${r.status === "failed" ? "text-[var(--color-danger)]" : r.status === "waiting" ? "text-amber-500" : "text-[var(--color-text-muted)]"}`}>{r.status}</span>
                          <span className="min-w-0 flex-1">
                            <span className="text-[var(--color-text-muted)]">{when(r.firedAt)}</span> · {r.source}
                            {r.costMicros > 0 && <span className="text-[var(--color-text-muted)]"> · ${(r.costMicros / 1e6).toFixed(2)}</span>}
                            {r.queuedFor && <span className="block text-amber-500">{r.queuedFor}</span>}
                            {r.error && <span className={`block break-words ${r.status === "skipped" ? "text-[var(--color-text-muted)]" : "text-[var(--color-danger)]"}`}>{r.error}</span>}
                          </span>
                          {r.status === "running" && r.chatId && <button className="shrink-0 text-[var(--color-accent)] hover:underline" onClick={() => openChat(r.chatId)}>chat</button>}
                        </div>
                        <ul className="ml-[4.5rem] flex flex-col gap-0.5">
                          {r.steps.map((st, i) => (
                            <li key={i} className="flex items-start gap-2" data-step-status={st.status}>
                              <span className="shrink-0 text-[var(--color-text-muted)]">step {i + 1}</span>
                              <span className={`shrink-0 ${st.status === "failed" ? "text-[var(--color-danger)]" : st.status === "skipped" || st.status === "cut_off" ? "text-amber-500" : ""}`}>{st.status.replace("_", " ")}</span>
                              <span className="min-w-0 flex-1 text-[var(--color-text-muted)]">
                                {st.carried ? <span className="block">carried on after MultiZone closed{st.carried > 1 ? ` (${st.carried} times)` : ""}</span> : null}
                                {st.status === "cut_off" && <span className="block">waiting for you, above</span>}
                                {st.condition && <span>{conditionText(st.condition)} → {st.condition.result ? "yes" : "no"}</span>}
                                {(st.attempts?.length ?? 0) > 1 || st.status === "retrying" ? <span>{st.condition ? " · " : ""}{st.attempts?.length} {st.attempts?.length === 1 ? "try" : "tries"}{st.status === "retrying" && st.retryAt ? `, next ${when(st.retryAt)}` : ""}</span> : null}
                                {st.costMicros ? <span>{st.condition || (st.attempts?.length ?? 0) > 1 ? " · " : ""}${(st.costMicros / 1e6).toFixed(2)}</span> : null}
                              </span>
                              {st.chatId && <button className="shrink-0 text-[var(--color-accent)] hover:underline" onClick={() => openChat(st.chatId ?? null)}>chat</button>}
                            </li>
                          ))}
                        </ul>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}

      <GoogleSection />
    </div>
  );
}

/** The step a close cut off in the middle of something, when that is what a waiting run asks about. */
function cutOff(r: TriggerRun) {
  const last = r.steps[r.steps.length - 1];
  return last?.status === "cut_off" ? last : undefined;
}

function conditionText(c: NonNullable<TriggerRun["steps"][number]["condition"]>): string {
  const of = c.step ? `step ${c.step}` : "the previous answer";
  if (c.type === "model") return `only if the model says yes to “${c.question}” (${of})`;
  return `only if ${of} ${c.type === "notContains" ? "doesn't contain" : "contains"} “${c.text}”`;
}

/** The steps after the run: asks, other zones, each with an optional "only if". Step 1 is the automation's own run. */
function StepsEditor({ steps, onChange }: { steps: TriggerStep[]; onChange: (s: TriggerStep[]) => void }) {
  const zones = useApp((s) => s.zones);
  const patch = (i: number, p: Partial<TriggerStep>) => onChange(steps.map((s, j) => (j === i ? ({ ...s, ...p } as TriggerStep) : s)));
  const cond = (i: number, c: StepCondition | null) => patch(i, { if: c });
  return (
    <div className="mb-2">
      <div className="mb-1 text-xs font-medium">Then, in order</div>
      <p className="mb-2 text-[11px] text-[var(--color-text-muted)]">
        The run above is step 1. A step can use {"{{previous}}"} (the last answer that ran) or {"{{steps.1}}"}, {"{{steps.2}}"}… (that step's answer).
      </p>
      {steps.map((s, i) => (
        <div key={i} className="mb-2 rounded border border-[var(--color-border)] p-2" data-step={i + 2}>
          <div className="mb-1 flex items-center gap-2 text-xs">
            <span className="font-medium">Step {i + 2}</span>
            <span className="text-[var(--color-text-muted)]">{s.type === "approval" ? "Ask me before carrying on" : "Run a zone"}</span>
            <button className={`${ICON} ml-auto`} title="Remove this step" onClick={() => onChange(steps.filter((_, j) => j !== i))}><Trash2 size={13} /></button>
          </div>
          {s.type === "approval" ? (
            <textarea className={`${INPUT} min-h-[50px]`} value={s.message ?? ""} onChange={(e) => patch(i, { message: e.target.value })} placeholder="What to show you" />
          ) : (
            <>
              <SettingSelect value={s.zoneId ?? ""} onChange={(v) => patch(i, { zoneId: v || null })}>
                <option value="">— the same zone —</option>
                {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
              </SettingSelect>
              <textarea className={`${INPUT} mt-1 min-h-[50px]`} value={s.prompt} onChange={(e) => patch(i, { prompt: e.target.value })} placeholder="Its prompt" />
              <label className="mt-1 flex items-center gap-2 text-[11px] text-[var(--color-text-muted)]">
                Retries for this step (empty: the automation's)
                <input type="number" min={0} max={5} className={`${INLINE} w-16`} value={s.retries ?? ""} onChange={(e) => patch(i, { retries: e.target.value === "" ? undefined : Math.min(5, Math.max(0, Number(e.target.value) || 0)) })} />
              </label>
            </>
          )}
          <div className="mt-1 flex flex-wrap items-center gap-2 text-[11px] text-[var(--color-text-muted)]">
            <span>Only if</span>
            <select className={`${INLINE} w-auto narrow:w-full`} value={s.if?.type ?? ""} aria-label={`Condition for step ${i + 2}`}
              onChange={(e) => { const v = e.target.value; cond(i, v === "" ? null : v === "model" ? { type: "model", question: "" } : { type: v as "contains" | "notContains", text: "" }); }}>
              <option value="">always</option>
              <option value="contains">the previous answer contains…</option>
              <option value="notContains">the previous answer doesn't contain…</option>
              <option value="model">the model says yes to…</option>
            </select>
            {s.if && (
              <input className={`${INLINE} min-w-[10rem] flex-1`} aria-label={`Condition text for step ${i + 2}`}
                value={s.if.type === "model" ? s.if.question : s.if.text}
                onChange={(e) => cond(i, s.if!.type === "model" ? { ...s.if!, question: e.target.value } as StepCondition : { ...s.if!, text: e.target.value } as StepCondition)}
                placeholder={s.if.type === "model" ? "Is this urgent?" : "urgent"} />
            )}
          </div>
        </div>
      ))}
      {steps.length < 8 && (
        <div className="flex gap-2">
          <button className={BTN} onClick={() => onChange([...steps, { type: "approval", message: "Approve to carry on:\n\n{{previous}}" }])}><Plus size={14} /> Ask me</button>
          <button className={BTN} onClick={() => onChange([...steps, { type: "run", zoneId: null, prompt: "Carry this out: {{previous}}" }])}><Plus size={14} /> Run a zone</button>
        </div>
      )}
    </div>
  );
}

/** Gmail and Calendar: your own OAuth client, then one Connect (docs/GOOGLE.md). */
function GoogleSection() {
  const client = useApp((s) => s.appSettings.googleOAuthClient ?? "");
  const drafts = useApp((s) => s.appSettings.googleDrafts ?? false);
  const [status, setStatus] = useState<GoogleStatus | null>(null);
  const [text, setText] = useState(client);
  useEffect(() => setText(client), [client]);

  const load = () => api.googleStatus().then(setStatus).catch(() => {});
  useEffect(() => void load(), []);
  // A sign-in finishes in the browser; look again until it does.
  usePoll(load, 3000, !status?.connected || status.signingIn || !!status.needsReconnect);

  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Google (Gmail and Calendar)</h3>
      <p className="mb-2 text-xs text-[var(--color-text-muted)]">
        Lets automations fire on new Gmail or upcoming events, and gives zones read-only Gmail and Calendar tools (turn on "Gmail & Calendar" in a zone's tools). Read-only unless you turn on drafts below; nothing is ever sent.
      </p>
      <Field label="Your Google OAuth client (paste the downloaded JSON or the client ID)">
        <textarea className={`${INPUT} min-h-[60px] font-mono text-xs`} value={text} onChange={(e) => setText(e.target.value)}
          onBlur={() => text !== client && void useApp.getState().setAppSettings({ googleOAuthClient: text.trim() })} placeholder='{"installed":{"client_id":"…apps.googleusercontent.com","client_secret":"…"}}' />
      </Field>
      <details className="mb-2 text-xs text-[var(--color-text-muted)]">
        <summary className="cursor-pointer">How to get one (about 5 minutes, once)</summary>
        <ol className="ml-4 mt-1 list-decimal space-y-1">
          <li>Open console.cloud.google.com and create a project (any name).</li>
          <li>APIs &amp; Services → Library: enable <b>Gmail API</b> and <b>Google Calendar API</b>.</li>
          <li>APIs &amp; Services → OAuth consent screen (Google Auth Platform): User type <b>External</b>, fill in the app name and your email. Under Audience, add your own Gmail address as a test user, or press <b>Publish app</b> so the sign-in doesn't expire after 7 days.</li>
          <li>Clients (Credentials) → Create OAuth client ID → Application type <b>Desktop app</b> → Create → <b>Download JSON</b>.</li>
          <li>Open the file and paste all of it above, then press Connect. Google will warn that the app isn't verified: it is your own, so choose Advanced → Go to (your app).</li>
        </ol>
      </details>
      <label className="mb-2 flex items-start gap-2 text-xs">
        <input type="checkbox" className="mt-0.5" checked={drafts} onChange={(e) => void useApp.getState().setAppSettings({ googleDrafts: e.target.checked })} />
        <span>
          Let zones put drafts in Gmail (off by default). Each draft shows you the recipient, subject and text, and is made only when you approve it; MultiZone never sends mail.
          Google has no "drafts only" permission, so this asks Google for permission to compose mail, which would also allow sending.
          {status?.connected && drafts !== !!status.canDraft && <b> Disconnect and connect Google again for this to take effect.</b>}
        </span>
      </label>
      {status?.connected ? (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <span>Connected{status.email ? ` as ${status.email}` : ""}{status.services?.length ? ` (${status.services.join(", ")})` : ""}.</span>
          <button className={BTN} onClick={() => api.googleDisconnect().then(() => api.googleStatus().then(setStatus)).catch(reportError("Couldn't disconnect"))}>Disconnect</button>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <button className={BTN} disabled={!status?.configured && !text.trim()}
            onClick={async () => {
              if (text !== client) await useApp.getState().setAppSettings({ googleOAuthClient: text.trim() });
              await api.googleConnect().catch(reportError("Couldn't start the Google sign-in"));
              void api.googleStatus().then(setStatus);
            }}>
            {status?.signingIn ? "Waiting for the browser…" : status?.needsReconnect ? "Reconnect Google" : "Connect Google"}
          </button>
          {status?.error && <span className="text-xs text-[var(--color-danger)]">{status.error}</span>}
        </div>
      )}
    </section>
  );
}

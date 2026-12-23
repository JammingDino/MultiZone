import { newAlso, newCatchUp, switchSource, whileClosed } from "../../../lib/triggerSwitch";
import { useEffect, useRef, useState } from "react";
import { useEditForm } from "@/lib/useEditForm";
import { Check, ExternalLink, History, LayoutDashboard, Pause, Pencil, Play, Plus, RotateCcw, Trash2, X, Zap } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import { boardTab, openTab } from "@/lib/tabLayout";
import { EmptyState } from "@/components/common/EmptyState";
import { More } from "@/components/common/ClampText";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { ToggleRow } from "@/components/common/Toggle";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { focusBack } from "@/lib/keyboard";
import { rawError } from "@/lib/errors";
import { ProblemNote } from "../ProblemNote";
import { KeychainNote } from "../KeychainNote";
import { BTN, DAYS, INPUT, SourceFields, hookUrl, blankConfig } from "../AutomationSource";
import type { GoogleStatus, StepCondition, Trigger, TriggerInput, TriggerKind, TriggerRun, TriggerStep } from "@/lib/types";
import { ChangedNote, GoneNote, Field, SettingSelect, radioKeys } from "../controls";
import { usePoll } from "@/lib/usePoll";
import { rovingTab } from "@/lib/keyboard";
import { curatedEntries } from "@/lib/zoneLibrary";
import { REPLY_PROMPT, REPLY_ZONE, curatedId } from "@/lib/defaultZones";
import { installEntry } from "@/lib/zoneLibrary";

const INLINE = INPUT.replace("w-full", "");
const ICON = "rounded p-1 hover:bg-[var(--color-panel-hover)] coarse:flex coarse:h-11 coarse:w-11 coarse:items-center coarse:justify-center";

const CHIP: Record<string, string> = { folder: "File", webhook: "Webhook", schedule: "Schedule", imap: "Email (IMAP)", gmail: "Gmail", github: "GitHub", calendar: "Calendar" };

const KINDS: { id: TriggerKind; label: string; name: string; fields: string; example: string }[] = [
  { id: "folder", label: "A file lands in a folder", name: "File new scans", fields: "{{name}} {{path}} {{change}}", example: "Read {{path}}, OCR it if it is a scan, and file it under Documents by type." },
  { id: "webhook", label: "A webhook is called", name: "Answer the contact form", fields: "{{body}} {{json.field}}", example: "A form was submitted: {{body}}. Draft a reply." },
  { id: "schedule", label: "On a schedule", name: "Daily summary", fields: "", example: "Summarise what changed in the project today." },
  { id: "imap", label: "New email (IMAP)", name: "Sum up new mail", fields: "{{from}} {{subject}} {{body}} {{date}}", example: "Summarise this email from {{from}} in two lines: {{subject}}\n\n{{body}}" },
  { id: "gmail", label: "New Gmail message", name: "Sum up new mail", fields: "{{from}} {{subject}} {{body}} {{snippet}}", example: "Summarise this email from {{from}}: {{subject}}\n\n{{body}}" },
  { id: "github", label: "GitHub issue, PR, label or comment", name: "Plan new issues", fields: "{{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}}", example: "A GitHub {{kind}} #{{number}} was opened: {{title}}\n\n{{body}}\n\nDraft a plan to fix it." },
  { id: "calendar", label: "Calendar event", name: "Brief me before meetings", fields: "{{title}} {{start}} {{end}} {{location}} {{description}} (Google also {{attendees}})", example: "Brief me for \"{{summary}}\" at {{start}}: who is coming and what to prepare." },
];

function when(ms: number | null | undefined): string {
  return ms ? new Date(ms).toLocaleString(undefined, { weekday: "short", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "—";
}

const blank = (kind: TriggerKind = "folder"): TriggerInput => ({ name: "", kind, prompt: KINDS.find((k) => k.id === kind)!.example, config: blankConfig(kind), steps: [], enabled: true, maxPerHour: 20 });

function describe(t: Trigger): string {
  const c = t.config;
  switch (t.kind) {
    case "folder": return `${(c.events ?? []).join(" or ")} in ${c.path} (${(c.globs ?? []).join(", ")})`;
    case "webhook": return c.public ? "Webhook, public link on" : "Webhook, this computer, network and Tailscale";
    case "schedule": return c.repeat === "interval" ? `Every ${c.intervalMinutes} min` : c.repeat === "weekly" ? `${(c.weekdays ?? []).map((d: number) => DAYS[d]).join(", ")} at ${c.timeOfDay}` : `Daily at ${c.timeOfDay}`;
    case "imap": return `Mail to ${c.username} in ${c.folder || "INBOX"}${c.from ? `, from “${c.from}”` : ""}${c.subject ? `, subject “${c.subject}”` : ""}`;
    case "gmail": return `Gmail matching “${c.query || "anything"}”`;
    case "github": return `GitHub ${c.repo}: ${({ issue: "a new issue", pr: "a new pull request", label: `label “${c.label}” added`, comment: `a comment mentioning “${c.word}”` } as Record<string, string>)[c.event] ?? c.event}`;
    case "calendar": return c.icsUrl ? `${c.minutesBefore} min before each event in a calendar link` : c.mode === "new" ? "A calendar event is added" : `${c.minutesBefore} min before an event`;
  }
}

/** An automation as the form holds it. */
const asInput = (t: Trigger): TriggerInput => ({ id: t.id, updatedAt: t.updatedAt, name: t.name, kind: t.kind, zoneId: t.zoneId, projectId: t.projectId, prompt: t.prompt, config: t.config, steps: t.steps, runName: t.runName, enabled: t.enabled, maxPerHour: t.maxPerHour, retries: t.retries, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp });


/**
 * Automations (docs/TRIGGERS.md): runs that start themselves on a file, a
 * webhook, a clock, new mail or a calendar event, with approval steps and a
 * run history. Google's connection lives here too.
 */
let startWith: TriggerKind | null = null;
/** Open Automations on a new one of this kind (Settings → Connections: mail, GitHub). */
export function newAutomation(kind: TriggerKind) {
  startWith = kind;
  useApp.getState().setSettingsTab("automations");
}

export function AutomationsTab() {
  const [triggers, setTriggers] = useState<Trigger[]>([]);
  const [waiting, setWaiting] = useState<TriggerRun[]>([]);
  const [running, setRunning] = useState<Set<string>>(new Set());
  const { draft, changed, open: setDraft, edit, look, gone, toSave } = useEditForm<TriggerInput>("automation");
  const stored = (l: Trigger[]) => { const t = l.find((x) => x.id === draft?.id); return t && asInput(t); };
  const now = async () => stored(await api.listTriggers());
  useEffect(() => { look(now).catch(() => {}); }, [triggers]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (startWith) setDraft(blank(startWith)); startWith = null; }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const [askDelete, setAskDelete] = useState<Trigger | null>(null);
  const [history, setHistory] = useState<{ id: string; runs: TriggerRun[] } | null>(null);
  const [started, setStarted] = useState(""); // Run now, said to a screen reader
  const zones = useApp((s) => s.zones);
  const projects = useApp((s) => s.projects);
  const settings = useApp((s) => s.appSettings);

  useEffect(() => {
    const load = () => {
      api.listTriggers().then(setTriggers).catch(reportError("Couldn't load automations"));
      api.listTriggerRuns({ status: "waiting" }).then(setWaiting).catch(() => {});
      api.listTriggerRuns({ status: "running" }).then((l) => setRunning(new Set(l.map((r) => r.triggerId)))).catch(() => {});
      setHistory((h) => {
        if (h) api.listTriggerRuns({ triggerId: h.id, limit: 30 }).then((runs) => setHistory((cur) => (cur?.id === h.id ? { id: h.id, runs } : cur))).catch(() => {});
        return h;
      });
    };
    load();
    const un = api.onTriggersChanged(load);
    return () => { un.then((f) => f()).catch(() => {}); };
  }, []);

  // A job ends without a word from the automations, so a list that names one is read again.
  const jobs = history?.runs.some((r) => r.background?.length) ? history.id : null;
  useEffect(() => {
    if (!jobs) return;
    const t = setInterval(() => api.listTriggerRuns({ triggerId: jobs, limit: 30 }).then((runs) => setHistory((cur) => (cur?.id === jobs ? { id: jobs, runs } : cur))).catch(() => {}), 5000);
    return () => clearInterval(t);
  }, [jobs]);

  async function openChat(id: string | null, show?: "terminals") {
    if (!id) return;
    useApp.getState().closeSettings();
    await useApp.getState().setActiveChat(id);
    if (show) useApp.getState().focusWorkspace(show);
  }

  async function save() {
    if (!draft) return;
    try {
      if (await look(now)) return;
      await api.upsertTrigger(toSave!);
      setDraft(null);
      focusBack("[data-new-automation]");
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

  const set = (patch: Partial<TriggerInput>) => edit((d) => ({ ...d, ...patch }));
  const setConfig = (patch: Record<string, any>) => edit((d) => ({ ...d, config: { ...d.config, ...patch } }));
  const kind = draft && KINDS.find((k) => k.id === draft.kind);
  const closed = draft && whileClosed(draft.kind, draft.config);
  // A new automation's form says nothing until touched: the backend writes these same values when it is made.
  const catchUp = draft?.catchUp ?? (draft && !draft.id ? newCatchUp(draft.kind) : 0);

  return (
    <div className="flex flex-col gap-6">
      <p role="status" className="sr-only">{started}</p>
      {askDelete && (
        <ConfirmDelete
          name={askDelete.name}
          detail="Its run history goes too, and a run under way stops. The chats its runs made stay. This can't be undone."
          onConfirm={() => { const t = askDelete; setAskDelete(null); void api.deleteTrigger(t.id).catch(reportError("Couldn't delete the automation")); }}
          onCancel={() => setAskDelete(null)}
        />
      )}

      <KeychainNote />

      {waiting.length > 0 && (
        <section className="rounded border border-[var(--color-accent)] p-3">
          <h3 className="mb-1 text-sm font-medium">Waiting for you</h3>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">These runs go on when you answer.</p>
          <ul className="flex flex-col gap-2">
            {waiting.map((r) => (
              <li key={r.id} className="rounded border border-[var(--color-border)] p-2">
                <div className="text-sm font-medium">{r.triggerName}</div>
                <div className="text-2xs text-[var(--color-text-muted)]">{when(r.firedAt)} · {r.source}</div>
                {(r.waiting ?? []).map((w) => ( // two paths can wait at once, each for its own answer
                  <div key={w.step} data-waiting-step={w.step}>
                    <div className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-xs">{w.message}</div>
                    <div className="mt-2 flex flex-wrap gap-2">
                      {w.cutOff ? (
                        <>
                          <button className="flex items-center gap-1 rounded bg-[var(--color-accent-fill)] px-3 py-1 text-sm text-[var(--color-on-accent)]" onClick={() => api.answerTriggerApproval(r.id, true, undefined, false, w.step).catch(reportError("Couldn't carry on"))}><Play size={14} /> {w.canRepeat ? "Carry on without repeating it" : "Carry on"}</button>
                          {w.canRepeat && <button className={BTN} onClick={() => api.answerTriggerApproval(r.id, true, undefined, true, w.step).catch(reportError("Couldn't run it again"))}><RotateCcw size={14} /> Run it again</button>}
                        </>
                      ) : (
                        <button className="flex items-center gap-1 rounded bg-[var(--color-accent-fill)] px-3 py-1 text-sm text-[var(--color-on-accent)]" onClick={() => api.answerTriggerApproval(r.id, true, undefined, false, w.step).catch(reportError("Couldn't approve"))}><Check size={14} /> Approve</button>
                      )}
                      <button className={BTN} onClick={() => api.answerTriggerApproval(r.id, false, undefined, false, w.step).catch(reportError("Couldn't stop the run"))}><X size={14} /> Stop here</button>
                      {(r.steps[w.step - 1]?.chatId ?? r.chatId) && <button className={BTN} onClick={() => openChat(r.steps[w.step - 1]?.chatId ?? r.chatId)}><ExternalLink size={14} /> Open the chat</button>}
                    </div>
                  </div>
                ))}
              </li>
            ))}
          </ul>
        </section>
      )}

      <section data-search="webhook|folder|mail|pull request|catch up|carry on|calendar">
        <h3 className="mb-1 text-sm font-medium">Automations</h3>
        <p className="text-xs text-[var(--color-text-muted)]">
          Runs that start by themselves while MultiZone is open: on a file, webhook, schedule, email, calendar event or GitHub issue.
        </p>
        <More className="mb-3">They use the zone's normal tools and approvals, with the shell sandbox on.</More>
        {!draft && (
          <div className="flex gap-2">
            <button data-new-automation="" onClick={() => setDraft(blank())} className={BTN}><Plus size={14} /> New automation</button>
            <button onClick={replyPreset} className={BTN} title="New Gmail gets a draft reply for you to approve">Reply to emails</button>
          </div>
        )}
      </section>

      {draft && kind && (
        <section className="rounded border border-[var(--color-border)] p-3">
          {/* Not a Field: its label would press the first of these buttons for a click anywhere near them. */}
          <div className="mb-2">
            <div className="mb-1 text-xs text-[var(--color-text-muted)]">When</div>
            <div role="radiogroup" aria-label="When" onKeyDown={radioKeys} className="flex flex-wrap gap-1.5">
              {KINDS.map((k, i) => (
                <button
                  key={k.id}
                  type="button"
                  role="radio"
                  aria-checked={draft.kind === k.id}
                  autoFocus={!draft.id && draft.kind === k.id}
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
          </div>
          <SourceFields draft={draft} set={set} setConfig={setConfig} />
          {triggers.find((t) => t.id === draft.id)?.configWarnings?.map((w) => (
            <p key={w} role="alert" className="text-xs text-amber-600 dark:text-amber-400">{w}. It is ignored; saving keeps it.</p>
          ))}

          <Field label="Name">
            <input className={INPUT} value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder={kind.name} />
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
          {(!!draft.prompt || !draft.steps?.length) && <Field label="Prompt">
            <textarea className={`${INPUT} min-h-[5.625rem]`} value={draft.prompt} onChange={(e) => set({ prompt: e.target.value })} />
          </Field>}
          <p className="mb-2 text-2xs text-[var(--color-text-muted)]">Fields: {kind.fields && `${kind.fields} `}{"{{time}}"} {"{{event}}"}. The run also sees the whole event.</p>

          {branched(draft) ? (
            <div className="mb-2 rounded border border-[var(--color-border)] p-2 text-xs text-[var(--color-text-muted)]">
              Its {draft.steps!.length} steps go more than one way: change them on a board.{draft.id && <ShowOnBoard id={draft.id} />}
            </div>
          ) : <StepsEditor steps={draft.steps ?? []} onChange={(steps) => set({ steps })} />}
          <Field label="Try again if it fails (0 to 5 times)">
            <input type="number" min={0} max={5} className={INPUT} value={draft.retries ?? 0} onChange={(e) => set({ retries: Math.min(5, Math.max(0, Number(e.target.value) || 0)) })} />
          </Field>
          {(draft.retries ?? 0) > 0 && (
            <Field label="Wait before trying again (seconds, doubles)">
              <input type="number" min={1} className={INPUT} value={draft.backoffSeconds ?? 30} onChange={(e) => set({ backoffSeconds: Math.max(1, Number(e.target.value) || 1) })} />
            </Field>
          )}
          <Field label="Most to spend in a day ($)">
            <input type="number" min={0} step={0.1} className={INPUT} value={draft.dailyCapUsd ?? ""} placeholder="no limit" onChange={(e) => set({ dailyCapUsd: e.target.value === "" ? null : Number(e.target.value) })} />
          </Field>
          <p className="mb-2 text-2xs text-[var(--color-text-muted)]">At this amount it pauses and tells you. Only models with a known price are counted.</p>
          <Field label="Most runs in an hour">
            <input type="number" min={1} className={INPUT} value={draft.maxPerHour ?? 20} onChange={(e) => set({ maxPerHour: Number(e.target.value) })} />
          </Field>
          {closed && (
            <div className="mb-2" data-while-closed>
              <div className="mb-1 text-xs font-medium">If MultiZone closes</div>
              <p className="mb-1 text-2xs text-[var(--color-text-muted)]">Nothing runs while MultiZone is closed. This is what happens when it starts again.</p>
              <ToggleRow
                label="Carry on runs that were cut off"
                description="From the last finished step. If it was in the middle of a command or a change, it asks you first. Off: they count as failed."
                checked={draft.carryOn ?? !draft.id}
                onChange={(v) => set({ carryOn: v })}
              />
              {"catchUp" in closed ? (
                <>
                  <ToggleRow label="Catch up on missed runs" description={closed.catchUp} checked={catchUp > 0} onChange={(v) => set({ catchUp: v ? 5 : 0 })} />
                  {catchUp > 0 && (
                    <Field label="Most to catch up on (1 to 50)">
                      <input type="number" min={1} max={50} className={INPUT} value={catchUp} onChange={(e) => set({ catchUp: Math.min(50, Math.max(1, Math.round(Number(e.target.value)) || 1)) })} />
                    </Field>
                  )}
                </>
              ) : (
                <p className="mt-1 text-2xs text-[var(--color-text-muted)]">{closed.note}</p>
              )}
            </div>
          )}
          <ToggleRow label="On" checked={draft.enabled ?? true} onChange={(v) => set({ enabled: v })} />
          <ChangedNote show={changed && !gone} />
          <GoneNote show={gone} also={newAlso(draft.kind)} />
          <div className="mt-3 flex gap-2">
            <button onClick={save} disabled={!draft.prompt.trim() && !draft.steps?.length} className="rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-sm text-[var(--color-on-accent)] disabled:opacity-50">{gone ? "Save as new" : "Save"}</button>
            <button onClick={() => { setDraft(null); focusBack("[data-new-automation]"); }} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-sm">Cancel</button>
          </div>
        </section>
      )}

      {triggers.length === 0 && !draft && (
        <EmptyState icon={<Zap size={16} />} title="No automations yet" className="rounded-lg border border-dashed border-[var(--color-border)]">
          Start one with New automation, or let a zone set it up: you approve it first.
        </EmptyState>
      )}
      {triggers.length > 0 && (
        <section>
          <ul className="flex flex-col gap-2">
            {triggers.map((t) => (
              <li key={t.id} className="mz-fold rounded border border-[var(--color-border)] p-2.5">
                <div className="mz-fold-line">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-baseline gap-x-2 text-sm font-medium"><span className="min-w-0 [overflow-wrap:anywhere]">{t.name || "Untitled"}</span> <AutoState t={t} waiting={waiting.some((r) => r.triggerId === t.id)} running={running.has(t.id)} /></div>
                    <div className="text-2xs text-[var(--color-text-muted)]">
                      {describe(t)}{t.nextRunAt ? ` · next ${when(t.nextRunAt)}` : ""}{t.lastFiredAt ? ` · last ran ${when(t.lastFiredAt)}` : ""}{t.dailyCapUsd ? ` · $${t.spentTodayUsd.toFixed(2)} of $${t.dailyCapUsd.toFixed(2)} today` : ""}
                    </div>
                    {t.kind === "webhook" && (
                      <div className="mt-1 break-all font-mono text-2xs" title="Send events here">
                        {hookUrl(t, settings)}{!settings.apiEnabled && <span className="ml-1 font-sans text-amber-500">(turn the API on in Settings → API)</span>}
                      </div>
                    )}
                    <div className="mt-1 line-clamp-2 text-xs text-[var(--color-text-muted)]">{t.prompt || t.steps.map((s) => s.name || (s.type === "run" ? s.prompt : s.type === "split" ? "Yes or no?" : "Ask you")).join(", ")}</div>
                    {t.missing && <div className="mt-1 text-2xs text-amber-500">Not finished: {t.missing}</div>}
                    {t.lastError && <div className="mt-1 text-2xs text-[var(--color-danger-ink)]">{t.lastError}</div>}
                  </div>
                  <div className="mz-fold-acts mz-fold-words">
                  <button title="Run now" onClick={(e) => e.detail < 2 && api.fireTrigger(t.id).then(() => { setStarted(`Started ${t.name || "the run"}`); if (history?.id !== t.id) void showHistory(t.id); }).catch(reportError("Couldn't start the run"))} className={ICON}><Play size={14} /></button>
                  <button title={t.enabled ? "Pause" : "Resume"} onClick={() => api.setTriggerEnabled(t.id, !t.enabled).catch(reportError("Couldn't change it"))} className={ICON}>
                    {t.enabled ? <Pause size={14} /> : <Check size={14} />}
                  </button>
                  <ShowOnBoard id={t.id} />
                  <button title="Run history" aria-expanded={history?.id === t.id} onClick={() => void showHistory(t.id)} className={ICON}><History size={14} /></button>
                  <button title="Edit" onClick={() => setDraft(asInput(t))} className={ICON}><Pencil size={14} /></button>
                  <button title="Delete" onClick={() => setAskDelete(t)} className={ICON}><Trash2 size={14} /></button>
                  </div>
                </div>
                {history?.id === t.id && (
                  <ul className="mt-2 flex flex-col gap-1 border-t border-[var(--color-border)] pt-2">
                    {history.runs.length === 0 && <li className="text-xs text-[var(--color-text-muted)]">It hasn't run yet.</li>}
                    {history.runs.map((r) => (
                      <li key={r.id} className="flex flex-col gap-0.5 text-xs">
                        <div className="flex items-start gap-2">
                          <span className={`w-16 shrink-0 ${r.status === "failed" ? "text-[var(--color-danger-ink)]" : r.status === "waiting" ? "text-amber-500" : "text-[var(--color-text-muted)]"}`}>{r.status}</span>
                          <span className="min-w-0 flex-1">
                            <span className="text-[var(--color-text-muted)]">{when(r.firedAt)}</span> · {r.source}
                            {r.costMicros > 0 && <span className="text-[var(--color-text-muted)]"> · ${(r.costMicros / 1e6).toFixed(2)}</span>}
                            {r.background?.map((b) => (
                              <button key={b.chatId} className="block text-left text-[var(--color-accent)] hover:underline coarse:min-h-11" title="Opens the run's chat, where its terminal is" onClick={() => void openChat(b.chatId, "terminals")}>
                                {b.count} background {b.count === 1 ? "job" : "jobs"} still running
                              </button>
                            ))}
                            {r.queuedFor && <span className="block text-amber-500">{r.queuedFor}</span>}
                            {r.error && <span className={`block break-words ${r.status === "skipped" ? "text-[var(--color-text-muted)]" : "text-[var(--color-danger-ink)]"}`}>{r.error}</span>}
                          </span>
                          {(r.status === "failed" || (r.status === "skipped" && !r.event.leftOut)) && (
                            <button className="shrink-0 text-[var(--color-accent)] hover:underline" title={r.status === "failed" ? "Goes on from the step that failed" : "Starts it now"} onClick={(e) => e.detail < 2 && api.retryTriggerRun(r.id).catch(reportError("Couldn't start the run"))}>
                              {r.status === "failed" ? "Try again" : "Run it"}
                            </button>
                          )}
                          {r.status === "running" && r.chatId && <button className="shrink-0 text-[var(--color-accent)] hover:underline" onClick={() => openChat(r.chatId)}>Open chat</button>}
                        </div>
                        <ul className="ml-[4.5rem] flex flex-col gap-0.5">
                          {r.steps.map((st, i) => st.status !== "later" && st.status !== "none" && ( // not come to, or not there
                            <li key={i} className="flex items-start gap-2" data-step-status={st.status}>
                              <span className="shrink-0 text-[var(--color-text-muted)]">{triggers.find((x) => x.id === r.triggerId)?.steps.find((x) => x.id && x.id === st.id)?.name || `step ${i + 1}`}</span>
                              <span className={`shrink-0 ${st.status === "failed" ? "text-[var(--color-danger-ink)]" : st.status === "skipped" || st.status === "cut_off" ? "text-amber-500" : ""}`}>{st.status === "off" ? "not this way" : st.status.replace("_", " ")}</span>
                              <span className="min-w-0 flex-1 text-[var(--color-text-muted)]">
                                {st.carried ? <span className="block">carried on after MultiZone closed{st.carried > 1 ? ` (${st.carried} times)` : ""}</span> : null}
                                {st.status === "cut_off" && <span className="block">waiting for you, above</span>}
                                {st.condition && <span>{conditionText(st.condition)} → {st.condition.result ? "yes" : "no"}</span>}
                                {(st.attempts?.length ?? 0) > 1 || st.status === "retrying" ? <span>{st.condition ? " · " : ""}{st.attempts?.length} {st.attempts?.length === 1 ? "try" : "tries"}{st.status === "retrying" && st.retryAt ? `, next ${when(st.retryAt)}` : ""}</span> : null}
                                {st.costMicros ? <span>{st.condition || (st.attempts?.length ?? 0) > 1 ? " · " : ""}${(st.costMicros / 1e6).toFixed(2)}</span> : null}
                              </span>
                              {st.chatId && <button className="shrink-0 text-[var(--color-accent)] hover:underline" onClick={() => openChat(st.chatId ?? null)}>Open chat</button>}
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

/** Whether its steps are more than one after the other: two ways, a join, or no run of its own. The list below can't show that; a board can. */
const branched = (t: Pick<TriggerInput, "prompt" | "steps">) => !!t.steps?.length && (!t.prompt.trim() || t.steps.some((s) => s.type === "split" || s.after));

function conditionText(c: NonNullable<TriggerRun["steps"][number]["condition"]>): string {
  const of = c.step ? `step ${c.step}` : c.step === 0 ? "what set it off" : "the previous answer";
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
      <p className="mb-2 text-2xs text-[var(--color-text-muted)]">
        The run above is step 1. A step can use {"{{previous}}"} (the last answer that ran) or {"{{steps.1}}"}, {"{{steps.2}}"}… (that step's answer).
      </p>
      {steps.map((s, i) => (
        <div key={i} className="mb-2 rounded border border-[var(--color-border)] p-2" data-step={i + 2}>
          <div className="mb-1 flex items-center gap-2 text-xs">
            <span className="font-medium">Step {i + 2}</span>
            <span className="text-[var(--color-text-muted)]">{s.name ? `${s.name}: ` : ""}{s.type === "approval" ? "Ask me before carrying on" : "Run a zone"}</span>
            <button className={`${ICON} ml-auto`} title="Remove this step" onClick={() => onChange(steps.filter((_, j) => j !== i))}><Trash2 size={13} /></button>
          </div>
          {s.type === "split" ? null : s.type === "approval" ? (
            <textarea className={`${INPUT} min-h-[3.125rem]`} value={s.message ?? ""} onChange={(e) => patch(i, { message: e.target.value })} placeholder="What to show you" />
          ) : (
            <>
              <SettingSelect value={s.zoneId ?? ""} onChange={(v) => patch(i, { zoneId: v || null })}>
                <option value="">— the same zone —</option>
                {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
              </SettingSelect>
              <textarea className={`${INPUT} mt-1 min-h-[3.125rem]`} value={s.prompt} onChange={(e) => patch(i, { prompt: e.target.value })} placeholder="Its prompt" />
              {s.ask != null && <p className="mt-1 text-2xs text-[var(--color-text-muted)]">Asks you first: "{s.ask}"</p>}
              <label className="mt-1 flex items-center gap-2 text-2xs text-[var(--color-text-muted)]">
                Times to try this step again (empty: as set above)
                <input type="number" min={0} max={5} className={`${INLINE} w-16`} value={s.retries ?? ""} onChange={(e) => patch(i, { retries: e.target.value === "" ? undefined : Math.min(5, Math.max(0, Number(e.target.value) || 0)) })} />
              </label>
            </>
          )}
          <div className="mt-1 flex flex-wrap items-center gap-2 text-2xs text-[var(--color-text-muted)]">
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

function Out({ href, children }: { href: string; children: React.ReactNode }) {
  return <a href={href} target="_blank" rel="noreferrer" className="text-[var(--color-accent)] hover:underline">{children}</a>;
}

/** Its children under a line to press, `when` there is a reason to put them away; `open` is how it starts. */
function Fold({ when, open: start, label, children }: { when: boolean; open: boolean; label: string; children: React.ReactNode }) {
  const [open, setOpen] = useState(start);
  if (!when) return <>{children}</>;
  return (
    <details className="rounded border border-[var(--color-border)] px-3 py-2" open={open} onToggle={(e) => { if (e.target === e.currentTarget) setOpen(e.currentTarget.open); }}>
      <summary className="cursor-pointer text-xs coarse:py-2">{label}</summary>
      <div className="pt-3">{children}</div>
    </details>
  );
}

/** Gmail and Calendar: your own OAuth client, then one Connect (docs/GOOGLE.md). */
export function GoogleSection({ pasted, onConnected, embedded }: { pasted?: string; onConnected?: (on: boolean) => void; /** In Connections, which has its own heading. */ embedded?: boolean } = {}) {
  const client = useApp((s) => s.appSettings.googleOAuthClient ?? "");
  const drafts = useApp((s) => s.appSettings.googleDrafts ?? false);
  const [status, setStatus] = useState<GoogleStatus | null>(null);
  const [text, setText] = useState(pasted ?? client);
  useEffect(() => { if (!pasted) setText(client); }, [client, pasted]);
  const on = !!status?.connected;
  useEffect(() => onConnected?.(on), [on]); // eslint-disable-line react-hooks/exhaustive-deps

  const load = () => api.googleStatus().then(setStatus).catch(() => {});
  useEffect(() => void load(), []);
  // A sign-in finishes in the browser; look again until it does.
  usePoll(load, 3000, !!status?.signingIn); // only while a sign-in is open: polling a Google that is simply not connected woke the page every 3 s

  return (
    <section data-search="oauth|compose|send|draft|read-only">
      {!embedded && <h3 className="mb-1 text-sm font-medium">Google (Gmail and Calendar)</h3>}
      <p className="mb-2 text-xs text-[var(--color-text-muted)]">
        Starts automations on new mail or events, and lets zones read Gmail and Calendar. Nothing is ever sent.
      </p>
      <Fold when={!embedded && !status?.connected} open={!!client} label={client ? "Your Google client, ready to connect" : "Set up Google"}>
      {!status?.connected && <>
      <details className="mb-3 rounded border border-[var(--color-border)] px-3 py-2 text-xs" open={!!status && !status.configured && !pasted}>
        <summary className="cursor-pointer coarse:py-2">First, make a Google client (5 minutes, once)</summary>
        <ol className="ml-4 mt-2 list-decimal space-y-1.5 text-[var(--color-text-muted)]">
          <li><Out href="https://console.cloud.google.com/projectcreate">Create a Google project</Out>, with any name.</li>
          <li>Turn on the <Out href="https://console.cloud.google.com/apis/library/gmail.googleapis.com">Gmail API</Out> and the <Out href="https://console.cloud.google.com/apis/library/calendar-json.googleapis.com">Calendar API</Out>.</li>
          <li><Out href="https://console.cloud.google.com/auth/overview">Set up the sign-in page</Out>: choose <b>External</b>, give it a name and your email, then <b>Publish app</b> under Audience. Without that, Google signs you out after 7 days.</li>
          <li><Out href="https://console.cloud.google.com/auth/clients">Create a client</Out> of type <b>Desktop app</b>, and <b>Download JSON</b>.</li>
          <li>Choose that file below and press Connect. Google warns that the app isn't verified: it is your own, so pick Advanced, then Go to (your app).</li>
        </ol>
      </details>
      <div className="mb-1 flex items-center justify-between gap-2">
        <span className="text-xs text-[var(--color-text-muted)]">Your Google client</span>
        <label className={`mz-focus-wrap cursor-pointer ${BTN}`}>
          Choose the JSON file
          <input type="file" accept=".json,application/json" className="sr-only" onChange={(e) => { void e.target.files?.[0]?.text().then(setText); e.target.value = ""; }} />
        </label>
      </div>
      <textarea aria-label="Google client" className={`${INPUT} mb-2 min-h-[3.75rem] font-mono text-xs`} value={text} onChange={(e) => setText(e.target.value)}
        onBlur={() => text !== client && void useApp.getState().setAppSettings({ googleOAuthClient: text.trim() })} placeholder="Or paste its text, or just the client ID" />
      </>}
      <label className="flex items-start gap-2 text-xs">
        <input type="checkbox" className="mt-0.5" checked={drafts} onChange={(e) => void useApp.getState().setAppSettings({ googleDrafts: e.target.checked })} />
        <span>
          Let zones draft Gmail, each draft for your approval
          {status?.connected && drafts !== !!status.canDraft && <b> Disconnect and connect Google again for this to take effect.</b>}
        </span>
      </label>
      <More className="mb-3 ml-5">MultiZone never sends mail. Google has no drafts-only permission, so turning this on gives MultiZone a permission that could also send.</More>
      {status?.connected ? (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <span>Connected{status.email ? ` as ${status.email}` : ""}{status.services?.length ? ` (${status.services.join(", ")})` : ""}.</span>
          {status.unread && <span className="w-full text-xs text-[var(--color-danger-ink)]">{status.unread}</span>}
          <button className={BTN} onClick={() => api.googleDisconnect().then(() => api.googleStatus().then(setStatus)).catch(reportError("Couldn't disconnect"))}>Disconnect</button>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <button className={`rounded px-3 py-1.5 coarse:min-h-10 text-sm ${PRIMARY_ACTION}`} disabled={!status?.configured && !text.trim()}
            onClick={async () => {
              if (text !== client) await useApp.getState().setAppSettings({ googleOAuthClient: text.trim() });
              await api.googleConnect().catch(reportError("Couldn't start the Google sign-in"));
              void api.googleStatus().then(setStatus);
            }}>
            {status?.signingIn ? "Waiting for the browser…" : status?.needsReconnect ? "Reconnect Google" : "Connect Google"}
          </button>
          {status?.error && <span className="text-xs text-[var(--color-danger-ink)]">{status.error}</span>}
        </div>
      )}
      </Fold>
    </section>
  );
}

/** What an automation is doing, in a word beside its name. */
function AutoState({ t, waiting, running }: { t: Trigger; waiting: boolean; running: boolean }) {
  const [dot, word] = waiting ? ["bg-amber-500", "Waiting for you"] : running ? ["bg-[var(--color-accent)] animate-pulse motion-reduce:animate-none", "Running"] : t.enabled ? ["bg-green-500", "On"] : ["bg-[var(--color-text-muted)] opacity-60", "Paused"];
  return <span className="flex shrink-0 items-center gap-1.5 text-2xs font-normal text-[var(--color-text-muted)]"><span aria-hidden className={`size-1.5 rounded-full ${dot}`} />{word}</span>;
}

/** "Show on a board": the automation as a frame of its nodes on a board (The Grid, step 8), then that board opened. The
 * board and this list are two views of the one automation: a change on either is the same change. */
function ShowOnBoard({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const boards = useApp((s) => s.boards);
  const show = (board: string | null) => {
    setOpen(false);
    void api.addBoardAuto(id, board).then((r) => { void useApp.getState().loadBoards(); useApp.getState().updateTabLayout((l) => openTab(l, boardTab(r.board.id))); if (useApp.getState().settingsOpen) useApp.getState().closeSettings(); }, reportError("Couldn't put the automation on a board"));
  };
  return (
    <>
      <button ref={btn} title="Show on a board" aria-label="Show on a board" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((v) => !v)} className={ICON}><LayoutDashboard size={14} /></button>
      <Popover open={open} onClose={() => setOpen(false)} anchorRef={btn} align="end" className="min-w-[13.75rem] rounded-lg bg-[var(--color-panel)] py-1 shadow-lg ring-1 ring-[var(--color-border)]">
        <div role="menu" aria-label="Show on a board">
          <p className="px-3 pb-1 pt-1.5 text-2xs text-[var(--color-text-muted)]">Its steps as cards that light up while it runs</p>
          {boards.filter((b) => !b.joined).slice(0, 10).map((b) => (
            <button key={b.id} type="button" role="menuitem" className="block w-full truncate px-3 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)] coarse:py-2.5" onClick={() => show(b.id)}>{b.title || "Untitled board"}</button>
          ))}
          <button type="button" role="menuitem" className="block w-full px-3 py-1.5 text-left text-sm font-medium text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] coarse:py-2.5" onClick={() => show("new")}>A new board</button>
        </div>
      </Popover>
    </>
  );
}

import { liveProjects, pickableChats } from "@/lib/archive";
import { asInput, byGoals, describe, formNeeds, groupRows, inAnHour, needsNewTime, newMaxPerHour, when, whoseTime, withLast } from "@/lib/automationRows";
import { mayJoinChat, newAlso, newCatchUp, switchSource, whileClosed } from "@/lib/triggerSwitch";
import { useEffect, useRef, useState } from "react";
import { useEditForm } from "@/lib/useEditForm";
import { CalendarClock, CalendarDays, ChevronRight, Copy, FileDown, Github, History, LayoutDashboard, Mail, MoreHorizontal, Pencil, Play, Plus, Trash2, Webhook, Zap } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import { HelpLink } from "@/components/common/HelpModal";
import { boardTab, openTab } from "@/lib/tabLayout";
import { openConnections } from "@/lib/connections";
import { putClip } from "@/lib/boardClip";
import { EmptyState } from "@/components/common/EmptyState";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { Toggle, ToggleRow } from "@/components/common/Toggle";
import { useApp } from "@/store/app";
import { whenSeen } from "@/lib/appActivity";
import { useToday } from "@/lib/today";
import { isResting } from "@/components/Board/flow/run";
import { COST_UNKNOWN, NO_PRICE, runCost, spentToday } from "@/lib/goals";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { focusBack, rovingTab } from "@/lib/keyboard";
import { useWantedAutomation } from "@/lib/openAutomation";
import { isReply, lastRunProblem, replyWords } from "@/lib/errors";
import { ErrorNote } from "@/components/common/ErrorNote";
import { KeychainNote } from "../KeychainNote";
import { PlanNudge, useNudgeRun } from "../UsageNudge";
import { BTN, INPUT, SourceFields, hookUrl, blankConfig } from "../AutomationSource";
import { RunAsks } from "@/components/Automations/WaitingRun";
import { useAutomationRuns } from "@/lib/automationRuns";
import type { GoogleStatus, StepCondition, Trigger, TriggerInput, TriggerKind, TriggerRun, TriggerStep } from "@/lib/types";
import { EditBox, ChangedNote, GoneNote, Field, NumberInput, SettingSelect, radioKeys } from "../controls";
import { usePoll } from "@/lib/usePoll";
import { curatedEntries, installEntry } from "@/lib/zoneLibrary";
import { REPLY_PROMPT, REPLY_ZONE, curatedId } from "@/lib/defaultZones";

const INLINE = INPUT.replace("w-full", "");
const dollars = (n: number) => `$${n.toFixed(2)}`;
/** Several lines: its own least height, not the 44 px a one-line field has for a finger. */
const AREA = `${INPUT.replace("coarse:min-h-11 ", "")} block min-h-[5.625rem]`;
const ICON = "rounded p-1 hover:bg-[var(--color-panel-hover)] coarse:flex coarse:h-11 coarse:w-10 coarse:items-center coarse:justify-center";

const CHIP: Record<TriggerKind, string> = { schedule: "Time", folder: "New file", webhook: "Webhook", imap: "Email (IMAP)", gmail: "Gmail", github: "GitHub", calendar: "Calendar" };

const KINDS: { id: TriggerKind; label: string; name: string; fields: string; example: string }[] = [
  { id: "schedule", label: "At a set time, once or again and again", name: "Morning summary", fields: "", example: "Summarise what changed in the project today." },
  { id: "folder", label: "A file lands in a folder", name: "File new scans", fields: "{{name}} {{path}} {{change}}", example: "Read {{path}}, OCR it if it is a scan, and file it under Documents by type." },
  { id: "webhook", label: "A webhook is called", name: "Answer the contact form", fields: "{{body}} {{json.field}}", example: "A form was submitted: {{body}}. Draft a reply." },
  { id: "imap", label: "New email (IMAP)", name: "Sum up new mail", fields: "{{from}} {{subject}} {{body}} {{date}}", example: "Summarise this email from {{from}} in two lines: {{subject}}\n\n{{body}}" },
  { id: "gmail", label: "New Gmail message", name: "Sum up new mail", fields: "{{from}} {{subject}} {{body}} {{snippet}}", example: "Summarise this email from {{from}}: {{subject}}\n\n{{body}}" },
  { id: "github", label: "GitHub issue, PR, label or comment", name: "Plan new issues", fields: "{{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}}", example: "A GitHub {{kind}} #{{number}} was opened: {{title}}\n\n{{body}}\n\nDraft a plan to fix it." },
  { id: "calendar", label: "Calendar event", name: "Brief me before meetings", fields: "{{title}} {{start}} {{end}} {{location}} {{description}} (Google also {{attendees}})", example: "Brief me for \"{{summary}}\" at {{start}}: who is coming and what to prepare." },
];

/** A clock made here waits for the plan as schedules do; the most runs an hour is said once it is saved (`newMaxPerHour`). */
const blank = (kind: TriggerKind = "schedule"): TriggerInput => ({ name: "", kind, prompt: KINDS.find((k) => k.id === kind)!.example, config: { ...blankConfig(kind), ...(kind === "schedule" && { waitForPlan: true }) }, steps: [], enabled: true });

let startWith: TriggerKind | null = null;
/** Open Automations on a new one of this kind (Settings → Connections: mail, GitHub). */
export function newAutomation(kind: TriggerKind) {
  startWith = kind;
  useApp.getState().setSettingsTab("automations");
}

/**
 * Automations (docs/TRIGGERS.md): what MultiZone does by itself, at a set time or when something happens, with steps,
 * approvals and a run history. The runs an agent sets with `schedule_run` and the goals' own clocks are here too.
 */
export function AutomationsTab() {
  const [triggers, setTriggers] = useState<Trigger[]>([]);
  const [loaded, setLoaded] = useState(false);
  const today = useToday(); // "next tomorrow 09:00" and what was spent today
  const [waiting, setWaiting] = useState<TriggerRun[]>([]);
  const [running, setRunning] = useState<TriggerRun[]>([]);
  const { draft, changed, open: setDraft, edit, look, gone, save: send } = useEditForm<TriggerInput>("automation");
  const stored = (l: Trigger[], id: string) => { const t = l.find((x) => x.id === id); return t && asInput(t); };
  const now = async (id: string) => stored(await api.listTriggers(true), id);
  useEffect(() => { look(now).catch(() => {}); }, [triggers]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (startWith) setDraft(blank(startWith)); startWith = null; }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const [askDelete, setAskDelete] = useState<Trigger | null>(null);
  const [history, setHistory] = useState<{ id: string; runs: TriggerRun[] } | null>(null);
  const [started, setStarted] = useState(""); // Run now, said to a screen reader
  const [copied, setCopied] = useState("");
  const zones = useApp((s) => s.zones);
  const projects = useApp((s) => s.projects);
  const chats = useApp((s) => s.chats);
  const settings = useApp((s) => s.appSettings);
  const nudged = useNudgeRun((s) => s.run?.id);
  const { news } = useAutomationRuns();
  const failed = (id: string) => news.find((n) => n.triggerId === id && n.what === "failed");
  const page = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let due: ReturnType<typeof setTimeout> | undefined;
    const load = () => {
      Promise.all([api.listTriggers(true), api.listScheduledRuns()]).then(([l, runs]) => { setTriggers(withLast(l, runs)); setLoaded(true); }).catch(reportError("Couldn't load automations"));
      api.listTriggerRuns({ status: "waiting", all: true }).then(setWaiting).catch(() => {});
      api.listTriggerRuns({ status: "running", all: true }).then(setRunning).catch(() => {});
      setHistory((h) => {
        if (h) api.listTriggerRuns({ triggerId: h.id, limit: 30 }).then((runs) => setHistory((cur) => (cur?.id === h.id ? { id: h.id, runs } : cur))).catch(() => {});
        return h;
      });
    };
    load();
    // One change is told both ways: read once for it.
    const soon = () => { clearTimeout(due); due = setTimeout(load, 60); };
    const un = [api.onTriggersChanged(whenSeen(soon)), api.onSchedulesChanged(whenSeen(soon))];
    return () => { clearTimeout(due); un.forEach((u) => void u.then((f) => f()).catch(() => {})); };
  }, [today]);

  // A job ends without a word from the automations, so a list that names one is read again.
  const jobs = history?.runs.some((r) => r.background?.length) ? history.id : null;
  usePoll(() => void api.listTriggerRuns({ triggerId: jobs!, limit: 30 }).then((runs) => setHistory((cur) => (cur?.id === jobs ? { id: jobs, runs } : cur))).catch(() => {}), 5000, !!jobs);

  // A notice or the home list leads here, to one of them. A form being filled in stays.
  const wanted = useWantedAutomation((s) => s.id);
  useEffect(() => {
    if (!wanted || !loaded) return;
    useWantedAutomation.setState({ id: null });
    show(wanted);
  }, [wanted, loaded]); // eslint-disable-line react-hooks/exhaustive-deps

  async function openChat(id: string | null, show?: "terminals") {
    if (!id) return;
    useApp.getState().closeSettings();
    await useApp.getState().setActiveChat(id);
    if (show) useApp.getState().focusWorkspace(show);
  }

  /** One automation as it is now, before the whole list is read again. */
  const put = (t: Trigger) => setTriggers((l) => (l.some((x) => x.id === t.id) ? l.map((x) => (x.id === t.id ? { ...t, lastFiredAt: x.lastFiredAt, lastError: t.asSchedule ? x.lastError : t.lastError } : x)) : [...l, t]));

  /** The list is away while the form is open: back to the row it was opened from, or the one just made. */
  function leave(id?: string) {
    setDraft(null);
    show(id);
  }

  function show(id?: string) {
    requestAnimationFrame(() => page.current?.querySelector(`[data-automation="${id ?? ""}"]`)?.scrollIntoView({ block: "center" }));
    focusBack(id ? `[data-automation="${id}"] [data-row-menu]` : "[data-new-automation]");
  }

  async function save() {
    if (!draft) return;
    try {
      if (await look(now)) return;
      let id = draft.id;
      await send(async (d) => { const t = await api.upsertTrigger({ ...d, maxPerHour: d.maxPerHour ?? newMaxPerHour(d.kind) }); put(t); id = t.id; });
      leave(id);
    } catch (e) {
      reportError("Couldn't save the automation")(e);
    }
  }

  async function showHistory(id: string) {
    if (history?.id === id) return setHistory(null);
    const runs = await api.listTriggerRuns({ triggerId: id, limit: 30 }).catch(() => []);
    setHistory({ id, runs });
  }

  const copyAddress = (t: Trigger) => void putClip(hookUrl(t, settings)).then(() => { setCopied(t.id); setTimeout(() => setCopied(""), 2500); }, reportError("Couldn't copy the address"));

  function turn(t: Trigger, on: boolean) {
    // Its one time has gone: the form asks for another, already switched on.
    if (on && needsNewTime(t)) return setDraft({ ...asInput(t), enabled: true, config: { ...t.config, runAt: inAnHour() } }, asInput(t));
    void api.setTriggerEnabled(t.id, on).then(put).catch(reportError("Couldn't change it"));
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
  const item = draft?.id ? triggers.find((t) => t.id === draft.id) : undefined;
  const goals = !!item && byGoals(item);
  const needs = draft && !goals ? formNeeds(draft) : null;
  const chatTitle = (id: string) => chats.find((c) => c.id === id)?.title ?? "a deleted chat";
  const chatChoices = (keep?: string) => pickableChats(chats, projects, keep).filter((c) => !c.initiatedByZoneId);

  const order = useRef<string[]>([]);
  const groups = groupRows(triggers, order.current);
  useEffect(() => { order.current = groups.flatMap(([, l]) => l.map((t) => t.id)); });

  const about = (t: Trigger) => [
    t.projectId && projects.some((p) => p.id === t.projectId) && `In ${projects.find((p) => p.id === t.projectId)!.name}`,
    describe(t),
    t.chatId && !byGoals(t) && `adds to “${chatTitle(t.chatId)}”`,
    t.watchChatId && `reports on “${chatTitle(t.watchChatId)}”`,
    t.enabled && t.nextRunAt && `next ${when(t.nextRunAt)}`,
    t.lastFiredAt && `last ran ${when(t.lastFiredAt)}`,
    t.dailyCapUsd && spentToday(t, dollars),
    t.countsTowards && `counts towards the daily limit of “${t.countsTowards.name}”: ${spentToday(t.countsTowards, dollars)}`,
  ].filter(Boolean).join(" · ");
  const problem = (t: Trigger) => (t.lastError && t.asSchedule ? lastRunProblem(t.lastError).replace(/^f/, "F") : replyWords(t.lastError || failed(t.id)?.text || ""));

  return (
    <div ref={page} className="flex flex-col gap-6">
      <p role="status" className="sr-only">{started}</p>
      <p role="status" className="sr-only">{copied && "Address copied"}</p>
      {askDelete && (
        <ConfirmDelete
          name={askDelete.name}
          detail={askDelete.goalId
            ? "These are a goal's check-ins. The goal goes on without them, so its lead won't read your answers. To stop the goal, pause or cancel it on its page."
            : "Its run history goes too, and a run under way stops. The chats its runs made stay. This can't be undone."}
          onConfirm={() => { const t = askDelete; setAskDelete(null); void api.deleteTrigger(t.id).then(() => { setTriggers((l) => l.filter((x) => x.id !== t.id)); focusBack("[data-new-automation]"); }).catch(reportError("Couldn't delete the automation")); }}
          onCancel={() => setAskDelete(null)}
        />
      )}

      <KeychainNote />
      {!draft && <PlanNudge />}

      {waiting.length > 0 && (
        <section className="rounded border border-[var(--color-accent)] p-3">
          <h3 className="mb-1 text-sm font-medium">Waiting for you</h3>
          <p className="mb-2 text-xs text-[var(--color-text-muted)]">These runs go on when you answer.</p>
          <ul className="flex flex-col gap-2">
            {waiting.map((r) => (
              <li key={r.id} className="rounded border border-[var(--color-border)] p-2">
                <div className="text-sm font-medium">{r.triggerName}</div>
                <div className="text-2xs text-[var(--color-text-muted)]">{when(r.firedAt)}{r.source && ` · ${r.source}`}</div>
                <RunAsks run={r} openChat={(id) => void openChat(id)} />
              </li>
            ))}
          </ul>
        </section>
      )}

      <section data-search="schedules|scheduled runs|daily|every day|weekly|reminder|once|webhook|folder|mail|pull request|catch up|carry on|calendar">
        <h3 className="mb-1 text-sm font-medium">Automations <HelpLink topic="automations" openHelp={(t) => useApp.getState().openHelp(t)} /></h3>
        <p className="text-xs text-[var(--color-text-muted)]">Things MultiZone does by itself while it is open{settings.closeToTray ? " (the tray counts)" : ""}: at a set time, or when something happens.</p>
        {!draft && (
          <div className="mt-3 flex flex-wrap gap-2">
            <button data-new-automation="" onClick={() => setDraft(blank())} className={BTN}><Plus size={14} /> New automation</button>
            <button onClick={replyPreset} className={BTN} title="New Gmail gets a draft reply for you to approve">Reply to emails</button>
          </div>
        )}
      </section>

      {draft && kind && (
        <EditBox key={draft.id}>
          {/* Not a Field: its label would press the first of these buttons for a click anywhere near them. */}
          <div className="mb-3">
            <div className="mb-1 text-xs font-medium">When</div>
            {/* What sets it off is picked once: a saved one only says it. The form opens with the focus here either way. */}
            {draft.id ? (
              <div ref={focusIt} tabIndex={-1} className="flex items-center text-sm outline-none"><KindIcon kind={draft.kind} on />{kind.label}</div>
            ) : <>
            <div role="radiogroup" aria-label="When" onKeyDown={radioKeys} className="flex flex-wrap gap-1.5 narrow:grid narrow:grid-cols-4">
              {KINDS.map((k, i) => (
                <button
                  key={k.id}
                  type="button"
                  role="radio"
                  aria-checked={draft.kind === k.id}
                  autoFocus={draft.kind === k.id}
                  tabIndex={rovingTab(draft.kind === k.id, i, true)}
                  title={k.label}
                  onClick={() => edit((d) => switchSource(d, blank(k.id), kind.example))}
                  className={`rounded-full border px-3 py-1 text-sm narrow:rounded narrow:px-0.5 narrow:text-xs coarse:min-h-11 ${draft.kind === k.id ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10 font-medium text-[var(--color-text)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"}`}
                >
                  {CHIP[k.id]}
                </button>
              ))}
            </div>
            <p className="mt-1.5 text-xs text-[var(--color-text-muted)]">{kind.label}</p>
            </>}
          </div>
          {(draft.kind === "gmail" || (draft.kind === "calendar" && !draft.config.icsUrl)) && <NeedsGoogle />}
          <SourceFields draft={draft} set={set} setConfig={setConfig} repeats={goals} />
          {item?.kind === "webhook" && !gone && (
            <div className="mb-2">
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">Its address</div>
              <div className="flex items-start gap-2">
                <code className="min-w-0 flex-1 break-all text-2xs">{hookUrl(item, settings)}</code>
                <button type="button" className={`${BTN} shrink-0`} onClick={() => copyAddress(item)}><Copy size={14} /> {copied === item.id ? "Copied" : "Copy"}</button>
              </div>
            </div>
          )}
          {item?.configWarnings?.map((w) => (
            <p key={w} role="alert" className="text-xs text-amber-600 dark:text-amber-400">{w}. It is ignored; saving keeps it.</p>
          ))}

          {goals ? (
            <p className="mb-2 text-xs text-[var(--color-text-muted)]">{item.goalId ? "Its goal says what happens: the lead reads the board and your answers, then goes on." : "It sends last week's numbers of your goals as a notification."} Here you set only when.</p>
          ) : (
            <>
              {(!!draft.prompt || !draft.steps?.length) && <div className="mt-4"><Field label={<span className="font-medium text-[var(--color-text)]">What it should do</span>}>
                {/* A new one starts with an example: picked whole on the way in, so typing takes its place. */}
                <textarea className={AREA} value={draft.prompt} onChange={(e) => set({ prompt: e.target.value })}
                  onFocus={(e) => { if (!draft.id && draft.prompt === kind.example) e.currentTarget.select(); }}
                  onMouseDown={(e) => { if (!draft.id && draft.prompt === kind.example && document.activeElement !== e.currentTarget) { e.preventDefault(); e.currentTarget.focus(); } }} />
              </Field></div>}
              {kind.fields && <p className="mb-2 text-2xs text-[var(--color-text-muted)]">Fields: {`${kind.fields} `}{"{{time}}"} {"{{event}}"}. The run also sees the whole event.</p>}

              <div className="grid grid-cols-2 gap-x-2 narrow:grid-cols-1">
                <Field label="Where">
                  <SettingSelect value={draft.chatId ?? ""} disabled={!mayJoinChat(draft.kind)} onChange={(chatId) => set({ chatId })}>
                    <option value="">A new chat each time</option>
                    {mayJoinChat(draft.kind) && chatChoices(draft.chatId).map((c) => <option key={c.id} value={c.id}>Add to “{c.title}”</option>)}
                  </SettingSelect>
                </Field>
                <Field label="Zone">
                  {draft.chatId ? (
                    <SettingSelect value="" disabled onChange={() => {}}><option value="">— the chat's own —</option></SettingSelect>
                  ) : (
                    <SettingSelect value={draft.zoneId ?? ""} onChange={(v) => set({ zoneId: v || null })}>
                      <option value="">— the default —</option>
                      {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
                    </SettingSelect>
                  )}
                </Field>
              </div>
            </>
          )}
          <Field label="Name">
            <input className={INPUT} value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder={kind.name} />
          </Field>

          {!goals && (
            <>
              <Part label="More steps" note={draft.steps?.length ? `${draft.steps.length} after this one` : "ask me, or hand on to another zone"} start={!!draft.steps?.length}>
                {branched(draft) ? (
                  <div className="mb-2 rounded border border-[var(--color-border)] p-2 text-xs text-[var(--color-text-muted)]">
                    Its {draft.steps!.length} steps go more than one way: change them on a board.{draft.id && <ShowOnBoard id={draft.id} />}
                  </div>
                ) : <StepsEditor steps={draft.steps ?? []} onChange={(steps) => set({ steps })} />}
                {draft.kind === "schedule" && <p className="mb-2 text-2xs text-[var(--color-text-muted)]">{"{{time}}"} is when it ran.</p>}
              </Part>
              <Part label="Project, limits and retries" note={limitsNote(draft)}>
                {!draft.chatId && (
                  <div className="grid grid-cols-2 gap-x-2 narrow:grid-cols-1">
                      <Field label="Project">
                        <SettingSelect value={draft.projectId ?? ""} onChange={(v) => set({ projectId: v || null })}>
                          <option value="">— none —</option>
                          {liveProjects(projects, draft.projectId).map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
                        </SettingSelect>
                      </Field>
                      <Field label="Report on a chat (each run sees its latest messages)">
                        <SettingSelect value={draft.watchChatId ?? ""} onChange={(watchChatId) => set({ watchChatId })}>
                          <option value="">— none —</option>
                          {chatChoices(draft.watchChatId).map((c) => <option key={c.id} value={c.id}>{c.title}</option>)}
                        </SettingSelect>
                      </Field>
                  </div>
                )}
                {/* Short names, two to a row on a phone as well: four small numbers. */}
                <div className="grid grid-cols-2 gap-x-2">
                  <Field label="Tries after a failure">
                    <NumberInput min={0} max={5} className={INPUT} value={draft.retries ?? 0} onCommit={(retries) => set({ retries })} />
                  </Field>
                  {(draft.retries ?? 0) > 0 && (
                    <Field label="Seconds between tries">
                      <NumberInput min={1} className={INPUT} value={draft.backoffSeconds ?? 30} onCommit={(backoffSeconds) => set({ backoffSeconds })} />
                    </Field>
                  )}
                  <Field label="Most to spend a day ($)">
                    <input type="number" min={0} step={0.1} className={INPUT} value={draft.dailyCapUsd ?? ""} placeholder="no limit" onChange={(e) => !e.target.validity.badInput && set({ dailyCapUsd: e.target.value === "" ? null : Number(e.target.value) })} />
                  </Field>
                  <Field label="Most runs an hour">
                    <NumberInput min={1} max={1000} className={INPUT} value={draft.maxPerHour ?? newMaxPerHour(draft.kind)} onCommit={(maxPerHour) => set({ maxPerHour })} />
                  </Field>
                </div>
                <p className="mb-2 text-2xs text-[var(--color-text-muted)]">{(draft.retries ?? 0) > 0 && "Up to 5 tries, each after twice the wait. "}At the most to spend it pauses and tells you. Only models with a known price are counted.</p>
                {draft.kind === "schedule" && (
                  <ToggleRow
                    label="Wait while the weekly plan is nearly used up"
                    description={settings.planUsagePauseAt !== null ? `It waits while weekly use is at ${settings.planUsagePauseAt}% or more (Settings → Chat → Usage limits).` : "Works once Hold runs near the limit is on, in Settings → Chat → Usage limits."}
                    checked={!!draft.config.waitForPlan}
                    onChange={(waitForPlan) => setConfig({ waitForPlan })}
                  />
                )}
                {closed && (
                  <div className="mb-2 mt-1" data-while-closed>
                    <div className="mb-1 text-xs font-medium">If MultiZone closes</div>
                    <p className="mb-1 text-2xs text-[var(--color-text-muted)]">Nothing runs while MultiZone is closed. This is what happens when it starts again.</p>
                    {draft.chatId ? <p className="text-2xs text-[var(--color-text-muted)]">A run that was cut off in a chat you use is not carried on by itself.</p> : (
                      <ToggleRow
                        label="Carry on runs that were cut off"
                        description="From the last finished step. It asks you first if a command or a change was cut off. Off: they count as failed."
                        checked={draft.carryOn ?? !draft.id}
                        onChange={(v) => set({ carryOn: v })}
                      />
                    )}
                    {"catchUp" in closed ? (
                      <>
                        <ToggleRow label="Catch up on missed runs" description={closed.catchUp} checked={catchUp > 0} onChange={(v) => set({ catchUp: v ? 5 : 0 })} />
                        {catchUp > 0 && (
                          <Field label="Most to catch up on (1 to 50)">
                            <NumberInput min={1} max={50} className={INPUT} value={catchUp} onCommit={(n) => set({ catchUp: n })} />
                          </Field>
                        )}
                      </>
                    ) : (
                      <p className="mt-1 text-2xs text-[var(--color-text-muted)]">{closed.note}</p>
                    )}
                  </div>
                )}
              </Part>
            </>
          )}
          {item?.createdByChatId && chats.some((c) => c.id === item.createdByChatId) && (
            <p className="mb-2 text-xs text-[var(--color-text-muted)]">Set up in <button type="button" className="text-[var(--color-accent)] hover:underline" onClick={() => void openChat(item.createdByChatId!)}>{chatTitle(item.createdByChatId)}</button></p>
          )}
          <ToggleRow label="On" checked={draft.enabled ?? true} onChange={(v) => set({ enabled: v })} />
          <ChangedNote show={changed && !gone} />
          <GoneNote show={gone} also={newAlso(draft.kind)} />
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <button onClick={save} disabled={!!needs} className={`rounded px-3 py-1.5 text-sm font-medium coarse:min-h-11 ${PRIMARY_ACTION}`}>{gone ? "Save as new" : "Save"}</button>
            <button onClick={() => leave(draft.id)} className={BTN}>Cancel</button>
            {needs && <span role="status" className="text-xs text-[var(--color-text-muted)]">{needs}</span>}
          </div>
        </EditBox>
      )}

      {loaded && triggers.length === 0 && !draft && (
        <EmptyState icon={<Zap size={16} />} title="No automations yet" className="rounded-lg border border-dashed border-[var(--color-border)]">
          Start one with New automation, or let a zone set it up: you approve it first.
        </EmptyState>
      )}
      {!draft && groups.map(([title, list]) => (
        <section key={title}>
          <h4 className="mb-1.5 text-xs font-medium text-[var(--color-text-muted)]">{title}</h4>
          <ul aria-label={title} className="divide-y divide-[var(--color-border)] rounded-lg border border-[var(--color-border)]">
            {list.map((t) => {
              const name = t.name || "Untitled", bad = problem(t);
              return (
                <li
                  key={t.id}
                  data-automation={t.id}
                  ref={t.id === nudged ? (el) => el?.scrollIntoView({ block: "nearest" }) : undefined}
                  className={`px-2.5 py-2 ${t.id === nudged ? "rounded-[inherit] ring-1 ring-inset ring-[var(--color-accent)]" : ""}`}
                >
                  {/* On a phone the name and controls share the top line, and what follows has the row's whole width under them. */}
                  <div className="flex items-center narrow:grid narrow:grid-cols-[auto_minmax(0,1fr)_auto]">
                    <KindIcon kind={t.kind} on={t.enabled} />
                    <div className="min-w-0 flex-1 text-2xs text-[var(--color-text-muted)] [overflow-wrap:anywhere] narrow:contents narrow:[&>*]:col-span-2 narrow:[&>*]:col-start-2 narrow:[&>:first-child]:col-span-1">
                      <div className="flex flex-wrap items-baseline gap-x-2">
                        <button className="line-clamp-2 min-w-0 text-left text-sm font-medium text-[var(--color-text)] hover:text-[var(--color-accent-ink)]" title={t.prompt || name} onClick={() => setDraft(asInput(t))}>{name}</button>
                        <AutoState waiting={waiting.some((r) => r.triggerId === t.id)} running={running.filter((r) => r.triggerId === t.id)} />
                      </div>
                      <div className={t.dailyCapUsd || t.countsTowards || whoseTime(t) ? undefined : "narrow:line-clamp-2"} title={(t.dailyCapUsd && t.unpriced) || t.countsTowards?.unpriced ? NO_PRICE : t.kind === "folder" ? t.config.path : undefined}>{about(t)}</div>
                      {copied === t.id && <div className="text-[var(--color-text)]">Address copied</div>}
                      {t.kind === "webhook" && !settings.apiEnabled && <div className="text-amber-600 dark:text-amber-400">Its address works once the API is on (Settings → API)</div>}
                      {t.missing && <div className="text-amber-600 dark:text-amber-400">Not finished: {t.missing}</div>}
                      {bad && <div className="text-[var(--color-danger-ink)]" title={t.lastError ?? undefined}>{bad}</div>}
                      {t.notice && <div className="text-amber-600 dark:text-amber-400">{t.notice}</div>}
                    </div>
                    <div className="ml-2 flex shrink-0 items-center gap-1 coarse:gap-0 narrow:col-start-3 narrow:row-start-1">
                      <button title="Run now" aria-label={`Run now: ${name}`} onClick={(e) => e.detail < 2 && api.fireTrigger(t.id).then(() => { setStarted(`Started ${name}`); if (history?.id !== t.id) void showHistory(t.id); }).catch(reportError("Couldn't start the run"))} className={ICON}><Play size={14} /></button>
                      <RowMenu
                        name={name}
                        board={byGoals(t) ? undefined : t.id}
                        items={[
                          ["Edit", <Pencil size={14} />, () => setDraft(asInput(t))],
                          ...(t.kind === "webhook" ? [["Copy its address", <Copy size={14} />, () => copyAddress(t)] as MenuItem] : []),
                          [history?.id === t.id ? "Hide run history" : "Run history", <History size={14} />, () => void showHistory(t.id)],
                          ["Delete", <Trash2 size={14} />, () => setAskDelete(t)],
                        ]}
                      />
                      <Toggle checked={t.enabled} label={`${name}: on`} onChange={(on) => turn(t, on)} />
                    </div>
                  </div>
                  {history?.id === t.id && (
                    <ul className="mt-2 flex flex-col gap-1 border-t border-[var(--color-border)] pt-2">
                      {history.runs.length === 0 && <li className="text-xs text-[var(--color-text-muted)]">It hasn't run yet.</li>}
                      {history.runs.map((r) => {
                        // One plain step says only what the run's own line says: its chat's link goes there instead.
                        const st = r.steps[0], one = r.steps.length === 1 && !st.carried && !st.condition && (st.attempts?.length ?? 0) < 2 && st.status === r.status;
                        const chat = one ? st.chatId : r.status === "running" ? r.chatId : null;
                        const shut = r.status === "running" && isShut(r), rests = shut || isResting(r); // a shut one can't be stopped in its chat
                        return (
                        <li key={r.id} className="flex flex-col gap-0.5 text-xs">
                          <div className="flex items-start gap-2 narrow:flex-wrap">
                            <span className={`w-16 shrink-0 ${r.status === "failed" ? "text-[var(--color-danger-ink)]" : r.status === "waiting" || rests ? "text-amber-500" : "text-[var(--color-text-muted)]"}`}>{rests ? "Waiting" : STATUS(r.status)}</span>
                            <div className="min-w-0 flex-1 narrow:basis-[calc(100%-4.5rem)]">
                              <span className="text-[var(--color-text-muted)]">{when(r.firedAt)}</span> · {r.locked ? <span className="text-[var(--color-text-muted)]">{r.unlock ?? "Unlock its chat to see this"}</span> : r.source}
                              {runCost(r) && <span className="text-[var(--color-text-muted)]" title={r.unpriced ? COST_UNKNOWN : undefined}> · {runCost(r)}</span>}
                              {r.background?.map((b) => (
                                <button key={b.chatId} className="block text-left text-[var(--color-accent)] hover:underline coarse:min-h-11" title="Opens the run's chat, where its terminal is" onClick={() => void openChat(b.chatId, "terminals")}>
                                  {b.count} background {b.count === 1 ? "job" : "jobs"} still running
                                </button>
                              ))}
                              {r.queuedFor && <span className="block text-amber-500">{r.queuedFor}</span>}
                              {r.error && (isReply(r.error)
                                ? <ErrorNote error={r.error} said className={`block break-words ${r.status === "skipped" ? "text-[var(--color-text-muted)]" : "text-[var(--color-danger-ink)]"}`} />
                                : <span className={`block break-words ${r.status === "skipped" ? "text-[var(--color-text-muted)]" : "text-[var(--color-danger-ink)]"}`}>{replyWords(r.error)}</span>)}
                            </div>
                            {/* On a phone, under the text, which needs the width. */}
                            <div className="flex shrink-0 gap-2 empty:hidden narrow:w-full narrow:gap-4 narrow:pl-[4.5rem]">
                            {!r.locked && (r.status === "failed" || r.status === "skipped") && r.event.leftOut === undefined && (
                              <button className="shrink-0 text-[var(--color-accent)] hover:underline coarse:min-h-11" title={r.status === "failed" ? "Goes on from the step that failed" : "Starts it now"} onClick={(e) => e.detail < 2 && api.retryTriggerRun(r.id).catch(reportError("Couldn't start the run"))}>
                                {r.status === "failed" ? "Try again" : "Run it"}
                              </button>
                            )}
                            {shut && <button className="shrink-0 text-[var(--color-accent)] hover:underline coarse:min-h-11" title="Ends this run" onClick={(e) => e.detail < 2 && api.stopTriggerRun(r.id).catch(reportError("Couldn't stop the run"))}>Stop</button>}
                            {chat && <button className="shrink-0 text-[var(--color-accent)] hover:underline coarse:min-h-11" onClick={() => openChat(chat)}>Open chat</button>}
                            </div>
                          </div>
                          {!one && <ul className="ml-[4.5rem] flex flex-col gap-0.5">
                            {r.steps.map((st, i) => st.status !== "later" && st.status !== "none" && ( // not come to, or not there
                              <li key={i} className="flex items-start gap-2" data-step-status={st.status}>
                                <span className="shrink-0 text-[var(--color-text-muted)]">{triggers.find((x) => x.id === r.triggerId)?.steps.find((x) => x.id && x.id === st.id)?.name || `Step ${i + 1}`}</span>
                                <span className={`shrink-0 ${st.status === "failed" ? "text-[var(--color-danger-ink)]" : st.status === "skipped" || st.status === "cut_off" || st.waits ? "text-amber-500" : ""}`}>{st.status === "off" ? "Not this way" : st.waits ? "Waiting" : STATUS(st.status)}</span>
                                <span className="min-w-0 flex-1 text-[var(--color-text-muted)]">
                                  {st.carried ? <span className="block">carried on after MultiZone closed{st.carried > 1 ? ` (${st.carried} times)` : ""}</span> : null}
                                  {st.status === "cut_off" && <span className="block">waiting for you, above</span>}
                                  {st.condition && <span>{conditionText(st.condition)} → {st.condition.result ? "yes" : "no"}</span>}
                                  {(st.attempts?.length ?? 0) > 1 || st.status === "retrying" ? <span>{st.condition ? " · " : ""}{st.attempts?.length} {st.attempts?.length === 1 ? "try" : "tries"}{st.status === "retrying" && st.retryAt ? `, next ${when(st.retryAt)}` : ""}</span> : null}
                                  {runCost(st) ? <span title={st.unpriced ? COST_UNKNOWN : undefined}>{st.condition || (st.attempts?.length ?? 0) > 1 ? " · " : ""}{runCost(st)}</span> : null}
                                </span>
                                {st.chatId && <button className="shrink-0 text-[var(--color-accent)] hover:underline" onClick={() => openChat(st.chatId ?? null)}>Open chat</button>}
                              </li>
                            ))}
                          </ul>}
                        </li>
                        );
                      })}
                    </ul>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      ))}
    </div>
  );
}

/** A run's or a step's state as a word: "cut_off" is "Cut off". */
const STATUS = (s: string) => (s.charAt(0).toUpperCase() + s.slice(1)).replace("_", " ");

/** What the folded limits hold that isn't as a new one has it. */
const limitsNote = (d: TriggerInput) => [
  !d.chatId && d.projectId && "in a project",
  !d.chatId && d.watchChatId && "reports on a chat",
  d.dailyCapUsd != null && `$${d.dailyCapUsd} a day`,
  !!d.retries && `tries ${d.retries + 1} times`,
].filter(Boolean).join(", ") || "as they come";

const KIND_ICON = { schedule: CalendarClock, folder: FileDown, webhook: Webhook, imap: Mail, gmail: Mail, github: Github, calendar: CalendarDays };
function KindIcon({ kind, on }: { kind: TriggerKind; on: boolean }) {
  const I = KIND_ICON[kind];
  return <span aria-hidden className={`mr-2.5 flex size-8 shrink-0 items-center justify-center rounded-md ${on ? "bg-[var(--color-accent)]/10 text-[var(--color-accent-ink)]" : "bg-[var(--color-panel-hover)] text-[var(--color-text-muted)]"}`}><I size={14} /></span>;
}

const focusIt = (e: HTMLElement | null) => e?.focus();

/** A part of the form most automations leave as it is: closed, it says how it stands. */
function Part({ label, note, start = false, children }: { label: string; note: string; start?: boolean; children: React.ReactNode }) {
  const [open, setOpen] = useState(start);
  return (
    <details open={open} onToggle={(e) => { if (e.target === e.currentTarget) setOpen(e.currentTarget.open); }} className="mb-2 rounded border border-[var(--color-border)] narrow:mb-0 narrow:rounded-none narrow:border-x-0 narrow:border-b-0">
      <summary className="flex cursor-pointer list-none items-center gap-1.5 rounded px-2.5 narrow:px-0 py-2 text-sm hover:bg-[var(--color-panel-hover)] coarse:py-3 [&::-webkit-details-marker]:hidden">
        <ChevronRight size={13} aria-hidden className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "rotate-90" : ""}`} />
        <span className="shrink-0">{label}</span>
        {!open && <span className="ml-auto truncate pl-2 text-xs text-[var(--color-text-muted)]">{note}</span>}
      </summary>
      <div className="px-2.5 pb-1 pt-1 narrow:px-0">{children}</div>
    </details>
  );
}

/** Google, where it is needed: only a Gmail or Google Calendar automation asks for it. It is set up in Connections. */
function NeedsGoogle() {
  const [status, setStatus] = useState<GoogleStatus | null>(null);
  useEffect(() => void api.googleStatus().then(setStatus).catch(() => {}), []);
  if (!status || status.connected) return null;
  return (
    <div className="mb-2 flex flex-wrap items-center gap-2 rounded bg-[var(--color-panel-hover)] px-2.5 py-2 text-xs">
      <span className="min-w-0 flex-1">{status.needsReconnect ? "Google ended the sign-in." : "Google isn't connected yet."} What you typed here stays.</span>
      <button type="button" className={BTN} onClick={() => openConnections("google")}>{status.needsReconnect ? "Reconnect Google" : "Connect Google"}</button>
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
        <div key={i} className="mb-2 rounded border border-[var(--color-border)] p-2 narrow:rounded-none narrow:border-x-0 narrow:border-b-0 narrow:px-0" data-step={i + 2}>
          <div className="mb-1 flex items-center gap-2 text-xs">
            <span className="font-medium">Step {i + 2}</span>
            <span className="text-[var(--color-text-muted)]">{s.name ? `${s.name}: ` : ""}{s.type === "approval" ? "Ask me before carrying on" : "Run a zone"}</span>
            <button className={`${ICON} ml-auto coarse:-my-2`} title="Remove this step" aria-label={`Remove step ${i + 2}`} onClick={() => onChange(steps.filter((_, j) => j !== i))}><Trash2 size={13} /></button>
          </div>
          {s.type === "split" ? null : s.type === "approval" ? (
            <textarea className={AREA} value={s.message ?? ""} onChange={(e) => patch(i, { message: e.target.value })} placeholder="What to show you" />
          ) : (
            <>
              <SettingSelect value={s.zoneId ?? ""} onChange={(v) => patch(i, { zoneId: v || null })}>
                <option value="">— the same zone —</option>
                {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
              </SettingSelect>
              <textarea className={`${AREA} mt-1`} value={s.prompt} onChange={(e) => patch(i, { prompt: e.target.value })} placeholder="Its prompt" />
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

/** It waits, and a chat of it is locked: until that is opened, or behind other runs. */
const isShut = (r: TriggerRun) => !!r.locked && !!r.queuedFor;

/** What a run of it is doing, in a word beside its name; whether it is on, its switch says, and what went wrong has a line of its own. */
function AutoState({ waiting, running }: { waiting: boolean; running: TriggerRun[] }) {
  const [dot, word] = waiting || running.some((r) => isResting(r) && !isShut(r)) ? ["bg-amber-500", "Waiting for you"] : running.length && running.every(isShut) ? ["bg-amber-500", "Waiting for a locked chat"] : running.length ? ["bg-[var(--color-accent)] animate-pulse motion-reduce:animate-none", "Running"] : [];
  return word && <span className="flex shrink-0 items-center gap-1.5"><span aria-hidden className={`size-1.5 rounded-full ${dot}`} />{word}</span>;
}

type MenuItem = [string, React.ReactNode, () => void];
const MENU_ROW = "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)] coarse:py-2.5";
const MENU = "rounded-lg bg-[var(--color-panel)] py-1 shadow-lg ring-1 ring-[var(--color-border)]";

/** What a row can do beside Run now and its switch; `board` is the automation it can show on a board. */
function RowMenu({ name, items, board }: { name: string; items: MenuItem[]; board?: string }) {
  const [open, setOpen] = useState<"menu" | "boards" | null>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const [edit, ...rest] = items;
  const row = ([label, icon, act]: MenuItem) => (
    <button key={label} type="button" role="menuitem" className={MENU_ROW} onClick={() => { setOpen(null); act(); }}>{icon}{label}</button>
  );
  return (
    <>
      <button ref={btn} data-row-menu="" title="More" aria-label={`More: ${name}`} aria-haspopup="menu" aria-expanded={!!open} onClick={() => setOpen((v) => (v ? null : "menu"))} className={ICON}><MoreHorizontal size={14} /></button>
      <Popover key={open} open={!!open} onClose={() => setOpen(null)} anchorRef={btn} align="end" className={`${open === "boards" ? "min-w-[13.75rem]" : "min-w-[11rem]"} ${MENU}`}>
        {open === "boards" ? <Boards id={board!} done={() => setOpen(null)} /> : (
          <div role="menu" aria-label={name}>
            {row(edit)}
            {board && <button type="button" role="menuitem" aria-haspopup="menu" className={MENU_ROW} onClick={() => setOpen("boards")}><LayoutDashboard size={14} />Show on a board</button>}
            {rest.map(row)}
          </div>
        )}
      </Popover>
    </>
  );
}

/** "Show on a board": the automation as a frame of its nodes on a board (The Grid, step 8), then that board opened. The
 * board and this list are two views of the one automation: a change on either is the same change. */
function Boards({ id, done }: { id: string; done: () => void }) {
  const boards = useApp((s) => s.boards);
  const show = (board: string) => {
    done();
    void api.addBoardAuto(id, board).then((r) => { void useApp.getState().loadBoards(); useApp.getState().updateTabLayout((l) => openTab(l, boardTab(r.board.id))); if (useApp.getState().settingsOpen) useApp.getState().closeSettings(); }, reportError("Couldn't put the automation on a board"));
  };
  return (
    <div role="menu" aria-label="Show on a board">
      <p className="px-3 pb-1 pt-1.5 text-2xs text-[var(--color-text-muted)]">Its steps as cards that light up while it runs</p>
      {boards.filter((b) => !b.joined).slice(0, 10).map((b) => (
        <button key={b.id} type="button" role="menuitem" className={MENU_ROW} onClick={() => show(b.id)}><span className="truncate">{b.title || "Untitled board"}</span></button>
      ))}
      <button type="button" role="menuitem" className={`${MENU_ROW} font-medium text-[var(--color-accent-ink)]`} onClick={() => show("new")}>A new board</button>
    </div>
  );
}

function ShowOnBoard({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button ref={btn} type="button" title="Show on a board" aria-label="Show on a board" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((v) => !v)} className={ICON}><LayoutDashboard size={14} /></button>
      <Popover open={open} onClose={() => setOpen(false)} anchorRef={btn} align="end" className={`min-w-[13.75rem] ${MENU}`}><Boards id={id} done={() => setOpen(false)} /></Popover>
    </>
  );
}

import { Ordered } from "@/components/Message/visuals/WholeText";
import { isolated } from "@/lib/scripts";
import { useCallback, useEffect, useRef, useState } from "react";
import { open as pickDialog } from "@tauri-apps/plugin-dialog";
import { BookmarkPlus, Check, Ellipsis, Flag, GitMerge, LayoutDashboard, Lock, MessageSquare, Pause, PenLine, Play, RefreshCw, Square, Trash2, TriangleAlert } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import { useApp } from "@/store/app";
import { whenSeen } from "@/lib/appActivity";
import * as api from "@/lib/tauri";
import { onComputer } from "@/lib/remote/transport";
import { phoneStandalone } from "@/lib/remote/phone";
import { plainError } from "@/lib/errors";
import { isModEnter } from "@/lib/keyboard";
import { IS_MAC } from "@/lib/shortcuts";
import { reportError } from "@/lib/reportError";
import { isNotFound } from "@/lib/goneIsDone";
import { ErrorNote } from "@/components/common/ErrorNote";
import { boardTab, goalOf, goalTab, openTab, closeTab } from "@/lib/tabLayout";
import { openGoals } from "./openGoals";
import { useToday } from "@/lib/today";
import { useGoalDraft } from "./goalDraft";
import { SaveAsTemplate, TemplateList, plainName, TemplateToggle, useTemplatesAsked } from "./GoalTemplates";
import { capWarning, cardOpen, readyWord, stuckLine, waitWord, finishedItems, fillBlanks, startNeeds, cardsByDay, estimateText, totalNote, goalStatus, ownModel, goalSpent, limitMisses, NO_PRICE, type PlanEstimate, type GoalCard, type GoalChanges, type GoalDetail, type GoalItem, type GoalKind, type GoalSummary, type GoalTemplate, cancelDetail, deleteDetail } from "@/lib/goals";
import { isStale } from "@/lib/boardLive";
import { Markdown } from "@/components/Renderers/Markdown";
import { OptionCards } from "@/components/Settings/controls";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";

const BTN = "inline-flex items-center gap-1.5 rounded-md border border-[var(--color-border)] px-2.5 py-1 text-xs coarse:min-h-11 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";
const BTN_MAIN = "inline-flex items-center gap-1.5 rounded-md border border-transparent bg-[var(--color-accent-fill)] px-2.5 py-1 text-xs font-medium text-[var(--color-on-accent)] coarse:min-h-11 hover:opacity-90";
const MENU = "min-w-[13.75rem] rounded-lg bg-[var(--color-panel)] py-1 shadow-lg ring-1 ring-[var(--color-border)]";
const ROW = "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)] coarse:py-2.5";
import { GoalWeek } from "./GoalWeek";
const INPUT = "w-full rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm text-[var(--color-text)] coarse:min-h-11 focus:border-[var(--color-accent)] focus:outline-none";
const money = (n: number) => `$${n.toFixed(2)}`;

/** A goal tab: `goal:all` lists goals and starts one; `goal:<id>` is one goal's plan and review page. */
export function GoalTab({ tab }: { tab: string }) {
  const id = goalOf(tab);
  return (
    <div className="mz-fade-end flex min-h-0 flex-1 flex-col overflow-y-auto [--mz-fade:var(--color-bg)]">
      <div className="mx-auto w-full max-w-[var(--mz-page,48rem)] px-4 py-4">{id && id !== "all" ? <GoalView id={id} /> : <GoalsHome />}</div>
    </div>
  );
}

/** Re-read whenever the backend says a goal changed. */
function useGoalsChanged(reload: () => void, id?: string) {
  useEffect(() => {
    reload();
    const again = whenSeen(reload), off = api.onGoalsChanged((e) => { if (!id || !e.id || e.id === id) again(); });
    return () => { void off.then((f) => f()); };
  }, [reload, id]);
}

function GoalsHome() {
  const [goals, setGoals] = useState<GoalSummary[] | null>(null);
  const [error, setError] = useState<unknown>(null);
  const reload = useCallback(() => { api.listGoals().then((l) => { setGoals(l); setError(null); }, setError); }, []);
  useGoalsChanged(reload);
  // Asked for by name, the form is above the list: below many goals it was far down the page. A standalone phone only
  // reviews: goals are planned and run on the computer.
  const first = useGoalDraft((s) => s.first);
  const form = !phoneStandalone() && <NewGoal />;
  return (
    <div className="space-y-6">
      <div className="mz-goals-head">
        <h1 className="flex items-center gap-2 text-lg font-semibold"><Flag size={18} style={{ color: "var(--color-accent)" }} /> Goals</h1>
        <p className="mt-1 text-sm text-[var(--color-text-muted)]">
          Hand over work that takes days. A lead plans it, workers do it, and you comment on the cards as they go.
        </p>
      </div>
      {!goals && <ErrorNote error={error} context="Couldn't load your goals" onRetry={reload} />}
      {first && form}
      {goals && goals.length > 0 && <GoalWeek />}
      {goals && goals.length > 0 && (
        <ul className="space-y-2" aria-label="Goals">
          {goals.map((g) => (
            <li key={g.id}>
              <button type="button" onClick={() => openGoals(g.id)}
                className="flex w-full flex-wrap items-center gap-x-3 gap-y-1.5 rounded-lg border border-[var(--color-border)] px-3 py-2 text-left hover:border-[var(--color-accent)]">
                <span className="min-w-0 flex-[1_1_15rem]">
                  <span className="block truncate text-sm font-medium">{g.title}</span>
                  <span className="block text-xs text-[var(--color-text-muted)]">
                    {!(goalStatus(g).startsWith("Waiting") && stuckLine(g)?.startsWith("Waiting")) && `${goalStatus(g)} · `}{g.itemsMerged}/{g.itemsTotal} {g.kind === "general" ? "done" : "merged"} · <span title={limitMisses(g) ? NO_PRICE : undefined}>{goalSpent(g, money)}{limitMisses(g)}</span>
                  </span>
                  {stuckLine(g) && <span className="mt-0.5 line-clamp-2 text-xs text-[var(--color-text)]">{stuckLine(g)}</span>}
                </span>
                {g.openCards > 0 && <span className={`shrink-0 rounded-full px-2 py-0.5 text-xs ${g.openQuestions ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "border border-[var(--color-border)] text-[var(--color-text-muted)]"}`}>{waitWord(g.openCards, g.openQuestions)}</span>}
              </button>
            </li>
          ))}
        </ul>
      )}
      {!first && form}
    </div>
  );
}

/** The form is taller than the page: why it didn't start must not land below the edge. */
const intoView = (el: HTMLElement | null) => el?.scrollIntoView({ block: "nearest" });

function NewGoal() {
  const zones = useApp((s) => s.zones);
  const { kind, finishLine, description, folder, testCommand, cap, checkin, leadZone, workerZone, workers, copyFolder, template, blanks, projectId, first } = useGoalDraft();
  const set = useGoalDraft.setState;
  const project = useApp((s) => s.projects.find((p) => p.id === projectId));
  const maxWorkers = useApp((s) => s.appSettings?.goalMaxWorkers ?? 3);
  const [recent, setRecent] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const words = useRef<HTMLTextAreaElement>(null);
  const blanksBox = useRef<HTMLDivElement>(null);
  // A frame later: the dialog it was asked from hands the focus back as it closes.
  useEffect(() => {
    if (!first) return;
    const show = () => { words.current?.focus({ preventScroll: true }); words.current?.closest("section")?.scrollIntoView({ block: "start" }); };
    show(); // at once, so that what is typed straight after is not lost
    const frame = requestAnimationFrame(show);
    return () => cancelAnimationFrame(frame);
  }, [first]);
  useEffect(() => { api.recentFolders(4).then(setRecent, () => setRecent([])); }, []);
  // From a template: the list, the one picked, and its blanks as the user fills them.
  const [listOpen, setListOpen] = useState(false);
  useTemplatesAsked(() => setListOpen(true));
  const pick = (t: GoalTemplate) => {
    setListOpen(false);
    // The list goes with what was pressed: on to the first blank, or the words. By touch that would bring up the keyboard.
    if (!matchMedia("(pointer: coarse)").matches) requestAnimationFrame(() => (blanksBox.current?.querySelector("input") ?? words.current)?.focus());
    set({
      template: t, blanks: {}, kind: t.kind, description: t.description, finishLine: t.finishLine ?? "", testCommand: t.testCommand ?? "",
      ...(t.kind === "code" ? { folder: t.folder ?? "" } : { copyFolder: t.folder ?? "" }),
      cap: t.capUsd != null ? String(t.capUsd) : "10", checkin: t.checkinMinutes ?? 60, workers: t.maxWorkers ?? 1,
      leadZone: t.leadZoneId ?? "", workerZone: t.workerZoneId ?? "",
    });
  };
  // As they will be used: a template's own number, and a zone that may be gone since it was saved.
  const most = kind === "code" ? 2 : maxWorkers, atOnce = Math.min(workers, most);
  const here = (id: string) => (zones.some((z) => z.id === id) ? id : "");
  const blanksLeft = template ? template.blanks.filter((b) => !blanks[b]?.trim()) : [];

  const choose = async () => {
    try {
      const p = await pickDialog({ directory: true, multiple: false });
      if (typeof p === "string") set({ folder: p });
    } catch { /* no dialog here (a phone or a browser): the field takes a typed path */ }
  };
  const pickCopy = async () => {
    try {
      const p = await pickDialog({ directory: true, multiple: false });
      if (typeof p === "string") set({ copyFolder: p });
    } catch { /* no dialog here: the field takes a typed path */ }
  };
  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      const capUsd = cap.trim() ? Number(cap) : undefined;
      const code = kind === "code";
      const g = await api.createGoal({
        templateId: template?.id, params: template ? blanks : undefined,
        kind, description: template ? fillBlanks(description, blanks) : description, folder: code ? folder : copyFolder.trim(), testCommand: (code && testCommand) || undefined, capUsd, checkinMinutes: checkin,
        projectId: project?.id, leadZoneId: here(leadZone) || undefined, workerZoneId: here(workerZone) || undefined, maxWorkers: atOnce,
        finishLine: (!code && (template ? fillBlanks(finishLine, blanks) : finishLine).trim()) || undefined,
      });
      set({ description: "", finishLine: "", template: null, projectId: null }); // the form is for the next one: a second press never starts this one twice
      openGoals(g.id);
    } catch (e) {
      setError(plainError(e));
    } finally {
      setBusy(false);
    }
  };
  const capBad = cap.trim() !== "" && !(Number(cap) > 0);
  const code = kind === "code";
  const needs = startNeeds({ kind, description, folder, blanksLeft, capBad });
  // The plan isn't written yet, so the words are asked as one task: what a task like it has cost before.
  const [guess, setGuess] = useState<PlanEstimate | null>(null);
  useEffect(() => {
    if (!description.trim()) { setGuess(null); return; }
    const t = setTimeout(() => { api.estimateGoal({ kind, items: [{ title: description.trim() }], maxWorkers: atOnce, capUsd: capBad || !cap.trim() ? undefined : Number(cap) }).then(setGuess, () => setGuess(null)); }, 600);
    return () => clearTimeout(t);
  }, [description, kind, atOnce, cap, capBad]);
  const guessText = estimateText(guess?.items[0]);
  const guessCap = capWarning(guess?.total, cap.trim() && !capBad ? Number(cap) : null);
  return (
    <section aria-labelledby="new-goal" className="space-y-3 rounded-lg border border-[var(--color-border)] p-3"
      onKeyDown={(e) => { if (isModEnter(e)) { e.preventDefault(); e.currentTarget.querySelector<HTMLButtonElement>("[data-start]")?.click(); } }}>
      <h2 id="new-goal" className="text-sm font-semibold">New goal</h2>
      <div className="space-y-2">
        <TemplateToggle open={listOpen} onClick={() => setListOpen((v) => !v)} />
        {listOpen && <TemplateList onPick={pick} />}
        {template && !listOpen && <p className="text-xs text-[var(--color-text-muted)]" data-testid="goal-template-chosen">From the template “{plainName(template.name)}”. Change anything below before you start.</p>}
      </div>
      {template && template.blanks.length > 0 && (
        <div ref={blanksBox} className="grid gap-3 rounded-lg bg-[var(--color-panel)] p-3 sm:grid-cols-2" role="group" aria-label="Blanks to fill in">
          {template.blanks.map((b) => (
            <label key={b} className="block text-xs font-medium text-[var(--color-text)]">{b.charAt(0).toUpperCase() + b.slice(1)}
              <input className={`${INPUT} mt-1 font-normal`} value={blanks[b] ?? ""} onChange={(e) => set({ blanks: { ...blanks, [b]: e.target.value } })} placeholder={`Fill in the ${b}`} />
            </label>
          ))}
        </div>
      )}
      <div aria-label="Kind of goal" role="group"><OptionCards value={kind} onChange={(k) => set({ kind: k })} options={[["code", "Code"], ["general", "Research, writing or planning"]]} /></div>
      {project && (
        <p className="flex items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
          Its chats are filed in the project “{project.name}”.
          <button type="button" className="underline hover:text-[var(--color-text)] coarse:py-2" onClick={() => set({ projectId: null })}>Leave it out</button>
        </p>
      )}
      <label className="block text-xs text-[var(--color-text-muted)]">{code ? "What should be true when it's done?" : "What's the goal?"}
        <textarea ref={words} className={`${INPUT} mt-1 min-h-[5.625rem]`} value={description} onChange={(e) => set({ description: e.target.value })}
          placeholder={code ? "Give the phone app every settings page the computer has" : "Find the best mirrorless camera under $1500 for travel"} />
      </label>
      {!code && (
        <label className="block text-xs text-[var(--color-text-muted)]">Finish line (empty: the goal above)
          <input className={`${INPUT} mt-1`} value={finishLine} onChange={(e) => set({ finishLine: e.target.value })}
            placeholder="A shortlist of 3 with prices, weight and one pick, each with sources" />
        </label>
      )}
      {!code && (
        <label className="block text-xs text-[var(--color-text-muted)]">Folder to work on (optional)
          <span className="mt-1 flex gap-1.5">
            <input aria-label="Folder to work on (optional)" className={INPUT} value={copyFolder} onChange={(e) => set({ copyFolder: e.target.value })} placeholder="Empty: results go on a board only" />
            {onComputer() && <button type="button" className={BTN} onClick={() => void pickCopy()}>Choose…</button>}
          </span>
          <span className="mt-1 block text-2xs">The workers get a copy. Your folder changes only when you review and apply.</span>
        </label>
      )}
      {code && <>
      <label className="block text-xs text-[var(--color-text-muted)]">Git folder
        <span className="mt-1 flex gap-1.5">
          <input aria-label="Git folder" className={INPUT} value={folder} onChange={(e) => set({ folder: e.target.value })} placeholder={IS_MAC ? "/Users/you/code/project" : "C:\\Users\\you\\code\\project"} />
          {onComputer() && <button type="button" className={BTN} onClick={() => void choose()}>Choose…</button>}
        </span>
      </label>
      {recent.length > 0 && (
        <div className="flex flex-wrap gap-1 text-2xs text-[var(--color-text-muted)]">
          {recent.map((f) => (
            <button key={f} type="button" className="rounded-full border border-[var(--color-border)] px-2.5 py-0.5 hover:text-[var(--color-text)] coarse:min-h-11 coarse:px-3" onClick={() => set({ folder: f })}>
              {isolated(f.split(/[\\/]/).pop() ?? f, true)}
            </button>
          ))}
        </div>
      )}
      </>}
      <div className="grid items-end gap-3 sm:grid-cols-2">
        {code && (
          <label className="block text-xs text-[var(--color-text-muted)]">Tests to pass before merging
            <input className={`${INPUT} mt-1`} value={testCommand} onChange={(e) => set({ testCommand: e.target.value })} placeholder="npm test" />
          </label>
        )}
        <label className="block text-xs text-[var(--color-text-muted)]">Stop spending at, $ (empty: no limit)
          <input className={`${INPUT} mt-1`} inputMode="decimal" value={cap} onChange={(e) => set({ cap: e.target.value })} aria-invalid={capBad} />
        </label>
        <label className="block text-xs text-[var(--color-text-muted)]">Lead zone
          <select className={`${INPUT} mt-1`} value={here(leadZone)} onChange={(e) => set({ leadZone: e.target.value })}>
            <option value="">Chosen for you</option>
            {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
          </select>
        </label>
        <label className="block text-xs text-[var(--color-text-muted)]">Worker zone
          <select className={`${INPUT} mt-1`} value={here(workerZone)} onChange={(e) => set({ workerZone: e.target.value })}>
            <option value="">Same as the lead</option>
            {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
          </select>
        </label>
        <label className="block text-xs text-[var(--color-text-muted)]">Check in every
          <select className={`${INPUT} mt-1`} value={checkin} onChange={(e) => set({ checkin: Number(e.target.value) })}>
            {[[30, "30 minutes"], [60, "hour"], [120, "2 hours"], [240, "4 hours"], [1440, "day"]].concat([30, 60, 120, 240, 1440].includes(checkin) ? [] : [[checkin, `${checkin} minutes`]]).map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </label>
        <label className="block text-xs text-[var(--color-text-muted)]">Workers at a time
          <select className={`${INPUT} mt-1`} value={atOnce} onChange={(e) => set({ workers: Number(e.target.value) })}>
            {Array.from({ length: most }, (_, i) => <option key={i + 1} value={i + 1}>{i + 1}</option>)}
          </select>
        </label>
      </div>
      {(guessText || guessCap) && (
        <div className="space-y-1 rounded-lg bg-[var(--color-panel)] px-3 py-2 text-xs">
          {guessText && <p className="text-[var(--color-text-muted)]" data-testid="goal-guess">A task like this: {guessText.replace(/^About /, "about ")}.</p>}
          {guessCap && <p role="status" className="flex items-start gap-1.5 text-[var(--color-warning,#b7791f)]" data-testid="goal-cap-warning"><TriangleAlert size={13} className="mt-0.5 shrink-0" />{guessCap}</p>}
        </div>
      )}
      {error && <p ref={intoView} role="alert" className="text-xs text-[var(--color-danger-ink,#c33)]">{error}</p>}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <button type="button" data-start className={`${BTN} border-transparent bg-[var(--color-accent-fill)] text-[var(--color-on-accent)] hover:text-[var(--color-on-accent)] hover:brightness-110 disabled:opacity-40`} disabled={busy || !!needs} onClick={() => void start()}>
          <Play size={13} /> {busy ? "Starting…" : "Start goal"}
        </button>
        <span role="status" className="text-2xs text-[var(--color-text-muted)]">{needs && `${needs} `}{(!needs || !description.trim()) && (code
          ? "Runs by itself, never pushes, and ends with a branch for you to merge."
          : "Runs by itself with the worker zone's tools; results go on a board.")}</span>
      </div>
    </section>
  );
}

/** A folder-copy goal's changes: what the workers changed in their copy, to read before Apply writes them into the folder. */
function ChangesPanel({ goal, stamp, onApplied }: { goal: GoalDetail; stamp: string; onApplied: () => void }) {
  const { id, folder } = goal;
  const [c, setC] = useState<GoalChanges | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const [moved, setMoved] = useState(false); // the last press applied nothing: the copy had changed since it was read
  const load = useCallback(() => api.goalChanges(id).then(setC), [id]);
  const have = useRef("");
  // One that fails leaves what is being read, and is tried again the next time the goal is read.
  useEffect(() => { if (have.current !== stamp) void load().then(() => { have.current = stamp; }, () => {}); }, [load, stamp, goal]);
  if (!c) return null;
  const apply = () => {
    setBusy(true);
    setMoved(false);
    void api.applyGoalChanges(id, c.tree)
      .then((r) => { setDone(`Applied ${r.applied.length} ${r.applied.length === 1 ? "file" : "files"} to ${folder}.`); onApplied(); }, (e) => (isStale(e) ? load().then(() => setMoved(true), reportError("Nothing was applied: the workers changed the copy, and the changes couldn't be read again")) : reportError("Couldn't apply")(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section aria-labelledby="goal-changes" className="rounded-lg border border-[var(--color-border)] p-3">
      <h2 id="goal-changes" className="text-sm font-semibold">Changes in the copy</h2>
      <p className="mt-1 break-words text-xs text-[var(--color-text-muted)]">
        The workers use a copy. <code>{folder}</code> changes only when you apply.
      </p>
      {c.files.length === 0 ? (
        <p className="mt-2 text-sm text-[var(--color-text-muted)]">{done ?? "Nothing changed yet."}</p>
      ) : (
        <>
          <p className="mt-2 text-sm" data-testid="changes-stat">{c.files.length} file{c.files.length === 1 ? "" : "s"} · +{c.added} −{c.removed}</p>
          <ul className="mt-1 space-y-0.5 text-xs" aria-label="Changed files">{c.files.map((f) => <li key={f} className="break-all"><code>{f}</code></li>)}</ul>
          <details className="mt-2">
            <summary className="cursor-pointer text-xs text-[var(--color-text-muted)]">Read the changes</summary>
            <pre className="mt-1 max-h-72 overflow-auto rounded bg-[var(--color-panel)] p-2 text-2xs">{c.patch}</pre>
          </details>
          {moved && <p role="status" className="mt-3 text-xs">Nothing was applied: the workers changed the copy while you were reading. These are the changes as they are now. Look at them, then apply.</p>}
          <button type="button" className={`${BTN} mt-3`} disabled={busy} onClick={apply}><Check size={13} /> {busy ? "Applying…" : "Apply to my folder"}</button>
        </>
      )}
    </section>
  );
}

/** A finished code goal's branch, merged into the one it started from in one press (and a confirmation). */
function MergeButton({ goal, onDone }: { goal: GoalDetail; onDone: () => void }) {
  const [plan, setPlan] = useState<api.GoalMerge | null>(null);
  const [busy, setBusy] = useState<"look" | "merge" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [ask, askDialog] = useConfirmDelete();
  const load = useCallback(() => api.goalMergePreview(goal.id).then(setPlan, () => setPlan(null)), [goal.id]);
  useEffect(() => { void load(); }, [load, goal]); // each time the goal is read: after a lost connection too, when nothing in it changed
  if (!plan || plan.merged) return null;
  const merge = async () => {
    setError(null);
    setBusy("look");
    const now = await api.goalMergePreview(goal.id).catch(() => plan);
    setBusy(null);
    if (now.merged) return setPlan(now); // by hand, or from another device
    const files = `${now.files} changed file${now.files === 1 ? "" : "s"}`;
    if (!(await ask({ name: now.into, action: "Merge into", button: "Merge", detail: `Merges ${now.from} into ${now.into} in ${goal.folder}: ${files}. Nothing is pushed.` }))) return;
    setBusy("merge");
    await api.mergeGoal(goal.id).then(() => { onDone(); return load(); }, (e) => setError(plainError(e)));
    setBusy(null);
  };
  return (
    <>
      <button type="button" className={`${BTN_MAIN} max-w-full`} disabled={!!busy} onClick={() => void merge()}>
        <GitMerge size={13} className="shrink-0" /> <span className="truncate">{busy === "merge" ? "Merging…" : `Merge into ${plan.into}`}</span>
      </button>
      {askDialog}
      {error && <p role="alert" className="order-last w-full break-words text-xs text-[var(--color-danger-ink,#c33)]">{error}</p>}
    </>
  );
}

const ITEM_BADGE: Record<GoalItem["status"], string> = {
  pending: "Waiting", working: "Working", merged: "Merged", done: "Done", failed: "Couldn't finish", skipped: "Skipped",
};

function GoalView({ id }: { id: string }) {
  const [goal, setGoal] = useState<GoalDetail | null>(null);
  const [missing, setMissing] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [asking, setAsking] = useState(false);
  const [deleting, setDeleting] = useState(false); // it waits for the workers to stop
  const [lost, setLost] = useState<number | null>(null);
  const [ask, askDialog] = useConfirmDelete();
  const [raise, setRaise] = useState<string | null>(null); // the new cap being typed, when a capped goal is resumed
  const [retrying, setRetrying] = useState<string | null>(null); // the item waiting for that cap, when Try again meets the limit
  useToday(); // the cards' "Today" and "Yesterday"
  const [askedAfter, setAskedAfter] = useState<string | null>(null); // the lead's last report when "Check in now" was pressed
  const [allGood, setAllGood] = useState<string[]>([]); // what "Looks good to all" just marked, for Undo
  const [menu, setMenu] = useState<"more" | "board" | null>(null);
  const [templating, setTemplating] = useState(false);
  const [showDone, setShowDone] = useState(false);
  const [models, setModels] = useState(false); // every item's model shown, to change one
  const moreBtn = useRef<HTMLButtonElement>(null);
  // "Show on a board": the goal in detail on a board (its lead and each sub-agent a card), then that board opened.
  const showOn = (board: string | null) => {
    setMenu(null);
    void api.addBoardGoal(id, board).then((r) => { void useApp.getState().loadBoards(); useApp.getState().updateTabLayout((l) => openTab(l, boardTab(r.board.id))); }, reportError("Couldn't put the goal on a board"));
  };
  const reload = useCallback(() => { api.getGoal(id).then((g) => { setGoal(g); setMissing(false); }, (e) => (isNotFound(e) ? setMissing(true) : setError(e))); }, [id]);
  useGoalsChanged(reload, id);
  // The tab strip's name for this tab (the store's tab-title map).
  useEffect(() => {
    if (goal) useApp.setState((s) => (s.studyTabTitles[goalTab(id)] === goal.title ? {} : { studyTabTitles: { ...s.studyTabTitles, [goalTab(id)]: goal.title } }));
  }, [goal, id]);
  if (missing || (!goal && error)) return (
    <div className="flex flex-col items-center gap-2 py-24 text-center text-sm text-[var(--color-text-muted)]">
      {missing ? <span>This goal was deleted.</span> : <ErrorNote error={error} context="Couldn't open the goal" className="text-[var(--color-danger-ink)]" onRetry={reload} />}
      <button type="button" className="text-xs underline hover:text-[var(--color-text)] coarse:min-h-11" onClick={() => openGoals()}>All goals</button>
    </div>
  );
  if (!goal) return null;
  if (goal.locked) return (
    <div className="flex flex-col items-center gap-3 py-24 text-center text-sm">
      <Lock size={28} className="text-[var(--color-text-muted)]" />
      <h1 className="font-medium">This goal is locked with its chat</h1>
      <p className="text-xs text-[var(--color-text-muted)]">{goalStatus({ ...goal, locked: false })}. {goal.status === "planning" || goal.status === "running" ? "It goes on when you unlock the chat." : "Unlock the chat to see it."}</p>
      {goal.leadChatId && <button type="button" className={BTN_MAIN} onClick={() => void useApp.getState().setActiveChat(goal.leadChatId!, "tab")}>Open its chat</button>}
      <button type="button" className="text-xs underline hover:text-[var(--color-text)] coarse:min-h-11" onClick={() => openGoals()}>All goals</button>
    </div>
  );
  // Counted as it is asked: what the workers changed or made is what deleting would take.
  const askDelete = () => void (goal.kind === "general" ? api.goalChanges(id).then((c) => c.files.length, () => null) : Promise.resolve(null)).then((n) => { setLost(n); setAsking(true); });
  const act = (fn: () => Promise<unknown>, what: string) => () => void fn().then(reload, reportError(what));
  const remove = (withBoard: boolean) => { const board = withBoard ? goal.boardId : null; setAsking(false); setDeleting(true); void api.deleteGoal(id, !!board).then(() => { useApp.getState().updateTabLayout((l) => closeTab(board ? closeTab(l, boardTab(board)) : l, goalTab(id))); openGoals(); }, reportError("Couldn't delete")).finally(() => setDeleting(false)); };
  const ended = goal.status === "done" || goal.status === "cancelled";
  const live = goal.status === "planning" || goal.status === "running", stopped = goal.status === "paused" || goal.status === "capped";
  const openChat = (chatId: string) => void useApp.getState().setActiveChat(chatId, "tab");
  const questions = goal.cards.filter((c) => c.kind === "question" && cardOpen(c));
  // The plan of a long goal is mostly finished items: they fold away, so what is left and the review are near.
  const finished = goal.items.filter((i) => i.status === "merged" || i.status === "done"), fold = finished.length > 5;
  const latest = ended ? undefined : goal.cards.find((c) => c.kind === "checkin"); // newest first
  const planned = goal.items.filter((i) => i.status !== "skipped").length;
  const results = goal.cards.filter((c) => c.kind === "item" && cardOpen(c));
  const answerAll = (ids: string[], a: { ticked?: boolean; waiting?: boolean }) => Promise.all(ids.map((c) => api.answerGoalCard(c, a))).then(reload, reportError("Couldn't save your answer"));
  const markAll = () => { const ids = results.map((c) => c.id); void answerAll(ids, { ticked: true }).then(() => setAllGood(ids)); };
  const undoAll = () => { const ids = allGood; setAllGood([]); void answerAll(ids, { waiting: true }); };
  const atLimit = goal.capUsd != null && goal.spentUsd >= goal.capUsd * 0.95; // goals.rs STOP_AT
  const tryAgain = (itemId: string) => () => {
    if (atLimit) { setRetrying(itemId); setRaise(String(Math.ceil((goal.capUsd ?? 0) * 2))); } else act(() => api.retryGoalItem(id, itemId), "Couldn't try it again")();
  };
  const workerZone = goal.workerZoneId ?? goal.leadZoneId ?? useApp.getState().chats.find((c) => c.id === goal.leadChatId)?.zoneId;
  const zoneModel = useApp.getState().zones.find((z) => z.id === workerZone)?.model;
  const review = phoneStandalone(); // away from the computer: progress and cards only, no controls
  return (
    <div className="space-y-5">
      <header className="space-y-2">
        <button type="button" className="-ml-1 rounded px-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11" onClick={() => openGoals()}>← All goals</button>
        <h1 className="flex items-center gap-2 text-lg font-semibold"><Flag size={18} style={{ color: "var(--color-accent)" }} /> {goal.title}</h1>
        <p className="text-xs text-[var(--color-text-muted)]">
          <span className="font-medium text-[var(--color-text)]">{goalStatus(goal)}</span>
          {planned > 0 && <>{" · "}{finishedItems(goal)} of {planned} {goal.kind === "general" ? "done" : "merged"}</>}
          {!review && <>{" · "}<span title={limitMisses(goal) ? NO_PRICE : undefined}>{goalSpent(goal, money)}{goal.capUsd == null && " (no limit)"}{limitMisses(goal)}</span></>}
          {goal.kind === "general" ? <>{" · "}done when: {goal.finishLine || goal.description}</> : <>{" · "}branch <code><Ordered text={goal.goalBranch} /></code></>}
          {goal.testCommand && <> · must pass <code>{goal.testCommand}</code></>}
        </p>
        {goal.note && <Markdown source={goal.note} className="text-sm" />}
        {!review && <div className="flex flex-wrap gap-1.5">
          {live && <button type="button" className={BTN} onClick={act(() => api.checkInGoal(id).then(() => setAskedAfter(latest?.id ?? "")), "Couldn't check in")}><RefreshCw size={13} /> Check in now</button>}
          {live && <button type="button" className={BTN} onClick={act(() => api.pauseGoal(id), "Couldn't pause")}><Pause size={13} /> Pause</button>}
          {stopped && (
            <button type="button" className={BTN_MAIN} onClick={() => (goal.status === "capped" ? setRaise(String(Math.ceil((goal.capUsd ?? 0) * 2))) : act(() => api.resumeGoal(id), "Couldn't resume")())}><Play size={13} /> Resume</button>
          )}
          {goal.status === "done" && goal.kind !== "general" && <MergeButton goal={goal} onDone={reload} />}
          {goal.boardId && <button type="button" className={BTN} onClick={() => useApp.getState().updateTabLayout((l) => openTab(l, boardTab(goal.boardId!)))}><PenLine size={13} /> Results</button>}
          {goal.leadChatId && <button type="button" className={BTN} onClick={() => openChat(goal.leadChatId!)}><MessageSquare size={13} /> Lead's chat</button>}
          <button ref={moreBtn} type="button" className={BTN} aria-label={deleting ? undefined : "More"} title="More" aria-haspopup="menu" aria-expanded={menu !== null} disabled={deleting} aria-busy={deleting} onClick={() => setMenu("more")}>{deleting ? "Deleting…" : <Ellipsis size={16} />}</button>
          <Popover open={menu === "more"} onClose={() => setMenu(null)} anchorRef={moreBtn} align="start" className={MENU}>
            <div role="menu" aria-label="More">
              <button type="button" role="menuitem" className={ROW} onClick={() => setMenu("board")}><LayoutDashboard size={13} /> Show on a board…</button>
              <button type="button" role="menuitem" className={ROW} onClick={() => { setMenu(null); setTemplating(true); }}><BookmarkPlus size={13} /> Save as template…</button>
              {(live || stopped) && <button type="button" role="menuitem" className={ROW} onClick={() => { setMenu(null); void ask({ name: goal.title, action: "Cancel", detail: cancelDetail(goal) }).then((ok) => ok && act(() => api.cancelGoal(id), "Couldn't cancel")()); }}><Square size={13} /> Cancel the goal…</button>}
              {!live && goal.status !== "paused" && <button type="button" role="menuitem" className={`${ROW} text-[var(--color-danger-ink,#c33)]`} onClick={() => { setMenu(null); askDelete(); }}><Trash2 size={13} /> Delete…</button>}
            </div>
          </Popover>
          <Popover open={menu === "board"} onClose={() => setMenu(null)} anchorRef={moreBtn} align="start" className={MENU}>
            <div role="menu" aria-label="Show on a board">
              <p className="px-3 pb-1 pt-1.5 text-2xs text-[var(--color-text-muted)]">Its sub-agents as cards, lit while they work</p>
              {[...(goal.boardId ? [{ id: goal.boardId, title: "Its results board" }] : []), ...useApp.getState().boards.filter((b) => !b.joined && b.id !== goal.boardId).slice(0, 10)].map((b) => (
                <button key={b.id} type="button" role="menuitem" className="block w-full truncate px-3 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)] coarse:py-2.5" onClick={() => showOn(b.id)}>{b.title || "Untitled board"}</button>
              ))}
              <button type="button" role="menuitem" className="block w-full px-3 py-1.5 text-left text-sm font-medium text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] coarse:py-2.5" onClick={() => showOn("new")}>A new board</button>
            </div>
          </Popover>
          <SaveAsTemplate goalId={id} title={goal.title} hasFolder={!!goal.folder} open={templating} setOpen={setTemplating} />
        </div>}
        {live && askedAfter === (latest?.id ?? "") && <p role="status" className="text-xs text-[var(--color-text-muted)]">Asked the lead to check in. Its report appears here when it answers.</p>}
      </header>
      {askDialog}
      {raise !== null && (
        <Modal onClose={() => { setRaise(null); setRetrying(null); }} header={<ModalTitle>Raise the limit</ModalTitle>} size="dialog" className="w-[23.75rem]">
          <form className="p-4" onSubmit={(e) => { e.preventDefault(); const n = Number(raise); if (!(n > (goal.capUsd ?? 0))) return; setRaise(null); setRetrying(null); act(() => (retrying ? api.retryGoalItem(id, retrying, n) : api.resumeGoal(id, n)), retrying ? "Couldn't try it again" : "Couldn't resume")(); }}>
            {retrying && <p className="mb-3 text-xs">The goal's spending limit is in the way: {money(goal.spentUsd)} spent of {money(goal.capUsd ?? 0)}. Raise it to try again.</p>}
            <label className="mb-4 flex flex-col gap-1 text-xs text-[var(--color-text-muted)]">New limit in $ (more than {money(goal.capUsd ?? 0)})
              <input autoFocus type="number" min="0" step="any" value={raise} onChange={(e) => setRaise(e.target.value)} aria-label="New limit in dollars" className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm text-[var(--color-text)] outline-none focus:border-[var(--color-accent)]" />
            </label>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={() => { setRaise(null); setRetrying(null); }} className="rounded px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]">Cancel</button>
              <button type="submit" disabled={!(Number(raise) > (goal.capUsd ?? 0))} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] disabled:opacity-50">{retrying ? "Try again" : "Resume"}</button>
            </div>
          </form>
        </Modal>
      )}
      {asking && (
        <Modal onClose={() => setAsking(false)} header={<ModalTitle>Delete “{goal.title}”?</ModalTitle>} size="dialog" className="w-[23.75rem]">
          <div className="p-4">
            <p className="mb-4 text-xs text-[var(--color-text-muted)]">{deleteDetail(goal, lost)}</p>
            <div className="flex flex-col gap-2">
              <button type="button" autoFocus onClick={() => remove(false)} className="flex flex-col items-start rounded border border-[var(--color-border)] px-3 py-2 text-left transition hover:border-[var(--color-accent)]"><span className="text-sm">Delete the goal</span>{goal.boardId && <span className="text-xs text-[var(--color-text-muted)]">Keep its results board</span>}</button>
              {goal.boardId && <button type="button" onClick={() => remove(true)} className="flex flex-col items-start rounded border border-[var(--color-danger)]/50 px-3 py-2 text-left text-[var(--color-danger-ink)] transition hover:bg-[var(--color-danger)]/10"><span className="text-sm">Delete the goal and its board</span><span className="text-xs opacity-80">Permanently removes the results board</span></button>}
            </div>
            <div className="mt-3 flex justify-end"><button type="button" onClick={() => setAsking(false)} className="rounded px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]">Cancel</button></div>
          </div>
        </Modal>
      )}

      {!review && goal.folderCopy && <ChangesPanel goal={goal} stamp={`${goal.updatedAt}:${goal.cards.length}:${goal.items.map((i) => i.status[0]).join("")}`} onApplied={reload} />}

      {questions.length > 0 && (
        <section aria-labelledby="goal-questions" className="space-y-2">
          <h2 id="goal-questions" className="text-sm font-semibold">{readyWord(questions)}</h2>
          {questions.map((c) => <CardView key={c.id} card={c} ended={ended} onSaved={reload} dated
            onRetry={!review && goal.status !== "cancelled" && goal.items.some((i) => i.id === c.itemId && i.status === "failed") ? tryAgain(c.itemId!) : undefined} />)}
        </section>
      )}

      {latest?.body && (
        <section aria-labelledby="goal-latest" className="rounded-lg bg-[var(--color-panel)] px-3 py-2">
          <h2 id="goal-latest" className="text-xs text-[var(--color-text-muted)]">From the lead, {new Date(latest.createdAt).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" })}</h2>
          <Markdown source={latest.body} className="mt-0.5 text-sm" />
        </section>
      )}

      <div className="space-y-2">
        <GoalWeek goal={id} />
        {!review && ((goal.estimate && estimateText(goal.estimate)) || capWarning(goal.estimate, goal.capUsd)) && (
          <div className="space-y-1 rounded-lg bg-[var(--color-panel)] px-3 py-2 text-xs">
            {goal.estimate && estimateText(goal.estimate) && <p className="text-[var(--color-text-muted)]" data-testid="goal-estimate">Still to do: {estimateText(goal.estimate)!.replace(/^About /, "likely ")}{totalNote(goal.estimate)}</p>}
            {capWarning(goal.estimate, goal.capUsd) && <p role="status" className="flex items-start gap-1.5 text-[var(--color-warning,#b7791f)]" data-testid="goal-cap-warning"><TriangleAlert size={13} className="mt-0.5 shrink-0" />{capWarning(goal.estimate, goal.capUsd)}</p>}
          </div>
        )}
      </div>

      <section aria-labelledby="goal-plan">
        <div className="mb-2 flex items-baseline gap-2">
          <h2 id="goal-plan" className="text-sm font-semibold">Plan</h2>
          {!review && goal.items.length > 0 && <button type="button" className="mz-hit ml-auto text-2xs text-[var(--color-text-muted)] underline hover:text-[var(--color-text)]" aria-pressed={models} onClick={() => setModels((v) => !v)}>{models ? "Hide models" : "Choose models"}</button>}
        </div>
        {goal.items.length === 0 ? (
          <p className="text-sm text-[var(--color-text-muted)]">{goal.status === "planning" ? "No plan yet." : "No items."}</p>
        ) : (
          <ol className="space-y-1.5">
            {fold && (
              <li><button type="button" className={BTN} aria-expanded={showDone} onClick={() => setShowDone((v) => !v)}><Check size={13} /> {showDone ? "Hide" : "Show"} the {finished.length} finished items</button></li>
            )}
            {goal.items.filter((i) => !fold || showDone || !finished.includes(i)).map((it) => (
              <li key={it.id} className="rounded-md border border-[var(--color-border)] px-3 py-2">
                <div className="flex items-start gap-2">
                  <span className="mt-0.5 w-5 shrink-0 text-xs text-[var(--color-text-muted)]">{it.position}.</span>
                  <span className="min-w-0 flex-1 text-sm">{it.title}</span>
                  <span className={`shrink-0 rounded-full px-2 py-0.5 text-2xs ${it.status === "merged" || it.status === "done" ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : it.status === "failed" ? "bg-[var(--color-danger,#c33)] text-white" : "border border-[var(--color-border)] text-[var(--color-text-muted)]"}`}>
                    {it.status === "pending" && ended ? (it.chatId ? "Not finished" : "Not started") : ITEM_BADGE[it.status]}
                  </span>
                </div>
                {it.status === "pending" && !review && (models || ownModel(goal, it, zoneModel)) && (
                  <label className="mt-1 flex items-center gap-2 pl-7 text-2xs text-[var(--color-text-muted)]">Model
                    <input key={`${it.id}:${it.model ?? ""}`} className={`${INPUT} max-w-[16rem] !py-0.5 text-xs`} defaultValue={it.model ?? ""} placeholder="the worker zone's"
                      aria-label={`Model for item ${it.position}`}
                      onBlur={(e) => {
                        const v = e.target.value.trim();
                        if (v === (it.model ?? "")) return;
                        const next = goal.items.filter((x) => x.status === "pending").map((x) => ({ title: x.title, detail: x.detail ?? undefined, model: x.id === it.id ? v : x.model ?? "" }));
                        void api.setGoalItems(id, next).then(reload, reportError("Couldn't set the model"));
                      }} />
                  </label>
                )}
                {it.status !== "pending" && !review && (models || ownModel(goal, it, zoneModel)) && (
                  <div className="mt-1 pl-7 text-2xs text-[var(--color-text-muted)]">Model <span className="text-[var(--color-text)]" data-testid={`item-model-${it.position}`}>{it.modelUsed || it.model || goal.workerModel || "the worker zone's"}</span></div>
                )}
                {!review && estimateText(it.estimate) && <div className="mt-1 pl-7 text-2xs text-[var(--color-text-muted)]" data-testid={`item-estimate-${it.position}`}>{estimateText(it.estimate)}</div>}
                {it.status === "working" && <div className="mt-1 pl-7 text-2xs text-[var(--color-text-muted)]">Since {new Date(it.updatedAt).toLocaleString(undefined, { ...(Date.now() - it.updatedAt > 43_200_000 && { weekday: "short" }), hour: "2-digit", minute: "2-digit" })}{it.attempts > 1 && `, try ${it.attempts}`}</div>}
                {(it.note || it.chatId || it.status === "failed") && (
                  <div className="mt-1 flex flex-wrap items-center gap-2 pl-7 text-2xs text-[var(--color-text-muted)]">
                    {it.note && <span className="min-w-0 break-words">{it.note}</span>}
                    {it.chatId && !review && <button type="button" className="mz-hit underline hover:text-[var(--color-text)]" onClick={() => openChat(it.chatId!)}>Worker's chat</button>}
                    {it.status === "failed" && !review && goal.status !== "cancelled" && <button type="button" className={BTN} onClick={tryAgain(it.id)}><RefreshCw size={13} /> Try again</button>}
                  </div>
                )}
              </li>
            ))}
          </ol>
        )}
      </section>

      <section aria-labelledby="goal-review">
        <h2 id="goal-review" className="mb-2 text-sm font-semibold">Review {results.length > 0 && <span className="font-normal text-[var(--color-text-muted)]">· {results.length} to look over</span>}</h2>
        {results.length >= 2 && <button type="button" className={`${BTN} mb-3`} onClick={markAll}><Check size={13} /> Looks good to all</button>}
        {allGood.length > 0 && results.length === 0 && (
          <p role="status" className="mb-3 flex items-center gap-2 text-xs text-[var(--color-text-muted)]">Marked {allGood.length} cards as looking good. <button type="button" className={BTN} onClick={undoAll}>Undo</button></p>
        )}
        {goal.cards.every((c) => questions.includes(c)) && <p className="text-sm text-[var(--color-text-muted)]">Cards appear here as items finish and the lead checks in.</p>}
        {cardsByDay(goal.cards.filter((c) => !questions.includes(c))).map((g) => (
          <div key={g.label} className="mb-4">
            <h3 className="mb-1.5 text-xs font-medium text-[var(--color-text-muted)]">{g.label}</h3>
            <div className="space-y-2">{g.cards.map((c) => <CardView key={c.id} card={c} ended={ended} onSaved={reload} />)}</div>
          </div>
        ))}
      </section>
    </div>
  );
}

/** Comments being typed, by card. */
const unsent = new Map<string, string>();

/** One review card of a goal's: on the goal's page, and beside its frame on a board (The Grid, step 5). */
export function CardView({ card, ended, onSaved, dated, onRetry }: { card: GoalCard; ended?: boolean; onSaved: () => void; /** Not under a day's heading. */ dated?: boolean; onRetry?: () => void }) {
  // Kept while unsent: a look at the worker's chat takes this page down.
  const [typed, setTyped] = useState(unsent.get(card.id));
  const comment = typed ?? card.comment ?? "";
  const setComment = (v: string | undefined) => { setTyped(v); if (v === undefined) unsent.delete(card.id); else unsent.set(card.id, v); };
  useEffect(() => { if (typed?.trim() === (card.comment ?? "")) setComment(undefined); }, [card.comment]); // sent: it is kept without the space or line typed after it
  const answer = (a: { rating?: number; ticked?: boolean; comment?: string }) => void api.answerGoalCard(card.id, a).then(onSaved, reportError("Couldn't save your answer"));
  // A question nobody answered that is closed (retried, or the goal over) is no longer asked.
  const closed = card.kind === "question" && !card.comment && (card.answeredAt != null || !!ended);
  const answerable = card.kind !== "note" && !closed;
  return (
    <article className={`rounded-lg border p-3 ${cardOpen(card) ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`}>
      <div className="flex items-baseline gap-2">
        <h4 className="min-w-0 flex-1 text-sm font-medium">{card.title}</h4>
        <time className="shrink-0 text-2xs text-[var(--color-text-muted)]">{new Date(card.createdAt).toLocaleString([], { ...(dated && { weekday: "short" }), hour: "2-digit", minute: "2-digit" })}</time>
      </div>
      {card.body && <Markdown source={card.body} className="mt-1 text-sm" />}
      {card.question && !closed && <p className="mt-2 text-sm font-medium">Your call: {card.question}</p>}
      {answerable && (
        <div className="mt-2 space-y-2">
          {/* A question wants words; there is nothing in it to rate. */}
          {card.kind !== "question" && <div className="flex flex-wrap items-center gap-x-2 gap-y-1.5">
            {/* all ten on one line (two of five under a finger), however narrow the card: they share its width */}
            <div className="grid min-w-0 max-w-[19rem] flex-[1_1_16rem] grid-cols-10 gap-1 coarse:max-w-[20rem] coarse:grid-cols-5" role="group" aria-label="Rating, 1 to 10">
            {Array.from({ length: 10 }, (_, i) => i + 1).map((n) => (
              <button key={n} type="button" aria-pressed={card.rating === n} onClick={() => answer({ rating: n })}
                className={`h-7 rounded-md border text-xs coarse:h-11 ${card.rating === n ? "border-[var(--color-accent)] bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)]"}`}>{n}</button>
            ))}
            </div>
            <button type="button" aria-pressed={card.ticked} onClick={() => answer({ ticked: !card.ticked })}
              className={`${BTN} ${card.ticked ? "border-[var(--color-accent)] text-[var(--color-accent)]" : ""}`}><Check size={13} /> Looks good</button>
          </div>}
          <div className="flex flex-wrap gap-1.5">
            <textarea className={`${INPUT} min-h-[2.25rem] flex-[1_1_12rem]`} rows={1} value={comment} onChange={(e) => setComment(e.target.value)} placeholder={card.kind === "question" ? "Your answer for the lead" : "A comment for the lead"} aria-label="Comment"
              onKeyDown={(e) => { if (isModEnter(e)) { e.preventDefault(); if (comment !== (card.comment ?? "")) answer({ comment }); } }} />
            <button type="button" className={BTN} disabled={comment === (card.comment ?? "")} onClick={() => answer({ comment })}>Send</button>
          </div>
          {/* Its own line, in words: beside Send it read as a second way to answer. */}
          {onRetry && <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-2xs text-[var(--color-text-muted)]">Or, without answering, start the item again: <button type="button" className={`${BTN} whitespace-nowrap`} onClick={onRetry}><RefreshCw size={13} /> Try again</button></p>}
          {card.answeredAt && (card.comment || card.rating || card.ticked) && <p className="text-2xs text-[var(--color-text-muted)]">{card.fedBackAt ? "The lead has read this." : ended ? "Kept here. The goal has ended, so the lead won't read it." : "The lead reads this at the next check-in."}</p>}
        </div>
      )}
    </article>
  );
}

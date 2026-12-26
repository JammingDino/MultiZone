import { useEffect, useRef, useState } from "react";
import { open as pickDialog } from "@tauri-apps/plugin-dialog";
import { ArrowRight, AudioLines, CircleCheck, CircleDollarSign, Flag, Folder, LayoutGrid, Loader2, MessageSquare, PenLine, SlidersHorizontal, SplitSquareHorizontal, Telescope, Users, X } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { capWarning } from "@/lib/goals";
import { onComputer } from "@/lib/remote/transport";
import { phoneStandalone } from "@/lib/remote/phone";
import { plainError } from "@/lib/errors";
import { usePersistentChoice } from "@/lib/uiState";
import { phoneNow } from "@/lib/mobileLayout";
import { Popover } from "@/components/common/Popover";
import { JOIN } from "@/components/Chat/ShareChat";
import { openGoals } from "@/components/Goals/openGoals";
import { draftGoal } from "@/components/Goals/goalDraft";
import { getZoneIcon } from "@/lib/zoneIcons";
import type { Project } from "@/lib/types";
import { openTheGrid } from "@/components/Sidebar/BoardList";
import { reportError } from "@/lib/reportError";
import { CHROME_OUTLINED, PRIMARY_ACTION } from "@/lib/chrome";

export const STARTS = ["chat", "side", "research", "goal", "board", "meeting"] as const;
export type Start = (typeof STARTS)[number];

const TABS: { id: Start; label: string; Icon: typeof Flag; hint: string }[] = [
  { id: "chat", label: "Chat", Icon: MessageSquare, hint: "Start a chat" },
  { id: "side", label: "Side by side", Icon: SplitSquareHorizontal, hint: "Ask two models the same thing and read both answers" },
  { id: "research", label: "Research", Icon: Telescope, hint: "Search the web on a budget and answer with sources (/research)" },
  { id: "goal", label: "Goal", Icon: Flag, hint: "Hand over work that takes days: it plans, works, and asks you when it must" },
  { id: "board", label: "Board", Icon: PenLine, hint: "Draw, sketch flowcharts, mark up PDFs" },
  { id: "meeting", label: "Meeting", Icon: AudioLines, hint: "Record a meeting: transcript with speakers, a write-up with decisions and to-dos" },
];

/** What the box starts. Research is the store's armed research (the palette and the chat's box share it); the rest is the `ui` row's `home.start`, so the API can pick it. */
export function useStart(): [Start, (s: Start) => void] {
  const [stored, setStored] = usePersistentChoice<Start>("home.start", "chat", STARTS);
  const armed = useApp((s) => s.researchArmed);
  const setArmed = useApp((s) => s.setResearchArmed);
  const start: Start = armed || stored === "research" ? "research" : stored;
  // Research is held as the armed flag, so sending it (which disarms) leaves Chat picked.
  const set = (s: Start) => {
    setArmed(s === "research");
    setStored(s === "research" ? "chat" : s);
  };
  // Leaving the home screen on a phone lets go of Research: it was still on in the next chat's box, out of sight.
  useEffect(() => () => { if (phoneNow()) useApp.getState().setResearchArmed(false); }, []);
  return [start, set];
}

/** The starts, on top of the box like tabs. Arrow keys move along them. */
export function StartTabs({ value, onChange }: { value: Start; onChange: (s: Start) => void }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const shown = TABS.filter((t) => t.id !== "goal" || !phoneStandalone());
  // Picked from "Try one of these", its tab may be past the strip's edge.
  useEffect(() => { refs.current.find((b) => b?.ariaSelected === "true")?.scrollIntoView({ block: "nearest", inline: "nearest" }); }, [value]);
  return (
    <div role="tablist" aria-label="Start" data-ring-in="" className="-mx-2 -mt-2 mb-1.5 flex items-stretch gap-0.5 overflow-x-auto border-b border-[var(--color-border)] px-1.5 [scrollbar-width:none]">
      {shown.map((t, i) => {
        const on = t.id === value;
        return (
          <button key={t.id} ref={(el) => { refs.current[i] = el; }} type="button" role="tab" aria-selected={on} tabIndex={on ? 0 : -1} title={t.hint}
            onClick={() => onChange(t.id)}
            onKeyDown={(e) => {
              if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
              e.preventDefault();
              const j = (i + (e.key === "ArrowRight" ? 1 : shown.length - 1)) % shown.length;
              onChange(shown[j].id);
              refs.current[j]?.focus();
            }}
            className={`relative flex shrink-0 items-center gap-1.5 px-2.5 pb-2 pt-2.5 text-[0.8125rem] outline-none transition-colors focus-visible:text-[var(--color-text)] coarse:min-h-11 narrow:px-1.5 narrow:text-xs @max-[28rem]:px-1.5 @max-[28rem]:text-xs ${
              on ? "font-medium text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
            }`}>
            {/* On a phone or in a narrow pane they fit one row by their words alone. */}
            <t.Icon size={14} className={`narrow:hidden @max-[36rem]:hidden ${on ? "text-[var(--color-accent)]" : ""}`} />
            {t.label}
            <span aria-hidden className={`absolute inset-x-2 -bottom-px h-0.5 rounded-full transition-opacity ${on ? "bg-[var(--color-accent)] opacity-100" : "opacity-0"}`} />
          </button>
        );
      })}
    </div>
  );
}

const CHIP = `flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs coarse:py-2 ${CHROME_OUTLINED}`;
const FIELD = "w-full rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm text-[var(--color-text)] outline-none focus:border-[var(--color-accent)]";

/** The project what is started here goes in, with a way out of it: the chat's own picker isn't in this row. */
function InProject({ project, onLeave }: { project: Project | null; onLeave: () => void }) {
  if (!project) return null;
  const Icon = getZoneIcon(project.icon);
  return (
    <button type="button" onClick={onLeave} title={`Goes in the project ${project.name}. Click to leave it out`} aria-label={`Project: ${project.name}. Leave it out`} className={CHIP}>
      <Icon size={12} style={{ color: project.accentColor ?? "var(--color-accent)" }} /> <b className="max-w-40 truncate font-medium">{project.name}</b> <X size={11} />
    </button>
  );
}

/**
 * Goal picked: the box's own row becomes the goal's few settings — a folder
 * (with one it is a code goal; without, research or writing), the check that
 * must pass, and where spending stops — and "Plan it". The rest is on the
 * Goals page.
 */
export function GoalFields({ text, project, onLeaveProject, onStarted, planRef }: {
  text: string; project: Project | null; onLeaveProject: () => void; onStarted: () => void; planRef: React.MutableRefObject<() => void>;
}) {
  // Until one is picked here, a project's own folder and check are the goal's.
  const [ownFolder, setFolder] = useState<string | null>(null);
  const [ownCheck, setCheck] = useState<string | null>(null);
  const folder = ownFolder ?? project?.directory ?? "";
  const check = ownCheck ?? project?.testCommand ?? "";
  const [cap, setCap] = useState("10");
  const [open, setOpen] = useState<null | "folder" | "check" | "cap">(null);
  const [recent, setRecent] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refs = { folder: useRef<HTMLButtonElement>(null), check: useRef<HTMLButtonElement>(null), cap: useRef<HTMLButtonElement>(null) };
  useEffect(() => { api.recentFolders(4).then(setRecent, () => setRecent([])); }, []);
  const capBad = cap.trim() !== "" && !(Number(cap) > 0);
  // What a task like the words has cost before; warns when that passes the cap (a warning only).
  const [guess, setGuess] = useState<string | null>(null);
  useEffect(() => {
    const capN = cap.trim() && !capBad ? Number(cap) : undefined;
    if (!text.trim()) { setGuess(null); return; }
    let live = true;
    const t = setTimeout(() => { api.estimateGoal({ kind: folder ? "code" : "general", items: [{ title: text.trim() }], capUsd: capN }).then((r) => live && setGuess(capWarning(r.total, capN ?? null)), () => live && setGuess(null)); }, 600);
    return () => { live = false; clearTimeout(t); };
  }, [text, folder, cap, capBad]);
  const name = folder ? folder.split(/[\\/]/).filter(Boolean).pop() : null;

  const choose = async () => {
    try {
      const p = await pickDialog({ directory: true, multiple: false });
      if (typeof p === "string") { setFolder(p); setOpen(null); }
    } catch { /* no dialog here (a phone or a browser): the field takes a typed path */ }
  };
  const plan = async () => {
    if (!text.trim() || capBad || busy) return;
    setBusy(true);
    setError(null);
    try {
      const g = await api.createGoal({
        kind: folder ? "code" : "general", description: text.trim(), folder, projectId: project?.id,
        testCommand: (folder && check.trim()) || undefined, capUsd: cap.trim() ? Number(cap) : undefined,
      });
      onStarted();
      openGoals(g.id);
    } catch (e) {
      setError(plainError(e));
    } finally {
      setBusy(false);
    }
  };
  // The box's send key plans it too.
  planRef.current = () => void plan();
  const pop = (k: "folder" | "check" | "cap", body: React.ReactNode) => (
    <Popover open={open === k} onClose={() => setOpen(null)} anchorRef={refs[k]} side="top" align="start" zIndex={30}
      className="w-72 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-2 shadow-lg">
      {body}
    </Popover>
  );

  return (
    <>
      {error && <p role="alert" className="px-1 pb-1 text-xs text-red-600 dark:text-red-400">{error}</p>}
      {guess && <p role="status" className="px-1 pb-1 text-xs text-[var(--color-warning,#b7791f)]">{guess}</p>}
      <div className="flex flex-wrap items-center gap-1.5 px-1 pt-1">
        <InProject project={project} onLeave={onLeaveProject} />
        <button ref={refs.folder} type="button" className={CHIP} onClick={() => setOpen(open === "folder" ? null : "folder")}
          title={folder || "Without a folder it is research, writing or planning; with a git folder, code"}>
          <Folder size={12} /> {name ? <b className="font-medium">{name}</b> : "No folder"}
        </button>
        {folder && (
          <button ref={refs.check} type="button" className={CHIP} onClick={() => setOpen(open === "check" ? null : "check")} title="A command that must pass before work is merged">
            <CircleCheck size={12} /> Check {check ? <b className="font-mono font-medium">{check}</b> : <span className="text-[var(--color-text-muted)]">none</span>}
          </button>
        )}
        <button ref={refs.cap} type="button" className={CHIP} onClick={() => setOpen(open === "cap" ? null : "cap")} title="Where spending stops">
          <CircleDollarSign size={12} /> Stop at <b className="font-medium">{cap.trim() ? `$${cap.trim()}` : "no limit"}</b>
        </button>
        <button type="button" onClick={() => {
            // The words go with it, so they are in one place and can't be planned twice.
            if (text.trim()) { draftGoal({ text, folder, check, cap, projectId: project?.id ?? null }); onStarted(); }
            openGoals(undefined, true);
          }} title="Every option: zones, check-ins, workers"
          className="flex shrink-0 items-center gap-1 rounded-full px-2 py-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:py-2">
          <SlidersHorizontal size={12} /> More
        </button>
        <button type="button" onClick={() => void plan()} disabled={!text.trim() || capBad || busy}
          title={text.trim() ? "The lead writes a plan for you to see first" : "Say what should be true when it's done"}
          className={`ml-auto flex shrink-0 items-center gap-1.5 rounded-full px-3.5 py-1.5 text-sm font-medium ${PRIMARY_ACTION}`}>
          {busy ? <Loader2 size={14} className="animate-spin" /> : null} Plan it <ArrowRight size={14} />
        </button>
      </div>
      {pop("folder", <>
        <div className="mb-1.5 text-xs text-[var(--color-text-muted)]">A git folder makes it a code goal: it ends with a branch for you to merge.</div>
        <div className="flex gap-1.5">
          <input className={FIELD} value={folder} onChange={(e) => setFolder(e.target.value)} placeholder="/path/to/repo" aria-label="Git folder" />
          {onComputer() && <button type="button" className={CHIP} onClick={() => void choose()}>Choose…</button>}
        </div>
        {recent.length > 0 && (
          <div className="mt-1.5 flex flex-wrap gap-1">
            {recent.map((f) => (
              <button key={f} type="button" onClick={() => { setFolder(f); setOpen(null); }} className={`${CHIP} !py-0.5`}>
                <Folder size={11} /> {f.split(/[\\/]/).pop()}
              </button>
            ))}
          </div>
        )}
        {folder && <button type="button" onClick={() => { setFolder(""); setOpen(null); }} className="mt-1.5 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">No folder: research, writing or planning</button>}
      </>)}
      {pop("check", <>
        <label className="block text-xs text-[var(--color-text-muted)]">Tests to pass before merging
          <input className={`${FIELD} mt-1 font-mono`} value={check} onChange={(e) => setCheck(e.target.value)} placeholder="npm test" autoFocus
            onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); setOpen(null); } }} />
        </label>
      </>)}
      {pop("cap", <>
        <label className="block text-xs text-[var(--color-text-muted)]">Stop spending at, $ (empty: no limit)
          <input className={`${FIELD} mt-1`} inputMode="decimal" value={cap} onChange={(e) => setCap(e.target.value)} aria-invalid={capBad} autoFocus
            onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); setOpen(null); } }} />
        </label>
      </>)}
    </>
  );
}

/** Board or Meeting picked: the words name it, one button makes it. */
export function MakeFields({ start, project, onLeaveProject, busy, onMake }: { start: "board" | "meeting"; project: Project | null; onLeaveProject: () => void; busy: boolean; onMake: () => void }) {
  return (
    <div className="flex flex-wrap items-center gap-1.5 px-1 pt-1">
      <InProject project={project} onLeave={onLeaveProject} />
      {start === "board" && !phoneStandalone() && (
        <button type="button" onClick={() => useApp.getState().openShare(JOIN)} title="Paste a share link from someone's MultiZone: draw on their board live" className={CHIP}>
          <Users size={12} /> Join with a link
        </button>
      )}
      {start === "board" && (
        <button type="button" onClick={() => void openTheGrid().catch(reportError("Couldn't make The Grid"))} title="A board of your chats: what's running, each goal and each project, kept up to date" className={CHIP}>
          <LayoutGrid size={12} /> The Grid
        </button>
      )}
      <span className="text-xs text-[var(--color-text-muted)] narrow:hidden">
        {start === "board" ? "Draw, sketch flowcharts, mark up PDFs" : "Records, then writes up the decisions and to-dos"}
      </span>
      <button type="button" onClick={onMake} disabled={busy}
        className={`ml-auto flex shrink-0 items-center gap-1.5 rounded-full px-3.5 py-1.5 text-sm font-medium ${PRIMARY_ACTION}`}>
        {busy ? <Loader2 size={14} className="animate-spin" /> : start === "board" ? <PenLine size={14} /> : <AudioLines size={14} />}
        {start === "board" ? "New board" : "New notebook"}
      </button>
    </div>
  );
}

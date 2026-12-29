import { Fragment, useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
  CheckCircle2,
  Circle,
  FileText,
  FilePlus,
  GraduationCap,
  Layers,
  Loader2,
  NotebookText,
  ImagePlus,
  PenLine,
  Play,
  Sparkles,
  SquareArrowOutUpRight,
  Trash2,
} from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { open } from "@tauri-apps/plugin-dialog";
import { phoneStandalone } from "@/lib/remote/phone";
import { onComputer } from "@/lib/remote/transport";
import * as api from "@/lib/tauri";
import { plainError } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { isNotFound } from "@/lib/goneIsDone";
import { useApp } from "@/store/app";
import type { SourceCoverage, StudyCard, StudyGrade, StudyOverview, StudySet, StudySetDetail } from "@/lib/types";
import { boardTab, deskLayout, studyReviewTab, studySetTab } from "@/lib/tabLayout";
import {
  CheatsheetBlock,
  Flashcard,
  FlashcardDeckBlock,
  ProbeBlock,
  QuizBlock,
  formatInterval,
} from "@/components/Renderers/StudyBlocks";

/**
 * How many cards are due in a project, kept current — for the tab's dot.
 * Null when the project is not a study project.
 */
export function useStudyDue(projectId: string | null): number | null {
  const [due, setDue] = useState<number | null>(null);
  useEffect(() => {
    if (!projectId) {
      setDue(null);
      return;
    }
    const load = () =>
      api
        .studyOverview(projectId)
        .then((o) => setDue(o.dueCount))
        .catch(() => setDue(null));
    load();
    const un = api.onStudyChanged(load);
    const t = window.setInterval(load, 60_000);
    return () => {
      un.then((f) => f());
      window.clearInterval(t);
    };
  }, [projectId]);
  return due;
}

/**
 * The Study tab: what is due, a review session to clear it, and every deck,
 * quiz and cheat sheet the project has — wherever in the project's chats it
 * was made. Any of them pops out into a tab beside the chat.
 *
 * "12 cards due" is the whole reason this exists rather than the decks living
 * only in the transcript: spaced repetition only works if the reviews happen,
 * and nobody remembers to scroll back to a deck from last Tuesday.
 */
export function StudyPanel({ projectId }: { projectId: string }) {
  const [overview, setOverview] = useState<StudyOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const openSettings = useApp((s) => s.openSettings);
  const setSettingsTab = useApp((s) => s.setSettingsTab);
  const openStudyTab = useApp((s) => s.openStudyTab);
  const refreshProjects = useApp((s) => s.refreshProjects);
  const [adding, setAdding] = useState(false);
  const [addNote, setAddNote] = useState<string | null>(null);
  const project = useApp((s) => s.projects.find((p) => p.id === projectId));
  const settingsOpen = useApp((s) => s.settingsOpen);
  // Whether there is an embedding model to read the files with: the project's own, else the default one.
  const [canRead, setCanRead] = useState(true);
  // The paths are this machine's, picked in its file dialog.
  const onThisComputer = !phoneStandalone() && onComputer();

  // Files in, indexed: all a study project made from the composer needs before
  // it can answer anything. With no paths it reads what is in the folder.
  async function read(paths: string[]) {
    setAdding(true);
    setAddNote(null);
    try {
      const n = await api.addProjectSources(projectId, paths);
      if (n > 0) setAddNote(n === 1 ? "Added the file and read it." : `Added ${n} files and read them.`);
    } catch (e) {
      setAddNote(plainError(e));
    } finally {
      // Also when it could not read them: the files are in the folder now.
      await refreshProjects().catch(() => {});
      load();
      setAdding(false);
    }
  }
  async function addSources() {
    const picked = await open({ multiple: true, directory: false });
    const paths = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    if (paths.length > 0) await read(paths);
  }

  // A web page in, as a Markdown file in the folder: works from a phone too, no path needed.
  const [link, setLink] = useState("");
  async function addLink(e: React.FormEvent) {
    e.preventDefault();
    setAdding(true);
    setAddNote(null);
    try {
      const name = await api.addProjectUrl(projectId, link.trim());
      setAddNote(`Saved the page as ${name} and read it.`);
      setLink("");
      await refreshProjects();
      load();
    } catch (err) {
      setAddNote(plainError(err));
    } finally {
      setAdding(false);
    }
  }

  const load = useCallback(() => {
    api
      .studyOverview(projectId)
      .then((o) => {
        setOverview(o);
        setError(null);
      })
      .catch((e) => setError(String(e)));
    api.getGlobalKb().then((kb) => setCanRead(!!kb.providerId && !!kb.embeddingModel)).catch(() => {});
  }, [projectId]);

  useEffect(() => {
    load();
    const un = api.onStudyChanged(load);
    const unread = api.onKnowledgeUpdated(load); // read from somewhere else: the project's settings, a changed file
    // Cards come due on a clock, not on an event: re-read once a minute so the
    // count is right for someone who leaves the tab open.
    const t = window.setInterval(load, 60_000);
    return () => {
      un.then((f) => f());
      unread.then((f) => f());
      window.clearInterval(t);
    };
  }, [load, settingsOpen]); // and back from Settings, where the embedding model is chosen

  // A folder never read (a new study project's) is read without being asked, once; reading it is all "Read them now" did.
  const unread = !!project?.directory && !project.kbIndexedAt;
  const tried = useRef("");
  useEffect(() => {
    if (!unread || !onThisComputer || tried.current === projectId) return;
    tried.current = projectId;
    void read([]);
  }, [projectId, unread, onThisComputer]);

  if (error) return <p className="text-2xs text-[var(--color-danger-ink)]">{error}</p>;
  if (!overview) return <p className="text-2xs text-[var(--color-text-muted)]">Loading…</p>;

  if (reviewing) {
    return (
      <ReviewSession
        projectId={projectId}
        onDone={() => {
          setReviewing(false);
          load();
        }}
      />
    );
  }

  const started = overview.indexed || !!project?.directory;
  // Read by words with no model to read by meaning: the card says what one would add.
  const byWords = overview.indexed && !canRead && !project?.kbEmbeddingModel;
  // Read, and nothing in it: there is nothing to read again, only to add.
  const empty = !!project?.kbIndexedAt && overview.sources.length === 0;
  const step = !started || empty ? "add" : byWords ? "model" : "read";
  const decks = overview.sets.filter((s) => s.kind === "flashcards");
  const quizzes = overview.sets.filter((s) => s.kind === "quiz");
  const probes = overview.sets.filter((s) => s.kind === "probe");
  const sheets = overview.sets.filter((s) => s.kind === "cheatsheet");
  const scratchpad = overview.sets.filter((s) => s.kind === "scratchpad");

  const start = (!overview.indexed || byWords) && (
    <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-3" data-study-start={step}>
      <div className="text-sm font-medium text-[var(--color-text)]">
        {step === "add" ? "Add what you're studying" : adding ? "Reading your files…" : step === "model" ? "Your files are in" : "Your files can't be searched yet"}
      </div>
      <p className="mt-0.5 text-[var(--color-text-muted)]">
        {step === "add"
          ? `Notes, slides, a chapter. Chats here answer only from these, and say which one.${onThisComputer ? "" : phoneStandalone() ? " Paste a link to a page below." : " Add files on your computer, or paste a link below."}`
          : step === "model"
            ? "Chats search them by words and show where an answer came from. With an embedding model they also find passages that put it another way."
            : `Chats can open them one at a time. ${onThisComputer ? "Read them once, and chats can" : "Read them on your computer, and chats can"} search them all and show where an answer came from.`}
      </p>
      {(step === "model" || onThisComputer) && (
        <button
          type="button"
          disabled={adding}
          onClick={() => {
            if (step === "add") void addSources();
            else if (step === "read") void read([]);
            else { setSettingsTab("knowledge"); openSettings(); }
          }}
          className={`mt-2 flex w-full items-center justify-center gap-1.5 rounded border px-3 py-1.5 text-xs coarse:min-h-11 coarse:text-sm font-medium disabled:opacity-60 ${overview.dueCount ? "border-[var(--color-border)] hover:border-[var(--color-accent)]" : "border-transparent bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]"}`}
        >
          {adding ? <Loader2 size={12} className="animate-spin" /> : step === "add" ? <FilePlus size={12} /> : null}
          {adding ? "Reading…" : step === "add" ? "Add files" : step === "model" ? "Choose the model" : "Read them now"}
        </button>
      )}
    </div>
  );

  return (
    <div className="flex flex-col gap-3">
      {!overview.dueCount && start}

      {/* What is due — the number that matters. */}
      {overview.cardCount > 0 && (
      <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-3">
        <div className="flex items-baseline gap-2">
          <span className="text-2xl font-semibold tabular-nums text-[var(--color-text)]">
            {overview.dueCount}
          </span>
          <span className="text-xs text-[var(--color-text-muted)]">
            card{overview.dueCount === 1 ? "" : "s"} due · {overview.cardCount} in total
          </span>
        </div>
        <div className="mt-2 flex gap-1.5 coarse:gap-2">
          <button
            type="button"
            disabled={overview.dueCount === 0}
            onClick={() => setReviewing(true)}
            className="flex flex-1 items-center justify-center gap-1.5 rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-xs coarse:min-h-11 coarse:text-sm font-medium text-[var(--color-on-accent)] disabled:opacity-40"
          >
            <Play size={12} /> Review now
          </button>
          <button
            type="button"
            disabled={overview.dueCount === 0}
            onClick={() => openStudyTab(studyReviewTab(projectId), "Review")}
            title="Review in a tab, full size"
            className="flex items-center justify-center rounded border border-[var(--color-border)] px-2 coarse:min-w-11 text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-40"
          >
            <SquareArrowOutUpRight size={12} />
          </button>
        </div>
        {overview.dueCount === 0 && (
          <div className="mt-1.5 text-center text-2xs text-[var(--color-text-muted)]">
            Nothing due.{overview.nextDueAt ? ` Next card in ${formatInterval(overview.nextDueAt - Date.now())}.` : ""}
          </div>
        )}
      </div>
      )}

      {!!overview.dueCount && start}

      {overview.reviews.length > 0 && <TopicReviews reviews={overview.reviews} />}

      {onThisComputer && started && step !== "add" && (
        <div>
          <button
            type="button"
            disabled={adding}
            onClick={addSources}
            title="Copy files into the project, so chats can answer from them"
            className="flex w-full items-center justify-center gap-1.5 rounded border border-dashed border-[var(--color-border)] px-3 py-1.5 text-2xs coarse:min-h-11 coarse:text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-60"
          >
            {adding ? <Loader2 size={12} className="animate-spin" /> : <FilePlus size={12} />}
            {adding ? "Copying and reading…" : "Add files"}
          </button>
        </div>
      )}
      <form onSubmit={addLink} className={`flex gap-1.5 ${started ? "-mt-2" : ""}`}>
        <input
          value={link}
          onChange={(e) => setLink(e.target.value)}
          placeholder="Or paste a link to a page"
          aria-label="Add a web page as a source"
          className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-2xs coarse:min-h-11 coarse:text-sm outline-none focus:border-[var(--color-accent)]"
        />
        <button
          type="submit"
          disabled={adding || !/^https?:\/\/\S+$/i.test(link.trim())}
          className="shrink-0 rounded border border-[var(--color-border)] px-2 text-2xs coarse:min-h-11 coarse:min-w-11 coarse:text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-40"
        >
          Add
        </button>
      </form>
      {/* The card above already says that a model is needed. */}
      {addNote && step !== "model" && <p className="-mt-2 text-2xs text-[var(--color-text-muted)]">{addNote}</p>}

      {started && <StudyTools projectId={projectId} />}

      <SourceList sources={overview.sources} projectId={projectId} />
      {started || overview.sets.length > 0 ? (<>
      {probes.length > 0 && <SetList title="Level checks" icon={<GraduationCap size={12} />} sets={probes} empty="" />}
      <SetList title="Decks" icon={<Layers size={12} />} sets={decks} empty="Ask for flashcards to make one." />
      <SetList title="Quizzes" icon={<GraduationCap size={12} />} sets={quizzes} empty="Ask to be quizzed to make one." />
      <SetList
        title="Cheat sheets"
        icon={<NotebookText size={12} />}
        sets={sheets}
        empty="Ask for a cheat sheet on a topic to make one."
      />
      <SetList
        title="Scratchpad"
        icon={<PenLine size={12} />}
        sets={scratchpad}
        empty="Mind maps and timelines are drawn here."
      />
      </>) : (
        <p className="text-2xs text-[var(--color-text-muted)]">Then ask for flashcards, a quiz, a cheat sheet or a mind map. They are kept here.</p>
      )}
    </div>
  );
}

/**
 * Known topics come back on the cards' spaced intervals: each level check with
 * some due offers its review turn, sent to the check's own chat (opened, so the
 * recap and its check question are seen), or the chat on screen.
 */
function TopicReviews({ reviews }: { reviews: StudyOverview["reviews"] }) {
  const activeChatId = useApp((s) => s.activeChatId);
  const setActiveChat = useApp((s) => s.setActiveChat);
  const send = async (r: StudyOverview["reviews"][number]) => {
    const chatId = r.chatId ?? activeChatId;
    if (!chatId) return;
    if (chatId !== activeChatId) await setActiveChat(chatId);
    await api
      .sendMessage(chatId, [
        { type: "text", text: r.step.text },
        { type: "hidden_text", text: r.step.instructions },
      ])
      .catch(console.error);
  };
  return (
    <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-3" data-topic-reviews>
      <div className="text-xs text-[var(--color-text-muted)]">
        <span className="font-medium text-[var(--color-text)]">Topics due for review: </span>
        {[...new Set(reviews.flatMap((r) => r.topics))].join(", ")}
      </div>
      <div className="mt-2 flex flex-wrap gap-1.5 coarse:gap-2">
        {/* Most overdue first; a project with many level checks shows the first few. */}
        {reviews.slice(0, SHOWN_REVIEWS).map((r) => (
          <button
            key={r.setId}
            type="button"
            disabled={!r.chatId && !activeChatId}
            onClick={() => send(r)}
            title="A short recap and a new check question: right pushes the next review further off"
            className="flex items-center gap-1.5 rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-xs coarse:min-h-11 font-medium text-[var(--color-on-accent)] disabled:opacity-40"
          >
            <Play size={12} /> Review: {r.step.topic}
          </button>
        ))}
      </div>
      {reviews.length > SHOWN_REVIEWS && (
        <div className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
          {reviews.length - SHOWN_REVIEWS} more level check{reviews.length - SHOWN_REVIEWS === 1 ? "" : "s"} have topics due.
        </div>
      )}
    </div>
  );
}

const SHOWN_REVIEWS = 3;

/** The three that keep what they make. The model has a tool for each, so the ask is all it needs. */
const KEPT = [
  { kind: "flashcards", label: "Flashcards", ask: "Make flashcards from {topic}." },
  { kind: "quiz", label: "Quiz", ask: "Quiz me on {topic}." },
  { kind: "cheatsheet", label: "Cheat sheet", ask: "Make a cheat sheet from {topic}." },
];

/**
 * Flashcards, a quiz, a cheat sheet; mind map, study guide, briefing, FAQ and timeline. Each sends a short ask to
 * the chat, with the instructions that hold it to the sources sent unseen,
 * as `POST /api/chats/:id/study-tools` does.
 */
function StudyTools({ projectId }: { projectId: string }) {
  const chatId = useApp((s) => s.activeChatId);
  const [tools, setTools] = useState<Awaited<ReturnType<typeof api.listStudyTools>>>([]);
  useEffect(() => {
    api.listStudyTools().then(setTools).catch(() => setTools([]));
  }, []);
  const [all, setAll] = useState(false);
  const triggerNewChat = useApp((s) => s.triggerNewChat);
  // Before the first chat: the ones that need no instructions, put in the new chat's box.
  const run = (t: { ask: string; instructions?: string }) => !chatId ? triggerNewChat(projectId, { draft: [useApp.getState().homeScreenDraft.trim(), t.ask.replace("{topic}", "these sources")].filter(Boolean).join("\n") }) :
    api
      .sendMessage(chatId, [
        { type: "text", text: t.ask.replace("{topic}", "these sources") },
        ...(t.instructions ? [{ type: "hidden_text" as const, text: t.instructions }] : []),
      ])
      .catch(reportError("Couldn't ask"));
  return (
    <div>
      <div className="mb-1 flex items-center gap-1.5 text-2xs coarse:mb-1.5 coarse:text-xs text-[var(--color-text-muted)]">
        <Sparkles size={12} /> From the sources
      </div>
      <div className="flex flex-wrap gap-1 coarse:gap-2">
        {[...KEPT, ...(chatId && all ? tools : [])].map((t) => (
          <button
            key={t.kind}
            type="button"
            onClick={() => run(t)}
            title={`${t.ask.replace("{topic}", "these sources")} Answers only from the sources, cited.`}
            className="rounded border border-[var(--color-border)] px-2 py-1 text-2xs coarse:min-h-11 coarse:px-3 coarse:text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          >
            {t.label}
          </button>
        ))}
        {chatId && tools.length > 0 && (
          <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="px-2 py-1 text-2xs coarse:min-h-11 coarse:px-3 coarse:text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
            {all ? "Fewer" : `${tools.length} more`}
          </button>
        )}
      </div>
    </div>
  );
}

/** Which sources have been studied: a card or question made from it, or an
 *  answer that cited it. Unstudied ones first, since they are the gap. */
/**
 * The study desk (Workings phase 1): the source as a tab and its board beside
 * it, a board per source named after the file, made the first time.
 */
async function openOnDesk(projectId: string, path: string, pages?: string) {
  const s = useApp.getState();
  const dir = s.projects.find((p) => p.id === projectId)?.directory;
  if (!dir) throw new Error("This project has no folder, so its sources cannot open.");
  const abs = dir.replace(/[\\/]+$/, "") + (dir.includes("\\") ? "\\" : "/") + path;
  const name = path.split(/[\\/]/).pop() || path;
  let id = s.boards.find((b) => b.projectId === projectId && b.title === name)?.id;
  if (!id) {
    id = (await api.createBoard(name, projectId)).id;
    await s.loadBoards();
  }
  // Pages of a PDF go on the board to write over, then the desk opens on it.
  if (pages) await api.addPdfPages(id, abs, pages);
  const board = boardTab(id);
  s.updateTabLayout((l) => deskLayout(l, abs, board));
}

function SourceList({ sources, projectId }: { sources: SourceCoverage[]; projectId: string }) {
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [placing, setPlacing] = useState<{ path: string; pages: string } | null>(null);
  if (sources.length === 0) return null;
  const studied = sources.filter((s) => s.studied).length;
  const sorted = [...sources].sort((a, b) => Number(a.studied) - Number(b.studied));
  return (
    <div>
      <button type="button" onClick={() => setOpen((v) => !v)} aria-expanded={open}
        className="mb-1 flex w-full items-center gap-1.5 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
        <FileText size={12} /> Sources
        <span className="ml-auto normal-case tracking-normal">{studied} of {sources.length} studied</span>
      </button>
      <div className="h-1 overflow-hidden rounded bg-[var(--color-border)]" aria-hidden>
        <div className="h-full bg-[var(--color-accent)]" style={{ width: `${(studied / sources.length) * 100}%` }} />
      </div>
      {open && (
        <ul className="mt-1 flex flex-col">
          {sorted.map((s) => (
            <Fragment key={s.path}>
            <li className="flex items-center gap-1.5 py-0.5 text-2xs" title={s.path}>
              {s.studied
                ? <CheckCircle2 size={11} className="shrink-0 text-[var(--color-accent)]" aria-label="studied" />
                : <Circle size={11} className="shrink-0 text-[var(--color-text-muted)]" aria-label="not studied yet" />}
              <span className={`min-w-0 flex-1 truncate font-mono ${s.studied ? "" : "text-[var(--color-text-muted)]"}`}>{s.path}</span>
              {s.studied && (
                <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">
                  {[s.items && `${s.items} card${s.items === 1 ? "" : "s"}`, s.cited && `cited ${s.cited}×`].filter(Boolean).join(" · ")}
                </span>
              )}
              <button type="button" aria-label={`Open ${s.path} on the desk`} title="Open the source with a board beside it"
                onClick={() => { setError(null); openOnDesk(projectId, s.path).catch((e) => setError(plainError(e))); }}
                className="flex shrink-0 items-center justify-center rounded p-0.5 coarse:size-11 text-[var(--color-text-muted)] hover:text-[var(--color-accent)]">
                <PenLine size={11} />
              </button>
              {/\.pdf$/i.test(s.path) && (
                <button type="button" aria-label={`Put pages of ${s.path} on its board`} title="Put pages on the board to write over"
                  onClick={() => setPlacing(placing?.path === s.path ? null : { path: s.path, pages: "1" })}
                  className="flex shrink-0 items-center justify-center rounded p-0.5 coarse:size-11 text-[var(--color-text-muted)] hover:text-[var(--color-accent)]">
                  <ImagePlus size={11} />
                </button>
              )}
            </li>
            {placing?.path === s.path && (
              <li className="flex items-center gap-1.5 pb-1 pl-4 text-2xs">
                <label className="text-[var(--color-text-muted)]" htmlFor="desk-pages">Pages</label>
                <input id="desk-pages" value={placing.pages} onChange={(e) => setPlacing({ ...placing, pages: e.target.value })}
                  placeholder="1, 2-4 or all" className="w-24 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
                <button type="button" onClick={() => { setError(null); openOnDesk(projectId, s.path, placing.pages || "1").then(() => setPlacing(null)).catch((e) => setError(plainError(e))); }}
                  className="rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)]">Place and open</button>
              </li>
            )}
            </Fragment>
          ))}
        </ul>
      )}
      {error && <p role="alert" className="mt-1 text-2xs text-[var(--color-danger-ink)]">{error}</p>}
    </div>
  );
}

function SetList({
  title,
  icon,
  sets,
  empty,
}: {
  title: string;
  icon: React.ReactNode;
  sets: StudySet[];
  empty: string;
}) {
  return (
    <div>
      <div className="mb-1 flex items-center gap-1.5 text-2xs coarse:mb-1.5 coarse:text-xs text-[var(--color-text-muted)]">
        {icon} {title}
      </div>
      {sets.length === 0 ? (
        <p className="text-2xs text-[var(--color-text-muted)]">{empty}</p>
      ) : (
        <ul className="flex flex-col gap-1 coarse:gap-2">
          {sets.map((s) => (
            <SetRow key={s.id} set={s} />
          ))}
        </ul>
      )}
    </div>
  );
}

function SetRow({ set }: { set: StudySet }) {
  const [open, setOpen] = useState(false);
  const [detail, setDetail] = useState<StudySetDetail | null>(null);
  const [confirming, setConfirming] = useState(false);
  const openStudyTab = useApp((s) => s.openStudyTab);

  useEffect(() => {
    if (!open) return;
    let live = true;
    // Read again when it changes elsewhere; a read that fails leaves what is shown.
    const load = () => void api.getStudySet(set.id).then((d) => live && setDetail(d), (e) => live && isNotFound(e) && setDetail(null));
    load();
    const un = api.onStudyChanged(load);
    return () => {
      live = false;
      void un.then((f) => f());
    };
  }, [open, set.id]);

  const badge =
    set.kind === "cheatsheet" || set.kind === "scratchpad"
      ? ""
      : set.kind === "probe"
        ? `${set.answered} answered`
        : set.kind === "quiz"
        ? set.answered > 0
          ? `${set.correct}/${set.itemCount}`
          : `${set.itemCount} q`
        : set.dueCount > 0
          ? `${set.dueCount} due`
          : `${set.itemCount}`;

  return (
    <li className="rounded border border-[var(--color-border)]">
      <div className="flex items-center gap-1.5 px-2 py-1.5 coarse:py-0 coarse:pr-0">
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          className="flex min-h-0 coarse:min-h-11 min-w-0 flex-1 items-center gap-1.5 text-left hover:text-[var(--color-text)]"
        >
          <Disclosure open={open} size={12} />
          <span className="truncate text-[var(--color-text)]">{set.title}</span>
        </button>
        <span
          className={`shrink-0 rounded px-1.5 py-px text-2xs tabular-nums ${
            set.kind === "flashcards" && set.dueCount > 0
              ? "bg-[var(--color-accent)]/15 text-[var(--color-accent)]"
              : "text-[var(--color-text-muted)]"
          }`}
        >
          {badge}
        </span>
        <button
          type="button"
          onClick={() => openStudyTab(studySetTab(set.id), set.title)}
          title="Open in its own tab beside the chat"
          className="flex shrink-0 items-center justify-center text-[var(--color-text-muted)] hover:text-[var(--color-accent)] coarse:size-11"
        >
          <SquareArrowOutUpRight size={11} />
        </button>
        {confirming ? (
          <span className="flex shrink-0 items-center gap-1 text-2xs coarse:text-xs">
            <button
              type="button"
              onClick={() => api.deleteStudySet(set.id).catch(reportError("Couldn't delete the set"))}
              className="text-[var(--color-danger-ink)] hover:underline coarse:min-h-11 coarse:px-2"
            >
              Delete
            </button>
            <button type="button" onClick={() => setConfirming(false)} className="hover:underline coarse:min-h-11 coarse:px-2">
              Keep
            </button>
          </span>
        ) : (
          <button
            type="button"
            onClick={() => setConfirming(true)}
            title="Delete this set and its review history"
            className="flex shrink-0 items-center justify-center text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)] coarse:size-11"
          >
            <Trash2 size={11} />
          </button>
        )}
      </div>
      {open && detail && (
        <div className="border-t border-[var(--color-border)] p-2">
          {set.kind === "flashcards" ? (
            <FlashcardDeckBlock setId={set.id} title={set.title} cards={detail.cards} inStudy />
          ) : set.kind === "cheatsheet" || set.kind === "scratchpad" ? (
            <CheatsheetBlock
              setId={set.id}
              title={set.title}
              markdown={detail.body ?? ""}
              revised={false}
              label={set.kind === "scratchpad" ? "Drawing page" : "Cheat sheet"}
            />
          ) : set.kind === "probe" ? (
            <ProbeBlock setId={set.id} title={set.title} />
          ) : (
            <QuizBlock setId={set.id} title={set.title} questions={detail.questions} />
          )}
        </div>
      )}
    </li>
  );
}

/**
 * The due cards across every deck in the project, one at a time. Space or
 * Enter flips; 1–4 grade. The queue is read once at the start, and a card
 * graded "Again" goes to the back of it, because it comes due again within
 * the sitting.
 */
export function ReviewSession({
  projectId,
  onDone,
  keyScope,
  large,
}: {
  projectId: string;
  onDone: () => void;
  /** Where its keys are heard: a tab's whole pane. Without it, the session itself, never
   *  the window, so a quiz answered beside it does not grade its card too. */
  keyScope?: RefObject<HTMLElement | null>;
  large?: boolean;
}) {
  const [queue, setQueue] = useState<StudyCard[] | null>(null);
  const [flipped, setFlipped] = useState(false);
  const [busy, setBusy] = useState(false);
  const [reviewed, setReviewed] = useState(0);
  const [total, setTotal] = useState(0);

  useEffect(() => {
    api.dueStudyCards(projectId).then((cards) => {
      setQueue(cards);
      setTotal(cards.length);
    }).catch((e) => {
      reportError("Couldn't read the cards")(e);
      onDone();
    });
  }, [projectId]);

  // A card graded in another window (or on the phone) leaves this queue, or it would be graded twice.
  useEffect(() => {
    const un = api.onStudyChanged(() =>
      void api.dueStudyCards(projectId).then((cards) => {
        const due = new Set(cards.map((c) => c.id));
        setQueue((q) => q && q.filter((c) => due.has(c.id) || c.dueAt > Date.now()));
      }).catch(() => {}),
    );
    return () => {
      un.then((f) => f());
    };
  }, [projectId]);

  const own = useRef<HTMLDivElement>(null);
  const card = queue?.[0] ?? null;
  const ready = !!queue;
  // A card that left from under the person (graded elsewhere) does not hand its turned side on.
  useEffect(() => setFlipped(false), [card?.id]);
  // Heard from the start, and again after a grade is clicked: that button goes, and the focus with it.
  useEffect(() => {
    if (ready && (!reviewed || document.activeElement === document.body)) (keyScope ?? own).current?.focus({ preventScroll: true });
  }, [ready, reviewed, keyScope]);

  const grade = useCallback(
    async (g: StudyGrade) => {
      if (!card || busy) return;
      setBusy(true);
      try {
        const next = await api.reviewStudyCard(card.id, g, card.setId);
        setReviewed((n) => n + 1);
        setQueue((q) => {
          const rest = (q ?? []).filter((c) => c.id !== card.id); // by id: the news of this very grade may have taken it out already
          return g === "again" ? [...rest, next] : rest;
        });
        setFlipped(false);
      } catch (e) {
        reportError("Couldn't save the grade")(e);
      } finally {
        setBusy(false);
      }
    },
    [card, busy],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) return;
      if (e.key === " " || e.key === "Enter") {
        if (t?.closest("button")) return; // its own press: the card turns, a grade grades
        e.preventDefault();
        setFlipped((f) => !f);
      } else if (flipped && ["1", "2", "3", "4"].includes(e.key)) {
        e.preventDefault();
        grade((["again", "hard", "good", "easy"] as const)[Number(e.key) - 1]);
      } else if (e.key === "Escape") {
        onDone();
      }
    };
    const target = (keyScope ?? own).current;
    target?.addEventListener("keydown", onKey);
    return () => target?.removeEventListener("keydown", onKey);
  }, [flipped, grade, onDone, keyScope, ready]);

  if (!queue) return <p className="text-2xs text-[var(--color-text-muted)]">Loading…</p>;

  const pct = total > 0 ? Math.min(100, Math.round(((total - queue.length) / total) * 100)) : 100;

  return (
    <div ref={own} tabIndex={-1} className="flex flex-col gap-3 outline-none">
      <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
        <span className="font-medium text-[var(--color-text)]">Review</span>
        <span>{queue.length} left</span>
        <div className="h-1 flex-1 overflow-hidden rounded-full bg-[var(--color-border)]">
          <div
            className="h-full rounded-full bg-[var(--color-accent)] transition-transform"
            style={{ translate: `${pct - 100}%` }}
          />
        </div>
        <button type="button" onClick={onDone} className={`mz-hit px-2 -mr-2 ${large ? "text-xs" : "text-2xs"} hover:text-[var(--color-text)]`}>
          {card ? "Stop" : "Back"}
          {large && card && <span className="ml-1.5 text-2xs coarse:hidden">Esc</span>}
        </button>
      </div>
      {card ? (
        <>
          <Flashcard
            front={card.front}
            back={card.back}
            source={card.source}
            flipped={flipped}
            onFlip={() => setFlipped((f) => !f)}
            onGrade={grade}
            busy={busy}
            large={large}
          />
          {/* At full size each button names its own key. */}
          {!large && <div className="text-center text-2xs text-[var(--color-text-muted)] coarse:hidden">
            Space flips · 1 Again · 2 Hard · 3 Good · 4 Easy · Esc stops
          </div>}
        </>
      ) : (
        <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-4 text-center">
          <div className="text-sm font-medium text-[var(--color-text)]">Done for now</div>
          <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
            {reviewed} review{reviewed === 1 ? "" : "s"} this session.
          </div>
        </div>
      )}
    </div>
  );
}

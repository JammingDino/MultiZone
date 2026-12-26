import { ask as askYesNo } from "@tauri-apps/plugin-dialog";
import { archiveChat, bringBack } from "@/lib/archiveActions";
import { goneChats, liveChats } from "@/lib/archive";
import { openEverything } from "@/lib/everything";
import { openFind } from "@/lib/chatFind";
import { HELP_TOPICS } from "@/lib/help";
import { phoneNow } from "@/lib/mobileLayout";
import { phoneStandalone } from "@/lib/remote/phone";
import { createPortal } from "react-dom";
import { useEffect, useMemo, useRef, useState } from "react";
import {
  Search,
  MessageSquare,
  Layers,
  Settings as SettingsIcon,
  FolderKanban,
  Sparkles,
  Plus,
  PenLine,
  NotebookPen,
  Play,
  PanelLeft,
  Keyboard,
  CornerDownLeft,
  Telescope,
  Download,
  Zap,
  Flag,
  Library,
  Package,
  Users,
  Cable,
  LayoutGrid,
  SplitSquareHorizontal,
  Archive,
  FileDown,
  Undo2,
} from "lucide-react";
import { startSideBySide } from "@/components/Home/SideBySide";
import { openGoals } from "@/components/Goals/openGoals";
import { askForTemplates } from "@/components/Goals/GoalTemplates";
import { openPacks } from "@/lib/packs";
import { inStudyProject, useApp } from "@/store/app";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { useDialogFocus } from "@/lib/useDialogFocus";
import { getZoneIcon } from "@/lib/zoneIcons";
import * as api from "@/lib/tauri";
import { byId } from "@/lib/byId";
import { backToComposer } from "@/lib/keyboard";
import { useZoneModel } from "@/lib/useZoneModel";
import { runParams, type SavedRun } from "@/lib/types";
import { TABS } from "@/components/Workspace/WorkspacePanel";
import { EmptyState } from "@/components/common/EmptyState";
import { openSettingAt } from "@/components/Settings/SettingsSearch";
import { SETTINGS_INDEX } from "@/lib/settingsIndex.generated";
import { headingMatch, namedScore, scoreSetting } from "@/lib/settingsSearch";
import { importWorkings, newBoard, newNotebook, openBoard, openTheGrid } from "@/components/Sidebar/BoardList";
import { openBoardMenu } from "@/components/Sidebar/BoardOptions";
import { reportError } from "@/lib/reportError";
import { isTauri } from "@tauri-apps/api/core";
import { isRemote } from "@/lib/remote/transport";
import { restartApp } from "@/components/Settings/GraphicsSection";
import { boardOf, focusedGroup } from "@/lib/tabLayout";
import { openConnections } from "@/lib/connections";
import { JOIN } from "@/components/Chat/ShareChat";

const NAMES: Record<string, string> = { chat: "This chat", terminals: "Terminals", context: "Context", research: "Research", review: "Review" };
const WORKSPACE_TABS = TABS.map((t) => ({ ...t, name: NAMES[t.id] ?? t.label }));

/**
 * Command palette (0.15.1).
 *
 * Everything this app can do is a named thing behind a menu — a zone in the
 * library, a project in a panel, a skill in a settings tab, a chat in a list
 * that is now long enough to scroll. The palette is the one surface where all
 * of them are reachable by typing their name.
 *
 * Deliberately *not* message search: that is [`ChatSearch`], it hits the
 * database, and mixing "jump to a thing" with "find where something was said"
 * makes both slower to read. The palette offers to open it instead.
 */

type Item = {
  id: string;
  /** What the user types against. */
  label: string;
  /** The name in it, where the label leads in to one ("Open board: …"). */
  name?: string;
  /** Second line, and also matched — a zone's model, a chat's project. */
  detail?: string;
  group: string;
  icon: React.ReactNode;
  run: () => void;
  /** A board's row: its right-click menu. */
  boardId?: string;
  /** Its own matcher, in place of the label and detail. */
  score?: (query: string) => number | null;
};

/** The palette's match score (lower is better), or null: Settings search's matcher, so letters strewn over a long line are no match. */
const fuzzyScore = (query: string, text: string): number | null => headingMatch(query, text)?.score ?? null;

// Portalled to the body like every Modal, so it can stack over one: ⌘K opens
// it over the Settings dialog (0.22), which would otherwise cover it.
export function CommandPalette() {
  return createPortal(<Palette />, document.body);
}

/** Rows drawn at most. */
const SHOWN = 60;

function Palette() {
  const zoneModel = useZoneModel();
  const open = useApp((s) => s.commandPaletteOpen);
  const close = useApp((s) => s.closeCommandPalette);
  const [query, setQuery] = useState("");
  // The row the person moved to, by id, so rows that arrive late don't slide another one under Enter. Until then, the best match.
  const [picked, setPicked] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLUListElement>(null);

  const chats = useApp((s) => s.chats);
  const zones = useApp((s) => s.zones);
  const projects = useApp((s) => s.projects);
  const skills = useApp((s) => s.skills);
  const boards = useApp((s) => s.boards);
  const savedRuns = useApp((s) => s.savedRuns);
  const refreshSavedRuns = useApp((s) => s.refreshSavedRuns);
  // Followed only while open: closed, it drew its whole list of items again on every chat switch.
  const activeChatId = useApp((s) => (s.commandPaletteOpen ? s.activeChatId : null));
  // A saved run with parameters asks for them here before it starts (0.15.4).
  const [form, setForm] = useState<{ run: SavedRun; values: Record<string, string> } | null>(null);

  // ⌘K opens over the Settings dialog (0.22); what it then runs happens in
  // the window, so the dialog goes with the palette rather than hiding it.
  const closeAll = () => {
    close();
    useApp.getState().closeSettings();
  };

  useDismissOnEscape(open, close);
  useBackDismiss(open, close);
  // Tab stays in the palette, and focus goes back where it was on close.
  const panelRef = useRef<HTMLDivElement>(null);
  useDialogFocus(panelRef, open);

  // A palette always opens empty — it is a fresh question every time, and a
  // stale query is one the user has to clear before they can start.
  useEffect(() => {
    if (open) void refreshSavedRuns();
  }, [open, refreshSavedRuns]);

  useEffect(() => {
    if (open) {
      setQuery("");
      setPicked(null);
      // `autoFocus` takes the first keys; this takes focus back from a menu that was closing as the palette opened.
      const id = window.requestAnimationFrame(() => inputRef.current?.focus());
      return () => window.cancelAnimationFrame(id);
    }
    // Cleared on close, not on open: a form left over would render for one
    // frame on the next open and take the focus the search box should get.
    setForm(null);
  }, [open]);

  // Until something is typed only the first rows are drawn, so thousands of chats aren't made into rows to open it.
  const asked = query.trim() !== "";
  const items = useMemo<Item[]>(() => {
    if (!open) return [];
    const s = useApp.getState();
    const go = (fn: () => void) => () => {
      closeAll();
      fn();
    };
    const out: Item[] = [];

    out.push(
      { id: "act:new", label: "New chat", group: "Actions", icon: <Plus size={14} />,
        run: go(() => { s.triggerNewChat(null); void s.setActiveChat(null); }) },
      { id: "act:side", label: "Side by side", detail: "Ask two models the same thing and read both answers", group: "Actions", icon: <SplitSquareHorizontal size={14} />, run: go(startSideBySide) },
      { id: "act:board", label: "New board", detail: "Draw, sketch flowcharts, mark up PDFs", group: "Actions", icon: <PenLine size={14} />,
        run: go(() => void newBoard().catch(reportError("Couldn't make the board"))) },
      ...(phoneStandalone() ? [] : [{ id: "act:workings", label: "Import a Workings board…", detail: "Open a .dpo or .board file as a new board", group: "Actions" as const, icon: <FileDown size={14} />,
        run: go(() => void importWorkings().catch(reportError("Couldn't import the board"))) }]),
      { id: "act:grid", label: "The Grid", detail: "A board of your chats: what's running, each goal and each project, kept up to date", group: "Actions", icon: <LayoutGrid size={14} />,
        run: go(() => void openTheGrid().catch(reportError("Couldn't make The Grid"))) },
      { id: "act:goal", label: "New goal…", detail: "A multi-day goal: a lead plans, workers do it, you review cards", group: "Actions", icon: <Flag size={14} />,
        run: go(() => openGoals(undefined, true)) },
      { id: "act:goal-template", label: "New goal from template…", detail: "Fix the failing tests, research a topic, or one of your own saved goals", group: "Actions", icon: <Flag size={14} />,
        run: go(() => { openGoals(); askForTemplates(); }) },
      { id: "act:notebook", label: "New notebook", detail: "Record a meeting: transcript with speakers, decisions and to-dos on a board", group: "Actions", icon: <NotebookPen size={14} />,
        run: go(() => void newNotebook().catch(reportError("Couldn't start the notebook"))) },
      { id: "act:research", label: "Deep research…", detail: "Search the web on a budget and answer with sources", group: "Actions",
        icon: <Telescope size={14} />, run: go(() => { s.setResearchArmed(true); s.focusComposer(); }) },
      { id: "act:everything", label: "Everything", detail: "Search and ask across chats, boards, memories and files; decisions and to-dos", group: "Actions", icon: <Library size={14} />, run: go(openEverything) },
      { id: "act:search", label: "Search chats", detail: "Find a chat by its name, or by what was said", group: "Actions", icon: <Search size={14} />,
        run: go(s.focusChatSearch) },
      { id: "act:settings", label: "Settings", group: "Actions", icon: <SettingsIcon size={14} />, run: go(s.openSettings) },
      ...(/Windows/.test(navigator.userAgent) && isTauri() && !isRemote()
        ? ([["builtIn", "built-in"], ["card", "graphics card"]] as const).map(([id, name]) => ({
            id: `act:graphics:${id}`, label: `Graphics: ${name}`, detail: "Which chip draws the app, from the next start", group: "Actions" as const, icon: <SettingsIcon size={14} />,
            run: go(() => {
              s.setAppSettings({ graphics: id });
              // Not window.confirm: in the app window that asks nothing and is always yes.
              void askYesNo(`MultiZone will draw with the ${name} from the next start. Restart now?`).then((yes) => (yes ? restartApp() : undefined)).catch(reportError("Couldn't restart"));
            }),
          }))
        : []),
      { id: "act:connections", label: "Connections", detail: "Connect models, tools, Gmail, GitHub, search, voice or a phone", group: "Actions", icon: <Cable size={14} />, run: go(() => openConnections()) },
      ...(phoneNow() ? [] : [{ id: "act:settings-tab", label: "Show Settings as a tab", detail: "Dock it beside a chat", group: "Actions", icon: <SettingsIcon size={14} />, run: go(s.showSettingsTab) }]),
      { id: "act:import-chats", label: "Import chats…", detail: "From ChatGPT, Claude.ai, Claude Code or Codex", group: "Actions", icon: <Download size={14} />,
        run: go(() => { useApp.setState({ settingsTab: "data" }); s.openSettings(); setTimeout(() => document.getElementById("import-chats")?.scrollIntoView(), 300); }) },
      ...(phoneStandalone() ? [] : [{ id: "act:automations", label: "Automations", detail: "Runs that start on a file, webhook, schedule, email or calendar event", group: "Actions" as const, icon: <Zap size={14} />,
        run: go(() => { useApp.setState({ settingsTab: "automations" }); s.openSettings(); }) }]),
      { id: "act:packs", label: "Share or install a pack…", detail: "Zones, skills, MCP servers, saved runs and boards as one file", group: "Actions", icon: <Package size={14} />,
        run: go(() => openPacks()) },
      ...(phoneStandalone() ? [] : [{ id: "act:join-board", label: "Join a shared board…", detail: "Paste a share link to draw on someone's board live", group: "Actions" as const, icon: <Users size={14} />, run: go(() => s.openShare(JOIN)) }]),
      ...(() => {
        const b = boardOf(focusedGroup(s.tabLayout).active);
        return b ? [{ id: "act:share-board", label: "Share this board…", detail: "Draw on it live with someone on your network or Tailscale, with everyone's cursors", group: "Actions" as const, icon: <Users size={14} />, run: go(() => s.openShare(`board:${b}`)) }] : [];
      })(),
      ...(s.activeChatId ? [{ id: "act:find", label: "Find in this chat", detail: "The whole conversation, also what is scrolled out of view (Ctrl+F)", group: "Actions" as const, icon: <Search size={14} />, run: go(() => openFind(s.activeChatId!)) }] : []),
      ...(s.activeChatId ? [goneChats(s.chats, s.projects).has(s.activeChatId)
        ? { id: "act:bring-back", label: "Bring back this chat", detail: "It goes back into the lists", group: "Actions" as const, icon: <Archive size={14} />, run: go(() => void bringBack(s.activeChatId!).catch(reportError("Couldn't bring it back"))) }
        : { id: "act:archive", label: "Archive this chat", detail: "Out of the lists; it keeps everything", group: "Actions" as const, icon: <Archive size={14} />, run: go(() => archiveChat(s.activeChatId!)) }] : []),
      ...(s.activeChatId ? [{ id: "act:share", label: "Share this chat…", detail: "Invite someone on your network or Tailscale; they see it live and can ask the agent", group: "Actions" as const, icon: <Users size={14} />, run: go(() => s.openShare(s.activeChatId)) }] : []),
      { id: "act:zones", label: "Zone library", detail: "Zones", group: "Actions", icon: <Layers size={14} />, run: go(() => s.openZoneLibrary()) },
      { id: "act:projects", label: "Projects", group: "Actions", icon: <FolderKanban size={14} />, run: go(() => s.openProjectsPanel()) },
      ...(s.canReopenTab() ? [{ id: "act:reopen", label: "Reopen closed tab", detail: "The one closed last, back where it was (Ctrl+Shift+T)", group: "Actions" as const, icon: <Undo2 size={14} />, run: go(() => void s.reopenTab()) }] : []),
      { id: "act:sidebar", label: "Show or hide the sidebar", group: "Actions", icon: <PanelLeft size={14} />, run: go(s.toggleSidebar) },
      { id: "act:help", label: "Help", detail: "Short guides to the main features", group: "Actions", icon: <Keyboard size={14} />, run: go(() => s.openHelp()) },
      ...HELP_TOPICS.map((t) => ({ id: `help:${t.id}`, label: `Help: ${t.title}`, group: "Actions" as const, icon: <Keyboard size={14} />, run: go(() => s.openHelp(t.id)) })),
      { id: "act:keys", label: "Keyboard shortcuts", group: "Actions", icon: <Keyboard size={14} />, run: go(s.openShortcutsHelp) },
      // Brings a closed workspace tab back, or forward if it is behind another.
      ...WORKSPACE_TABS.filter((t) => (t.id !== "study" || inStudyProject(s)) && (t.id !== "review" || s.appSettings.reviewQueue)).map((t) => ({
        id: `act:show:${t.id}`, label: `Show ${t.name[0].toLowerCase()}${t.name.slice(1)}`, detail: t.title, group: "Actions", icon: t.icon,
        run: go(() => s.focusWorkspace(t.id)),
      })),
    );

    for (const b of boards) {
      out.push({ id: `board:${b.id}`, label: `Open board: ${b.title}`, name: b.title, detail: "Boards", group: "Boards", icon: <PenLine size={14} />, run: go(() => openBoard(b.id)), boardId: b.id });
    }

    // Chats, most-recent first. Sub-agents and branches are included — they are
    // exactly the conversations that are hard to reach any other way — and named
    // by the chat they hang under so two "Research" rows are tellable apart.
    // Until something is typed, archived chats aren't offered; a search finds them, marked.
    const gone = goneChats(chats, projects);
    for (const c of asked ? chats : liveChats(chats, projects).slice(0, SHOWN + 1)) {
      // Typed for, the open chat is offered too: another tab may be in front of it.
      if (!asked && c.id === activeChatId) continue;
      const parent = byId(chats, c.parentChatId)?.title;
      const project = projects.find((p) => p.id === c.projectId)?.name;
      out.push({
        id: `chat:${c.id}`,
        label: c.title,
        detail: [gone.has(c.id) && "Archived", parent ? `in ${parent}` : project].filter(Boolean).join(" · ") || undefined,
        group: "Chats",
        icon: <MessageSquare size={14} />,
        run: go(() => { void s.setActiveChat(c.id); backToComposer(c.id, true); }),
      });
    }

    // A zone in a palette means "start work here" — the one zone action worth a
    // keystroke. Editing it is the zone library, which is its own entry above.
    for (const z of zones) {
      const ZoneIcon = getZoneIcon(z.icon);
      out.push({
        id: `zone:${z.id}`,
        label: `New chat in ${z.name}`,
        detail: zoneModel(z),
        group: "Zones",
        icon: <ZoneIcon size={14} />,
        run: go(() => { s.triggerNewChat(null, { zoneId: z.id }); void s.setActiveChat(null); }),
      });
    }

    // A saved run is a task worth repeating. Running it from here fills the
    // template with its defaults and opens a chat with the prompt staged — not
    // sent, because a run is kept *because* it worked once and seeing the
    // filled-in prompt is how you tell it still does.
    for (const r of savedRuns) {
      out.push({
        id: `run:${r.id}`,
        label: `Run: ${r.name}`,
        name: r.name,
        detail: r.description ?? undefined,
        group: "Saved runs",
        icon: <Play size={14} />,
        run: () => {
          const params = runParams(r);
          if (params.length === 0) return void startRun(r, {});
          setForm({ run: r, values: Object.fromEntries(params.map((p) => [p.name, p.default ?? ""])) });
        },
      });
    }

    // Skills are otherwise three clicks deep in a settings tab, and the thing
    // you actually want to do to one is turn it on or off.
    for (const sk of skills) {
      out.push({
        id: `skill:${sk.id}`,
        label: `${sk.enabled ? "Disable" : "Enable"} skill: ${sk.name}`,
        detail: sk.description ?? undefined,
        group: "Skills",
        icon: <Sparkles size={14} />,
        run: go(() => void api.setSkillEnabled(sk.id, !sk.enabled).then(s.refreshSkills).catch(reportError(`Couldn't change “${sk.name}”`))),
      });
    }

    // Every section of every Settings tab, opened scrolled to and highlighted.
    for (const e of SETTINGS_INDEX) {
      out.push({
        id: `setting:${e.tab}:${e.heading}`,
        label: `Settings › ${e.tabLabel} › ${e.heading}`,
        group: "Settings",
        icon: <SettingsIcon size={14} />,
        run: go(() => openSettingAt(e)),
        // By its section's words and options too, not only the name.
        score: (q) => scoreSetting(e, q),
      });
    }

    return out;
  }, [open, asked, chats, boards, zones, projects, skills, savedRuns, activeChatId, close]);

  const results = useMemo(() => {
    const q = query.trim();
    if (!q) return items.slice(0, SHOWN);
    return items
      .map((it) => {
        if (it.score) {
          const s = it.score(q); // behind what does the thing: "goal" is New goal before it is the Goals setting ("New " costs 4)
          return s === null ? null : { it, score: s + 4.5 };
        }
        // Score the label and the detail separately and keep the better of the
        // two, so a zone found by its model name still ranks on that match
        // rather than on a poor read of its title.
        const a = namedScore(q, it.label, it.name);
        const b = it.detail ? fuzzyScore(q, it.detail) : null;
        const best = Math.min(a ?? Infinity, b === null ? Infinity : b + 3);
        return best === Infinity ? null : { it, score: best };
      })
      .filter((r): r is { it: Item; score: number } => r !== null)
      .sort((x, y) => x.score - y.score)
      .slice(0, SHOWN)
      .map((r) => r.it)
      // Rows are drawn under one header per run of a group, so keep each group
      // together, groups ordered by their best hit (a stable sort keeps the rank within).
      .map((it, _, all) => ({ it, g: all.findIndex((o) => o.group === it.group) }))
      .sort((x, y) => x.g - y.g)
      .map((r) => r.it);
  }, [items, query]);

  const cursor = Math.max(0, results.findIndex((r) => r.id === picked));

  // Keep the highlighted row on screen when moving through a long list.
  useEffect(() => {
    listRef.current?.querySelector('[data-active="true"]')?.scrollIntoView({ block: "nearest" });
  }, [cursor, results]);

  if (!open) return null;

  async function startRun(r: SavedRun, values: Record<string, string>) {
    closeAll();
    try {
      const s = useApp.getState();
      const rendered = await api.renderSavedRun(r.id, values);
      // The new-chat screen, zone picked and prompt staged: the chat is made
      // when it is sent, exactly as from New chat.
      s.triggerNewChat(null, { zoneId: rendered.zoneId, draft: rendered.prompt });
      await s.setActiveChat(null);
    } catch (e) {
      reportError(`Couldn't start “${r.name}”`)(e);
    }
  }

  if (form) {
    const params = runParams(form.run);
    const blank = params.filter((p) => p.required && !form.values[p.name]?.trim()).map((p) => p.label || p.name);
    const submit = (e: React.FormEvent) => {
      e.preventDefault();
      if (!blank.length) void startRun(form.run, form.values);
    };
    return (
      <div className="mz-safe-overlay fixed inset-0 z-[60] flex items-start justify-center bg-black/40 pt-[12vh] backdrop-blur-[2px]" onMouseDown={close}>
        <form
          ref={panelRef as React.RefObject<HTMLFormElement & HTMLDivElement>}
          onSubmit={submit}
          onMouseDown={(e) => e.stopPropagation()}
          role="dialog"
          aria-modal="true"
          aria-label={`Run ${form.run.name}`}
          className="flex max-h-[64vh] w-full max-w-xl flex-col gap-3 overflow-y-auto rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-4 shadow-2xl"
        >
          <div className="flex items-center gap-2">
            <Play size={14} className="text-[var(--color-text-muted)]" />
            <span className="min-w-0 flex-1 truncate text-sm font-medium">{form.run.name}</span>
          </div>
          {params.map((p, i) => (
            <label key={p.name} className="block">
              <span className="mb-1 block text-xs text-[var(--color-text-muted)]">
                {p.label || p.name}{p.required ? " *" : ""}
              </span>
              <input
                autoFocus={i === 0}
                value={form.values[p.name] ?? ""}
                onChange={(e) => setForm({ ...form, values: { ...form.values, [p.name]: e.target.value } })}
                className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]"
              />
              {p.description && <span className="mt-0.5 block text-2xs text-[var(--color-text-muted)]">{p.description}</span>}
            </label>
          ))}
          <div className="flex items-center gap-2">
            <span className="mr-auto text-2xs text-[var(--color-text-muted)]">
              {blank.length ? `Needs ${blank.join(", ")}` : "Opens a new chat with the prompt filled in, not sent."}
            </span>
            <button type="button" onClick={() => setForm(null)} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-sm">
              Back
            </button>
            <button type="submit" disabled={blank.length > 0} className="rounded bg-[var(--color-accent-fill)] px-3 py-1.5 text-sm text-[var(--color-on-accent)] disabled:opacity-50">
              Run
            </button>
          </div>
        </form>
      </div>
    );
  }

  // No name has it, but a message, a board or a file may.
  const searchAll = () => { closeAll(); openEverything(query); };

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setPicked(results[(cursor + 1) % results.length]?.id ?? null);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setPicked(results[(cursor - 1 + results.length) % results.length]?.id ?? null);
    } else if (e.key === "Enter") {
      e.preventDefault();
      (results[cursor]?.run ?? searchAll)();
    }
  }

  let lastGroup = "";

  return (
    <div
      className="mz-safe-overlay fixed inset-0 z-[60] flex items-start justify-center bg-black/40 pt-[12vh] backdrop-blur-[2px]"
      onMouseDown={close}
    >
      <div
        className="mz-pal flex max-h-[64vh] w-full max-w-xl flex-col overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] shadow-2xl"
        ref={panelRef}
        onMouseDown={(e) => e.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
      >
        <div className="flex shrink-0 items-center gap-2 border-b border-[var(--color-border)] px-3">
          <Search size={15} className="text-[var(--color-text-muted)]" />
          <input
            ref={inputRef}
            // In the same commit as the palette: a key typed before the next frame went nowhere, and "oard 12" found another row.
            autoFocus
            value={query}
            onChange={(e) => { setQuery(e.target.value); setPicked(null); }}
            onKeyDown={onKeyDown}
            placeholder="Go to a chat, a zone, a setting…"
            aria-label="Command palette"
            // The highlighted row is announced as the arrows move it; focus stays here.
            role="combobox"
            aria-expanded={results.length > 0}
            aria-controls="palette-results"
            aria-activedescendant={results.length ? `palette-row-${cursor}` : undefined}
            className="w-full bg-transparent py-3 text-sm outline-none placeholder:text-[var(--color-text-muted)]"
          />
        </div>

        {results.length === 0 ? (
          <EmptyState icon={<Search size={16} />} title={`Nothing matches “${query.trim()}”`}>
            <button type="button" onClick={searchAll} className="text-[var(--color-accent)] hover:underline">Search everything for it ↵</button>
          </EmptyState>
        ) : (
          <ul ref={listRef} id="palette-results" role="listbox" aria-label="Results" className="mz-fade-end flex-1 overflow-y-auto pt-1">
            {results.map((it, i) => {
              const header = it.group !== lastGroup ? it.group : null;
              lastGroup = it.group;
              const activeRow = i === cursor;
              return (
                <li key={it.id} role="presentation">
                  {header && (
                    <p aria-hidden="true" className="px-3 pb-1 pt-2 text-2xs text-[var(--color-text-muted)]">
                      {header}
                    </p>
                  )}
                  <button
                    id={`palette-row-${i}`}
                    role="option"
                    aria-selected={activeRow}
                    tabIndex={-1}
                    data-active={activeRow}
                    onMouseMove={() => setPicked(it.id)}
                    onClick={it.run}
                    onContextMenu={(e) => { if (it.boardId) { closeAll(); openBoardMenu(e, it.boardId); } }}
                    className={`flex w-full items-center gap-2.5 px-3 py-1.5 text-left transition ${
                      activeRow ? "bg-[var(--color-panel-hover)]" : ""
                    }`}
                  >
                    <span className="shrink-0 text-[var(--color-text-muted)]">{it.icon}</span>
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-sm">{it.label}</span>
                      {it.detail && (
                        <span className="block truncate text-2xs text-[var(--color-text-muted)] narrow:whitespace-normal">
                          {it.detail}
                        </span>
                      )}
                    </span>
                    {activeRow && (
                      <CornerDownLeft size={12} className="shrink-0 text-[var(--color-text-muted)]" />
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </div>
  );
}

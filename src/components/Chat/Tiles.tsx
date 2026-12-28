import { openConnections } from "@/lib/connections";
import { isolated, titled } from "@/lib/scripts";
import { openFind } from "@/lib/chatFind";
import "@danfessler/trellis/style.css";
import { memo, startTransition, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { afterPaint } from "@/lib/afterPaint";
import { ChevronsRight, ClipboardList, Flag, GraduationCap, Library, Maximize2, MessageSquare, Minimize2, PanelLeft, PenLine, Plus, Repeat, Settings } from "lucide-react";
import { loadOptouts, openEverything, optedOut, setOptout } from "@/lib/everything";
import { ViewType, Workspace, useView, useViewBadge, useViewTitle, type MenuEntry, type MenuItem, type WorkspaceHandle } from "@danfessler/trellis-react";
import { Sidebar } from "@/components/Sidebar/Sidebar";
import { SectionBody, StudySection, TABS as SECTIONS } from "@/components/Workspace/WorkspacePanel";
import { useStudyDue } from "@/components/Workspace/StudyPanel";
import { importWorkings, newBoard, newNotebook, openBoard, openTheGrid } from "@/components/Sidebar/BoardList";
import { askBoard, askChatName, duplicateBoard, exportBoard } from "@/components/Sidebar/BoardOptions";
import { JOIN } from "@/components/Chat/ShareChat";
import { phoneStandalone } from "@/lib/remote/phone";
import { openGoals } from "@/components/Goals/openGoals";
import { reportError } from "@/lib/reportError";
import { IS_MAC } from "@/lib/shortcuts";
import { useIsNarrow } from "@/lib/useIsNarrow";
import { phoneNow } from "@/lib/mobileLayout";
import { useSettledChatId } from "@/lib/paneChat";
import { layerOpen } from "@/lib/useDismissOnEscape";
import { inStudyProject, studyInFront, useApp } from "@/store/app";
import { useStagedEdits } from "@/components/Chat/ReviewQueue";

/** A dot on the Review tab while edits wait. */
function ReviewBadge({ chatId }: { chatId: string }) {
  useViewBadge(useStagedEdits(chatId).edits.length > 0 ? true : null);
  return null;
}
import { part } from "@/lib/part";
import { paneTokens } from "@/lib/themes";
import { Popover } from "@/components/common/Popover";
import { EmptyState } from "@/components/common/EmptyState";
import { CHROME_ACTIVE, CHROME_QUIET } from "@/lib/chrome";
import * as api from "@/lib/tauri";
import { getUi, setUi, useUiRowRead } from "@/lib/uiState";
import { isRemote } from "@/lib/remote/transport";
import { iconFor } from "@/components/Workspace/FilesPanel";
import { windowOf } from "@/lib/gridCards";
import { followDrag, type DragPhase } from "@/lib/followDrag";
import {
  DEFAULT_SECTIONS, HOME_TAB, activate, SETTINGS_TAB, EVERYTHING_TAB, SIDEBAR_TAB, allGroups, chatOf, closeTab, closeWhere, sectionTab, focusGroup, focusedGroup, groupOf, revealSection,
  isPanelTab, moveTab, sectionOf, studyOf, planOf, boardOf, goalOf, type DropZone, type Section, type TabLayout,
} from "@/lib/tabLayout";
import { clippedTabs, dropZone, evenPanels, focusAfter, fromDocument, nearDivider, onScreen, paneMinimums, resizePanel, sameLayout, samePanes, tabBarMetrics, toDocument } from "@/lib/trellisLayout";
import { backToComposer, lastPress } from "@/lib/keyboard";
import { nextInPanes } from "@/lib/paneTab";
import { widthsShown } from "@/lib/sideWidths";
import { startSideBySide } from "@/components/Home/SideBySide";
import { formatCombo, type Command, type LayoutDocument, type LayoutNode, type PanelNode } from "@danfessler/trellis";

/** What scripts/trellis-patch.ts adds: the side columns' widths in a document, and a resize that starts from what is on screen. */
type Patched = LayoutDocument & { mzSides?: TabLayout["sides"] };
type Trellis = WorkspaceHandle & { mzResize: (change: (root: LayoutNode | null) => LayoutNode | null) => void };

const EverythingView = part(() => import("@/components/Everything/EverythingView").then((m) => m.default));
const SettingsView = part(() => import("@/components/Settings/SettingsModal").then((m) => m.SettingsView));

const COARSE = typeof window === "undefined" ? null : window.matchMedia("(pointer: coarse)");
const coarseNow = () => !!COARSE?.matches;
const onCoarse = (cb: () => void) => { COARSE?.addEventListener("change", cb); return () => COARSE?.removeEventListener("change", cb); };

/** The tiles on screen, for drags that start outside them. */
let tilesDrag: ((tab: string, x: number, y: number, phase: DragPhase) => void) | null = null;

/** Maximize the pane a tab is in, or put it back (POST /api/layout/show). */
export let maximizeTab: (tab: string, on: boolean) => void = () => {};

/**
 * Drag a tab in from outside the tiles — a chat from the sidebar — onto a
 * pane: into it, or onto an edge to open it beside what is there.
 */
export function dragIntoTiles(e: React.PointerEvent<HTMLElement>, tab: string, dragged: { current: boolean }, onStart?: () => void) {
  const chat = chatOf(tab);
  followDrag(e, (x, y, phase) => {
    // A chat let go of over a board's paper goes on it as a card (the board puts it there), not into the pane.
    const board = chat ? document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-board-tab]") : null;
    if (board && !document.elementFromPoint(x, y)?.closest("[data-board-controls] button, [data-board-controls] [role=toolbar]")) {
      tilesDrag?.(tab, x, y, "cancel");
      board.dataset.chatOver = phase === "move" ? "1" : "";
      if (phase === "drop") board.dispatchEvent(new CustomEvent("mz-chat-drop", { detail: { chat, x, y } }));
      return;
    }
    document.querySelectorAll<HTMLElement>("[data-chat-over='1']").forEach((b) => (b.dataset.chatOver = ""));
    tilesDrag?.(tab, x, y, phase);
  }, dragged, onStart);
}

export function nameOf(tab: string, s: ReturnType<typeof useApp.getState>): string {
  const id = chatOf(tab);
  if (id) return s.chats.find((c) => c.id === id)?.title || "Untitled chat";
  if (tab === HOME_TAB) return "New chat";
  if (tab === SIDEBAR_TAB) return "Chats";
  if (tab === SETTINGS_TAB) return "Settings";
  if (tab === EVERYTHING_TAB) return "Everything";
  const section = sectionOf(tab);
  if (section) return SECTION_NAMES[section];
  const study = studyOf(tab);
  if (study) return s.studyTabTitles[tab] || (study.kind === "review" ? "Review" : "Study");
  const planChat = planOf(tab);
  if (planChat) return `Plan: ${s.chats.find((c) => c.id === planChat)?.title || "Untitled chat"}`;
  const board = boardOf(tab);
  if (board) return s.boards.find((b) => b.id === board)?.title || "Board";
  const goal = goalOf(tab);
  if (goal) return goal === "all" ? "Goals" : s.studyTabTitles[tab] || "Goal";
  return isolated(tab.slice(Math.max(tab.lastIndexOf("/"), tab.lastIndexOf("\\")) + 1), true);
}

const SECTION_NAMES: Record<Section, string> = {
  files: "Files", plan: "Plan", chat: "This chat", terminals: "Terminals", context: "Context", study: "Study", research: "Research", review: "Review", browser: "Browser",
};

/** What a section's pane says while no chat is in front (only a board, say). */
const NO_CHAT: Record<Section, string> = {
  files: "Open a chat to see the files it works with.",
  plan: "Open a chat to see its plan.",
  chat: "Open a chat to see its project, tags and instructions.",
  terminals: "Open a chat to use its terminals.",
  context: "Open a chat to see what fills its context.",
  study: "Open a chat in a study project to see its sources and cards.",
  research: "Open a chat to see its research.",
  review: "Open a chat to see the edits waiting for your yes.",
  browser: "Open a chat to use its browser.",
};

/**
 * On a phone the sidebar and the workspace stay drawers over the chat — two
 * panes beside it would leave it no width — so Trellis is not shown them.
 */
const withoutPanels = (l: TabLayout) => closeWhere(l, isPanelTab);

// Trellis draws with the app's own colours, so a theme or accent change in
// Settings reaches the tiles too.
const TOKENS: Record<string, string> = {
  "--trellis-bg": "var(--color-bg)",
  "--trellis-stage": "var(--color-bg)",
  "--trellis-slot": "var(--color-bg)",
  "--trellis-panel": "var(--color-bg)",
  "--trellis-tabbar": "var(--color-panel)",
  "--trellis-tab-active": "var(--color-bg)",
  "--trellis-tab-hover": "var(--color-panel-hover)",
  "--trellis-menu": "var(--color-panel)",
  "--trellis-menu-hover": "var(--color-panel-hover)",
  "--trellis-text": "var(--color-text)",
  "--trellis-text-muted": "var(--color-text-muted)",
  "--trellis-border": "var(--color-border)",
  "--trellis-accent": "var(--color-accent)",
  "--trellis-font": "inherit",
};

/**
 * The window (0.21.0): chats, files, study sets, the new-chat screen, the
 * sidebar and each workspace section as Trellis views — dragged between
 * panels, split onto edges, stacked as tabs, floated out as windows and docked
 * back. The store's `TabLayout` stays the model the app's
 * rules work on (lib/tabLayout.ts); this keeps Trellis and it in step. A
 * change made in the tiles comes back as a document; a change made anywhere
 * else (the sidebar, a shortcut, a tool) is handed to Trellis to draw.
 */
export function Tiles({ renderTab, renderBar }: {
  renderTab: (tab: string) => ReactNode;
  /** A chat's controls, at the end of its pane's tab bar. */
  renderBar: (tab: string) => ReactNode;
}) {
  const layout = useApp((s) => s.tabLayout);
  const change = useApp((s) => s.updateTabLayout);
  const mode = useApp((s) => s.theme.mode);
  const paneGap = useApp((s) => s.theme.paneGap);
  const paneRadius = useApp((s) => s.theme.paneRadius);
  const uiPx = useApp((s) => s.uiPx);
  const coarse = useSyncExternalStore(onCoarse, coarseNow);
  // Tokens rather than a stylesheet rule: Trellis re-reads its gap, bar height and minimums for the layout maths only when
  // they change. In px: it reads them with parseFloat, so a rem would be taken for pixels.
  const narrow = useIsNarrow();
  // The side columns' own widths (lib/sideWidths.ts), which Trellis lays every row out with; "share" is the old way.
  const steady = useApp((s) => s.appSettings.sideColumns !== "share");
  const [windowPx, setWindowPx] = useState(() => window.innerWidth);
  const kept = layout.sides;
  const was = widthsShown(layout, windowPx, uiPx);
  const sidebar = kept?.sidebar ?? was.sidebar, workspace = kept?.workspace ?? was.workspace;
  // A layout from before 0.23.13 has only shares: it keeps the widths they come to once the window, which starts at a
  // default size, has been its own size for a second.
  useEffect(() => {
    if (kept || narrow) return;
    const size = () => setWindowPx(window.innerWidth);
    window.addEventListener("resize", size);
    const t = window.setTimeout(() => change((l) => (l.sides ? l : { ...l, sides: widthsShown(l, window.innerWidth, uiPx) })), 1000);
    return () => { clearTimeout(t); window.removeEventListener("resize", size); };
  }, [kept, narrow, windowPx, uiPx, change]);
  const tokens = useMemo(() => {
    const min = paneMinimums(uiPx), bar = tabBarMetrics(uiPx, coarse);
    return { ...TOKENS, ...paneTokens({ paneGap, paneRadius }), "--mz-pane-min-w": `${min.w}px`, "--mz-pane-min-h": `${min.h}px`,
      "--mz-sides": steady ? `${sidebar} ${workspace} ${uiPx}` : "",
      "--trellis-tabbar-height": `${bar.bar}px`, "--trellis-font-size": `${bar.font}px`, "--trellis-tab-max-width": `${bar.tabMax}px` };
  }, [paneGap, paneRadius, uiPx, coarse, steady, sidebar, workspace]);
  // A study project's Study tab opens by itself the first time you are in it; closed, it stays closed.
  const studyId = useApp(studyInFront);
  const rowRead = useUiRowRead();
  useEffect(() => {
    if (!rowRead) return;
    const seen = getUi("study.shown"), ids = Array.isArray(seen) ? seen : [];
    if (!studyId || narrow || api.WINDOW !== "main" || ids.includes(studyId)) return;
    setUi("study.shown", [...ids, studyId]);
    change((l) => revealSection(l, "study"));
  }, [studyId, narrow, change, rowRead]);
  const shown = useMemo(() => (narrow ? withoutPanels(layout) : layout), [narrow, layout]);
  const nothing = shown.root.kind === "group" && !shown.root.tabs.length;
  const narrowRef = useRef(narrow);
  narrowRef.current = narrow;
  // The phone's drawer runs its own (WorkspacePanel).
  const [ws, setWs] = useState<WorkspaceHandle | null>(null);
  const host = useRef<HTMLDivElement>(null);
  // The layout the tiles last reported, so it is not handed straight back.
  const fromTiles = useRef<TabLayout | null>(null);
  const initial = useMemo(() => toDocument(shown), []); // eslint-disable-line react-hooks/exhaustive-deps

  function take(next: TabLayout) {
    // At phone width the phone's own tabs (MobileTiles) are in charge, and
    // what Trellis reports as the window narrows is it dropping the panels
    // and squeezing the rest, not the user: taking it re-docked the panels at
    // their default sizes, or lost them, so the widened window did not get
    // its layout back (BU 6).
    if (narrowRef.current || phoneNow()) return;
    const cur = useApp.getState().tabLayout;
    if (sameLayout(next, cur)) return;
    fromTiles.current = next;
    change(() => next);
  }

  useEffect(() => {
    if (!ws) return;
    // Compared, not assumed: what Trellis shows can differ from the store's
    // layout without the layout changing — a window widened past the phone
    // breakpoint now has panes to show.
    const drawn = { ...fromDocument(ws.getDocument(), shown.focused), sides: shown.sides };
    if (!sameLayout(drawn, shown)) {
      ws.setDocument(toDocument(shown), { animate: !samePanes(drawn, shown) });
    }
    // A change the tiles made already has focus where the user put it.
    if (layout === fromTiles.current) return;
    // The empty group (nothing open) is not a panel Trellis has.
    const g = focusedGroup(shown);
    // Nor one behind the workspace or the sidebar, maximized: going to it would bring all the panes back.
    if (g.tabs.length && ws.getSnapshot().focusedPanel !== g.id && (!shown.full || shown.full === g.id)) ws.focus(g.id);
  }, [ws, shown]); // eslint-disable-line react-hooks/exhaustive-deps

  // Trellis scrolls a tab into view only as it is selected, so a strip laid
  // out or narrowed afterwards could open with its active tab cut off.
  useEffect(() => {
    const strips = host.current?.querySelectorAll<HTMLElement>('[data-trellis-part="tabs"]') ?? [];
    const ro = new ResizeObserver((entries) => entries.forEach(({ target }) => revealSelected(target as HTMLElement)));
    strips.forEach((s) => ro.observe(s));
    return () => ro.disconnect();
  }, [ws, layout, narrow]);

  // Middle-click (BW 3): Trellis closes a tab on it, through the same guard as its ✕. Here: no
  // autoscroll from the press, and on a chat pane's empty strip a new chat tab, as browsers do.
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const down = (e: MouseEvent) => {
      if (e.button === 1 && (e.target as Element).closest('[data-trellis-part="tabbar"]')) e.preventDefault();
    };
    const aux = (e: MouseEvent) => {
      const t = e.target as Element;
      if (e.button !== 1 || !t.closest('[data-trellis-part="tabbar"]') || t.closest('[data-trellis-part="tab"], button')) return;
      const id = t.closest<HTMLElement>('[data-trellis-part="panel"]')?.dataset.panel;
      const l = useApp.getState().tabLayout;
      const g = allGroups(l).find((x) => x.id === id);
      if (!g?.tabs.some((x) => x === HOME_TAB || chatOf(x))) return;
      take(focusGroup(l, g.id));
      const s = useApp.getState();
      s.triggerNewChat(null);
      void s.setActiveChat(null, "tab");
    };
    el.addEventListener("mousedown", down);
    el.addEventListener("auxclick", aux);
    return () => { el.removeEventListener("mousedown", down); el.removeEventListener("auxclick", aux); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // A mouse press on a tab in the strip picks it as the button goes down, not when it comes up (R17): a click holds the
  // button about 80 ms, so a chat already seen is on screen by the time it would have started to draw. Trellis picks it
  // again on the click and finds it there. Not on a finger or pen (it may be a scroll or a drag), nor with a modifier.
  useEffect(() => {
    const el = host.current;
    if (!ws || !el) return;
    const down = (e: PointerEvent) => {
      if (e.pointerType !== "mouse" || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
      const t = (e.target as Element).closest<HTMLElement>('[data-trellis-part="tab"]');
      if (t?.dataset.view && t.getAttribute("aria-selected") !== "true" && !(e.target as Element).closest('[data-trellis-part="tab-close"]')) ws.focus(t.dataset.view);
    };
    el.addEventListener("pointerdown", down, true);
    return () => el.removeEventListener("pointerdown", down, true);
  }, [ws]);

  // A finger or pen (20 Dec). The gap between panes is a hairline, so a press within reach of a divider grabs it.
  // A finger held on a tab: the browser's own long press cancelled the drag that followed it, so the tab bar takes
  // the touch itself, and holding still opens the tab's menu as before (moving then drags the tab and shuts it).
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let own = -1;
    let hold: { id: number; x: number; y: number; timer: number } | null = null;
    const stopHold = () => { if (hold) clearTimeout(hold.timer); hold = null; };
    const down = (e: PointerEvent) => {
      if (e.pointerType === "mouse" || e.button !== 0 || !e.isTrusted) return;
      const t = e.target as Element;
      if (!t.closest('[data-trellis-part="divider"], [data-trellis-part="tabbar"], [data-trellis-part="resize"]')) {
        const box = (d: Element) => { const r = d.getBoundingClientRect(); return { el: d, axis: (d as HTMLElement).dataset.axis === "y" ? "y" as const : "x" as const, left: r.left, top: r.top, width: r.width, height: r.height }; };
        const all = [...el.querySelectorAll<HTMLElement>('[data-trellis-part="divider"]')].filter((d) => d.style.display !== "none").map(box);
        const near = nearDivider(all, e.clientX, e.clientY, e.pointerType === "touch" ? 14 : 10);
        if (!near) return;
        e.preventDefault();
        e.stopPropagation();
        own = e.pointerId;
        near.el.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, pointerId: e.pointerId, pointerType: e.pointerType, clientX: e.clientX, clientY: e.clientY, button: 0, buttons: 1, isPrimary: e.isPrimary }));
        return;
      }
      const tab = t.closest<HTMLElement>('[data-trellis-part="tab"]');
      if (e.pointerType !== "touch" || !tab || t.closest('[data-trellis-part="tab-close"], button')) return;
      own = e.pointerId;
      stopHold();
      hold = { id: e.pointerId, x: e.clientX, y: e.clientY, timer: window.setTimeout(() => {
        if (!hold || el.querySelector('.trellis[data-dragging]')) return;
        tab.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: hold.x, clientY: hold.y, button: 2 }));
        hold = null;
      }, 500) };
    };
    // Pointer events come first: a touch taken above must not also scroll a pane or start the browser's long press.
    const touch = (e: TouchEvent) => { if (own !== -1) e.preventDefault(); };
    const move = (e: PointerEvent) => { if (hold?.id === e.pointerId && Math.hypot(e.clientX - hold.x, e.clientY - hold.y) > 10) stopHold(); };
    const up = (e: PointerEvent) => { if (e.pointerId === own) own = -1; if (hold?.id === e.pointerId) stopHold(); };
    el.addEventListener("pointerdown", down, true);
    el.addEventListener("touchstart", touch, { capture: true, passive: false });
    window.addEventListener("pointermove", move, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      stopHold();
      el.removeEventListener("pointerdown", down, true);
      el.removeEventListener("touchstart", touch, true);
      window.removeEventListener("pointermove", move, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);

  // Moving around the panes from the keyboard (0.21.0).
  useEffect(() => {
    if (!ws) return;
    const onKey = (e: KeyboardEvent) => { paneKeys(e, ws); paneTab(e, ws); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ws]);

  useEffect(() => {
    if (!ws) return;
    maximizeTab = (tab, on) => {
      const id = groupOf(useApp.getState().tabLayout, tab)?.id;
      if (id && (ws.navigation.framed === id) !== on) ws.navigation.toggle(id);
    };
    return () => { maximizeTab = () => {}; };
  }, [ws]);

  // Drags from the sidebar: the pane under the pointer, and which part of it.
  const [drop, setDrop] = useState<{ tab: string; x: number; y: number; target: Target | null } | null>(null);
  const dropRef = useRef(drop);
  dropRef.current = drop;
  // What the chat menu's "Include in Everything" tick reads.
  useEffect(() => { void loadOptouts(); }, []);
  useEffect(() => {
    tilesDrag = (tab, x, y, phase) => {
      if (phase === "move") return setDrop({ tab, x, y, target: hit(x, y, host.current) });
      const t = dropRef.current?.target;
      setDrop(null);
      if (phase === "drop" && t) change((l) => moveTab(l, tab, t.panelId ?? l.root.id, t.zone));
    };
    return () => { tilesDrag = null; };
  }, [change]);

  // The same elements every time: new ones here redrew the whole of every open tab on each change to the layout.
  const kinds = useMemo(
    () =>
      (["chat", "home", "study", "plan", "board", "goal", "file", "sidebar", "section", "settings", "everything"] as const).map((k) => (
        <ViewType
          key={k}
          id={k}
          title={(v) => titled(nameOf(v.id, useApp.getState()))}
          icon={<TabIcon />}
          menu={MENUS[k]}
          accessory={(v) => <>{v.selected && <TabOverflow ws={v.workspace} tab={v.id} />}{k === "chat" && renderBar(v.id)}{v.selected && <MaximizeButton ws={v.workspace} tab={v.id} />}</>}
        >
          <Tile render={renderTab} />
        </ViewType>
      )),
    [renderTab, renderBar],
  );
  return (
    <div ref={host} className="relative min-h-0 flex-1 overflow-hidden" onClick={toChat}>
      <Workspace
        ref={setWs}
        theme={mode === "light" ? "light" : "dark"}
        tokens={tokens}
        defaultLayout={initial}
        // No Hide: the app has no tray to bring a hidden pane back from.
        panelMenu={(entries, ctx) => [...entries
          .filter((e) => e === "separator" || e.id !== "hide")
          .map((e) =>
            e === "separator" ? e
            // Trellis puts the tab's title in these labels ("Move New chat to"); a plain word reads better.
            : e.id === "close" ? { ...e, label: "Close tab", shortcut: "Ctrl+W" }
            : e.id === "move" ? { ...e, label: "Move tab to" }
            // The keymap entry is off (paneKeys has it), which took its hint with it.
            : e.id === "maximize" ? { ...e, shortcut: formatCombo("Mod+Shift+Enter") }
            : e),
          ...(useApp.getState().canReopenTab() ? [{ label: "Reopen closed tab", shortcut: formatCombo("Mod+Shift+T"), run: () => void useApp.getState().reopenTab() }] : []),
          ...windowEntries(ctx.panelId, ctx.view.id), ...boardPutEntries(ctx.view.id)]}
        // F6 and the zoom toggle go through paneKeys instead, which stands
        // down while a dialog or a list is open; Trellis's own binding does not.
        keymap={{ "navigation.stepOut": null, "panel.next": null, "panel.previous": null, "frame.toggle": null }}
        tabs={{ inset: 0 }}
        label="Workspace"
        onDocumentChange={(doc) => {
          // Trellis floats a pane where it sat, which can be partly off the tiles: put it back inside.
          const off = doc.floating.some((f) => JSON.stringify(onScreen(f.rect)) !== JSON.stringify(f.rect));
          if (off) ws?.setDocument({ ...doc, floating: doc.floating.map((f) => ({ ...f, rect: onScreen(f.rect) })) });
          const cur = useApp.getState().tabLayout;
          const view = ws?.getSnapshot().focusedView, front = focusAfter(cur, doc, view), chat = view && front !== cur.focused && chatOf(view);
          if (chat) backToComposer(chat); // dragged with the words' box in it: the move took the focus out
          const next = fromDocument(doc, front);
          take({ ...next, sides: (cur.sides && (doc as Patched).mzSides) ?? cur.sides, full: next.full ?? "" });
        }}
        onFocus={(viewId) => {
          const l = useApp.getState().tabLayout;
          // The sidebar and the sections take focus to be used, but a chat
          // or a file still opens where the user last was.
          const g = viewId && !isPanelTab(viewId) ? groupOf(l, viewId) : undefined;
          if (g) take(focusGroup(l, g.id));
        }}
      >
        {kinds}
        {/* Only while nothing is open: Trellis keeps it in the page all the time, so a second home screen, hidden, read all its lists too. */}
        {nothing && !shown.floating?.length ? (
          <Workspace.Empty>
            <div className="flex h-full min-h-0 flex-col">{renderTab(HOME_TAB)}</div>
          </Workspace.Empty>
        ) : null}
        {/* Only windows open: the new-chat screen behind them, not a blank column. */}
        {nothing && shown.floating?.length ? (
          <Workspace.Backdrop>
            <div className="flex h-full min-h-0 flex-col">{renderTab(HOME_TAB)}</div>
          </Workspace.Backdrop>
        ) : null}
      </Workspace>
      {drop?.target && <DropPreview target={drop.target} />}
      {drop && (
        <div
          className="pointer-events-none fixed z-50 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs shadow-lg"
          style={{ left: drop.x + 12, top: drop.y + 8 }}
        >
          {nameOf(drop.tab, useApp.getState())}
        </div>
      )}
    </div>
  );
}

// What the sidebar's own header used to hold, in its pane's menu (0.21.0).
const SIDEBAR_MENU = [
  {
    label: "New chat",
    shortcut: "Ctrl+N",
    run: () => {
      const s = useApp.getState();
      s.triggerNewChat(null);
      void s.setActiveChat(null);
    },
  },
  { label: "Search chats", run: () => useApp.getState().focusChatSearch() },
  { label: "New project", run: () => useApp.getState().openProjectsPanel("__new__") },
  "separator" as const,
];

// A chat's pane has no header of its own (0.21.0); what is not in its tab
// bar is here. Read when the menu opens, so the ticks are current.
function chatMenu(view: { id: string }): MenuEntry[] {
  const id = chatOf(view.id);
  if (!id) return [];
  const s = useApp.getState();
  return [
    ...boardEntries(),
    { label: "Rename…", run: () => askChatName(id) },
    { label: "Find in chat", shortcut: "Ctrl+F", run: () => openFind(id) },
    { label: "Share…", run: () => s.openShare(id) },
    { label: "Include in Everything", checked: !optedOut.chats.has(id), run: () => void setOptout("chat", id, !optedOut.chats.has(id)).catch(reportError("Couldn't change it")) },
    { label: "Replay this chat", run: () => s.openReplay(id) },
    { label: "Workspace", checked: s.workspaceOpen, run: () => s.setWorkspaceOpen(!s.workspaceOpen) },
    settingsEntry(),
    { label: "Help", run: () => useApp.getState().openHelp() },
    "separator",
  ];
}

/** What a board's row offers, for the board in this tab. */
function boardMenu(view: { id: string }): MenuEntry[] {
  const id = boardOf(view.id);
  const s = useApp.getState();
  const board = s.boards.find((b) => b.id === id);
  if (!id || !board) return boardEntries();
  return [
    ...boardEntries(),
    { label: "Rename board…", run: () => askBoard(id, "rename") },
    ...(board.joined ? [] : [{ label: "Duplicate board", run: () => void duplicateBoard(id).catch(reportError("Couldn't duplicate the board")) }]),
    { label: "Export board…", run: () => exportBoard(id) },
    ...(board.joined || phoneStandalone() ? [] : [{ label: "Share board…", run: () => s.openShare(`board:${id}`) }]),
    { label: "Delete board…", run: () => askBoard(id, "delete") },
    "separator",
  ];
}

/** Settings as a tab, from a pane's menu: ticked while open, like the sections. */
function settingsEntry(): MenuEntry {
  const s = useApp.getState();
  const open = !!groupOf(s.tabLayout, SETTINGS_TAB);
  return open
    ? { label: "Settings", checked: true, run: () => s.updateTabLayout((l) => closeTab(l, SETTINGS_TAB)) }
    : { label: "Settings", checked: false, run: () => s.showSettingsTab() };
}

// The file viewer's toolbar keeps what is used while reading; the rest is here.
function fileMenu(view: { id: string }): MenuEntry[] {
  return api.filesElsewhere() ? [] : [
    { label: "Open in the default app", run: () => void api.openPath(view.id).catch(reportError("Couldn't open the file")) },
    { label: "Show in the file manager", run: () => void api.revealPath(view.id).catch(reportError("Couldn't show the file")) },
    "separator",
  ];
}

// A closed workspace tab comes back from here, ticked ones close: without it,
// the only way back to one was closing the whole group and reopening it.
/** New board and Open board ▸ (the five latest, then all of them), at the top of a pane's menu. */
function boardEntries(): MenuEntry[] {
  const boards = useApp.getState().boards;
  const open = (b: { id: string; title: string }): MenuEntry => ({ label: b.title || "Untitled board", run: () => openBoard(b.id) });
  return [
    { label: "Side by side", run: startSideBySide },
    { label: "New board", shortcut: IS_MAC ? "⌘⇧B" : "Ctrl+Shift+B", run: () => void newBoard().catch(reportError("Couldn't make the board")) },
    { label: "The Grid", run: () => void openTheGrid().catch(reportError("Couldn't make The Grid")) },
    boards.length === 0
      ? { label: "Open board", disabled: true }
      : { label: "Open board", items: [
          ...boards.slice(0, 10).map(open) as MenuItem[],
          ...(boards.length > 10 ? [{ label: "All boards…", run: () => useApp.getState().openCommandPalette() }] : []),
        ] },
    ...(phoneStandalone() ? [] : [{ label: "Import a Workings board…", run: () => void importWorkings().catch(reportError("Couldn't import the board")) } as MenuEntry]),
    { label: "New notebook", run: () => void newNotebook().catch(reportError("Couldn't start the notebook")) },
    ...(phoneStandalone() ? [] : [{ label: "Join a shared board…", run: () => useApp.getState().openShare(JOIN) } as MenuEntry]),
    { label: "Goals", run: () => openGoals() },
    { label: "Everything", run: openEverything },
    { label: "Connections", run: () => openConnections() },
    "separator",
  ];
}

function sectionMenu(): MenuEntry[] {
  const s = useApp.getState();
  const open = new Set(allGroups(s.tabLayout).flatMap((g) => g.tabs));
  // Study only belongs to study projects: listed while the active chat is in one, or once it is open. Research is opt-in, always listed.
  const study = open.has(sectionTab("study")) || inStudyProject(s);
  // Review only when it is open or the review queue is on (edits staged without it are rare and open it themselves).
  const review = open.has(sectionTab("review")) || s.appSettings.reviewQueue;
  const shown = [...DEFAULT_SECTIONS, ...(study ? ["study" as const] : []), ...(review ? ["review" as const] : []), "research" as const, "browser" as const];
  return [
    ...boardEntries(),
    ...shown.map((section): MenuEntry => {
      const tab = sectionTab(section);
      return open.has(tab)
        ? { label: SECTION_NAMES[section], checked: true, run: () => s.updateTabLayout((l) => closeTab(l, tab)) }
        : { label: SECTION_NAMES[section], checked: false, run: () => s.focusWorkspace(section) };
    }),
    "separator",
    settingsEntry(),
    { label: "Help", run: () => useApp.getState().openHelp() },
    "separator",
  ];
}

/**
 * Moving a tab or a pane into a native window of its own, or back to the
 * main one (docs/MULTI_WINDOW.md). Only in the desktop app: a browser tab or
 * the phone has no second window to give.
 */
function windowEntries(panelId: string, tab: string): MenuEntry[] {
  if (!("__TAURI_INTERNALS__" in window) || isRemote() || phoneNow()) return [];
  const tabs = allGroups(useApp.getState().tabLayout).find((g) => g.id === panelId)?.tabs ?? [];
  const fail = reportError("Couldn't move it to another window");
  return [
    "separator",
    { id: "window-tab", label: "Move tab to new window", run: () => void api.openWindow([tab]).catch(fail) },
    ...(tabs.length > 1 ? [{ id: "window-pane", label: "Move pane to new window", run: () => void api.openWindow(tabs).catch(fail) }] : []),
    ...(api.WINDOW !== "main" ? [{ id: "window-main", label: "Move tab to main window", run: () => void api.moveTab(tab, "main").catch(fail) }] : []),
  ];
}

/**
 * "Put on a board" (The Grid, step 7): this tab as a window on a board, far out a picture and zoomed in the real thing (a
 * chat's tab goes on as its live card). A workspace section goes on about the chat it shows now.
 */
function boardPutEntries(tab: string): MenuEntry[] {
  const s = useApp.getState(), chat = chatOf(tab), of = sectionOf(tab) ? s.activeChatId : null;
  if (!chat && (!windowOf(tab) || (sectionOf(tab) && !of) || phoneStandalone())) return [];
  const put = (boardId: string) => (chat ? api.addBoardCard(boardId, chat) : api.addBoardWindow(boardId, tab, of ?? "")).then(() => openBoard(boardId));
  const fail = reportError("Couldn't put it on the board");
  return [
    "separator",
    { id: "board-put", label: "Put on a board", items: [
      ...s.boards.filter((b) => !b.joined).slice(0, 10).map((b): MenuItem => ({ label: b.title || "Untitled board", run: () => void put(b.id).catch(fail) })),
      { label: "A new board", run: () => void api.createBoard(`Board: ${nameOf(tab, s).replace(/[\u2066-\u2069\u200E]/g, "")}`).then((b) => put(b.id).then(() => s.loadBoards())).catch(fail) },
    ] },
  ];
}

const MENUS: Partial<Record<string, MenuEntry[] | ((view: { id: string }) => MenuEntry[])>> = {
  sidebar: () => [...boardEntries(), ...SIDEBAR_MENU],
  chat: chatMenu,
  file: fileMenu,
  section: sectionMenu,
  board: boardMenu,
  home: boardEntries,
};

const DIRS: Record<string, "left" | "right" | "top" | "bottom"> = {
  ArrowLeft: "left", ArrowRight: "right", ArrowUp: "top", ArrowDown: "bottom",
};

/**
 * Trellis's own commands on the keys a browser has them on. Run from the
 * window rather than put in Trellis's keymap: that only hears keys while focus
 * is inside the tiles (after a click on plain text it is on the page itself),
 * it hears them before the composer does, and it matches a letter by where it
 * sits — Ctrl+W there is Ctrl+Z, undo, on a French keyboard.
 */
function commandFor(e: KeyboardEvent): Command | null {
  if (e.key === "F6" && !(e.ctrlKey || e.metaKey)) return e.shiftKey ? "panel.previous" : "panel.next";
  if (!(e.ctrlKey || e.metaKey)) return null;
  if (e.key === "Enter" && e.shiftKey) return "frame.toggle";
  if (e.key === "Tab") return e.shiftKey ? "tab.previous" : "tab.next";
  if (e.shiftKey) return null;
  if (e.key === "PageDown") return "tab.next";
  if (e.key === "PageUp") return "tab.previous";
  if (e.key.toLowerCase() === "w") return "view.close";
  return null;
}

/** A step of Ctrl+= / Ctrl+-, as a share of the split the pane is in. */
const RESIZE_STEP = 0.05;

function panelIn(n: LayoutNode | null | undefined, id: string): PanelNode | undefined {
  if (!n) return undefined;
  if (n.kind === "panel") return n.id === id ? n : undefined;
  if (n.kind === "stage") return panelIn(n.child, id);
  for (const c of n.children) {
    const p = panelIn(c, id);
    if (p) return p;
  }
  return undefined;
}

/**
 * The panes from the keyboard (0.21.0):
 *
 * - Ctrl+Arrow moves to the pane on that side; Ctrl+Shift+Arrow moves the
 *   pane itself past its neighbour on that side.
 * - Ctrl+Enter zooms the pane in front to fill the window, and again to put
 *   the others back; Ctrl+Escape zooms back out too, where Windows lets it
 *   through (it is also the Start menu's).
 * - Ctrl+= (or +) and Ctrl+- make the pane in front bigger and smaller,
 *   Ctrl+0 evens the panes out — the keys a browser zooms with, and the
 *   webview's own zoom keys are off (Tauri's default), so they are free.
 * - Ctrl+Tab, Ctrl+PageDown and back go through the pane's tabs, Ctrl+1–8
 *   pick one and Ctrl+9 the last, Ctrl+W closes it, F6 goes to the next pane.
 *
 * The keys keep their meaning where they already have one: an arrow in a
 * text field that has text in it moves the caret by word, and a Ctrl+Enter
 * the composer or an edit box used (to send or save) is theirs. Those
 * handlers run first, so a used key arrives here marked as handled.
 */
function paneKeys(e: KeyboardEvent, ws: WorkspaceHandle) {
  // A dialog or menu on top owns the keyboard (0.21).
  if (e.altKey || e.defaultPrevented || layerOpen()) return;
  const command = commandFor(e);
  if (command) {
    e.preventDefault();
    // Undo goes by itself after a while, and is past everything else by Tab.
    const undo = command === "panel.next" && [...document.querySelectorAll<HTMLElement>("[data-notice]")].at(-1);
    if (undo && !undo.contains(document.activeElement)) return undo.querySelector("button")?.focus();
    ws.run(command);
    return;
  }
  if (!(e.ctrlKey || e.metaKey)) return;
  const focused = ws.getSnapshot().focusedPanel;
  const doc = ws.getDocument();
  const nth = !e.shiftKey && /^Digit([1-9])$/.exec(e.code);
  if (nth && focused) {
    const views = (panelIn(doc.root, focused) ?? doc.floating.find((f) => f.panel.id === focused)?.panel)?.views ?? [];
    const view = nth[1] === "9" ? views[views.length - 1] : views[Number(nth[1]) - 1];
    if (view) {
      e.preventDefault();
      ws.focus(view);
    }
    return;
  }
  const grow = e.key === "=" || e.key === "+" ? 1 : e.key === "-" ? -1 : e.key === "0" || e.code === "Digit0" ? 0 : null;
  if (grow !== null) {
    e.preventDefault();
    // Zoomed in, the pane has the window and nothing beside it to trade with.
    if (!focused || ws.navigation.framed) return;
    if (grow) return (ws as Trellis).mzResize((root) => resizePanel(root, focused, grow * RESIZE_STEP));
    const root = evenPanels(doc.root);
    if (root !== doc.root) ws.setDocument({ ...doc, root });
    return;
  }
  if (e.key === "Enter" && !e.shiftKey) {
    if (ws.navigation.toggle()) e.preventDefault();
    return;
  }
  if (e.key === "Escape") {
    if (ws.navigation.framed) {
      e.preventDefault();
      ws.navigation.overview();
    }
    return;
  }
  const dir = DIRS[e.key];
  if (!dir) return;
  const field = (e.target as HTMLElement | null)?.closest?.("input, textarea, [contenteditable='true']") as HTMLInputElement | null;
  if (field && (field.value ?? field.textContent ?? "") !== "") return;
  const from = ws.getSnapshot().focusedPanel;
  const to = from ? neighbour(from, dir) : null;
  if (!from || !to) return;
  e.preventDefault();
  if (e.shiftKey) {
    ws.dock(from, { beside: to, edge: dir });
    return;
  }
  ws.focus(to);
  // Into the pane's text box, if it has one, so typing carries on there.
  requestAnimationFrame(() => {
    const selected = ws.views().find((v) => v.panelId === to && v.selected);
    const surface = [...document.querySelectorAll<HTMLElement>('[data-trellis-part="surface"]')].find((el) => el.dataset.view === selected?.id);
    surface?.querySelector<HTMLTextAreaElement>("textarea")?.focus();
  });
}

/** Tab goes along the panes as they are seen (nextInPanes). */
function paneTab(e: KeyboardEvent, ws: WorkspaceHandle) {
  if (e.key !== "Tab" || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || layerOpen()) return;
  const layer = document.querySelector<HTMLElement>(".trellis-layer"), doc = ws.getDocument();
  if (!layer) return;
  const parts = [...layer.children] as HTMLElement[];
  const boxes = [...panelsIn(doc.root), ...(doc.floating ?? []).map((f) => f.panel)].flatMap((p) => parts.filter((b) => b.dataset.panel === p.id || b.dataset.view === p.selected));
  const next = nextInPanes(document.activeElement ?? document.body, e.shiftKey, layer, boxes);
  if (!next) return;
  e.preventDefault();
  next.focus();
}

const panelsIn = (n: LayoutNode | null | undefined): PanelNode[] =>
  !n ? [] : n.kind === "panel" ? [n] : n.kind === "stage" ? panelsIn(n.child) : n.children.flatMap(panelsIn);

/** The nearest pane on one side of another, by the edges they face. */
function neighbour(panelId: string, dir: "left" | "right" | "top" | "bottom"): string | null {
  const rects = [...document.querySelectorAll<HTMLElement>('[data-trellis-part="panel"]')]
    .map((el) => ({ id: el.dataset.panel ?? "", r: el.getBoundingClientRect() }))
    .filter((p) => p.id && p.r.width > 0);
  const from = rects.find((p) => p.id === panelId)?.r;
  if (!from) return null;
  const across = dir === "left" || dir === "right";
  let best: { id: string; score: number } | null = null;
  for (const { id, r } of rects) {
    if (id === panelId) continue;
    // How far it is in that direction, edge to edge; behind it does not count.
    const gap =
      dir === "left" ? from.left - r.right
      : dir === "right" ? r.left - from.right
      : dir === "top" ? from.top - r.bottom
      : r.top - from.bottom;
    if (gap < -4) continue;
    // How far it is off the line, centre to centre.
    const off = across
      ? Math.abs((r.top + r.bottom) / 2 - (from.top + from.bottom) / 2)
      : Math.abs((r.left + r.right) / 2 - (from.left + from.right) / 2);
    const score = Math.max(gap, 0) + off * 2;
    if (!best || score < best.score) best = { id, score };
  }
  return best?.id ?? null;
}

/** Scroll a tab strip just far enough to show its selected tab. */
function revealSelected(list: HTMLElement) {
  const tab = list.querySelector<HTMLElement>('[aria-selected="true"]');
  if (!tab) return;
  const left = tab.offsetLeft - list.offsetLeft;
  if (left < list.scrollLeft) list.scrollLeft = Math.max(0, left - 8);
  else if (left + tab.offsetWidth > list.scrollLeft + list.clientWidth) list.scrollLeft = left + tab.offsetWidth - list.clientWidth + 8;
}

/** One view's content, with its tab's name kept current. */
// The first frame of a start draws the shell, the sidebar and the tab in focus; the other panes come in the frames just after,
// and tabs behind others in spare moments, one at a time (so does a tab opened behind later). Drawn once, a tab stays drawn.
let starting = true, ending = false;
const waiting: { draw: () => void; soon: boolean }[] = [];
let drawing = false;
function drawLater(draw: () => void, soon: boolean) {
  waiting.splice(soon ? waiting.filter((w) => w.soon).length : waiting.length, 0, { draw, soon });
  if (drawing) return;
  drawing = true;
  const idle = (f: () => void) => (window.requestIdleCallback ?? ((g: () => void) => window.setTimeout(g, 50)))(f);
  const next = () => {
    starting = false;
    const w = waiting.shift();
    if (!w) { drawing = false; return; }
    startTransition(w.draw);
    if (waiting[0]?.soon) window.setTimeout(next); else idle(next);
  };
  afterPaint(() => (waiting[0]?.soon ? next() : idle(next)));
}
const firstFrame = (tab: string) => tab === SIDEBAR_TAB || tab === focusedGroup(useApp.getState().tabLayout).active;

function Tile({ render }: { render: (tab: string) => ReactNode }) {
  const view = useView();
  const name = useApp((s) => titled(nameOf(view.id, s)));
  useViewTitle(name);
  if (!ending) { ending = true; afterPaint(() => { starting = false; }); }
  const [drawn, setDrawn] = useState(() => view.visible && (!starting || firstFrame(view.id)));
  const now = drawn || (view.visible && !starting);
  useEffect(() => {
    if (drawn) return;
    if (now) return void setDrawn(true);
    let live = true;
    drawLater(() => { if (live) setDrawn(true); }, view.visible);
    return () => { live = false; };
  }, [drawn, now, view.visible]);
  return <TileBody tab={view.id} render={render} drawn={now} />;
}

/** On its own so that picking a tab (which changes the view) does not draw its content again. */
const TileBody = memo(function TileBody({ tab, render, drawn }: { tab: string; render: (tab: string) => ReactNode; drawn: boolean }) {
  const section = sectionOf(tab);
  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden">
      {!drawn ? null : tab === SIDEBAR_TAB ? <Sidebar />
        : tab === SETTINGS_TAB ? <SettingsView />
        : tab === EVERYTHING_TAB ? <EverythingView />
        : section ? <SectionView section={section} />
        : render(tab)}
    </div>
  );
});

/** A workspace section as a pane of its own, about the chat in front. */
function SectionView({ section }: { section: Section }) {
  const chatId = useSettledChatId();
  const pendingPlan = useApp((s) => (chatId ? !!s.pendingPlanByChat[chatId] : false));
  const studyId = useApp((s) => (section === "study" ? studyInFront(s) : null));
  const due = useStudyDue(studyId);
  useViewBadge((section === "plan" && pendingPlan) || due ? true : null);
  // Behind another tab Context only polls (every 5 s) and re-reads everything when shown. Terminals stays
  // mounted to keep its selection and unsent input, and pauses its own polling.
  const visible = useView().visible;
  if (!visible && section === "context") return null;
  // A study project is set up before its first chat: its sources go in here.
  if (studyId && !chatId) return <div className="flex min-h-0 flex-1 flex-col bg-[var(--color-panel)]"><StudySection projectId={studyId} /></div>;
  if (!chatId) {
    return (
      <EmptyState icon={SECTIONS.find((t) => t.id === section)?.icon} title={SECTION_NAMES[section]} className="flex-1">
        {NO_CHAT[section]}
      </EmptyState>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col bg-[var(--color-panel)]">
      {section === "review" && <ReviewBadge chatId={chatId} />}
      <SectionBody chatId={chatId} section={section} />
    </div>
  );
}

/** A click on a chat's tab puts you in its message box, as a click on its row in the sidebar does. */
function toChat(e: React.MouseEvent) {
  const tab = (e.target as HTMLElement).closest<HTMLElement>('[data-trellis-part="tab"]'), chat = tab && chatOf(tab.dataset.view ?? "");
  if (chat && lastPress.mouse && !(e.target as HTMLElement).closest('[data-trellis-part="tab-close"]')) backToComposer(chat, true);
}

/** The pane to the whole window and back (Ctrl+Shift+Enter, or a double-click on the bar). Nothing to show with one pane open. */
function MaximizeButton({ ws, tab }: { ws: WorkspaceHandle; tab: string }) {
  const pane = useApp((s) => (allGroups(s.tabLayout).length > 1 ? groupOf(s.tabLayout, tab)?.id : undefined));
  const on = useSyncExternalStore(ws.subscribe, () => ws.getSnapshot().framed === pane);
  if (!pane) return null;
  const Icon = on ? Minimize2 : Maximize2;
  const label = on ? "Restore size" : "Maximise";
  return (
    <button onClick={() => ws.navigation.toggle(pane)} aria-label={label} title={`${label} (${formatCombo("Mod+Shift+Enter")})`} className={`mz-maximize flex shrink-0 items-center rounded p-1 ${CHROME_QUIET}`}>
      <Icon size={12} />
    </button>
  );
}

/**
 * "»" after a crowded tab strip (BT 9 suggestion 3): the tabs it has cut off,
 * by name. Picking one makes it the pane's tab through the app's layout, the
 * same layout /api/layout reads and sets. Shown only while something is cut.
 */
function TabOverflow({ ws, tab }: { ws: WorkspaceHandle; tab: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  // It goes with its tab to another pane, whose strip it then measures.
  const pane = useApp((s) => groupOf(s.tabLayout, tab)?.id);
  const [cut, setCut] = useState<string[]>([]);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const strip = ref.current?.closest('[data-trellis-part="tabbar"]')?.querySelector<HTMLElement>('[data-trellis-part="tabs"]');
    if (!strip) return;
    let whole = true; // the tab in front was all in sight, last measured
    const measure = () => {
      const tabs = [...strip.querySelectorAll<HTMLElement>('[data-trellis-part="tab"]')], box = strip.getBoundingClientRect(), rects = tabs.map((t) => t.getBoundingClientRect());
      const ids = clippedTabs(box, rects).map((i) => tabs[i].dataset.view ?? "");
      whole = !ids.includes(tabs.find((t) => t.getAttribute("aria-selected") === "true")?.dataset.view ?? "");
      // Less than an icon of it in sight: it is in the list, and half a mark beside the tab in front only looks broken.
      tabs.forEach((t, i) => t.toggleAttribute("data-sliver", clippedTabs(box, [rects[i]]).length > 0 && Math.min(rects[i].right, box.right) - Math.max(rects[i].left, box.left) < 24));
      setCut((was) => (was.join("\n") === ids.join("\n") ? was : ids));
    };
    // The tab in front grew (a new chat got its name) or the strip shrank: its end, with the ✕, stays in sight. Not once the
    // user has scrolled it away.
    const fit = () => {
      const t = strip.querySelector('[data-trellis-part="tab"][aria-selected="true"]')?.getBoundingClientRect(), box = strip.getBoundingClientRect();
      if (t && whole) strip.scrollLeft += Math.min(Math.max(0, t.right - box.right), t.left - box.left);
      measure();
    };
    // Never in the middle of a change: reading sizes there made the page lay itself out an extra time on every chat switch.
    const ro = new ResizeObserver(fit); // measures once by itself, after layout
    ro.observe(strip);
    let frame = 0;
    const mo = new MutationObserver(() => { cancelAnimationFrame(frame); frame = requestAnimationFrame(fit); });
    mo.observe(strip, { childList: true, subtree: true, characterData: true });
    strip.addEventListener("scroll", measure, { passive: true });
    return () => { cancelAnimationFrame(frame); ro.disconnect(); mo.disconnect(); strip.removeEventListener("scroll", measure); };
  }, [pane]);
  const pick = (tab: string) => {
    setOpen(false);
    useApp.getState().updateTabLayout((l) => {
      const g = groupOf(l, tab);
      return g ? focusGroup(activate(l, g.id, tab), g.id) : l;
    });
    // The strip redraws under the menu, taking the » it would hand focus back to.
    requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-trellis-part="tab"][data-view="${CSS.escape(tab)}"]`)?.focus());
  };
  return (
    <span ref={ref} className="flex shrink-0 items-center">
      {cut.length > 0 && (
        <button
          onClick={() => setOpen((o) => !o)}
          aria-haspopup="menu"
          aria-expanded={open}
          title={`${cut.length} more tab${cut.length === 1 ? "" : "s"}`}
          className={`flex items-center rounded px-1 py-0.5 text-xs ${open ? CHROME_ACTIVE : CHROME_QUIET}`}
        >
          <ChevronsRight size={13} />
          <span className="tabular-nums">{cut.length}</span>
        </button>
      )}
      <Popover
        open={open && cut.length > 0}
        onClose={() => setOpen(false)}
        anchorRef={ref}
        align="end"
        className="min-w-[12.5rem] max-w-[20rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div role="menu" aria-label="More tabs">
          {cut.map((tab) => (
            <button
              key={tab}
              role="menuitem"
              onClick={() => pick(tab)}
              // Middle-click closes it, as on the strip, through the same guard as its ✕.
              onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }}
              onAuxClick={(e) => { if (e.button === 1) void ws.close(tab); }}
              className="block w-full truncate px-3 py-1.5 coarse:min-h-10 text-left text-xs hover:bg-[var(--color-panel-hover)]"
            >
              {nameOf(tab, useApp.getState())}
            </button>
          ))}
        </div>
      </Popover>
    </span>
  );
}

function TabIcon() {
  const tab = useView().id;
  if (tab === SIDEBAR_TAB) return <PanelLeft size={12} />;
  if (tab === SETTINGS_TAB) return <Settings size={12} />;
  if (tab === EVERYTHING_TAB) return <Library size={12} />;
  const section = sectionOf(tab);
  // The name as a tooltip: a narrow sections pane shows its tabs as icons alone (styles.css).
  if (section) return <span className="inline-flex" title={SECTION_NAMES[section]}>{SECTIONS.find((s) => s.id === section)?.icon}</span>;
  const study = studyOf(tab);
  const { Icon, color } = chatOf(tab)
    ? { Icon: MessageSquare, color: undefined }
    : tab === HOME_TAB
      ? { Icon: Plus, color: undefined }
      : study
        ? { Icon: study.kind === "review" ? Repeat : GraduationCap, color: "var(--color-accent)" }
        : planOf(tab)
          ? { Icon: ClipboardList, color: "var(--color-accent)" }
        : boardOf(tab)
          ? { Icon: PenLine, color: "var(--color-accent)" }
        : goalOf(tab)
          ? { Icon: Flag, color: "var(--color-accent)" }
        : iconFor(tab.slice(Math.max(tab.lastIndexOf("/"), tab.lastIndexOf("\\")) + 1));
  return <Icon size={12} style={color ? { color } : undefined} />;
}

type Target = { panelId: string | null; zone: DropZone; rect: DOMRect };

/** The pane under the pointer: its middle joins it, an edge splits it. */
function hit(x: number, y: number, host: HTMLElement | null): Target | null {
  const panel = document.elementsFromPoint(x, y)
    .map((el) => el.closest<HTMLElement>('[data-trellis-part="panel"]'))
    .find((el) => el && host?.contains(el));
  if (!panel) {
    // Nothing open: the whole column is the drop.
    const r = host?.getBoundingClientRect();
    return r && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom && !host!.querySelector('[data-trellis-part="panel"]')
      ? { panelId: null, zone: "center", rect: r }
      : null;
  }
  const r = panel.getBoundingClientRect();
  return { panelId: panel.dataset.panel ?? null, zone: dropZone(r, x, y), rect: r };
}

function DropPreview({ target: { rect: r, zone } }: { target: Target }) {
  const half = { left: { w: 0.5, h: 1, x: 0, y: 0 }, right: { w: 0.5, h: 1, x: 0.5, y: 0 }, top: { w: 1, h: 0.5, x: 0, y: 0 }, bottom: { w: 1, h: 0.5, x: 0, y: 0.5 }, center: { w: 1, h: 1, x: 0, y: 0 } }[zone];
  return (
    <div
      className="pointer-events-none fixed z-40 grid place-items-center rounded border-2 border-[var(--color-accent)] bg-[var(--color-accent)]/15 transition-all duration-100"
      style={{ left: r.left + half.x * r.width, top: r.top + half.y * r.height, width: half.w * r.width, height: half.h * r.height }}
    >
      {/* What the drop does, worded as Trellis's own drops are (styles.css draws both alike). */}
      <span className="mz-drop-label">{zone === "center" ? "Add as tab" : "Open beside"}</span>
    </div>
  );
}

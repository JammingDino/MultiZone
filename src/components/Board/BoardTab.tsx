import { fileBase } from "@/lib/exportText";
import { liveChats, liveProjects } from "@/lib/archive";
import { mayAsk, pictureRules, showOnce, webSite } from "@/lib/webPictures";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { useInFront } from "@/lib/paneChat";
import { useSame } from "@/lib/useSame";
import { createPortal } from "react-dom";
import { CircleStop, Flag, List, Bell, CircleDollarSign, LayoutDashboard, AppWindow, Globe, TerminalSquare, Ellipsis, SlidersHorizontal, ChevronDown, ChevronUp, Expand, PanelsTopLeft, Pointer, Users, RectangleHorizontal, Activity, Cable, ArrowBigRight, RotateCcw, Waypoints, NotebookPen, ArrowUpRight, CircleDot, Gauge, PenLine, Pipette, BringToFront, Copy, Crosshair, FlipHorizontal2, FlipVertical2, Frame, Group, SendToBack, Ungroup, History, Info, Mic, Pause, Play, Presentation, X, ChevronLeft, ChevronRight, BoxSelect, Calculator, Sigma, Circle, CornerDownRight, Diamond, DraftingCompass, Eraser, Grid3x3, Hand, Highlighter, Lasso, FileText, Maximize2, MoreHorizontal, MessageSquarePlus, MessageSquare, MoveHorizontal, Network, Pen, Redo2, Ruler, Shapes, Square, Zap, StickyNote, Trash2, Type, Undo2, Workflow, Scissors, ClipboardPaste, Lock, LockOpen, AlignStartVertical, AlignCenterVertical, AlignEndVertical, AlignStartHorizontal, AlignCenterHorizontal, AlignEndHorizontal, AlignHorizontalSpaceAround, AlignVerticalSpaceAround, Bookmark, BookmarkPlus, ZoomIn, ZoomOut, Pencil, MousePointer2, Check, Equal, Hexagon, Spline, RotateCw, Search, Link2, Link2Off, ImageDown, Triangle, Slash, MoveUpRight, Minus, Plus, Package, GripHorizontal, LayoutGrid, Folder } from "lucide-react";
import { open as pickFile } from "@tauri-apps/plugin-dialog";
import { useShallow } from "zustand/react/shallow";
import { cardScale, useApp } from "@/store/app";
import { inkOn } from "@/lib/color";
import { openPacks } from "@/lib/packs";
import { takeAhead } from "@/lib/boardAhead";
import { whenSeen } from "@/lib/appActivity";
import * as api from "@/lib/tauri";
import { plainError, rawError } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { isModEnter, lastPress, rovingKeyDown, rovingTab, tabbables, wrapTab } from "@/lib/keyboard";
import { typesetIn } from "@/lib/boardTex";
import { PRESSURE_AMOUNT, withAmount, wrapText, bendPoint, bendTo, connectorPath, calibrate, inlineTex, attachDim, fmtArea, pathLen, polyArea, constrainDrag, fmtLen, rulerGeometry, bounds, bindEnds, bindable, cleanItems, undrawn, cloneItems, cornerAt, turnHandleAt, ensureId, labelPoint, mathKey, mathSizes, relink, within, fitClear, type Clear, fitView, isFlowchart, itemsText, itemWords, rubAlong, hits, inBox, inLasso, moveItem, resizeBy, scaleItem, toBoard, unionBox, zoomAt, type Box, type View } from "@/lib/board";
import { arcPoints, momentArrow } from "@/lib/boardArc";
import { growTree, snapAt, SNAP_WORD, GRID_STEP, flipItems, frameAround, framesOf, guideTargets, insideFrames, reorder, snapGrid, snapMove, isOneGroup, toggleGroup, withGroups, type Guide, type GapMark } from "@/lib/boardArrange";
import { restyle, cropImages, uncrop, repeatItems, rotateAbout, turnItems, HIGHLIGHT, MARKER_O, SIZES, alignItems, lookOf, paintLook, type Look, hasInk, hasText, hasWidth, lockItems, recolour, scaleBy, sharedInk, sizeTo, thicken, unitsOf, type Align } from "@/lib/boardStyle";
import { findText, hitsNow, nextHit, placeOf, type Hit } from "@/lib/boardSearch";
import { oneAtATime } from "@/lib/oneAtATime";
import { findInBoardPdfs } from "./pdfFind";
import { closeTab, isShowing, openBeside } from "@/lib/tabLayout";
import { isNotFound } from "@/lib/goneIsDone";
import { EmptyState } from "@/components/common/EmptyState";
import { MAX_PENS, cleanPens, isPen, savePen } from "@/lib/boardPens";
import { AddPanel } from "./AddPanel";
import { addGroups, addSections, landing } from "./addMenu";
import { BoardMenu, type MenuItem, type MenuModel, type MenuSection } from "./BoardMenu";
import { boardPng } from "./exportPng";
import { ExportDialog } from "./ExportDialog";
import { boardPdf } from "./pdfCtx";
import { saveBytesFile } from "@/lib/saveFile";
import { useBackDismiss } from "@/lib/useBackDismiss";
import { pdfPages, pdfWithJpeg } from "@/lib/pdfOnePage";
import { phoneStandalone } from "@/lib/remote/phone";
import { splitDrop } from "@/lib/dropPaths";
import { WritingStrip, openBox, type StripBox, type StripHost } from "./WritingStrip";
import { KNOB_R, followEdge, knobAt, paintReadout, paintSnap, paintStencil, snapTurn, stencilHit, type Stencil, type StencilHit, type StencilKind } from "@/lib/stencil";
import { PageStrip } from "./PageStrip";
import { LookBar, MoreMenu, MoreSheet, NeedCount, useAsks, type More } from "./BoardMore";
import { giveWay, type BoardPanels } from "@/lib/boardPanels";
import { HistoryPanel } from "./HistoryPanel";
import { useBoardOptions } from "@/components/Sidebar/BoardOptions";
import { boardPhone, phoneNow } from "@/lib/mobileLayout";
import { MOD_KEY } from "@/lib/shortcuts";
import { boardTime } from "@/lib/speed";
import { clipWords, isOurs, putClip, readClip, wrapWords } from "@/lib/boardClip";
import { NotebookCard, NotebookView, type NoteBoard } from "./notebook/card";
import { NotebookNow } from "./notebook/now";
import { FRESH, LIVE, OPEN, cardOf, cardless, saidAt, tierOf } from "@/lib/notebookCard";
import { boardUp, noteOf, watchNotes } from "@/lib/notebooks";
import { askFor, pause as pauseNote } from "@/lib/notebookPlayer";
import { pageRecs } from "@/lib/notebookRec";
import { isEmptyNotebook } from "@/lib/notebookEmpty";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { useBoardSound } from "./useBoardSound";
import { applySteps, asHeld, deltaOf, joinPages, newPageId, openLists, normPages, packBlob, packDelta, pageName, placeWanted, replayFrame, splitPages, type BoardPage, type RecEvent } from "@/lib/boardPages";
import { holdPictures, sharpen } from "./sharpPdf";
import { Held, carries, muchInk, restOf, toOf, type Carry, type Mat } from "@/lib/boardHeld";
import { LiveSync, Unheard, type Sent, isStale, indexOfItem, merge3, keyOf, mergeKnown, mergePages, mergeStep, named, oneOfEach, sameList, withIds } from "@/lib/boardLive";
import { applyUnsaved, dropUnsaved, keepUnsaved, leftUnsaved, packUnsaved, readUnsaved, unsavedKey, type Unsaved } from "@/lib/boardUnsaved";
import { paintCursors, throttleLast, type SeenCursor } from "./livePaint";
import { BoardShareButton, JOIN, JoinedBadge, makeEditableCopy } from "@/components/Chat/ShareChat";
import type { ChatShare } from "@/lib/types";
import { HAND_FONT, NOTE_FONT, NOTE_LINE, NOTE_PAD, oldInk, paintGrid, paintItem, paperFill, printBox, onImageLoaded, knownPicture, setNamePx, setPictureSource, wrap } from "./paint";
import { Scene, boxOf, itemBox, mathsIn } from "./scene";
import { LiveInk } from "./liveInk";
import { paintSelection, type Theme } from "./overlay";
import { Camera, keepTrail, letGoSpeed, notched } from "@/lib/boardCamera";
import { HIGHLIGHTER_COLOURS, PEN_COLOURS, PEN_COLOURS_DARK, PAPERS, PAPER_COLOURS, PRESSURES, densify, isLight, isScribble, liveAmount, pressureCurve, recognise, relaxPx, settle, smoothStep, xyOf } from "@/lib/ink";
import { GROUPS as SYM_GROUPS, ORDER, STRIP, SYMBOLS, defOf, labelAt, makeSymbol, nextName, pinsOf, spanning, squareUp, swapKind, type Group as SymGroup, type Part } from "@/lib/symbols";
import { calcLines, latexOf, walkLines } from "@/lib/calc";
import { VIEW3, GRAPH_PAD, sampleGraph, arcThrough3 } from "@/lib/graph";
import { PHONE_OPENS_BYTES, isFullError, mb, raiseTo, roomLine, slowSave, triedBytes } from "@/lib/boardRoom";
import { BoardInfo } from "./BoardInfo";
import { ChatStarter } from "./ChatStarter";
import { askable, askedWords, intoCard, ownArrow, tieAsked } from "@/lib/handover";
import { handoverParts } from "@/components/Chat/Handover";
import { setBoardBack } from "@/lib/boardBack";
import { syncEmptyFills } from "./emptyFills";
import { GoalSheet, NeedsSheet, Sheet } from "./PhoneSheets";
import { BoardFlow } from "./flow/canvas";
import { FlowSheet } from "./flow/list";
import { blankConfig } from "@/components/Settings/AutomationSource";
import { byGoals } from "@/lib/automationRows";
import { anchor as flowAnchor, fromTrigger, needs as flowSize, places as flowPlaces } from "./flow/model";
import type { FlowApi, FlowBoard } from "./flow/store";
import { firstView, halfSeen, leaveIn, leftFar, leftIn, openingView, placesOf, placeView, wholeCards } from "@/lib/boardPlaces";
import { reachable } from "@/lib/approvalHere";
import { ChatCards, autoFor, goalFor, type FlowHost, dressCard, markSeen, restage, type CardRow, type LiveCard, type NoteHost, type ReviewCard } from "./chatCards";
import { part } from "@/lib/part";
import { CARD_RADIUS, USE_MIN, usedBox, WIDGET_SIZE, WINDOW_SIZE, chatsByState, freeSpot, goalSize, landingView, READ_MIN, needsOrder, onCards, overCards, readingView, widgetTitle, windowOf } from "@/lib/gridCards";
import { openGoals } from "@/components/Goals/openGoals";
import type { GoalSummary } from "@/lib/goals";
import { GRID_LOOKS, lookOf as cardLook, worn, wornLook } from "@/lib/gridTheme";
import { ChatInCard, WindowInCard } from "@/components/Chat/ChatPanel";
import { layerOpen } from "@/lib/useDismissOnEscape";
import { inkPressure, laserWidth, percentOr, pressureAmount, pressurePatch, penAhead, DOUBLE_GUARD, GRAB_GRACE, MOVE_SLOP, TAP_MS, axisLock, dragSlop, endPx, handlePx, hitPx, isDoubleTap, settleTurn, tapSlop, turnPx, isEraserEnd, type Tap } from "@/lib/boardFeel";
import { boardPending, zoneHasBoards, type BoardRef } from "@/lib/attachmentParts";
import { HOME_TAB, allGroups, boardTab, chatTab, goalOf, openTab, sectionOf, showBeside, type Section } from "@/lib/tabLayout";
import type { AppSettings, Board, BoardAuto, BoardGoal, BoardChat, BoardGraph, BoardNotebook, BoardPen, BoardItem, BoardMath, BoardShape, BoardStroke, BoardUnit, BoardWidget, Trigger, TriggerKind, WidgetFilter, WidgetKind, Notebook } from "@/lib/types";
import { zoneById } from "@/lib/zoneById";
import { smoothScroll } from "@/lib/smoothScroll";
const ReviewBody = part("This question", () => import("./ReviewCards").then((m) => m.ReviewBody)); // what waits for your yes, beside its card (The Grid, step 5)

setPictureSource((hash) => api.getBoardPicture(hash).then((p) => p.src)); // a board is read with its pictures beside it (getBoard)

type Stroke = BoardStroke & { t: "stroke"; at?: number; d?: number };

/** What "ink" is on this paper: the theme's text, or dark or light to suit a coloured sheet. */
/** The locked items of a list, found once per list (a frame must not walk 20,000 strokes for a padlock). */
const lockedLists = new WeakMap<BoardItem[], BoardItem[]>();
const lockedOf = (items: BoardItem[]) => { let l = lockedLists.get(items); if (!l) lockedLists.set(items, (l = items.filter((i) => i.lk))); return l; };
const linkedLists = new WeakMap<BoardItem[], BoardItem[]>();
const linkedOf = (items: BoardItem[]) => { let l = linkedLists.get(items); if (!l) linkedLists.set(items, (l = items.filter((i) => i.ln))); return l; };
const BADGE_R = 11; // the link badge's radius, screen px
/** Where a linked item's badge sits on screen (just off its top right corner), or null when the item is too small there to wear one. */
const badgeAt = (it: BoardItem, v: View): [number, number] | null => {
  const b = itemBox(it);
  return (b[2] - b[0]) * v.z < 18 && (b[3] - b[1]) * v.z < 18 ? null : [b[2] * v.z + v.x + 4, b[1] * v.z + v.y - 4];
};
const inkOf = (cv: HTMLElement, paperColor: string) => {
  const light = isLight(paperColor);
  return light === null ? getComputedStyle(cv).getPropertyValue("--color-text").trim() || "#000" : light ? "#111827" : "#e5e7eb";
};
const readTheme = (cv: HTMLElement, paperColor: string): Theme => {
  const css = getComputedStyle(cv), c = (n: string, or: string) => css.getPropertyValue(n).trim() || or;
  return { accent: c("--color-accent", "#3b82f6"), bg: c("--color-bg", "#fff"), ink: inkOf(cv, paperColor) };
};

let penHere: boolean | null = null;
/** A pen has touched a board on this device (kept on the device, not in the settings: another may have none). */
const penSeen = (now = false) => {
  try {
    penHere ??= localStorage.getItem("mz.board.pen") === "1";
    if (now && !penHere) { penHere = true; localStorage.setItem("mz.board.pen", "1"); }
  } catch { penHere = penHere || now; }
  return penHere;
};

/** This window's name in `boards-changed`, so it skips reloading what it saved itself. */
const SOURCE = `w${Math.random().toString(36).slice(2)}`;
/** "ink" is the theme's text colour, so a board reads in light and dark. */
const FIVE = "grid grid-cols-5 items-center justify-items-center gap-y-1.5"; // the style panel's dots and sizes, in one set of columns
const COLOURS = PEN_COLOURS;
/** The original's palette on a dark board: the same hues, lighter. */
const COLOURS_DARK = PEN_COLOURS_DARK;
const NEW_FLOW = "flowchart TD\n  A[Start] --> B[Next]";
const ERASER_PX = 13; // the original's 26 wide eraser, in screen pixels at any zoom
const SAVE_MS = 40; // a change is saved this soon, however fast the next follows; a board slow to save waits 20 times as long as its saves take
const SAVE_MAX = 500; // and never longer, nor put off longer while the pen is down: what a kill of the app can take is this and the save under way
/** The zoom a board opens at: as big as the rest of the app, so 150% on a 4K screen, where 100% is a small note a long way off. */
const openZoom = () => cardScale();
/** Where the view goes so card `b` can be used, clear of the bars (`c`): "big enough to read" is as much bigger as the cards' words are. */
const readAt = (b: { x: number; y: number; w: number; h: number }, cv: HTMLCanvasElement, v: View, c: Clear, min?: [number, number]): View | null => {
  const k = openZoom(), to = readingView(b, cv.clientWidth / k, cv.clientHeight / k, { x: v.x / k, y: v.y / k, z: v.z / k }, { l: c.l / k, t: c.t / k, r: c.r / k, b: c.b / k }, 48, min);
  return to && { x: to.x * k, y: to.y * k, z: to.z * k };
};
/** Presenting: the view of the frame `at` on this page (down the board, left to right), or of the whole page when it has none or `at` is -1. */
const presentFit = (items: BoardItem[], at: number, cv: HTMLCanvasElement | null) => { const f = framesOf(items)[at]; return fitView(f ? [f] : items, cv?.clientWidth ?? 0, cv?.clientHeight ?? 0, 24, 4); };
const LASER = "#ef4444";
const LASER_LIFE = 900; // the laser's trail fades over this, as the original's
const MATH_STEP = 3; // formulas out of view typeset in one frame
const HIDDEN_KEEP_MS = 20_000; // going back and forth between two boards stays instant
const INK_FADE_MS = 2500; // the ink drawn while presenting is gone this long after the pen lifts
const SHEET = 0.52; // how much of the board the Add sheet covers on a phone
type Tool = "chat" | "radius" | "diameter" | "mpath" | "marea" | "wire" | "polyline" | "force" | "moment" | "circle" | "line" | "arrow" | "triangle" | "polygon" | "arc" | "measure" | "laser" | "frame" | "pen" | "highlighter" | "eraser" | "pan" | "select" | "lasso" | "text" | "note" | "node" | "rect" | "ellipse" | "diamond" | "connector" | "elbow" | "dim" | "ruler" | "angle" | "symbol" | "graph" | "math";
/** Tools that draw a box (Shift squares it, Alt draws it from the centre); the rest draw a line (Shift: 15 degree steps). */
/** Tools drawn a corner at a time (press, drag, lift; tap the last point or Enter to finish): the polyline, and measuring a path or an area. */
const POLY_TOOLS: string[] = ["polyline", "mpath", "marea"];
/** Tools whose first drag is not yet the thing drawn, or is only a reading. */
const TWO_STEP: string[] = [...POLY_TOOLS, "angle", "arc", "measure", "node"];
/** How far down `box` an element starts, in the box's own px. */
/** A straight line or arrow (not a connector's elbow or a polyline): selected, it shows its two ends and no box, as the original's. */
const inField = (e: React.SyntheticEvent) => !!(e.target as HTMLElement).closest?.("input, textarea, select, [contenteditable]");
const bareLine = (it: BoardItem | undefined) => it?.t === "shape" && (it.k === "line" || it.k === "arrow") && !it.r && !it.pts;
/** Tools whose points land on the ends, corners, middles and edges of what is near (Settings: Snap to points), as the original's shape, dimension and measure tools. */
const SNAP_TOOLS: string[] = ["dim", "ruler", "angle", "measure", "mpath", "marea", "line", "arrow", "polyline", "force", "node", "rect", "ellipse", "circle", "diamond", "triangle", "polygon", "arc", "symbol", "wire"];
const BOX_TOOLS: string[] = ["node", "rect", "ellipse", "circle", "diamond", "triangle", "polygon", "graph", "symbol", "frame"];
const SHAPE_TOOLS = ["radius", "diameter", "mpath", "marea", "wire", "polyline", "force", "moment", "circle", "line", "arrow", "triangle", "polygon", "arc", "measure", "node", "rect", "ellipse", "diamond", "connector", "elbow", "dim", "ruler", "angle", "symbol", "graph", "frame"] as const;
/** One board unit is this many of each unit on a printed page at 100% (a CSS pixel is 1/96 inch). */
const UNIT_PER_PX: Record<BoardUnit, number> = { px: 1, mm: 25.4 / 96, cm: 2.54 / 96, in: 1 / 96 };
/** A text box or note being typed into; `i` is its place in the items, or -1 for a new one. */
type Edit = { i: number; kind: "text" | "note" | "label" | "math"; x: number; y: number; w: number; h: number; s: string; /** a new text box's width, dragged out with the text tool */ fw?: number };
const NOTE_BG = "#ffe58a"; // the original's note yellow
/** A sticky note's pastels, the original's eight: yellow, green, blue, pink, orange, purple, grey, teal. */
const NOTE_COLOURS = [NOTE_BG, "#c7f0d8", "#cfe3ff", "#ffd6e7", "#ffd9b3", "#e2d9ff", "#e8eaee", "#c8f0f0"];
/** What Copy took, kept for the page so a paste can land on another board. */
const clip = { items: [] as BoardItem[], n: 0, text: "" };
const holdItems = (items: BoardItem[]) => { Object.assign(clip, { items, n: 0, text: clipWords(items) }); void putClip(clip.text); };
/** The look Copy style took, kept for the page like the clipboard above. */
const looks: { held: Look | null } = { held: null };
const IMAGE_MAX = 2400; // longest side kept of a pasted picture, in pixels
const IMAGE_SHOWN = 400; // longest side a pasted picture opens at, in board units
type Pt = { x: number; y: number };
const round = (n: number, k: number) => Math.round(n * k) / k;
const HOLD_MS = 550; // hold still this long at the end of a stroke to snap it to a shape
const HOLD_SLOP = 7; // screen px of wobble a hold allows
type Meta = Pick<Board, "paper" | "paperColor" | "touch" | "pressure" | "unit" | "scale">;
const META: Meta = { paper: "plain", paperColor: "", touch: "draw", pressure: "normal", unit: "px", scale: 1 };

/**
 * A board as a tab (Workings phase 1, docs/WORKINGS.md): pen, highlighter,
 * eraser and pan on an endless canvas. One finger draws; two pan and zoom.
 * Saved whole, 400 ms after each change.
 *
 * shortcut: every change redraws every stroke; fine for a page of notes, cache
 * the settled strokes in a bitmap if large boards start to lag.
 */
type Kept = { items: BoardItem[]; pages: BoardPage[]; base: BoardItem[]; basePages: BoardPage[]; rev: number; unheard?: Sent };

const ENDED = "The share has ended: this copy is read-only.";

/** A board in its tab; or, when there is no board of that id, words that say so. */
export function BoardTab({ boardId }: { boardId: string }) {
  const [gone, setGone] = useState(false);
  useEffect(() => { // it can come: a board made with that id, or one brought back
    if (!gone) return;
    const un = api.onBoardsChanged((e) => { if (e.id === boardId && !e.deleted) setGone(false); });
    return () => void un.then((f) => f());
  }, [gone, boardId]);
  if (!gone) return <OpenBoard boardId={boardId} onGone={() => setGone(true)} />;
  return <EmptyState className="min-h-0 flex-1" icon={<Pencil size={17} />} title="This board isn't here"
    action={<button type="button" className="rounded-md border border-[var(--color-border)] px-3 py-1.5 text-xs hover:bg-[var(--color-panel-hover)] coarse:min-h-11" onClick={() => useApp.getState().updateTabLayout((l) => closeTab(l, boardTab(boardId)))}>Close this tab</button>}>It was deleted, or the link to it is wrong.</EmptyState>;
}

const NOT_OPENED = "Not opened: it is a big board for this device.";

function OpenBoard({ boardId, onGone }: { boardId: string; onGone: () => void }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [strokes] = useState(() => new Held());
  const draft = useRef<Stroke | null>(null);
  const [view] = useState(() => new Camera()); // `current` is the view; setting it moves the board at once
  const scene = useRef<Scene | null>(null), inkCv = useRef<HTMLCanvasElement>(null), inkLine = useRef<LiveInk | null>(null);
  const theme = useRef<Theme | null>(null); // read again when the theme or the paper changes
  const zoomText = useRef<HTMLButtonElement>(null); // the zoom's reading, written as it changes without rendering the board's controls
  /** Each change as the page was before (`b`) and after (`a`) it: on a shared board undo merges, so it takes back only your own edit. */
  const undo = useRef<{ b: BoardItem[]; a: BoardItem[]; /** adding this page */ page?: string }[]>([]);
  const redo = useRef<{ b: BoardItem[]; a: BoardItem[]; page?: string }[]>([]);
  /** Shared live (docs/LIVE_SHARING.md, phase 2): saves merge with the guests' (`LiveSync`), and their cursors show. */
  const live = useRef<LiveSync | null>(null), soon = useRef<LiveSync | null>(null); // `soon`: shared, and live once the board is read with the ids sharing gave its items
  const cursors = useRef(new Map<string, SeenCursor>());
  const pointers = useRef(new Map<number, Pt>());
  const gesture = useRef<"crop" | "draw" | "erase" | "pan" | "pinch" | "move" | "resize" | "marquee" | "place" | "shape" | null>(null);
  const shapeDraft = useRef<BoardItem | null>(null); // the box, connector, dimension… being dragged out
  const makeDraft = useRef<(to: [number, number], from?: [number, number]) => BoardItem>(() => ({ t: "ruler", c: "ink", x1: 0, y1: 0, x2: 0, y2: 0 }));
  const findSeq = useRef(0); // a newer search ends an older one still reading PDF pages
  const findRef = useRef<{ q: string; n: number; hits: Hit[] } | null>(null);
  const polyPend = useRef<number[] | null>(null); // a polyline's corners so far, while it is being drawn
  const polyKind = useRef<Tool>("polyline");
  const arcPend = useRef<{ a: [number, number]; b: [number, number] } | null>(null); // an arc's chord, waiting for the click that sets its bulge
  const anglePend = useRef<{ x: number; y: number; x1: number; y1: number } | null>(null); // a protractor waiting for its second arm
  const mathLayer = useRef<HTMLDivElement>(null);
  const emptyHost = useRef<HTMLDivElement>(null);
  const cardsHost = useRef<HTMLDivElement>(null), cards = useRef<ChatCards | null>(null); // chats on the board, as live cards
  const [cardRows, setCardRows] = useState<CardRow[]>([]);
  const goalRows = useRef<GoalSummary[]>([]); // for "Add here…" and the Add panel
  const autoRows = useRef<Trigger[]>([]);
  const addNotes = useRef<Notebook[]>([]); // every recording, whichever board it was made on
  const [, setAddRows] = useState(0), addOn = useRef(false); // counts their loads while the panel is out, so it shows them
  useEffect(() => {
    let t = 0;
    const load = () => { window.clearTimeout(t); t = window.setTimeout(() => void api.listTriggers(true).then((l) => { autoRows.current = l.filter((x) => !byGoals(x)); if (addOn.current) setAddRows((n) => n + 1); }, () => {}), autoRows.current.length ? 2000 : 0); };
    load();
    const off = api.onTriggersChanged(whenSeen(load));
    return () => { window.clearTimeout(t); void off.then((f) => f()); };
  }, []);
  useEffect(() => {
    let t = 0;
    const load = () => { window.clearTimeout(t); t = window.setTimeout(() => void api.listGoals().then((g) => { goalRows.current = g; if (addOn.current) setAddRows((n) => n + 1); }, () => {}), goalRows.current.length ? 2000 : 0); };
    load();
    const off = api.onGoalsChanged(whenSeen(load));
    return () => { window.clearTimeout(t); void off.then((f) => f()); };
  }, []);
  const needs = useMemo(() => cardRows.filter((r) => r.state === "needs"), [cardRows]), asks = useAsks(needs.map((r) => r.chat));
  const [hop, setHop] = useState(0), [goalSheet, setGoalSheet] = useState<string | null>(null), [autoSheet, setAutoSheet] = useState<string | null>(null), [needSheet, setNeedSheet] = useState<{ chat: string; title: string } | null>(null); // a phone: where the hop bar is, the goal list, the approval screen
  const [liveCards, setLiveCards] = useState<LiveCard[]>([]); // cards whose real chat is ready (portals below)
  const [reviewCards, setReviewCards] = useState<ReviewCard[]>([]); // review cards big enough to answer on (portals below)
  const [flowHosts, setFlowHosts] = useState<FlowHost[]>([]), flows = useRef(new Map<string, FlowApi>()); // automations on the board (portals below)
  const [chatList, setChatList] = useState(false); // the phone's list of the board's chats
  const [starter, setStarter] = useState<{ bx: number; by: number; ask?: BoardItem[] } | null>(null); // the Chat tool's box, where a new chat goes; `ask`: what goes with it (Ask)
  const overCv = useRef<HTMLCanvasElement>(null), overOf = useRef<{ items: BoardItem[] | null; o: ReturnType<typeof overCards> }>({ items: null, o: { items: [], cards: [] } }); // what lies on a card, drawn again above it
  const backTo = useRef<View | null>(null), pinchFrom = useRef<View | null>(null), projRef = useRef<string | null>(null);
  const mathEls = useRef(new Map<string, HTMLElement>());
  const mathWas = useRef<{ items: BoardItem[] | null; ink: string; edit: number; dpr: number; held?: boolean }>({ items: null, ink: "", edit: -1, dpr: 0 });
  const [calc, setCalc] = useState<string | null>(null);
  const lastCalc = useRef("F = 2 kN\nL = 3 m\nF*L"); // what was typed in it comes back with it
  if (calc !== null) lastCalc.current = calc;
  const toggleCalc = () => setCalc((c) => (c === null ? lastCalc.current : null));
  const [symbol, setSymbol] = useState("resistor");
  const [symGroup, setSymGroup] = useState<SymGroup>("circuit");
  const sel = useRef<number[]>([]); // indices into the items
  const drag = useRef<{ box: Box; corner: number; from: [number, number]; moved: boolean; end?: 1 | 2 | 3; carry?: Set<number>; /** many, and moving only moves them: they are carried as one picture (lib/boardHeld.ts) */ rigid?: Set<number> | null; /** what goes along, when so much of it is ink that it goes as a picture */ many?: Set<number> | null; /** the names of what goes along */ ids?: Set<string>; targets?: Box[]; /** an Alt-drag: the board before the copies were made */ dupBase?: BoardItem[] }>({ box: [0, 0, 0, 0], corner: -1, from: [0, 0], moved: false });
  const marquee = useRef<{ from: [number, number]; pts: [number, number][]; lasso: boolean; keep?: number[] } | null>(null);
  const gaps = useRef<GapMark[]>([]); // the equal gaps a drag is spaced on
  const guides = useRef<Guide[]>([]); // the lines a drag is lined up on, while it is
  const snapMark = useRef<ReturnType<typeof snapAt>>(null); // what the pen's point snapped to, while it is down
  const [frameN, setFrameN] = useState(-1); // the same, for the buttons
  const frameAt = useRef(-1); // presenting: the frame in view on this page, or -1 for the whole page
  const taps = useRef<{ t0: number; fingers: Map<number, Pt>; live: number; most: number; moved: boolean; dead: boolean; view: View; held?: boolean; timer?: number } | null>(null);
  const editIdx = useRef(-1);
  const eraseBase = useRef<BoardItem[]>([]);
  const spaceRef = useRef(false);
  const [space, setSpace] = useState(false); // Space held: drag to pan, as in the original
  const eraseLast = useRef<[number, number] | null>(null);
  const raw = useRef<number[]>([]); // the pen's samples before smoothing
  const penWay = useRef<[number, number, number][]>([]), penTime = useRef(0); // its last few on screen and when; the newest one taken
  const snap = useRef<BoardShape | null>(null); // the shape a held stroke turned into
  const holdTimer = useRef(0);
  const holdAt = useRef<Pt>({ x: 0, y: 0 });
  const metaRef = useRef<Meta>(META);
  const editing = useRef(false);
  const ui = useRef(1); // how big the board's controls are (Settings > Boards > Panels, Button size), for handles and their reach
  const saveTimer = useRef(0);
  const frame = useRef(0);
  // Settings → Boards: read when a gesture needs them, so a change applies to a board that is open.
  const prefs = useRef(useApp.getState().appSettings);
  useEffect(() => useApp.subscribe((st) => { prefs.current = st.appSettings; }), []);
  const penList = useApp((st) => st.appSettings.boardPens);
  const shown = useApp(useShallow((st) => { const a = st.appSettings; return { tools: a.boardToolsShown, style: a.boardStyleShown, more: a.boardStyleMore, top: a.boardTopShown, bottom: a.boardBottomShown, clear: a.boardClear, touch: a.boardTouch, size: a.boardControlSize, pressure: pressureAmount(a), smooth: a.boardSmoothing ?? 0.5, hold: a.boardHoldMs ?? HOLD_MS, scribble: a.boardScribbleErase !== false, eraser: a.boardEraser, add: a.boardAddShown, addDocked: a.boardAddDocked }; }));
  const holdWas = useRef(HOLD_MS); // how long a hold was, for when snapping is turned on again
  /** The pressure to keep for a press, by the board's hand (light, firm) and the Pressure setting. */
  const pressOf = (kind: string, p: number) => withAmount(inkPressure(kind, p, (q) => pressureCurve(q, metaRef.current.pressure)), pressureAmount(prefs.current));
  const setApp = (p: Partial<AppSettings>) => void useApp.getState().setAppSettings(p);
  const [tool, setTool] = useState<Tool>(() => prefs.current.boardTool ?? "pen");
  const [nib, setNib] = useState<"round" | "chisel">(() => prefs.current.boardNib ?? "round");
  const toolRef = useRef<Tool>("pen");
  const [colour, setColour] = useState(() => prefs.current.boardColour || COLOURS[0]);
  const [size, setSize] = useState(() => SIZES[prefs.current.boardSize] ?? SIZES[1]);
  /** A shape's weight for the pen size in hand: the original's shape weights 1.5, 3, 5, 8. */
  const shapeW = size <= 1.2 ? 1.5 : size <= 2.2 ? 3 : size <= 4.2 ? 5 : 8;
  toolRef.current = tool;
  const [meta, setMeta] = useState<Meta>(META);
  const [find, setFind] = useState<{ q: string; n: number; hits: Hit[] } | null>(null);
  const [edit, setEdit] = useState<Edit | null>(null);
  editing.current = !!edit;
  const editNow = useRef<Edit | null>(null); // the words being typed, until they are on the board
  editNow.current = edit;
  const [selN, setSelN] = useSame(0);
  const [paperMenu, setPaperMenu] = useState(false);
  const cardsLook = useApp((s) => cardLook(s.theme.gridCards));
  /** A phone-width pane: the tools beyond the pen, eraser, pan, select and undo sit behind "More". */
  const [narrow, setNarrow] = useState(false), [tight, setTight] = useState(false), [compact, setCompact] = useState(false), [inRow, setInRow] = useSame(true); // phone width; the zoom bar and the page strip share a line only cut short; each has a line of its own
  /** No mouse or trackpad: a tablet, a phone, or a laptop with its keyboard folded away, which changes while a board is open. */
  const [coarse, setCoarse] = useState(false), [touched, setTouched] = useState(fingerSeen);
  const places = narrow && boardPhone() ? placesOf(strokes.current) : []; // a phone, not a narrow pane on a computer
  const [moreOpen, setMoreOpen] = useState<false | "top" | "bottom">(false); // a bar's More, by which bar; a phone has one
  /** A phone's one bar: from thing to thing while you look (a finger moves the board), the tools while you draw. */
  const phone = narrow && boardPhone();
  const [drawing, setDrawing] = useState(false), looking = useRef(false); looking.current = phone && !drawing;
  const lastDraw = useRef<Tool>("pen"), [detailsAway, setDetailsAway] = useState(false); // the style details, put away by a press on a board with little room
  useEffect(() => { if (!["select", "lasso", "pan"].includes(tool)) { if (tool === "pen" || tool === "highlighter") lastDraw.current = tool; setDrawing(true); } }, [tool]); // however it was picked: a key, the menu
  const clear = useRef<() => Clear>(() => ({ l: 0, t: 0, r: 0, b: 0 })); // what the bars and panels cover now
  /** The right-click menu (Settings → Boards → Open a menu), where it was opened. */
  const [ctx, setCtx] = useSame<{ x: number; y: number; bx: number; by: number; locked: BoardItem | null; held: boolean } | null>(null);
  const [addHere, setAddHere] = useState(false), [roomy, setRoomy] = useState(false); // the Add panel over this board; whether there is room for it beside the board
  const edge = useRef<[number, number, number, number] | null>(null); // the ruler edge a stroke is running along
  const [cropOn, setCropOn] = useState(false); // dragging a picture's edges trims it
  const cropSide = useRef<0 | 1 | 2 | 3>(0);
  const cropRef = useRef(false);
  const barRef = useRef<HTMLDivElement>(null);
  const winRef = useRef<HTMLDivElement>(null), winOff = useRef({ dx: 0, dy: 0 }); // the graph's window, and how far it was dragged from its place beside the graph
  const arcPts = useRef<[number, number][]>([]); // an arc being drawn on the selected graph: its points so far, in graph units
  const [arcStep, setArcStep] = useState(0); // 0 off, else how many points are set
  const ctxOpen = useRef(false);
  const downAt = useRef<Pt | null>(null); // where the first contact landed: a hold only opens the menu if the finger is still there
  const [stripOn, setStripOn] = useState(false); // the zoom pad: a strip to write large in, landing small on the board
  const stripBox = useRef<StripBox | null>(null), stripPaint = useRef<(() => void) | null>(null), stripDrag = useRef<{ id: number; x: number; y: number; bx: number; by: number } | null>(null);
  const [stencilOn, setStencilOn] = useState<StencilKind | null>(null); // a ruler or protractor laid over the board (not saved)
  const stencil = useRef<Stencil | null>(null), stencilRead = useRef<{ text: string; x: number; y: number } | null>(null);
  const stencilDrag = useRef<{ id: number; turn: boolean; sx: number; sy: number; x: number; y: number; ang: number; a0: number } | null>(null);
  const stencilSnap = useRef<{ h: Extract<StencilHit, { what: "edge" }>; off: number } | null>(null);
  const [dropper, setDropper] = useState(false); // the eyedropper is in hand: the next press takes the colour under it
  const touchIds = useRef(new Set<number>()); // the pointers that are fingers
  const penAt = useRef(-1e9), penOnAt = useRef(-1e9), palms = useRef(new Set<number>()); // when the pen was last seen, and last on the board; touches taken for a resting palm
  const ptrKind = useRef("mouse"); // the last press's pointer type: how near counts as on an item
  const oneTap = useRef<(Tap & { id: number; moved: boolean }) | null>(null), lastTap = useRef<Tap | null>(null), dblAt = useRef(-1e9); // a pen or finger's own double tap
  const coarseNow = () => ptrKind.current !== "mouse"; // a pen or finger last: bigger handles, as the original's
  const rightAt = useRef<Pt | null>(null); // a right press that has not moved: a click, which opens the menu when it lifts, or a drag, which draws a selection
  const [flow, setFlow] = useState<{ code: string; error?: string } | null>(null), lastFlow = useRef(NEW_FLOW); // what was typed in it comes back, until it is on the board
  if (flow) lastFlow.current = flow.code;
  const toggleFlow = () => setFlow((f) => (f ? null : { code: lastFlow.current }));
  const [pdf, setPdf] = useState<{ path: string; pages: string; busy?: boolean; error?: string } | null>(null);
  const [noteColour, setNoteColour] = useState(NOTE_BG);
  /** Colours mixed with the any-colour well, newest first (nine, kept on this device, as the original's second row). */
  const [recent, setRecent] = useState<string[]>(() => { try { const v = JSON.parse(localStorage.getItem("mz.board.recentColours") || "[]"); return Array.isArray(v) ? v.filter((c) => typeof c === "string").slice(0, 9) : []; } catch { return []; } });
  /** The board's rail, panel and bars are shown (Ctrl+\ hides them all, as the original). Each also folds by itself; all are settings, so they are remembered and an agent can set them. */
  const chrome = !shown.clear;
  /** On a pane too narrow for it, the style panel covers the board: there it opens only when asked for. */
  const [styleHere, setStyleHere] = useState(false);
  /** How big the controls are, and the same for the drawing code. */
  const uiK = useApp((st) => st.appSettings.boardControlSize || Math.max(1, st.uiPx / 16)); // as big as the rest of the app, unless a size is set
  const layerRef = useRef<HTMLDivElement>(null), refit = useRef(() => {});
  /** The rail's flyout that is open, and the tool each rail group last had. */
  const [fly, setFly] = useState<{ g: string; x: number; y: number } | null>(null);
  // Opened by a key, the other tools of a group and the history and info panels take the focus; by mouse the board keeps it.
  const flyRef = useRef<HTMLDivElement>(null), sideRef = useRef<HTMLDivElement>(null);
  useEffect(() => { const el = flyRef.current; if (el && lastPress.key) (el.querySelector<HTMLElement>('[aria-checked="true"]') ?? tabbables(el)[0])?.focus(); }, [fly]);
  const [groupPick, setGroupPick] = useState<Record<string, Tool>>({ select: "select", shapes: "rect", link: "connector", measure: "measure", insert: "graph" });
  /** The look new shapes, strokes and text get, from the style panel. */
  const [fillIn, setFillIn] = useState("");
  const [dashIn, setDashIn] = useState<0 | 1 | 2 | 3 | 4>(0);
  const [opacity, setOpacity] = useState(() => prefs.current.boardOpacity ?? 1), [markerO, setMarkerO] = useState(() => prefs.current.boardHighlighterOpacity ?? MARKER_O);
  const [corners, setCorners] = useState(10);
  const [textSize, setTextSize] = useState(20);
  const [textFont, setTextFont] = useState<"hand" | undefined>(undefined), [textAl, setTextAl] = useState<"c" | "r" | undefined>(undefined);
  const [, setEditMoved] = useState(0); // the box being typed in follows the view
  const railRef = useRef<HTMLDivElement>(null);
  const flyHold = useRef(0); // a held rail button opens its flyout (420 ms, as the original)
  const flyHeld = useRef(false);
  /** A chat let go over the board from the sidebar (`mz-chat-drop`). */
  const dropRef = useRef<(e: Event) => void>(() => {});
  /** A pen or finger held still where it landed: the menu's ring fills, then the menu opens under the press (`slide`). */
  const holdMenu = useRef<{ x: number; y: number; t0: number; delay: number; id: number; slop: number; timer: number } | null>(null);
  /** Where a mouse or pen hovers with the eraser out, for its ring. */
  const hoverAt = useRef<(Pt & { rub: boolean }) | null>(null);
  const noteBg = useRef(NOTE_BG);
  const [note, setNote] = useState<string | null>(null);
  const [grabbing, setGrabbing] = useSame(false); // a pan under way: the closed hand, as the original's
  // A board opened with nothing else focused takes the keys, as the original's page does: R, P, V… work before a click.
  useEffect(() => { const t = window.setTimeout(() => { const a = document.activeElement; if (!a || a === document.body) wrapRef.current?.focus({ preventScroll: true }); }, 0); return () => window.clearTimeout(t); }, [boardId]);
  const trial = useRef<BoardItem[] | null>(null), trialEnds = useRef(0); // the page before a change being tried out on it (`tryOut`)
  const [measured, setMeasured] = useState<[number, number, number, number] | null>(null); // the measure tool's last reading, kept on the board until cleared
  const [exportOn, setExportOn] = useState(false);
  const exportAsked = useBoardOptions((s) => s.exportId === boardId); // from the board's menu in a list
  const [regionPick, setRegionPick] = useState<((b: Box | null) => void) | null>(null);
  const [noteAct, setNoteAct] = useState<{ label: string; run: () => void } | null>(null);
  /** A note that goes by itself, as the original's toasts; `act` is its one button (Back after a link). */
  const toast = (m: string, act?: { label: string; run: () => void }) => { setNote(m); setNoteAct(act ?? null); window.setTimeout(() => setNote((n) => (n === m ? null : n)), act ? 6000 : 3500); };
  const titleRef = useRef("board");
  const [hist, setHist] = useState({ u: 0, r: 0 });
  const [state, setState] = useState<"loading" | "ready" | string>("loading");
  // Pages: the canvas holds the page in front (`strokes`); the others wait in `lists`.
  const pagesRef = useRef<BoardPage[]>(normPages());
  const lists = useRef<BoardItem[][]>([[]]);
  const views = useRef<View[]>([]);
  const viewKey = `mz.board.view.${boardId}`, viewSaved = useRef(0), viewRestored = useRef(false), opened = useRef<{ v: View; at: number } | null>(null), reopen = useRef(() => {}); // each page's view kept between visits, as the original's dpo:view:
  const left = useRef<Record<string, unknown>>({}); // by page id: where it was left by hand, in each size of window (boardPlaces.ts leftIn)
  const cur = useRef(0);
  const [pages, setPages] = useState<BoardPage[]>(normPages());
  const [curN, setCurN] = useState(0);
  const [panel, setPanel] = useState<"history" | "info" | null>(null);
  useEffect(() => { const el = sideRef.current; if (el && lastPress.key) tabbables(el)[0]?.focus(); }, [panel]);
  /** The room the items take against the limit (from the app on each read and save), and what a save the limit refused had. */
  const [room, setRoom] = useState<Board["size"]>(), [refused, setRefused] = useState<number | null>(null), [slow, setSlow] = useState(false);
  /** The meeting notebooks (docs/NOTEBOOK.md): the cards near the view, this board's recordings, the menu a card has open, and the one filling the screen (a phone's, or one with no card here). */
  const [noteHosts, setNoteHosts] = useState<NoteHost[]>([]), [notes, setNotes] = useState<Notebook[]>([]), [noteMenu, setNoteMenu] = useState<{ x: number; y: number; model: MenuModel } | null>(null), [noteSheet, setNoteSheet] = useState<string | null>(null);
  /** Joined from another app's share (live sharing phase 4): live with its host, read-only once it has ended. */
  const [joined, setJoined] = useState<Board["joined"]>();
  const readOnly = useRef(false);
  const noteJoined = (j: Board["joined"]) => { setJoined(j); readOnly.current = !!j?.ended; };
  /** Edits made while the host of a joined board was unreachable: shown, kept (also across a restart), sent when it is back. */
  const [offline, setOffline] = useState(false);
  const offKey = `mz.board.offline.${boardId}`;
  const keptRef = useRef<Kept | null>(null);
  const readKept = (): Kept | null => keptRef.current ?? (() => { try { return JSON.parse(localStorage.getItem(offKey) ?? "null") as Kept | null; } catch { return null; } })();
  // Presenting: one page full-window, a laser and ink that fades.
  const [present, setPresent] = useState(false);
  const presenting = useRef(false);
  const presentTool = useRef<"laser" | "ink">("laser");
  const [laserOn, setLaserOn] = useState(true);
  const laser = useRef<Pt | null>(null);
  const laserTrail = useRef<[number, number, number][]>([]); // where the laser went while pressed, in board units and when
  const trail = useRef<{ pts: [number, number][]; end: number }[]>([]);
  const swipe = useRef<Pt | null>(null);
  // Sound: recording time stamps new items; replay (ms into the sound) draws only what existed by then.
  const replay = useRef<number | null>(null);
  const recAt = useRef<number | null>(null);
  const recEvents = useRef<RecEvent[]>([]);
  const replayPg = useRef<number | null>(null);
  const preReplay = useRef<View | null>(null);

  /** The action bar rides just over the selection (under it when there is no room above); hidden while a drag, a menu or a typed box has the pointer. Moved with a transform, never a re-render. */
  const placeBar = (sb: Box | null, v: View, cv: HTMLCanvasElement) => {
    const el = barRef.current;
    if (!el) return;
    const g = gesture.current, busy = g === "move" || g === "resize" || g === "marquee" || g === "pinch" || g === "draw" || ctxOpen.current;
    if (!sb || busy) { el.style.visibility = "hidden"; return; }
    const k = ui.current, w = el.offsetWidth * k, h = el.offsetHeight * k, W = cv.clientWidth, H = cv.clientHeight;
    const cx = (sb[0] + sb[2]) / 2 * v.z + v.x, top = sb[1] * v.z + v.y, bottom = sb[3] * v.z + v.y;
    if (bottom < 0 || top > H || sb[2] * v.z + v.x < 0 || sb[0] * v.z + v.x > W) { el.style.visibility = "hidden"; return; }
    let y = top - h - 8 - (coarseNow() ? 53 : 40) * k; // clear of the turn handle, which stands on the selection
    if (y < 56) y = bottom + 14; // under the toolbar, so below the selection
    if (y + h > H - 8) y = Math.min(H - h - 8, Math.max(56, top + 8));
    const x = Math.max(8, Math.min(W - w - 8, cx - w / 2));
    el.style.transform = `translate(${Math.round(x / k)}px,${Math.round(y / k)}px)`;
    el.style.visibility = "visible";
  };
  /** The graph's window sits beside the selected graph (left, then under it, when there is no room) plus where it was dragged to; moved with a transform on every redraw, so it follows pan, zoom and move. */
  const placeWin = (sb: Box | null, v: View, cv: HTMLCanvasElement) => {
    const el = winRef.current;
    if (!el) return;
    const g = gesture.current, busy = g === "move" || g === "resize" || g === "marquee" || g === "pinch" || g === "draw" || ctxOpen.current;
    if (!sb || busy) { el.style.visibility = "hidden"; return; }
    const k = ui.current, w = el.offsetWidth * k, h = el.offsetHeight * k, W = cv.clientWidth, H = cv.clientHeight;
    const l = sb[0] * v.z + v.x, r = sb[2] * v.z + v.x, top = sb[1] * v.z + v.y, bottom = sb[3] * v.z + v.y;
    if (bottom < 0 || top > H || r < 0 || l > W) { el.style.visibility = "hidden"; return; }
    let [x, y] = [r + 12, top];
    if (x + w > W - 8) [x, y] = l - 12 - w >= 8 ? [l - 12 - w, top] : [l, bottom + 12];
    x = Math.max(8, Math.min(W - w - 8, x + winOff.current.dx)); y = Math.max(56, Math.min(H - h - 8, y + winOff.current.dy));
    el.style.transform = `translate(${Math.round(x / k)}px,${Math.round(y / k)}px)`;
    el.style.visibility = "visible";
  };
  const paced = useRef<{ v: View; kind: "Zooming" | "Panning" | null; at: number }>({ v: { x: 0, y: 0, z: 0 }, kind: null, at: 0 });
  const asleep = useRef(false), wake = useRef(() => {}); // behind another tab for a while: no pixels are kept
  /**
   * What lies on a chat card (ink, notes, shapes after it) drawn again on a canvas above the cards, so it is seen on them;
   * over a card whose real chat is showing it is faint, as the chat is what you are using. Nothing on a card: the canvas is
   * emptied once and nothing more is done.
   */
  const paintOver = (shown: BoardItem[], v: View, dpr: number, cv: HTMLCanvasElement, ink: string, where: ((it: BoardItem) => BoardItem) | null) => {
    const oc = overCv.current;
    if (!oc) return;
    const memo = overOf.current;
    if (memo.items !== shown) { memo.items = shown; memo.o = overCards(shown); }
    const o = memo.o;
    if (!o.items.length) { if (oc.width) oc.width = oc.height = 0; return; }
    if (oc.width !== cv.width || oc.height !== cv.height) { oc.width = cv.width; oc.height = cv.height; oc.style.width = cv.style.width; oc.style.height = cv.style.height; }
    const g = oc.getContext("2d");
    if (!g) return;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, oc.width, oc.height);
    g.setTransform(dpr * v.z, 0, 0, dpr * v.z, dpr * v.x, dpr * v.y);
    g.lineCap = g.lineJoin = "round";
    const live = cards.current?.liveItems() ?? new Set<BoardItem>(), at = (it: BoardItem) => (where ? where(it) : it);
    for (const faint of [false, true]) {
      const cs = o.cards.map((k) => shown[k]!).filter((c) => live.has(c) === faint).map((c) => at(c) as BoardChat);
      if (!cs.length) continue;
      g.save();
      g.beginPath();
      for (const c of cs) g.roundRect(c.x, c.y, c.w, c.h, Math.min(CARD_RADIUS, c.w / 4, c.h / 4));
      g.clip();
      g.globalAlpha = faint ? 0.22 : 1;
      for (const i of o.items) paintItem(g, at(shown[i]!), ink, metaRef.current);
      g.restore();
    }
  };

  const draw = useCallback(() => {
    const cv = canvasRef.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx || asleep.current) return;
    const now = performance.now();
    if (view.step(now)) redraw();
    const pct = `${Math.round(view.current.z * 100)}%`;
    if (zoomText.current && zoomText.current.textContent !== pct) zoomText.current.textContent = pct;
    if (editing.current) setEditMoved(view.current.x * 1e3 + view.current.y + view.current.z * 1e6);
    window.clearTimeout(viewSaved.current);
    viewSaved.current = window.setTimeout(() => { // keep each page's view for the next visit
      if (presenting.current || replay.current !== null || !viewRestored.current) return; // not before the kept ones are read
      leaveView();
      try { localStorage.setItem(viewKey, JSON.stringify(Object.fromEntries(pagesRef.current.map((pg) => [pg.id, left.current[pg.id]])))); } catch { /* private window */ }
    }, 600);
    const carry = strokes.carry;
    let shown = carry?.from ?? strokes.current;
    if (replay.current !== null) {
      lists.current[cur.current] = strokes.current;
      const f = replayFrame(lists.current, pagesRef.current, recEvents.current, replay.current, cur.current);
      shown = f.items;
      if (replayPg.current !== f.page) { // the recording changed page: show that page's view, and give ours back afterwards
        preReplay.current ??= view.current;
        view.current = f.page === cur.current ? preReplay.current : (views.current[f.page] ?? fitView(f.items, cv.clientWidth, cv.clientHeight));
        replayPg.current = f.page;
      }
    } else if (replayPg.current !== null) {
      if (preReplay.current) view.current = preReplay.current;
      preReplay.current = replayPg.current = null;
    }
    const dpr = window.devicePixelRatio || 1, whole = (n: number) => Math.round(n * dpr) / dpr;
    const v: View = { x: whole(view.current.x), y: whole(view.current.y), z: view.current.z }; // painted on whole pixels, so nothing softens as it is moved
    const p = paced.current, kind = v.z !== p.v.z ? "Zooming" : v.x !== p.v.x || v.y !== p.v.y ? "Panning" : null; // for the speed report: from one frame of a move to the next
    if (kind && kind === p.kind && now - p.at < 100) boardTime(kind, now - p.at);
    paced.current = { v, kind, at: now };
    const th = (theme.current ??= readTheme(cv, metaRef.current.paperColor)), { ink, accent } = th;
    oldInk.smooth = prefs.current.boardSmoothing ?? 0.5;
    paperFill.c = metaRef.current.paperColor || th.bg;
    const m = metaRef.current, g = gesture.current;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, cv.width, cv.height);
    paintGrid(ctx, m.paper, v, dpr, cv.width, cv.height, ink);
    (scene.current ??= new Scene(() => redraw())).draw(ctx, { items: shown, ink, units: m, img: imgVer.current, edit: editIdx.current, carry, landed: strokes.landed, sel: g ? undefined : sel.current, drag: g === "move" || g === "resize" || g === "crop", paper: paperFill.c, smooth: oldInk.smooth,
      key: `${oldInk.smooth}|${m.paper}|${m.paperColor}|${m.unit}|${m.scale}|${dpr}|${cur.current}|${worn ? worn.panel + worn.border + worn.accent + wornLook : ""}` }, v, dpr, cv.width, cv.height, view.end);
    ctx.setTransform(dpr * v.z, 0, 0, dpr * v.z, dpr * v.x, dpr * v.y);
    ctx.lineCap = ctx.lineJoin = "round";
    let live = snap.current ?? draft.current ?? shapeDraft.current, host: BoardItem | undefined;
    if (live && live === shapeDraft.current && live.t === "shape" && (toolRef.current === "connector" || toolRef.current === "elbow")) {
      // as the original's connector: while dragged, its ends already sit on the edges of what they are on, and what it would land on is outlined
      const n = strokes.current.length, tied = relink(bindEnds([...strokes.current, live], n, 8 / v.z)), c = tied[n] as BoardShape;
      live = c;
      host = c.b ? tied.find((it) => "id" in it && it.id === c.b) : undefined;
    }
    if (!paintInk() && live) paintItem(ctx, live === draft.current ? { ...live, p: [...draft.current.p, ...tipOf()] } : live, ink, m);
    ctx.strokeStyle = ctx.fillStyle = accent;
    if (host) { const [x0, y0, x1, y1] = bounds(host), m = 3 / v.z; ctx.lineWidth = 2 / v.z; ctx.setLineDash([]); ctx.strokeRect(x0 - m, y0 - m, x1 - x0 + 2 * m, y1 - y0 + 2 * m); }
    ctx.lineWidth = 1.5 / v.z;
    ctx.setLineDash([5 / v.z, 4 / v.z]);
    const where = (it: BoardItem) => (carry?.ids.has(shown.indexOf(it)) ? toOf(carry)(it) : it); // in the hand: where it is by now
    paintOver(cards.current?.expand(shown) ?? shown, v, dpr, cv, ink, carry ? where : null);
    for (const it of lockedOf(shown).map(where)) { // a small padlock at the top right of what is locked
      const b = itemBox(it), s = 9 / v.z, x = b[2] - s * 0.6, y = b[1] - s * 0.4;
      ctx.setLineDash([]); ctx.lineWidth = 1.4 / v.z; ctx.fillRect(x, y + s * 0.45, s, s * 0.7); ctx.beginPath(); ctx.arc(x + s / 2, y + s * 0.45, s * 0.3, Math.PI, 0); ctx.stroke();
    }
    for (const it of linkedOf(shown).map(where)) { // the original's chain badge at the top right of what links somewhere; a tap on it follows the link
      const p = badgeAt(it, v);
      if (!p) continue;
      ctx.save(); ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.setLineDash([]);
      ctx.fillStyle = "#4f6bff"; ctx.beginPath(); ctx.arc(p[0], p[1], BADGE_R, 0, Math.PI * 2); ctx.fill();
      ctx.strokeStyle = "#fff"; ctx.lineWidth = 1.7; ctx.translate(p[0], p[1]); ctx.rotate(-Math.PI / 4);
      ctx.beginPath(); ctx.roundRect(-6.5, -2.6, 7.5, 5.2, 2.6); ctx.roundRect(-1, -2.6, 7.5, 5.2, 2.6); ctx.stroke();
      ctx.restore();
    }
    ctx.setLineDash([5 / v.z, 4 / v.z]);
    const held = selBox.current, at0 = carry?.from ?? strokes.current, inHand = sel.current.length ? scene.current.heldBox() : null;
    if (!inHand && (held.items !== at0 || held.sel !== sel.current)) selBox.current = { items: at0, sel: sel.current, box: boxOf(sel.current.map((i) => at0[i]).filter(Boolean)) };
    const b0 = selBox.current.box, sb: Box | null = inHand ?? (b0 && carry ? [b0[0] + carry.dx, b0[1] + carry.dy, b0[2] + carry.dx, b0[3] + carry.dy] : b0);
    placeBar(sb, v, cv);
    placeWin(sel.current.length === 1 && at0[sel.current[0]!]?.t === "graph" ? sb : null, v, cv);
    const fh = findRef.current; // words found inside a PDF page: every one on this page in yellow, the current one stronger
    if (fh?.hits.length) {
      ctx.setLineDash([]); ctx.fillStyle = "#facc15";
      fh.hits.forEach((h, k) => { if (h.rects && h.page === cur.current) { ctx.globalAlpha = k === fh.n ? 0.55 : 0.28; for (const r of h.rects) ctx.fillRect(r[0], r[1], r[2], r[3]); } });
      ctx.globalAlpha = 1;
    }
    if (cropRef.current && sb) { // the four edge handles of the picture being cropped
      ctx.setLineDash([]); ctx.fillStyle = accent; const s = 10 / v.z;
      for (const [x, y] of [[sb[0], (sb[1] + sb[3]) / 2], [(sb[0] + sb[2]) / 2, sb[1]], [sb[2], (sb[1] + sb[3]) / 2], [(sb[0] + sb[2]) / 2, sb[3]]]) ctx.fillRect(x - s / 2, y - s / 2, s, s);
    }
    const lone = sel.current.length === 1 ? at0[sel.current[0]] : undefined;
    if (sb && !bareLine(lone)) { // as the original: a thin solid outline a little outside, and eight hollow handles (corners and the middles of the sides)
      paintSelection(ctx, dpr, v, sb, ui.current, coarseNow(), th);
    }
    const zb = stripBox.current;
    if (zb) { // the zoom pad's box, dashed, with the tab that drags it
      ctx.save(); ctx.strokeStyle = ctx.fillStyle = "#4f6bff"; ctx.lineWidth = 1.5 / v.z; ctx.setLineDash([5 / v.z, 4 / v.z]);
      ctx.strokeRect(zb.x, zb.y, zb.w, zb.h); ctx.setLineDash([]);
      const t = 22 / v.z; ctx.beginPath(); ctx.roundRect(zb.x - t, zb.y - t, t, t, [6 / v.z, 0, 0, 6 / v.z]); ctx.fill(); ctx.restore();
    }
    stripPaint.current?.();
    const one = sel.current.length === 1 ? at0[sel.current[0]] : undefined;
    if (one?.t === "shape" && (one.k === "line" || one.k === "arrow")) { // as the original's: a straight line shows its centreline faintly and a round handle at each end, filled when that end is tied
      ctx.setLineDash([]);
      if (bareLine(one)) { ctx.save(); ctx.globalAlpha = 0.5; ctx.lineWidth = 1 / v.z; ctx.setLineDash([4 / v.z, 4 / v.z]); ctx.beginPath(); const q = connectorPath(one); ctx.moveTo(q[0], q[1]); for (let i = 2; i < q.length; i += 2) ctx.lineTo(q[i], q[i + 1]); ctx.stroke(); ctx.restore(); }
      const panel = th.bg;
      ctx.lineWidth = 1 / v.z;
      for (const [x, y, tied] of [[one.x1, one.y1, !!one.a], [one.x2, one.y2, !!one.b]] as const) { ctx.beginPath(); ctx.arc(x, y, (4.6 * ui.current) / v.z, 0, Math.PI * 2); ctx.fillStyle = tied ? accent : panel; ctx.fill(); ctx.stroke(); }
      if (bareLine(one)) { const [x, y] = bendPoint(one), r = (4.96 * ui.current) / v.z; ctx.beginPath(); ctx.moveTo(x, y - r); ctx.lineTo(x + r, y); ctx.lineTo(x, y + r); ctx.lineTo(x - r, y); ctx.closePath(); ctx.fillStyle = panel; ctx.fill(); ctx.stroke(); } // the bend diamond in the middle, as the original's
      ctx.fillStyle = accent;
    }
    if (gaps.current.length) { // equal gaps, each marked with its size
      ctx.strokeStyle = ctx.fillStyle = "#f0389b"; ctx.lineWidth = 1 / v.z; ctx.setLineDash([]); ctx.font = `${11 / v.z}px sans-serif`; ctx.textAlign = "center";
      for (const g of gaps.current) {
        const [x0, y0, x1, y1] = g.axis === "x" ? [g.a, g.at, g.b, g.at] : [g.at, g.a, g.at, g.b], t = 4 / v.z;
        ctx.beginPath(); ctx.moveTo(x0, y0); ctx.lineTo(x1, y1);
        if (g.axis === "x") { ctx.moveTo(x0, y0 - t); ctx.lineTo(x0, y0 + t); ctx.moveTo(x1, y1 - t); ctx.lineTo(x1, y1 + t); } else { ctx.moveTo(x0 - t, y0); ctx.lineTo(x0 + t, y0); ctx.moveTo(x1 - t, y1); ctx.lineTo(x1 + t, y1); }
        ctx.stroke(); ctx.fillText(String(Math.round(g.b - g.a)), (x0 + x1) / 2, (y0 + y1) / 2 - 5 / v.z);
      }
      ctx.textAlign = "start";
    }
    if (guides.current.length) {
      ctx.strokeStyle = "#f0389b";
      ctx.lineWidth = 1 / v.z;
      ctx.setLineDash([]);
      ctx.beginPath();
      for (const g of guides.current) { if (g.axis === "x") { ctx.moveTo(g.v, g.lo - 6 / v.z); ctx.lineTo(g.v, g.hi + 6 / v.z); } else { ctx.moveTo(g.lo - 6 / v.z, g.v); ctx.lineTo(g.hi + 6 / v.z, g.v); } }
      ctx.stroke();
    }
    const mq = marquee.current;
    if (mq) {
      ctx.lineWidth = 1 / v.z;
      ctx.setLineDash([5 / v.z, 4 / v.z]);
      ctx.beginPath();
      if (mq.lasso) mq.pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
      else { const e = mq.pts[mq.pts.length - 1]; ctx.rect(mq.from[0], mq.from[1], e[0] - mq.from[0], e[1] - mq.from[1]); }
      ctx.globalAlpha = 0.08; ctx.fill(); ctx.globalAlpha = 1;
      ctx.stroke();
    }
    ctx.setLineDash([]);
    if (presenting.current || toolRef.current === "laser" || toolRef.current === "eraser" || hoverAt.current?.rub || holdMenu.current) paintPointer(ctx, dpr, ink);
    const sd = shapeDraft.current;
    if (sd?.t === "shape" && gesture.current === "shape") { // the original's readout beside the pen: a line's length and angle, a box's size
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const [dx, dy] = [sd.x2 - sd.x1, sd.y2 - sd.y1];
      const text = sd.k === "line" || sd.k === "arrow" ? `${fmtLen(Math.hypot(dx, dy), m)}  ${Math.round(((-Math.atan2(dy, dx) * 180) / Math.PI + 360) % 360)}°` : `${fmtLen(Math.abs(dx), m)} × ${fmtLen(Math.abs(dy), m)}`;
      paintReadout(ctx, text, sd.x2 * v.z + v.x, sd.y2 * v.z + v.y, isLight(ink) === true);
    }
    if (snapMark.current) {
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const q = snapMark.current;
      paintSnap(ctx, q.t, SNAP_WORD[q.t], q.x * v.z + v.x, q.y * v.z + v.y, isLight(ink) === true);
    }
    if (stencil.current) { // over everything, the same size on screen at any zoom
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      paintStencil(ctx, stencil.current, v, isLight(ink) === true, (m.scale ?? 1) / v.z, m.unit && m.unit !== "px" ? m.unit : "", stencilRead.current ?? undefined);
    }
    if (cursors.current.size) paintCursors(ctx, dpr, v, cursors.current.values(), shown, cur.current ? pagesRef.current[cur.current]?.id ?? null : null, where);
    syncMath(ink, shown, v, carry);
    if (emptyHost.current) syncEmptyFills(emptyHost.current, shown, v);
    if (cards.current) { // a card in the hand follows it now; the rest are laid out once the view is still
      const held = carry ? new Set<BoardItem>([...carry.ids].map((i) => shown[i]!).filter((it) => it?.t === "chat" || it?.t === "goal")) : null;
      const to = held?.size ? toOf(carry!) : null, follow = (it: BoardItem): BoardItem => { // a goal frame's cards go with it
        if (held!.has(it)) return to!(it);
        if (it.t !== "chat" || !it.sub || !held!.has(it.sub.of)) return it;
        const f = to!(it.sub.of) as typeof it.sub.of;
        return { ...it, x: it.x + f.x - it.sub.of.x, y: it.y + f.y - it.sub.of.y };
      };
      cards.current.sync(cards.current.expand(shown), v, cv.clientWidth, cv.clientHeight, to ? follow : undefined);
    }
    const w = window as unknown as { __boardDrawMs?: number[] };
    (w as { __boardView?: View }).__boardView = v; // read by the test scripts
    (w.__boardDrawMs ??= []).push(performance.now() - now);
    if (w.__boardDrawMs.length > 600) w.__boardDrawMs.shift();
    window.clearTimeout(sharpTimer.current); // once the view is still, PDF pages in view are drawn at this zoom's pixels
    sharpTimer.current = window.setTimeout(() => void sharpen(strokes.carry?.from ?? strokes.current, view.current, dpr, cv.clientWidth, cv.clientHeight, () => { imgVer.current++; redraw(); }), 300);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps -- everything it reads is a ref
  const imgVer = useRef(0);
  const selBox = useRef<{ items: BoardItem[]; sel: number[]; box: Box | null }>({ items: [], sel: [], box: null }); // worked out once for the same items chosen
  const sharpTimer = useRef(0);
  /** From the steadied line's end to the pen: its last sample, then where it will be when the frame is seen. */
  const tipOf = (): number[] => {
    const q = raw.current, n = q.length, v = view.current, on = [q[n - 3], q[n - 2], q[n - 1]];
    if (n < 3 || edge.current || stencilSnap.current) return n < 3 ? [] : on;
    const a = penAhead(penWay.current);
    return a ? [...on, ...toBoard(v, a[0], a[1]), q[n - 1]] : on;
  };
  /** The line under the pen on its own canvas; false when it has to be on the main one (highlighter, see-through, snapped to a shape). */
  const paintInk = (): boolean => {
    const l = inkLine.current, s = draft.current, dpr = window.devicePixelRatio || 1;
    if (!l) return false;
    if (s && !snap.current && !s.e && !s.o && prefs.current.boardFastInk !== false && theme.current) {
      const v = view.current;
      l.paint(s, tipOf(), { x: Math.round(v.x * dpr) / dpr, y: Math.round(v.y * dpr) / dpr, z: v.z }, dpr, theme.current.ink);
      return true;
    }
    if (l.left > 0) { l.left--; redraw(); } else l.clear();
    return false;
  };
  /** The laser dot and the ink that fades, in screen pixels over the page. */
  function paintPointer(ctx: CanvasRenderingContext2D, dpr: number, ink = "#888") {
    const cv = ctx.canvas;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const now = performance.now();
    trail.current = trail.current.filter((t) => !t.end || now - t.end < INK_FADE_MS);
    ctx.strokeStyle = LASER;
    ctx.lineWidth = 4;
    for (const t of trail.current) {
      ctx.globalAlpha = t.end ? 1 - (now - t.end) / INK_FADE_MS : 1;
      ctx.beginPath();
      t.pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
    const lt = (laserTrail.current = laserTrail.current.filter((q) => now - q[2] < LASER_LIFE));
    if (lt.length > 1) { // the original's trail: red, thinning and fading behind the laser
      const v = view.current;
      ctx.save(); ctx.setTransform(dpr * v.z, 0, 0, dpr * v.z, dpr * v.x, dpr * v.y); ctx.lineCap = ctx.lineJoin = "round"; ctx.strokeStyle = "#ff3b30"; // board units: it zooms with the page, as Workings'
      for (let i = 1; i < lt.length; i++) { const k = 1 - (now - lt[i][2]) / LASER_LIFE; ctx.globalAlpha = k; ctx.lineWidth = laserWidth(k, v.z); ctx.beginPath(); ctx.moveTo(lt[i - 1][0], lt[i - 1][1]); ctx.lineTo(lt[i][0], lt[i][1]); ctx.stroke(); }
      ctx.restore();
    }
    const l = laser.current;
    if (l && (presenting.current ? presentTool.current === "laser" : toolRef.current === "laser")) {
      ctx.fillStyle = LASER;
      ctx.shadowColor = LASER;
      ctx.shadowBlur = 14;
      ctx.beginPath();
      ctx.arc(l.x, l.y, 7, 0, Math.PI * 2);
      ctx.fill();
      ctx.shadowBlur = 0;
    }
    const h = holdMenu.current;
    if (h) { // the original's hold ring: it fills over the last 340 ms before the menu (never before 120 ms), then stays full
      const lead = Math.min(340, h.delay - 120), k = Math.max(0, Math.min(1, (performance.now() - h.t0 - (h.delay - lead)) / lead));
      if (k > 0) {
        const acc = theme.current?.accent ?? "#3b82f6";
        ctx.lineWidth = 3; ctx.strokeStyle = acc; ctx.globalAlpha = 0.25;
        ctx.beginPath(); ctx.arc(h.x, h.y, 26, 0, Math.PI * 2); ctx.stroke();
        ctx.globalAlpha = 1; ctx.beginPath(); ctx.arc(h.x, h.y, 26, -Math.PI / 2, -Math.PI / 2 + k * Math.PI * 2); ctx.stroke();
      }
      redraw();
    }
    const ha = hoverAt.current;
    if (ha && (ha.rub || toolRef.current === "eraser") && !pointers.current.size) { // the eraser's size, shown round the pointer
      ctx.lineWidth = 1; ctx.strokeStyle = ink; ctx.globalAlpha = 0.7;
      ctx.beginPath(); ctx.arc(ha.x, ha.y, ERASER_PX, 0, Math.PI * 2); ctx.stroke();
      ctx.globalAlpha = 1;
    }
    if (trail.current.some((t) => t.end) || laserTrail.current.length) redraw();
  }
  /** Keep a typeset formula's size (its key here is its place among the same ones, then the formula); whether it was news. */
  function sizeMath(key: string, el: HTMLElement) {
    const k = key.slice(key.indexOf("|") + 1), was = mathSizes.get(k), now: [number, number] = [el.offsetWidth, el.offsetHeight];
    if (!now[0] || (was && was[0] === now[0] && was[1] === now[1])) return false;
    mathSizes.set(k, now);
    return true;
  }
  /** Typeset maths sits in a layer over the canvas, moved and scaled with the view; its measured size feeds the item's box. */
  function syncMath(ink: string, items: BoardItem[], v: View, carry: Carry | null = null) {
    const layer = mathLayer.current;
    if (!layer) return;
    layer.style.transform = `translate(${v.x}px, ${v.y}px) scale(${v.z})`;
    const was = mathWas.current, dpr = window.devicePixelRatio, held = carry?.by ? carry : null;
    if (!held && !was.held && was.items === items && was.ink === ink && was.edit === editIdx.current && was.dpr === dpr) return;
    if (was.dpr !== dpr) { for (const el of mathEls.current.values()) el.remove(); mathEls.current.clear(); } // on another screen: set afresh, as sharp as that one is, and measured there
    mathWas.current = { items, ink, edit: editIdx.current, dpr, held: !!held };
    const seen = new Map<string, number>(), all: (readonly [number, BoardMath, string])[] = mathsIn(items).filter(([i]) => i !== editIdx.current).map(([i, it]) => { const k = mathKey(it), nth = seen.get(k) ?? 0; seen.set(k, nth + 1); return [i, it, `${nth}|${k}`] as const; }); // the same formula twice: one element each
    const keep = new Set<string>(all.map(([, , key]) => key)), left = [...mathEls.current.keys()].filter((k) => !keep.has(k));
    const fresh: [string, HTMLElement][] = [];
    // Typeset out of view a few a frame, so a board of many formulas does not hold up its first frame.
    // The canvas is measured once, before the first is put in: asked again for each, the page was laid out for each.
    const cv = canvasRef.current, cw = cv?.clientWidth ?? 0, ch = cv?.clientHeight ?? 0, near = (it: BoardMath) => !cv || (it.x * v.z + v.x < cw + 200 && it.y * v.z + v.y < ch + 200 && (it.x + 2000) * v.z + v.x > -200 && (it.y + 400) * v.z + v.y > -200);
    let room = MATH_STEP, later = false;
    for (const [i, it, key] of all) {
      let el = mathEls.current.get(key);
      if (!el) {
        const had = left.findIndex((k) => k.slice(k.indexOf("\n") + 1) === it.s); // only its size has changed: the same one, larger
        if (had >= 0) { const k = left.splice(had, 1)[0]!; el = mathEls.current.get(k)!; mathEls.current.delete(k); el.style.fontSize = `${it.size}px`; }
        else if (!near(it) && room-- <= 0) { later = true; continue; }
        else {
          el = document.createElement("div");
          el.style.cssText = `position:absolute;left:0;top:0;transform-origin:0 0;white-space:nowrap;line-height:1.25;font-size:${it.size}px`;
          typesetIn(el, it.s);
          layer.appendChild(el);
        }
        mathEls.current.set(key, el);
        fresh.push([key, el]);
      }
      el.style.color = it.c === "ink" ? ink : it.c;
      const to = held?.ids.has(i) ? toOf(held)(items[i]!) : null, now = to && (to.t === "math" ? to : inlineTex(to)); // in the hand it is stretched; set afresh at its new size when put down
      el.style.transform = now ? `translate(${now.x}px, ${now.y}px) scale(${now.size / it.size})` : `translate(${it.x}px, ${it.y}px)`;
    }
    for (const [k, el] of mathEls.current) if (!keep.has(k)) { el.remove(); mathEls.current.delete(k); }
    // Measured after they are all in, so the page is laid out once, not once for each new formula.
    let measured = false;
    for (const [key, el] of fresh) measured = sizeMath(key, el) || measured;
    if (later) { mathWas.current.held = true; redraw(); }
    if (measured) window.setTimeout(() => { if (idle()) strokes.current = relink(strokes.current); redraw(); }, 0); // what is tied to it meets its real edge
  }
  /** The items as the hand leaves them. Maths at a new size is measured first: what is tied to it meets its real edge. */
  const inHand = () => {
    const c = strokes.carry;
    if (c?.by && mathsIn(c.from).length) syncMath((theme.current ??= readTheme(canvasRef.current!, metaRef.current.paperColor)).ink, restOf(c), view.current);
    return strokes.current;
  };
  const redraw = useCallback(() => {
    if (!frame.current) frame.current = requestAnimationFrame(() => { frame.current = 0; draw(); });
  }, [draw]);
  /** Take the view there over a moment, so the eye can follow; from further than a few screens away it is a cut. */
  const go = (to: View, tau = 70) => {
    const a = view.current, z = Math.min(a.z, to.z), cv = canvasRef.current;
    cards.current?.ahead(to);
    if (Math.hypot(to.x / to.z - a.x / a.z, to.y / to.z - a.y / a.z) * z > 4 * (cv?.clientWidth ?? 0)) view.current = to; else view.glide(to, tau);
    redraw();
  };
  /** `to`, with the cards round `keep` (what it goes to) whole or out of sight: for a jump the app makes, never for a view moved by hand or by the zoom buttons. It comes no further out than `keep` reads at, or `least`. */
  const land = (to: View, keep: { x: number; y: number; w: number; h: number }, least = 0, opening = false): View => {
    const cv = canvasRef.current, c = cards.current, k = openZoom();
    return cv && c && !presenting.current ? (opening ? openingView : wholeCards)(to, c.boxes(to.z), cv.clientWidth, cv.clientHeight, clear.current(), keep, Math.min(to.z, Math.max(least, (READ_MIN[0] * k) / keep.w, (READ_MIN[1] * k) / keep.h))) : to;
  };
  /** Zoom by `f` about the middle, on from where the last press will have got to. */
  const zoomMid = (f: number) => { const cv = canvasRef.current; if (cv) go(zoomAt(view.end, cv.clientWidth / 2, cv.clientHeight / 2, f)); };

  // KaTeX's fonts come in when first used, one by one, so a first size can be of the fallback font: measure again as each is in.
  useEffect(() => {
    const again = () => {
      let news = false;
      for (const [k, el] of mathEls.current) news = sizeMath(k, el) || news;
      if (!news) return;
      if (idle()) strokes.current = relink(strokes.current);
      if (presenting.current) view.current = presentFit(strokes.current, frameAt.current, canvasRef.current);
      redraw();
    };
    document.fonts.addEventListener("loadingdone", again);
    return () => document.fonts.removeEventListener("loadingdone", again);
  }, [redraw]); // eslint-disable-line react-hooks/exhaustive-deps -- refs only

  /** Every page's items as the one list the board stores. */
  const allItems = () => {
    lists.current[cur.current] = strokes.current;
    return joinPages(lists.current, pagesRef.current);
  };
  const closed = useRef(false), deleted = useRef(false);
  /** The board as the app last had it, and its revision: what a save is made from, and what others' changes are told by. */
  const agreed = useRef<{ items: BoardItem[]; pages: BoardPage[]; rev: number; /** the items as the app sent or was sent them, in its order: what a save counts from. None: the next save sends everything */ wire?: BoardItem[] }>({ items: [], pages: normPages(), rev: 0 });
  const unheard = useRef(new Unheard());
  const saving = useRef<Promise<void>>(Promise.resolve()), saveMs = useRef<number[]>([]), wanted = useRef(0);
  const idle = () => !gesture.current && !pointers.current.size && editIdx.current < 0 && !editing.current && !trial.current;
  /** The hand is off the board (and no words are being typed): what is on it may be swapped for a merged list. */
  const handsOff = async () => { while (!idle()) await new Promise((ok) => window.setTimeout(ok, 100)); };
  /** What could not be saved, kept on this device under this tab's own key (lib/boardUnsaved.ts); and the copies other tabs left that are on the board here now. */
  const keepKey = useMemo(() => unsavedKey(boardId), [boardId]);
  const brought = useRef(new Map<string, string>());
  /** Keep what is not saved yet (or forget it, when that is nothing). False: this device has no room for it. */
  const keepHere = () => {
    const l = live.current;
    if (deleted.current) return true;
    const was = l ? { items: l.base, pages: l.basePages } : agreed.current;
    if (!keepUnsaved(keepKey, packUnsaved(was.items, was.pages, allItems(), pagesRef.current, (l?.unheard ?? unheard.current).sent()))) return false;
    brought.current.delete(keepKey);
    dropUnsaved(brought.current); // in this copy now
    brought.current.clear();
    return true;
  };
  /** Called as a save goes out; what it gives is called once it has landed: only what was drawn since it went is still kept. */
  const sending = (items: BoardItem[], pages: BoardPage[]) => {
    const sent = new Map(brought.current);
    return () => {
      dropUnsaved(sent);
      for (const [k, v] of sent) if (brought.current.get(k) === v) brought.current.delete(k);
      keepUnsaved(keepKey, deleted.current ? null : packUnsaved(items, pages, allItems(), pagesRef.current));
    };
  };
  /** Put back what tabs that are gone could not save, on to the board as it is now. */
  const bringBack = async () => {
    let any = false;
    for (const k of (await leftUnsaved(boardId)).filter((x) => x !== keepKey)) {
      await handsOff();
      const raw = readUnsaved(k);
      if (closed.current || readOnly.current) return;
      if (!raw || brought.current.get(k) === raw) continue;
      brought.current.set(k, raw);
      try {
        const kept = JSON.parse(raw) as Unsaved, b = applyUnsaved({ ...kept, items: kept.items.flatMap((x): (string | BoardItem)[] => (typeof x === "string" ? [x] : cleanItems([x]))) }, allItems(), pagesRef.current);
        show(b.items, b.pages);
        any = true;
      } catch { /* not ours to read: dropped with the next save */ }
    }
    if (!any) return;
    toast("What wasn't saved before is back on the board.");
    saveSoon();
  };
  /** A frame's worth of room in a long job; none when the tab is closing, as there may not be another. */
  const breather = () => (closed.current || document.hidden ? Promise.resolve() : new Promise<void>((ok) => window.setTimeout(ok, 0)));
  /** Send what changed, not a board of many MB for every line drawn; all of it when that was not understood. */
  const put = async (items: BoardItem[], pages: BoardPage[]): Promise<Board> => {
    const { wire, rev } = agreed.current;
    let had: Board | null = null;
    if (wire) try {
      const d = deltaOf(wire, items), many = d.length - d.filter(Array.isArray).length >= 100; // a few go as they are; many as text, written out a bit at a time and sent as it is
      had = many ? await api.updateBoardWritten(boardId, await packBlob(d, breather), { itemsOf: wire.length, pages, baseRev: rev }, SOURCE)
        : await api.updateBoard(boardId, { itemsDelta: await packDelta(d, breather), itemsOf: wire.length, pages, baseRev: rev }, SOURCE);
      if (!had.items) return had;
    } catch (e) { if (isStale(e)) throw e; }
    return api.updateBoard(boardId, { items, pages, baseRev: had?.updatedAt ?? rev }, SOURCE);
  };
  const save = useCallback((): Promise<void> => {
    window.clearTimeout(saveTimer.current);
    saveTimer.current = 0;
    keepHere(); // before anything is sent: the page or the app can go while it is on its way, or before the board is even read
    const push = async () => { // one at a time, each from the revision the last one left
      if (live.current) { live.current.save(); return; }
      const items = allItems(), wire = withOdd(items), pages = pagesRef.current, t0 = performance.now(), landed = sending(items, pages);
      unheard.current.add(agreed.current, items, pages);
      try {
        const b = await put(wire, pages);
        unheard.current.clear();
        agreed.current = { items, pages, rev: b.updatedAt, wire };
        saveMs.current = [...saveMs.current.slice(-4), performance.now() - t0]; // the last five: one slow save doesn't hold up the next
        if (b.size) setRoom(b.size);
        setRefused(null);
        setSlow(slowSave(saveMs.current));
        landed();
        setState((s) => (s === "loading" ? s : "ready"));
      } catch (e0) {
        let e = e0;
        if (isStale(e)) try { await takeRef.current(); return await push(); } catch (e1) { e = e1; } // someone saved first: theirs with mine, then again
        const kept = keepHere();
        if (isFullError(rawError(e))) setRefused(triedBytes(rawError(e)));
        setState(`Not saved yet. ${isFullError(rawError(e)) ? "This board is full: raise its limit in the page bar." : plainError(e)} It tries again every few seconds while the board is open. ${kept ? "Until then it is kept on this device." : "This device has no room to keep it, so leave the board open."}`);
        if (!saveTimer.current && !closed.current) saveTimer.current = window.setTimeout(save, 5000); // still only here: try again; not once the tab is closed, when what was drawn since is newer
      }
    };
    return (saving.current = saving.current.then(push));
  }, [boardId]); // eslint-disable-line react-hooks/exhaustive-deps -- the rest are refs
  /** Save in a moment; not while the pen is down, when it would cost the line a frame, unless it has been down a while. */
  const saveSoon = useCallback(() => {
    if (saveTimer.current) return;
    wanted.current = performance.now();
    const go = () => { if (gesture.current && performance.now() - wanted.current < SAVE_MAX) saveTimer.current = window.setTimeout(go, 60); else void save(); };
    const took = [...saveMs.current].sort((a, b) => a - b)[saveMs.current.length >> 1] ?? 0;
    saveTimer.current = window.setTimeout(go, Math.min(SAVE_MAX, Math.max(SAVE_MS, took * 20)));
  }, [save]);
  /** Take a whole board's items and pages (a load, or a server change): the page in front stays in front when it still exists. */
  const setAll = (items: BoardItem[], pgs?: BoardPage[]) => {
    const ps = normPages(pgs);
    pagesRef.current = ps;
    setPages(ps);
    lists.current = splitPages(items, ps);
    cur.current = Math.min(cur.current, ps.length - 1);
    setCurN(cur.current);
    strokes.current = lists.current[cur.current];
    sel.current = [];
    setSelN(0);
  };
  /** A whole board as the app has it, in place of what is here. */
  const setBoardAs = (b: Board) => {
    if (b.size) setRoom(b.size);
    setAll(readItems(b.items ?? b.strokes?.map((x) => ({ ...x, t: "stroke" as const }))), b.pages);
    agreed.current = { items: allItems(), pages: pagesRef.current, rev: b.updatedAt, wire: b.items };
  };
  /** What of the board as last read this app can't draw (undrawn): not shown, and part of every save. */
  const odd = useRef<BoardItem[]>([]);
  const readItems = (v: unknown) => { const l = cleanItems(v); odd.current = l.length === (v as unknown[] | undefined)?.length ? [] : undrawn(v); return l; };
  const withOdd = (items: BoardItem[]) => (odd.current.length ? [...items, ...odd.current] : items);
  /** The same items and pages with the view, the page in front and the selection kept. */
  const show = (items: BoardItem[], pages: BoardPage[]) => {
    const had = sel.current.map((i) => strokes.current[i]).filter(Boolean), front = pagesRef.current[cur.current]?.id;
    const autos = [...flows.current].map(([k, F]) => [k, F, autoAt(k)?.[1]] as const), shape = (a: BoardAuto) => keyOf([a.w, a.h, a.np ?? {}]);
    const ps = normPages(pages);
    if (JSON.stringify(ps) !== JSON.stringify(pagesRef.current)) { pagesRef.current = ps; setPages(ps); }
    lists.current = splitPages(items, ps);
    const at = ps.findIndex((p) => p.id === front);
    cur.current = at < 0 ? Math.min(cur.current, ps.length - 1) : at;
    if (at < 0) { undo.current = []; redo.current = []; setHist({ u: 0, r: 0 }); } // the page in front was removed elsewhere: its steps must not land on another
    setCurN(cur.current);
    strokes.current = lists.current[cur.current];
    sel.current = had.map((h) => strokes.current.findIndex((it) => it === h || (!!h.u && it.u === h.u))).filter((i) => i >= 0);
    setSelN(sel.current.length);
    for (const [k, F, was] of autos) { const it = autoAt(k)?.[1]; if (was && it && shape(it) !== shape(was)) F.elsewhere(it.np ?? {}); }
    redraw();
  };
  /** A board just read, or changed elsewhere: theirs, with whatever was done here since the last save (or since the tab opened). `l`: live from here on. */
  const take = (b: Board, l = live.current) => {
    if (b.size) setRoom(b.size);
    noteMeta(b);
    const first = !(live.current ?? agreed.current).rev, pages = normPages(b.pages), theirs = asHeld(readItems(b.items), pages);
    const was = live.current ? live.current.since(theirs, pages) : unheard.current.since(agreed.current, theirs, pages), [base, mine] = named(was.items, allItems(), theirs);
    live.current = l;
    if (b.updatedAt !== agreed.current.rev) unheard.current.clear(); // else one of them may land yet
    if (l) l.reset(theirs, pages, b.updatedAt); else agreed.current = { items: theirs, pages, rev: b.updatedAt, wire: b.items };
    if (sameList(mine, base) && JSON.stringify(pagesRef.current) === JSON.stringify(was.pages)) { show(theirs, pages); return; }
    // Done before the board was read: on top of it, where it was seen to go.
    show(first ? mergeKnown([], theirs, l ? withIds(mine) : mine) : l ? merge3(base, withIds(mine), theirs) : mergeKnown(base, ...oneOfEach(base, mine, theirs)), mergePages(was.pages, pagesRef.current, pages));
    saveSoon();
  };
  /** Read the board again and take it in, once the hand is off it: only what changed since the list this tab has, when the app still knows. */
  const takeNow = async () => {
    for (;;) {
      await handsOff();
      const { wire, rev } = agreed.current;
      let b = await api.getBoard(boardId, wire && { rev, of: wire.length });
      if (b.itemsSince) { const items = wire && applySteps(wire, b.itemsSince); b = items ? { ...b, items } : await api.getBoard(boardId); }
      if (!idle()) continue; // picked up the pen meanwhile: read again when it lifts
      take(b);
      redraw();
      return;
    }
  };
  const takeRef = useRef(takeNow);
  takeRef.current = takeNow;
  // A picture of this board for an agent starts from the list here (lib/useBoardSnapshotBridge.ts): read and painted already.
  useEffect(() => {
    const mine = () => { const { wire, rev } = agreed.current; return wire && !live.current ? { rev, wire } : null; };
    openLists.set(boardId, mine);
    return () => { if (openLists.get(boardId) === mine) openLists.delete(boardId); };
  }, [boardId]);
  const noteMeta = (b: Board) => {
    sound.setMs(b.recordingMs ?? null);
    theme.current = null;
    metaRef.current = { paper: b.paper, paperColor: b.paperColor, touch: b.touch, pressure: b.pressure, unit: b.unit ?? "px", scale: b.scale ?? 1 };
    setMeta(metaRef.current);
  };
  const [askFirst, askDialog] = useConfirmDelete();
  const unopened = useRef(false); // a big board on a small screen, not said yes to
  const sound = useBoardSound({ boardId, source: SOURCE, replay, recAt, events: recEvents, redraw: () => redraw(), save: () => save(), say: (m) => setNote(m) });

  const commit = useCallback((to: BoardItem[]) => {
    let next = relink(to); // a connector follows what it is attached to, and lets go of what was deleted
    const was = trial.current ?? strokes.current; // what was being tried out is part of this step
    trial.current = null;
    if (readOnly.current) { strokes.current = was; setNote(ENDED); redraw(); return; }
    if (next === was) return;
    if (live.current) next = withIds(next); // every item its own u, which the guests' edits merge by
    if (recAt.current !== null && next.length > strokes.current.length) {
      const t = Math.round(performance.now() - recAt.current), n = strokes.current.length; // what was added is at the end
      next = next.map((it, i) => (i >= n && it.at === undefined ? { ...it, at: t } : it));
    }
    sel.current = [];
    setSelN(0);
    { const keep = prefs.current.boardUndo ?? 200; undo.current = [...(keep > 0 ? undo.current.slice(1 - keep) : undo.current), { b: was, a: next }]; } // 200 steps as the original, or Settings → Boards
    redo.current = [];
    strokes.current = next;
    setHist({ u: undo.current.length, r: 0 });
    saveSoon();
    redraw();
  }, [saveSoon, redraw]);

  /** Show a change while a slider (or a colour) is still being moved. It is kept as one undo step by `endTrial`: as it is let go, or once it has been still a second, which the keyboard, a lost pointer and a control taken off the page all come to. */
  const tryOut = (next: BoardItem[]) => {
    trial.current ??= strokes.current;
    strokes.current = next;
    setHist((h) => ({ ...h })); // drawn again: the control shows what is on the board
    const end = () => { if (document.querySelector("input[type=range]:active")) trialEnds.current = window.setTimeout(end, 1000); else endTrialRef.current(); };
    window.clearTimeout(trialEnds.current);
    trialEnds.current = window.setTimeout(end, 1000);
    redraw();
  };
  const endTrial = () => {
    window.clearTimeout(trialEnds.current);
    if (!trial.current) return;
    const keep = sel.current;
    commit(strokes.current);
    sel.current = keep;
    setSelN(keep.length);
  };
  const endTrialRef = useRef(endTrial);
  endTrialRef.current = endTrial;
  const pageStep = useRef<(id: string, back: boolean) => void>(() => {});
  const step = useCallback((back: boolean) => {
    if (replay.current !== null || readOnly.current) return; // what it would change is not in view, or can't be changed
    if (gesture.current && gesture.current !== "pinch" && gesture.current !== "pan") return; // a line or a drag under way ends first
    endTrialRef.current();
    const [from, to] = back ? [undo, redo] : [redo, undo];
    const ch = from.current.pop();
    if (!ch) return;
    if (ch.page) { pageStep.current(ch.page, back); setHist({ u: undo.current.length, r: redo.current.length }); return; }
    // The step is merged onto the board as it is now, so what others, or the app, changed since stays.
    if (live.current) { to.current.push(ch); strokes.current = back ? merge3(ch.a, ch.b, strokes.current) : merge3(ch.b, ch.a, strokes.current); }
    else { const m = mergeStep(back ? ch.a : ch.b, back ? ch.b : ch.a, strokes.current); to.current.push(back ? { b: m.to, a: m.was } : { b: m.was, a: m.to }); strokes.current = m.now; }
    sel.current = [];
    setSelN(0);
    setHist({ u: undo.current.length, r: redo.current.length });
    saveSoon();
    redraw();
  }, [saveSoon, redraw]);

  useEffect(() => holdPictures(() => [...lists.current.flat(), ...strokes.current]), []);
  useEffect(() => onImageLoaded((src) => { if (scene.current?.loaded(src)) redraw(); }), [redraw]);
  useEffect(() => { if (tool !== "measure") setMeasured((m) => { if (m) shapeDraft.current = null; return null; }); }, [tool]);
  useEffect(() => { if (!POLY_TOOLS.includes(tool) && polyPend.current) { if (polyKind.current === "polyline") finishPoly(); else polyPend.current = shapeDraft.current = null; } }, [tool]); // eslint-disable-line react-hooks/exhaustive-deps -- a polyline left half drawn is kept as it stands

  // Load, and reload when another window or the API changes it. The board can be worked on before the first read is in: that is merged on to what comes.
  useEffect(() => {
    let alive = true, again = 0;
    closed.current = false;
    let openBig = false; // yes was said to a big board on a small screen
    let hadView: boolean | null = null; // whether this device kept a view of the board: a phone's first look starts at the first thing on it
    const load = (): Promise<void> =>
      (takeAhead(boardId) ?? api.getBoard(boardId)).then(async (b) => {
        if (!alive) return;
        if (!openBig && !viewRestored.current && (b.size?.bytes ?? 0) > PHONE_OPENS_BYTES && (window.matchMedia("(pointer: coarse)").matches || window.innerWidth < 640)) {
          unopened.current = true; // nothing else reads it in meanwhile
          // Not window.confirm: in the app window that asks nothing and is always yes.
          openBig = await askFirst({ action: "Open", button: "Open it", name: b.title, detail: `This board is ${mb(b.size!.bytes)} MB. It may be slow on this device.` });
          if (!alive) return;
          if (!openBig) return setState(NOT_OPENED);
          unopened.current = false;
          return load(); // afresh: it may have changed, or gone, while the question showed
        }
        do { await handsOff(); await saving.current; } while (!idle()); // a line or words under way end first, and a save on its way lands
        if (!alive) return;
        const go = soon.current, old = b.updatedAt < (live.current?.rev || agreed.current.rev); // a save (or another read) went past this one
        if (go && old) return load();
        const used = undo.current.length > 0; // something was done here already: the view stays with it
        titleRef.current = b.title;
        projRef.current = b.projectId ?? null;
        noteJoined(b.joined);
        if (!old) take(b, live.current ?? go);
        if (go) { soon.current = null; undo.current = []; redo.current = []; setHist({ u: 0, r: 0 }); } // steps from before the items had their ids
        const firstLoad = !viewRestored.current;
        if (firstLoad) { // the first load: each page's view as it was left last time
          viewRestored.current = true;
          hadView = false;
          try {
            left.current = (JSON.parse(localStorage.getItem(viewKey) ?? "{}") ?? {}) as Record<string, unknown>;
            pagesRef.current.forEach((pg, i) => { const v = leftIn(left.current[pg.id], [window.innerWidth, window.innerHeight]); if (!v) return; const k = v.ui! > 0 ? openZoom() / v.ui! : 1; views.current[i] = { x: v.x * k, y: v.y * k, z: v.z * k }; }); // left on a screen where the app is another size: the same part of the page, in proportion
            if (used) hadView = true;
            else if (views.current[cur.current]) {
              const v = views.current[cur.current]!, cv = canvasRef.current;
              if (!cv || !leftFar(v, strokes.current, cv.clientWidth, cv.clientHeight, clear.current(), openZoom())) { view.current = v; hadView = true; }
            }
          } catch { /* nothing kept, or private window */ }
        }
        const kept = live.current && !b.joined?.ended ? readKept() : null;
        if (kept) { // a restart (or a reload) with edits still waiting for the host: they are the board again, from the revision they were made at
          keptRef.current = kept;
          show(merge3(live.current!.base, withIds(allItems()), cleanItems(kept.items)), mergePages(live.current!.basePages, pagesRef.current, kept.pages));
          live.current!.reset(kept.base, kept.basePages, kept.rev);
          live.current!.unheard = new Unheard(kept.unheard);
          setOffline(true);
          live.current!.offline = true; // so the first answer from the host clears the note and the kept copy
          live.current!.save();
        }
        setState("ready");
        const onPhone = boardPhone(), first = placesOf(strokes.current)[0];
        if (firstLoad && prefs.current.boardTool === "pen" && toolRef.current === "pen" && (first || (onPhone && strokes.current.length))) { setTool("select"); setDrawing(false); } // a board of chats, goals and widgets is there to be used first, and on a phone every board to be looked at; the pen is a press away
        if (hadView === false) openView(); // not moved by hand on this device, in a window like this
        hadView = true;
        redraw();
        if (!b.joined?.ended) void bringBack();
      }).catch((e) => {
        if (!alive) return;
        if (isNotFound(e) && !viewRestored.current) return onGone(); // one that was open keeps what is on it, and says why it isn't saved
        setState(`The board can't be read: ${plainError(e)} It tries again every few seconds.`);
        again = window.setTimeout(load, 5000);
      });
    void load();
    loadRef.current = load;
    // A reload or a closed window inside the moment before a save goes out: kept on this device as the page leaves.
    const leaving = () => { wrapUpRef.current(); keepHere(); };
    window.addEventListener("pagehide", leaving);
    let unread = ""; // why a change made elsewhere isn't here yet
    const reread = () => {
      if (viewRestored.current) window.clearTimeout(again); // until the first read lands, that timer is the first read's own
      void takeRef.current().then(() => { if (alive && unread) { const said = unread; unread = ""; setState((s) => (s === said ? "ready" : s)); } }, (e) => {
        if (!alive) return;
        setState((unread = `A change made elsewhere can't be read: ${plainError(e)}${isNotFound(e) ? "" : " It tries again every few seconds."}`));
        if (!isNotFound(e)) again = window.setTimeout(reread, 5000);
      });
    };
    const un = api.onBoardsChanged(({ id, deleted: gone, source }) => {
      if (id === boardId && gone) deleted.current = true; // nothing of it is kept any more
      if ((id && id !== boardId) || gone || source === SOURCE) return; // an empty id is whichever board (tellMissed)
      if (unopened.current || (!id && !viewRestored.current)) return; // not read yet: that read is still trying
      if (live.current) live.current.pull(); // shared: merge theirs with ours, keep undo
      else reread();
    });
    return () => {
      alive = false;
      window.removeEventListener("pagehide", leaving);
      window.clearTimeout(again);
      closed.current = true;
      void un.then((f) => f());
      wrapUpRef.current(); // the tab closed with the pen still down, or words half typed: those too
      if (saveTimer.current) void save();
    };
  }, [boardId, redraw, save]);

  // While this tab is open it holds a lock by its copy's name, so no other takes it for left behind. Closed, with its last save
  // landed or given up, it lets go and says so: the board may be open again by then, here or in another window.
  useEffect(() => {
    const channel = new BroadcastChannel("mz-board-closed");
    channel.onmessage = (e) => { if (e.data === boardId && !closed.current && !unopened.current) void takeRef.current().then(() => bringBack()).catch(() => {}); };
    let free = () => {};
    const held = new Promise<void>((ok) => (free = ok)), lock = navigator.locks?.request(keepKey, () => held).catch(() => {});
    return () => void (async () => { // runs after the clean-up above, which sends the last save
      channel.onmessage = null;
      await saving.current;
      while (live.current?.busy) await new Promise((ok) => window.setTimeout(ok, 100));
      free();
      await lock;
      channel.postMessage(boardId);
      channel.close();
    })();
  }, [boardId, keepKey]); // eslint-disable-line react-hooks/exhaustive-deps -- the rest are refs

  useEffect(() => { if (exportAsked && state === "ready") { setExportOn(true); useBoardOptions.setState({ exportId: null }); } }, [exportAsked, state]);

  const loadRef = useRef<() => Promise<unknown>>(() => Promise.resolve());
  /** Sharing started or stopped (the Share button reports it): go live, or back to plain saves. */
  const onShare = useCallback((sh: ChatShare | null) => {
    const on = !!sh?.active;
    const here = new Set((sh?.people ?? []).map((p) => p.id));
    for (const id of cursors.current.keys()) if (!on || !here.has(id)) cursors.current.delete(id);
    const l = live.current;
    if (on === !!(l ?? soon.current)) { redraw(); return; }
    if (!on) { if (l) { agreed.current = { items: l.base, pages: l.basePages, rev: l.rev }; unheard.current = l.unheard; } live.current = soon.current = null; if (l && !readOnly.current && !sameList(allItems(), l.base)) saveSoon(); /* drawn since the last save that went through */ redraw(); return; }
    soon.current = new LiveSync({
      get: () => api.getBoard(boardId).then((b) => { noteJoined(b.joined); return { items: readItems(b.items), pages: normPages(b.pages), rev: b.updatedAt }; }),
      put: (items, pages, baseRev) => { const landed = sending(items, pages); return api.updateBoard(boardId, { items: withOdd(items), pages, baseRev }, SOURCE).then((b) => { landed(); return b.updatedAt; }); },
      local: () => ({ items: allItems(), pages: pagesRef.current }),
      apply: show,
      idle,
      error: (e) => { keepHere(); setNote(plainError(e)); },
      offline: (on, kept) => {
        setOffline(on);
        if (!on) keepHere(); // the host has it all, perhaps by a save whose answer never came
        keptRef.current = on ? kept ?? null : null;
        try { if (on && kept) localStorage.setItem(offKey, JSON.stringify(kept)); else localStorage.removeItem(offKey); } catch { /* too big (pictures) or private window: kept until the app closes */ }
      },
    });
    void loadRef.current(); // a fresh read: sharing gave every item its u, and live starts from there
  }, [boardId, redraw]); // eslint-disable-line react-hooks/exhaustive-deps -- refs and stable setters
  // A joined board is live while its share is (its saves merge with the host's), plain once it has ended.
  const isJoined = !!joined, joinEnded = !!joined?.ended;
  useEffect(() => { if (isJoined) onShare(joinEnded ? null : ({ active: true, people: [] } as unknown as ChatShare)); }, [isJoined, joinEnded, onShare]);
  // The host stopped sharing while edits were waiting: they go into an editable copy of your own instead of being lost.
  useEffect(() => {
    const kept = joinEnded ? readKept() : null;
    if (!kept) return;
    keptRef.current = null;
    setOffline(false);
    try { localStorage.removeItem(offKey); } catch { /* private window */ }
    void makeEditableCopy(boardId).then(async (c) => {
      const theirs = cleanItems(c.items), pages = normPages(c.pages), was = new Unheard(kept.unheard).since({ items: kept.base, pages: kept.basePages }, theirs, pages);
      await api.updateBoard(c.id, { items: [...merge3(was.items, kept.items, theirs), ...undrawn(c.items)], pages: mergePages(was.pages, kept.pages, pages) }, SOURCE);
      setNote(`The host stopped sharing while you were offline. Your changes are in "${c.title}", a board of your own, in a tab beside this one.`);
    }).catch((e) => setNote(`The host stopped sharing and your waiting changes could not be copied: ${plainError(e)}`));
  }, [joinEnded]); // eslint-disable-line react-hooks/exhaustive-deps -- refs and stable setters
  // The guests' cursors and selections.
  useEffect(() => {
    let off: (() => void) | undefined, dead = false;
    void api.onBoardCursor((c) => {
      if (c.boardId !== boardId || c.kind === "host" || !live.current) return;
      cursors.current.set(c.id, { ...c, at: Date.now() });
      const w = window as unknown as { __boardCursors?: string[]; __boardCursorSel?: string[] }; // read by the test scripts
      w.__boardCursors = [...cursors.current.values()].map((x) => x.name);
      w.__boardCursorSel = [...cursors.current.values()].flatMap((x) => x.sel);
      redraw();
    }).then((u) => (dead ? u() : (off = u)));
    return () => { dead = true; off?.(); };
  }, [boardId, redraw]);
  /** Tell the guests where the host is pointing and what is selected (at most ~12 times a second). */
  const cursorOut = useMemo(() => throttleLast((p: Pt) => {
    const [x, y] = toBoard(view.current, p.x, p.y);
    const sel1 = sel.current.map((i) => (strokes.carry?.from ?? strokes.current)[i]?.u).filter((u): u is string => !!u);
    void api.boardShareCursor(boardId, x, y, cur.current ? pagesRef.current[cur.current]?.id : undefined, sel1).catch(() => {});
  }), [boardId]);
  const sendCursor = (p: Pt) => { if (live.current) cursorOut(p); };

  /** Bring page `i` to the front: the one leaving keeps its items and its view; undo starts afresh. */
  const goPage = (i: number, fit = false) => {
    if (i < 0 || i >= pagesRef.current.length || i === cur.current) return;
    wrapUpRef.current();
    if (recAt.current !== null) { // a recording replays its page changes
      const at = Math.round(performance.now() - recAt.current);
      if (!recEvents.current.length) recEvents.current.push({ at: 0, k: "page", id: pagesRef.current[cur.current].id });
      recEvents.current.push({ at, k: "page", id: pagesRef.current[i].id });
    }
    lists.current[cur.current] = strokes.current;
    if (!presenting.current) leaveView();
    const back = i < cur.current;
    cur.current = i;
    setCurN(i);
    strokes.current = lists.current[i] ?? [];
    const cv = canvasRef.current;
    const nf = framesOf(strokes.current).length;
    frameAt.current = fit && nf ? (back ? nf - 1 : 0) : -1;
    setFrameN(frameAt.current); // stepping onto a page with frames starts at its first (or, going back, its last)
    if (fit) view.current = presentFit(strokes.current, frameAt.current, cv);
    else if (views.current[i]) view.current = views.current[i]!;
    else openView();
    sel.current = [];
    setSelN(0);
    undo.current = [];
    redo.current = [];
    setHist({ u: 0, r: 0 });
    editIdx.current = -1;
    setEdit(null);
    redraw();
    // Typeset maths on a page not drawn before is measured by that first draw: fit again with the real sizes.
    if (fit) window.setTimeout(() => { if (presenting.current && cur.current === i) { view.current = presentFit(strokes.current, frameAt.current, cv); redraw(); } }, 80);
  };
  /** Change the page list (and what is on the pages) and save it at once. */
  const setPageList = (ps: BoardPage[], order: number[], to: number) => {
    wrapUpRef.current();
    lists.current[cur.current] = strokes.current;
    leaveView();
    const old = lists.current, oldViews = views.current;
    lists.current = order.map((o) => (o < 0 ? [] : old[o]));
    views.current = order.map((o) => (o < 0 ? undefined : oldViews[o])) as View[];
    pagesRef.current = ps;
    setPages(ps);
    cur.current = to;
    setCurN(to);
    strokes.current = lists.current[to];
    if (views.current[to]) view.current = views.current[to]!; else openView();
    sel.current = [];
    setSelN(0);
    undo.current = [];
    redo.current = [];
    setHist({ u: 0, r: 0 });
    save();
    redraw();
  };
  const idx = () => pagesRef.current.map((_, i) => i);
  const addPage = (id = newPageId()) => {
    const most = prefs.current.boardMaxPages ?? 100;
    if (most > 0 && pagesRef.current.length >= most) { setNote(`This board has ${most} pages, its limit. Raise it in Settings → Boards.`); return; }
    const order = [...idx()], ps = [...pagesRef.current], at = cur.current + 1;
    order.splice(at, 0, -1);
    ps.splice(at, 0, { id, name: "" });
    setPageList(ps, order, at);
    undo.current = [{ b: [], a: [], page: id }]; setHist({ u: 1, r: 0 });
  };
  pageStep.current = (id, back) => { // a page just added, undone: back to the one before it. Redo brings it back, and what was drawn on it after
    const later = redo.current;
    if (!back) { addPage(id); redo.current = later; return; }
    const i = pagesRef.current.findIndex((p) => p.id === id);
    if (i < 0 || pagesRef.current.length < 2) return;
    if (strokes.current.length) { setNote("The new page stays: something else has been put on it since."); return; }
    setPageList(pagesRef.current.filter((_, k) => k !== i), idx().filter((k) => k !== i), Math.max(0, i - 1));
    redo.current = [...later, { b: [], a: [], page: id }];
  };
  const renamePage = (name: string) => setPageList(pagesRef.current.map((p, i) => (i === cur.current ? { ...p, name } : p)), idx(), cur.current);
  /** Page `from` moved to place `to`; the page in front stays in front, wherever it lands. */
  const reorderPage = (from: number, to: number) => {
    if (from === to) return;
    const order = idx(), ps = [...pagesRef.current];
    order.splice(to, 0, order.splice(from, 1)[0]!);
    ps.splice(to, 0, ps.splice(from, 1)[0]!);
    setPageList(ps, order, order.indexOf(cur.current));
  };
  const movePage = (by: -1 | 1) => reorderPage(cur.current, cur.current + by);
  /** A frame as a small picture's URL, for the Frames list, as the original's Pages list shows each sheet. */
  const frameThumb = async (f: Extract<BoardItem, { t: "frame" }>) => {
    const cv = canvasRef.current, b: Box = [f.x, f.y, f.x + f.w, f.y + f.h];
    if (!cv) return null;
    const inside = strokes.current.filter((it) => { const q = bounds(it); return q[2] >= b[0] && q[0] <= b[2] && q[3] >= b[1] && q[1] <= b[3]; });
    const png = await boardPng(inside, metaRef.current.paper, metaRef.current.paperColor || getComputedStyle(cv).getPropertyValue("--color-bg").trim() || "#fff", inkOf(cv, metaRef.current.paperColor), metaRef.current, { box: b, maxSide: 112 });
    return png ? URL.createObjectURL(png) : null;
  };
  const pageThumb = async (i: number) => {
    const cv = canvasRef.current;
    if (!cv) return null;
    lists.current[cur.current] = strokes.current;
    const png = await boardPng(lists.current[i] ?? [], metaRef.current.paper, metaRef.current.paperColor || getComputedStyle(cv).getPropertyValue("--color-bg").trim() || "#fff", inkOf(cv, metaRef.current.paperColor), metaRef.current, { maxSide: 112 });
    return png ? URL.createObjectURL(png) : null;
  };
  const deletePage = () => {
    if (pagesRef.current.length < 2) return;
    const order = idx().filter((i) => i !== cur.current);
    setPageList(pagesRef.current.filter((_, i) => i !== cur.current), order, Math.min(cur.current, order.length - 1));
  };
  /** Present mode: the page full-window, fitted large; the view it left is put back. */
  const startPresent = (page?: number) => {
    if (presenting.current) { if (page !== undefined) goPage(page, true); return; }
    wrapUpRef.current();
    leaveView();
    presenting.current = true;
    trail.current = [];
    laser.current = null;
    sel.current = [];
    setSelN(0);
    setPanel(null);
    setPresent(true);
    if (page !== undefined) goPage(page);
    window.setTimeout(() => wrapRef.current?.focus({ preventScroll: true }), 0);
  };
  const playSound = (from?: number) => {
    if (replay.current === null) { wrapUpRef.current(); sel.current = []; setSelN(0); redraw(); }
    void sound.play(from);
  };
  const stopPresent = () => {
    if (!presenting.current) return;
    presenting.current = false;
    trail.current = [];
    laser.current = null;
    setPresent(false);
    wrapRef.current?.focus({ preventScroll: true }); // the bar with "Leave" on it is gone
    const kept = views.current[cur.current];
    if (kept) view.current = kept;
    else window.setTimeout(() => { if (!presenting.current) { openView(); redraw(); } }, 60); // a page first seen while presenting: fitted once the board is its own size again
    redraw();
  };
  /** Next or previous: the next frame on this page if it has frames, else the next page. */
  const presentStep = (d: number) => {
    const n = frameAt.current + d, count = framesOf(strokes.current).length;
    if (count && frameAt.current >= 0 && n >= 0 && n < count) { frameAt.current = n; setFrameN(n); go(presentFit(strokes.current, n, canvasRef.current), 110); }
    else goPage(cur.current + d, true);
  };
  // The top layer, so no pane's transform or clip can hold the page back from filling the window.
  useEffect(() => {
    const el = wrapRef.current as (HTMLDivElement & { showPopover?: () => void; hidePopover?: () => void }) | null;
    if (!present || !el?.showPopover) return;
    el.setAttribute("popover", "manual");
    try { el.showPopover(); } catch { /* a browser without it keeps the fixed box */ }
    return () => { try { el.hidePopover?.(); } catch { /* already hidden */ } el.removeAttribute("popover"); };
  }, [present]);
  useEffect(() => {
    if (!present) return;
    // The wrapper grows to the whole window; fit the page once the canvas has its new size.
    const id = window.setTimeout(() => { frameAt.current = framesOf(strokes.current).length ? Math.max(0, frameAt.current) : -1; setFrameN(frameAt.current); view.current = presentFit(strokes.current, frameAt.current, canvasRef.current); redraw(); }, 60);
    return () => window.clearTimeout(id);
  }, [present, redraw]);
  useEffect(() => {
    const un = api.onBoardPresent((e) => {
      if (e.id !== boardId) return;
      if (!e.on) stopPresent();
      else startPresent(e.page ? e.page - 1 : undefined);
    });
    return () => { void un.then((f) => f()); };
  });

  // Size the canvas to its pane; wheel and Safari's pinch need listeners that can preventDefault.
  useEffect(() => {
    const wrap = wrapRef.current, cv = canvasRef.current;
    if (!wrap || !cv) return;
    // At 125% or 150% a pane can start on part of a screen pixel, and then what lies over the canvas (panels, words, maths) is soft: it is moved on to a whole one.
    const pane = wrap.closest<HTMLElement>(".trellis-layer > *");
    let off = [0, 0];
    const onPixel = () => {
      const at = pane?.getBoundingClientRect(), dpr = window.devicePixelRatio || 1;
      if (!at?.width) return;
      const next = [at.x - off[0], at.y - off[1]].map((v) => Math.round(v * dpr + 0.02) / dpr - v); // a hair over, or exactly half a pixel goes up one time and down the next, for ever
      if (Math.hypot(next[0] - off[0], next[1] - off[1]) < 0.01) return;
      off = next;
      pane!.style.translate = `${off[0]}px ${off[1]}px`;
    };
    const finger = window.matchMedia("(pointer: coarse)");
    let kept = 0;
    const fit = () => {
      if (asleep.current) return;
      const c = finger.matches, w0 = wrap.clientWidth / ui.current; // in the controls' own px; a finger's buttons are wider
      setCoarse(c); setTouched(fingerSeen); setNarrow(w0 < 560 || boardPhone()); setTight(w0 < (c || fingerSeen ? 1120 : 900)); setCompact(w0 < (c || fingerSeen ? 800 : 760)); // compact: the style panel would cover the toolbar, so it starts folded
      setRoomy((wrap.parentElement?.clientWidth ?? 0) / ui.current >= 272 + 640); // of the board and the panel together, so docking it can't change the answer
      const dpr = window.devicePixelRatio || 1;
      onPixel();
      const w = Math.ceil(wrap.clientWidth * dpr), h = Math.ceil(wrap.clientHeight * dpr);
      if (cv.width !== w && boardPhone() && opened.current && !undo.current.length) { opened.current.at = performance.now(); window.setTimeout(() => reopen.current(), 60); } // a phone turned round before the board was moved (its keyboard changes only the height): opened again, once the bars are in place
      if (cv.width !== w || cv.height !== h) { cv.width = w; cv.height = h; if (cards.current?.inKey) { window.clearTimeout(kept); kept = window.setTimeout(() => keepIn.current(), 200); } } // once it stops changing
      for (const c of [cv, inkCv.current]) if (c) { c.style.width = `${w / dpr}px`; c.style.height = `${h / dpr}px`; } // a canvas pixel is a screen pixel, at 125% and 150% too
      if (inkCv.current) (inkLine.current ??= new LiveInk(inkCv.current)).size(w, h);
      theme.current = null;
      draw();
    };
    wake.current = () => { asleep.current = false; fit(); };
    refit.current = fit;
    finger.addEventListener("change", fit);
    wrap.addEventListener("pointerup", (e) => { if (e.pointerType === "touch" && !fingerSeen) { fingerSeen = true; const grow = () => { if (pointers.current.size) window.setTimeout(grow, 350); else fit(); }; window.setTimeout(grow, 350); } }, true); // a touch laptop: its mouse is what it says it has, so a finger is noticed when it comes, and the bars grow once that press is over, never in the middle of the next
    const ro = new ResizeObserver(fit);
    ro.observe(wrap);
    const moved = new MutationObserver(onPixel); // the layout moves a pane by its style
    if (pane) moved.observe(pane, { attributeFilter: ["style"] });
    // Moving the window to another screen, or the browser's own zoom, changes the pixel ratio without resizing the pane.
    let mq: MediaQueryList | null = null, ratio = window.devicePixelRatio;
    const watchDpr = () => { ratio = window.devicePixelRatio; mq?.removeEventListener("change", onDpr); mq = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`); mq.addEventListener("change", onDpr); };
    const onDpr = () => { fit(); watchDpr(); };
    watchDpr();
    const checkDpr = () => { if (window.devicePixelRatio !== ratio) onDpr(); }; // the query's event does not always come, so the pointer's first move on the board looks too
    window.addEventListener("resize", checkDpr);
    wrap.addEventListener("pointermove", checkDpr, { passive: true });
    cv.addEventListener("contextrestored", redraw); // the graphics card was reset: the canvas is empty until it is drawn again
    const at = (e: { clientX: number; clientY: number }): Pt => {
      const r = cv.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top };
    };
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (presenting.current) return;
      // A trackpad pinch arrives as a wheel with ctrl held.
      const zoom = e.ctrlKey || e.metaKey || (prefs.current.boardWheel === "zoom" && !e.shiftKey), line = e.deltaMode === 1 ? 33 : 1, dx = e.deltaX * line, dy = e.deltaY * line;
      const step = notched(e as WheelEvent & { wheelDeltaX?: number; wheelDeltaY?: number }), v = step ? view.end : view.current, p = at(e);
      const to = zoom ? zoomAt(v, p.x, p.y, Math.exp(-dy * 0.0035)) : e.shiftKey && !dx ? { ...v, x: v.x - dy } : { ...v, x: v.x - dx, y: v.y - dy };
      if (step) view.glide(to); else view.current = to; // a mouse's notch is eased over a few frames; a trackpad is followed as it moves
      redraw();
    };
    let scale = 1;
    const onGesture = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale: number; clientX: number; clientY: number };
      if (e.type === "gesturestart") scale = 1;
      const p = at(g);
      view.current = zoomAt(view.current, p.x, p.y, g.scale / scale);
      scale = g.scale;
      redraw();
    };
    // "ink" is the theme's text colour: redraw when the theme changes under an open board.
    const mo = new MutationObserver(() => { theme.current = null; redraw(); });
    const calm = window.matchMedia("(prefers-reduced-motion: reduce)"), onCalm = () => { view.calm = calm.matches; };
    onCalm();
    calm.addEventListener("change", onCalm);
    // A pen reports faster than the screen refreshes: its ink goes on as each report comes, on the canvas of its own.
    let beat = 0; // when the last frame of the line under way began, for the speed report
    const pace = () => { const t = performance.now(); if (gesture.current !== "draw" || pointers.current.size !== 1) { beat = 0; return; } boardTime("Drawing", t - beat); beat = t; requestAnimationFrame(pace); };
    const onRaw = (e: Event) => {
      const q = e as PointerEvent, s = draft.current;
      if (gesture.current !== "draw" || !s || s.e || s.o || snap.current || !pointers.current.has(q.pointerId) || q.timeStamp <= penTime.current) return;
      takePoints.current(q, q.pointerType);
      if (performance.now() - inkedAt.current > 2) { inkedAt.current = performance.now(); paintInk(); boardTime("Pen to ink", performance.now() - q.timeStamp); if (!beat) { beat = performance.now(); requestAnimationFrame(pace); } }
    };
    cv.addEventListener("pointerrawupdate", onRaw);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "style", "data-theme"] });
    cv.addEventListener("wheel", onWheel, { passive: false });
    // Over a panel the wheel still moves the board, and Ctrl still zooms it (not the page), unless the panel has its own to scroll.
    const layer = layerRef.current, onOver = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) for (let el = e.target as HTMLElement | null; el && el !== layer; el = el.parentElement) if (el.scrollHeight > el.clientHeight + 1 && getComputedStyle(el).overflowY !== "visible") return;
      onWheel(e);
    };
    layer?.addEventListener("wheel", onOver, { passive: false });
    cv.addEventListener("gesturestart", onGesture);
    cv.addEventListener("gesturechange", onGesture);
    return () => {
      ro.disconnect(); window.clearTimeout(kept);
      moved.disconnect();
      if (pane) pane.style.translate = ""; // what opens here next starts from the layout's own place
      finger.removeEventListener("change", fit); // left on, it held every board ever opened: its canvases, items and controls
      mq?.removeEventListener("change", onDpr);
      window.removeEventListener("resize", checkDpr);
      wrap.removeEventListener("pointermove", checkDpr);
      cv.removeEventListener("contextrestored", redraw);
      mo.disconnect();
      calm.removeEventListener("change", onCalm);
      cv.removeEventListener("pointerrawupdate", onRaw);
      cv.removeEventListener("wheel", onWheel); layer?.removeEventListener("wheel", onOver);
      cv.removeEventListener("gesturestart", onGesture);
      cv.removeEventListener("gesturechange", onGesture);
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      scene.current?.free();
      scene.current = null;
    };
  }, [draw, redraw]); // eslint-disable-line react-hooks/exhaustive-deps -- the rest are refs

  // An open tab nobody is looking at: its pixels (up to 320 MB at 4K) go after a while, and are painted again when it is shown.
  const inView = useInFront();
  useLayoutEffect(() => { cards.current?.sleep(!inView); if (inView) redraw(); }, [inView]); // cards stop at once behind another tab; the pixels go after a while
  // POST /api/boards/:id/cards/open: into a chat's card, or back out. Kept by the app's shell until this board is here to take it.
  const asked = useBoardOptions((s) => (s.card?.id === boardId ? s.card : null));
  useEffect(() => {
    if (!asked || (asked.on && (state !== "ready" || !inView))) return;
    let timer = 0, tries = 0;
    const done = () => useBoardOptions.setState({ card: null });
    const take = () => {
      if (!asked.on) { done(); setNoteSheet(null); leaveCard(false); return; }
      if (asked.notebook) { done(); void takeRef.current().catch(() => {}).then(() => toNote(asked.notebook!, asked.ms ?? undefined)); return; } // its card may have been put there just now
      const it = withCards().find((x) => (asked.tab ? x.t === "window" && x.tab === asked.tab && (!asked.chat || x.chat === asked.chat) : x.t === "chat" && x.chat === asked.chat)), key = it && cards.current?.keyOf(it);
      if (key) { done(); enterKey(key); } else if (++tries < 20) timer = window.setTimeout(take, 150); // a goal's cards are read after the board
      else { done(); setNote(asked.tab ? "That window isn't on this page of the board" : "That chat isn't on this page of the board"); }
    };
    timer = window.setTimeout(take, 60); // a board that has just come to the front is measured first
    return () => window.clearTimeout(timer);
  }, [asked, state, inView]); // eslint-disable-line react-hooks/exhaustive-deps -- once for each request; what it calls reads refs
  useLayoutEffect(() => {
    if (inView) { if (asleep.current) wake.current(); return; }
    const id = window.setTimeout(() => {
      asleep.current = true;
      scene.current?.clear();
      inkLine.current?.size(0, 0);
      if (canvasRef.current) canvasRef.current.width = canvasRef.current.height = 0;
    }, HIDDEN_KEEP_MS);
    return () => window.clearTimeout(id);
  }, [inView]);
  const hush = () => { // its own only (one taken off the board too): a board beside this one plays on
    everyItem().forEach((it) => { if (it.t === "notebook") pauseNote(it.notebook); });
    addNotes.current.forEach((n) => { if (n.boardId === boardId) pauseNote(n.id); });
  };
  useEffect(() => { if (inView) return boardUp(boardId); hush(); if (sound.mode === "playing") sound.pause(); }, [inView, boardId]); // eslint-disable-line react-hooks/exhaustive-deps -- as it is when the tab goes behind // what records here shows here; nothing plays on behind another tab
  useEffect(() => hush, []); // eslint-disable-line react-hooks/exhaustive-deps -- it reads refs
  useEffect(() => watchNotes(undefined, (all) => {
    addNotes.current = all;
    const mine = all.filter((n) => n.boardId === boardId), said = (l: Notebook[]) => l.map((n) => [n.id, n.title, n.status, n.hasAudio, n.recStartedAt, n.carded].join()).join("|");
    setNotes((was) => (said(was) === said(mine) ? was : mine));
    if (addOn.current) setAddRows((n) => n + 1);
  }), [boardId]);
  // Notebooks from before they were cards: each gets its card, once, over its write-up where that is on this page, else in free space near what is in view. The app puts it there
  // (`once`), so another window or device doing the same makes no second one, and it is no step of this board's undo.
  const carding = useRef(new Set<string>());
  useEffect(() => {
    const cv = canvasRef.current;
    if (state !== "ready" || !inView || !cv?.clientWidth || readOnly.current || joined) return;
    const due = cardless(notes, everyItem()).filter((n) => !carding.current.has(n.id)), page = cur.current + 1, there = [...strokes.current];
    if (!due.length) return;
    const c = clear.current(), [x, y] = board({ x: c.l + 60, y: c.t + 40 });
    void (async () => {
      for (const n of due) {
        carding.current.add(n.id);
        const own = boxOf(there.filter((it) => (it as { nb?: string }).nb === n.id));
        const [fx, fy] = freeSpot({ x: own ? own[0] : x, y: own ? own[1] - FRESH[1] - 24 : y, w: FRESH[0], h: FRESH[1] }, there);
        there.push({ t: "notebook", notebook: n.id, x: fx, y: fy, w: FRESH[0], h: FRESH[1] });
        await api.placeNotebookCard(n.id, { boardId, x: Math.round(fx), y: Math.round(fy), page, once: true })
          .then(() => { if (cur.current + 1 === page && !(view.current === opened.current?.v && performance.now() - opened.current.at < 5000)) seeNew({ x: fx, y: fy, w: FRESH[0], h: FRESH[1] }); }) // a board just opened for the first time is fitted again by itself
          .catch((e) => { carding.current.delete(n.id); setNote(plainError(e)); });
      }
    })();
  }, [notes, state, inView, joined]); // eslint-disable-line react-hooks/exhaustive-deps -- what is on the board is read when it runs
  useEffect(() => {
    const h = cardsHost.current;
    if (!h) return;
    const c = new ChatCards(h, {
      open: openChat, needs: setCardRows, live: setLiveCards, into: (key) => enterKey(key),
      left: () => { backTo.current = null; if (cardsHost.current?.contains(document.activeElement)) wrapRef.current?.focus({ preventScroll: true }); },
      pinch: (cx0, cy0, cx, cy, k, start) => { if (start || !pinchFrom.current) pinchFrom.current = view.current; const z = zoomAt(pinchFrom.current, cx0, cy0, k); view.current = { ...z, x: z.x + cx - cx0, y: z.y + cy - cy0 }; redraw(); },
      wheel: (e) => canvasRef.current?.dispatchEvent(new WheelEvent("wheel", { deltaX: e.deltaX, deltaY: e.deltaY, deltaMode: e.deltaMode, clientX: e.clientX, clientY: e.clientY, ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey, bubbles: true, cancelable: true })),
      redraw: () => redraw(),
      reviews: (l) => { setReviewCards(l); reopen.current(); },
      look: (b) => { const cv = canvasRef.current, to = cv && readAt(b, cv, view.current, clear.current()); if (to) go(land(to, b), 110); },
      widget: (it, filter) => { const i = strokes.current.indexOf(it); if (i >= 0) commit(strokes.current.map((x, k) => (k === i ? { ...it, filter } : x))); },
      flows: setFlowHosts, notes: setNoteHosts,
      openTab: (tab, chat) => openWindowTab(tab, chat),
    });
    cards.current = c;
    if (!inView) c.sleep(true); // opened behind another tab: the effect that says so ran before there were cards
    redraw();
    // A chat dragged in from the sidebar lands as a card where it is let go.
    const el = wrapRef.current, drop = (e: Event) => dropRef.current(e);
    el?.addEventListener("mz-chat-drop", drop);
    return () => { el?.removeEventListener("mz-chat-drop", drop); c.destroy(); cards.current = null; };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps -- once; what it calls reads refs
  /** This page as it opens when it was not left by hand in a window like this one. */
  const openView = () => {
    opened.current = { v: view.current = { x: 0, y: 0, z: openZoom() }, at: strokes.current.length ? performance.now() : -Infinity }; // an empty one stays put for what is added
    reopen.current();
  };
  /** Keeps where this page is looked at: for as long as the board is open, and past that if it was moved from where it opened. */
  const leaveView = () => {
    const was = views.current[cur.current], v = view.current, id = pagesRef.current[cur.current]?.id;
    views.current[cur.current] = v;
    if (id && v !== was && v !== opened.current?.v) left.current[id] = leaveIn(left.current[id], { ...v, ui: openZoom(), win: [window.innerWidth, window.innerHeight] });
  };
  /** The board just opened, not moved yet: to where it opens, and again as what is on it turns out bigger (an automation's steps are read after it) or has review cards beside it, if they are drawn that far out. */
  reopen.current = () => {
    const o = opened.current, cv = canvasRef.current;
    if (!o || !cv || view.current !== o.v || performance.now() - o.at > 5000) return;
    const { v, fit, first, column } = firstView(strokes.current, cv.clientWidth, cv.clientHeight, clear.current(), openZoom(), boardPhone());
    let to = fit ? fitAll(24, fit) : first ? land(v, first, 0, true) : v;
    if (column) { // the first with what stands under it, where that leaves fewer half seen: a column of goals on a laptop
      const under = land(column.v, column.first, 0, true), n = (at: View) => halfSeen(at, cards.current?.boxes(at.z) ?? [], cv.clientWidth, cv.clientHeight, clear.current());
      if (n(under) < n(to)) to = under;
    }
    o.v = view.current = to; cards.current?.arrive(to); redraw();
  };
  /** The board's items with each goal frame's cards (its lead and sub-agents) after it, as the cards lay them out. */
  const withCards = () => cards.current?.expand(strokes.current) ?? strokes.current;
  /**
   * Arrow `i` drawn or an end moved by the owner: its ends tied to what they land on, connected when its head is on a chat
   * card. One from an automation frame starts on the step under its tail (`ap`); while that automation is on it would run
   * on its own with each run, so it asks first, and stays a line if the answer is no.
   */
  const tie = (items: BoardItem[], i: number, moved?: "a" | "b"): BoardItem[] => {
    let out = bindEnds(items, i, 8 / view.current.z);
    const s = out[i];
    const from = s?.t === "shape" && s.a ? out.find((it) => it.t === "auto" && it.id === s.a) : undefined;
    const raw = items[i]; let hands = "";
    if (s?.t === "shape" && from?.t === "auto" && raw?.t === "shape") {
      const at = cards.current?.autoNodeAt(from, raw.x1, raw.y1);
      out = [...out]; const { ap: _p, af: _f, ...rest } = s;
      out[i] = at ? { ...rest, ap: at.key, af: at.af } : rest; hands = at?.name ?? "";
      out = relink(out);
    }
    const was = items[i]?.t === "shape" && !!(items[i] as BoardShape).cn;
    out = ownArrow(out, i, moved);
    const now = out[i];
    if (from?.t === "auto" && now?.t === "shape" && now.cn && !was && cards.current?.autoOn(from.trigger)) {
      const into = useApp.getState().chats.find((c) => c.id === (out.find((it) => it.t === "chat" && it.id === now.b) as BoardChat | undefined)?.chat)?.title || "this chat";
      // It stays a plain line until the yes. (window.confirm can't ask in the app window: it is always yes there.)
      const { cn: _c, ...rest } = now; out = [...out]; out[i] = rest;
      void askFirst({ action: "Connect to", button: "Connect", name: into, detail: `This automation is on. With every run, ${hands ? `${hands}'s` : "its"} answer goes into this chat, which answers it, and that spends.` }).then((yes) => {
        const at = yes ? strokes.current.findIndex((it) => "id" in it && it.id === now.id) : -1;
        if (at >= 0) commit(ownArrow(strokes.current, at));
      });
    }
    return out;
  };
  const hopTo = (i: number) => {
    const p = places[i], cv = canvasRef.current;
    if (!p || !cv) return;
    setHop(i);
    go(land(placeView(p, cv.clientWidth, cv.clientHeight, clear.current(), openZoom()), p.box), 110);
  };
  const placeName = (p: (typeof places)[number]) => {
    const it = p.item;
    if (it.t === "chat") return cardRows.find((r) => r.key === cards.current?.keyOf(it))?.title || "Chat";
    if (it.t === "widget") { const f = it.filter ?? {}, s = useApp.getState(); return widgetTitle(it, { zone: s.zones.find((z) => z.id === f.zone)?.name, project: s.projects.find((p) => p.id === f.project)?.name, goal: f.goal && goalFor(f.goal).g?.title }); }
    if (it.t === "notebook") return noteOf(it.notebook).nb?.title ?? it.keep?.title ?? "Notebook";
    return it.t === "window" ? windowOf(it.tab)?.name ?? "Window" : it.t === "auto" ? autoFor(it.trigger).t?.name || "Automation" : it.t === "goal" ? goalFor(it.goal).g?.title || "Goal" : "";
  };
  /** Opens a card's chat: beside the board, or full screen on a phone (Back comes back to the same spot). */
  const openChat = (chat: string) => { markSeen(chat); if (boardPhone()) setBoardBack(boardId); void useApp.getState().setActiveChat(chat, boardPhone() ? "tab" : "right"); };
  /** Opens a window's tab: beside the board, or full screen on a phone. A workspace section opens about its chat. */
  const openWindowTab = (tab: string, chat: string) => {
    const s = useApp.getState(), sec = sectionOf(tab), phone = boardPhone();
    if (phone) setBoardBack(boardId);
    if (sec) { if (chat) void s.setActiveChat(chat, phone ? "tab" : "right").then(() => window.setTimeout(() => useApp.getState().focusWorkspace(sec as Section), 250)); return; } // once the chat is in front (a phone's drawer opens over it)
    if (tab === "@settings:automations") { useApp.setState({ settingsTab: "automations" }); s.openSettings(); return; }
    if (goalOf(tab)) { openGoals(goalOf(tab) === "all" ? undefined : goalOf(tab)!); return; }
    s.updateTabLayout((l) => (phone ? openTab(l, tab) : showBeside(l, tab, boardTab(boardId))));
  };
  /** The view card or window `it` is used in, all of it in sight; null when it is already. A window is a whole page: near its own size; a chat has room for its words and its message box. */
  const toUse = (it: { t: "chat" | "window"; x: number; y: number; w: number; h: number }, cv: HTMLCanvasElement) => {
    const b = it.t === "window" ? it : usedBox(it), min: [number, number] = it.t === "window" ? [it.w * 0.8, it.h * 0.8] : USE_MIN, to = readAt(b, cv, view.current, clear.current(), min);
    return to && land(to, b, 1.001 * openZoom() * Math.max(min[0] / b.w, min[1] / b.h));
  };
  /**
   * Into a card: its real chat, in place, taking the keys. A small card first glides up to reading size (Esc glides back).
   * On a phone the chat opens full screen instead, and Back comes back to the same spot.
   */
  const enterKey = (key: string) => {
    const c = cards.current, cv = canvasRef.current;
    const it = c && withCards().find((x) => (x.t === "chat" || x.t === "window") && c.keyOf(x) === key);
    if (!c || !cv || !it || (it.t !== "chat" && it.t !== "window")) return;
    if (it.t === "window") { // a window: the real tab in place, taking the keys once you are in it
      const why = c.windowBlock(it);
      if (why) { setNote(why === "Locked chat" ? "Its chat is locked: open the chat to unlock it" : why); return; }
      if (boardPhone()) { openWindowTab(it.tab, it.chat ?? ""); return; }
    } else {
      if (!it.chat) { setNote("A private chat: only its owner can open it"); return; }
      if (!useApp.getState().chats.some((x) => x.id === it.chat)) { setNote(phoneStandalone() ? "This chat is on your computer" : "This chat was deleted"); return; }
      if (boardPhone()) { openChat(it.chat); return; }
    }
    const to = toUse(it, cv);
    if (to) { if (!c.inKey) backTo.current = view.current; go(to, 110); }
    if (c.enter(key) && sel.current.length) { sel.current = []; setSelN(0); redraw(); } // the chat is open, not picked: no handles or style panel over it
  };
  /** The board's room changed (a pane opened beside it, the screen turned): the card or window you are in comes whole into what is left. */
  const keepIn = useRef(() => {});
  keepIn.current = () => {
    const c = cards.current, cv = canvasRef.current, it = c?.inKey && withCards().find((x) => (x.t === "chat" || x.t === "window") && c.keyOf(x) === c.inKey);
    if (!cv || !it || (it.t !== "chat" && it.t !== "window")) return;
    const to = toUse(it, cv);
    if (to) go(to, 110);
  };
  /** Tab went to a control on a card that is out of view: the board moves so it is seen. */
  const focusSeen = (e: React.FocusEvent) => {
    const el = e.target, cv = canvasRef.current;
    if (!cv || !lastPress.key) return;
    requestAnimationFrame(() => {
      const a = el.getBoundingClientRect(), b = cv.getBoundingClientRect(), v = view.current;
      const by = (lo: number, hi: number, min: number, max: number) => (lo < min ? min + 60 - lo : hi > max ? max - 60 - hi : 0);
      const dx = by(a.left, a.right, b.left, b.right), dy = by(a.top, a.bottom, b.top, b.bottom);
      if (el.isConnected && (dx || dy)) go({ ...v, x: v.x + dx, y: v.y + dy }, 110);
    });
  };
  /** Gives the keys back to the board; with `glide`, the view goes back to where it was before a small card was brought up. */
  const leaveCard = (glide: boolean) => {
    cards.current?.exit();
    wrapRef.current?.focus({ preventScroll: true });
    if (glide && backTo.current) go(backTo.current, 110);
    backTo.current = null;
  };
  /** The dots a tap or two drew are taken back (they are the newest, after anything they landed on). */
  const dropDots = (above: number, max = 2) => {
    const z = view.current.z;
    let n = strokes.current.length, k = 0;
    while (k < max && n > above + 1) { const it = strokes.current[n - 1], b = it.t === "stroke" ? bounds(it) : null; if (!b || (b[2] - b[0]) * z > 6 || (b[3] - b[1]) * z > 6) break; n--; k++; }
    if (k) { commit(strokes.current.slice(0, n)); redraw(); }
  };
  /** Item `key` of the automation frames on this page (chatCards.ts setItems numbers them so), as it is now. */
  const autoAt = (key: string): [number, BoardAuto] | null => {
    const nth = new Map<string, number>();
    for (const [i, it] of strokes.current.entries()) if (it.t === "auto") { const n = nth.get(it.trigger) ?? 0; nth.set(it.trigger, n + 1); if (`a:${it.trigger}|${n}` === key) return [i, it]; }
    return null;
  };
  /** What the board does for the flow in automation frame `key` (flow/store.ts). */
  const flowOps = (key: string): FlowBoard => ({
    fit: (np, [w, h], pos, grow) => {
      if (readOnly.current || replay.current !== null || recAt.current !== null) return;
      if (gesture.current && gesture.current !== "pan" && gesture.current !== "pinch") { const now = () => flows.current.get(key)?.get().flow, f = now(); window.setTimeout(() => { if (!f || f === now()) flowNow.current(key).fit(np, [w, h], pos, grow); }, 200); return; } // not while something is in the hand; a change since has asked for its own
      const at = autoAt(key), none = !Object.keys(np).length;
      if (!at) return;
      if (grow) { if (at[1].w >= w && at[1].h >= h) return; w = Math.max(w, at[1].w); h = Math.max(h, at[1].h); }
      const [i, it] = at, same = it.w === w && it.h === h && JSON.stringify(it.np ?? {}) === JSON.stringify(np), next: BoardAuto = { ...it, w, h };
      if (none) delete next.np; else next.np = np;
      let moved = !same;
      const out = strokes.current.map((s, k) => {
        if (k === i) return same ? it : next;
        const p = s.t === "shape" && s.a && s.a === it.id && s.ap ? pos[s.ap] : undefined, af = p && flowAnchor({ w, h }, p);
        if (!af || s.t !== "shape" || (s.af && Math.abs(s.af[0] - af[0]) < 1e-4 && Math.abs(s.af[1] - af[1]) < 1e-4)) return s;
        moved = true; return { ...s, af };
      });
      if (!moved) return;
      strokes.current = relink(out); // no step of the board's undo: the flow has its own
      saveSoon(); redraw(); reopen.current();
    },
    hand: (id, chat) => {
      const at = autoAt(key), F = flows.current.get(key);
      if (!at || !F || readOnly.current) return;
      let [items, from] = ensureId(strokes.current, at[0]), to = items.findIndex((it) => it.t === "chat" && it.chat === chat);
      const it = at[1], pos = flowPlaces(F.get().flow)[id]!;
      if (to < 0) { const [x, y] = freeSpot({ x: it.x + it.w + 80, y: it.y, w: 440, h: 320 }, items); to = items.length; items = [...items, { t: "chat", chat, x, y, w: 440, h: 320 }]; }
      if (items.some((s) => s.t === "shape" && s.a === from && s.ap === id && s.cn && s.b === (items[to] as BoardChat).id)) return;
      let b: string; [items, b] = ensureId(items, to);
      commit([...items, { t: "shape", k: "arrow", he: "closed", c: "ink", w: 2, id: `f${Date.now().toString(36)}`, x1: it.x + pos[0], y1: it.y + pos[1], x2: it.x + it.w, y2: it.y, a: from, ap: id, af: flowAnchor(it, pos), b, cn: true }]);
      redraw();
    },
    chatAt: (x, y) => {
      const [bx, by] = board(at({ clientX: x, clientY: y })), it = [...strokes.current].reverse().find((s): s is BoardChat => s.t === "chat" && !!s.chat && within(s, bx, by, 0)), c = it && useApp.getState().chats.find((q) => q.id === it.chat);
      return c ? { id: c.id, title: c.title || "Untitled chat" } : null;
    },
    look: (b, read) => {
      const cv = canvasRef.current; if (!cv) return;
      const v = view.end, W = cv.clientWidth, H = cv.clientHeight, top = over * uiK + 12, foot = H - under * uiK - 12, oz = openZoom(), k = read && v.z < 0.8 * oz ? Math.min(oz, (W - 40) / b.w) : v.z;
      const to = k === v.z ? { ...v } : zoomAt(v, v.x + (b.x + b.w / 2) * v.z, v.y + b.y * v.z, k / v.z), x0 = to.x + b.x * to.z, y0 = to.y + b.y * to.z, w = b.w * to.z, h = b.h * to.z;
      to.x += x0 < 20 ? 20 - x0 : x0 + w > W - 20 ? Math.max(20 - x0, W - 20 - x0 - w) : 0;
      to.y += y0 < top ? top - y0 : y0 + h > foot ? Math.max(top - y0, foot - y0 - h) : 0;
      if (to.x !== v.x || to.y !== v.y || to.z !== v.z) go(to, 70);
    },
    pan: (dx, dy) => { const v = view.current; view.current = { ...v, x: v.x + dx, y: v.y + dy }; redraw(); },
    takes: (e, grip) => e.button !== 0 || spaceRef.current || presenting.current || replay.current !== null || readOnly.current || (e.pointerType === "touch" && fingerPans() ? !grip : tool !== "select" && tool !== "lasso"),
    pass: (e) => {
      const o = e as PointerEvent & WheelEvent, to = canvasRef.current; if (!to) return;
      const all = { bubbles: true, cancelable: true, composed: true, clientX: o.clientX, clientY: o.clientY, screenX: o.screenX, screenY: o.screenY, button: o.button, buttons: o.buttons, ctrlKey: o.ctrlKey, shiftKey: o.shiftKey, altKey: o.altKey, metaKey: o.metaKey };
      to.dispatchEvent(e.type === "wheel" ? new WheelEvent("wheel", { ...all, deltaX: o.deltaX, deltaY: o.deltaY, deltaMode: o.deltaMode }) : new PointerEvent(e.type, { ...all, pointerId: o.pointerId, pointerType: o.pointerType, isPrimary: o.isPrimary, pressure: o.pressure, width: o.width, height: o.height, tiltX: o.tiltX, tiltY: o.tiltY, twist: o.twist }));
    },
    leave: () => wrapRef.current?.focus({ preventScroll: true }),
  });
  const flowNow = useRef(flowOps); flowNow.current = flowOps;
  /** The same, kept for as long as the frame is there: each call goes to this render's. */
  const flowBoard = (key: string): FlowBoard => {
    const b = (): FlowBoard => flowNow.current(key);
    return { fit: (...a) => b().fit(...a), hand: (...a) => b().hand(...a), chatAt: (...a) => b().chatAt(...a), look: (...a) => b().look(...a), pan: (...a) => b().pan(...a), takes: (...a) => b().takes(...a), pass: (e) => b().pass(e), leave: () => b().leave() };
  };
  /** A notebook's card as it is now, by its key (chatCards.ts setItems numbers copies so). */
  const noteAt = (key: string): [number, BoardNotebook] | null => {
    const nth = new Map<string, number>();
    for (const [i, it] of strokes.current.entries()) if (it.t === "notebook") { const n = nth.get(it.notebook) ?? 0; nth.set(it.notebook, n + 1); if (`b:${it.notebook}|${n}` === key) return [i, it]; }
    return null;
  };
  const byGrip = useRef(false), noteWas = useRef(new Map<string, [number, number]>()); // how big each was before it was opened
  /** What the board does for the notebook in card `key` (notebook/card.tsx). */
  const noteOps = (key: string): NoteBoard => {
    const change = (p: Partial<BoardNotebook>) => { const a = noteAt(key); if (!a || readOnly.current || replay.current !== null) return; strokes.current = relink(strokes.current.map((s, k) => (k === a[0] ? { ...a[1], ...p } : s))); saveSoon(); redraw(); }; // no step of undo
    return {
      say: (m) => toast(m),
      grow: (w, h) => { const it = noteAt(key)?.[1]; if (it && boardPhone()) { if (pageRecs().has(it.notebook)) setNoteSheet(it.notebook); return; } if (!it) return; const box = { x: it.x, y: it.y, w: Math.max(w, it.w), h: Math.max(h, it.h) }, cv = canvasRef.current; if (it.w < w || it.h < h) change(box); const to = cv && readAt(box, cv, view.end, clear.current(), [260, 120]); if (to) go(to, 110); /* its Stop is not left under a bar */ },
      open: () => {
        const a = noteAt(key), cv = canvasRef.current;
        if (!a || !cv) return;
        const [i, it] = a, z = view.end.z, big = tierOf(it.w, it.h) === 2;
        if (boardPhone()) { setNoteSheet(it.notebook); return; }
        const size = tierOf(it.w * z, it.h * z) === 2 ? noteWas.current.get(key) ?? FRESH : big ? null : OPEN;
        if (size && !readOnly.current) {
          if (size === OPEN) noteWas.current.set(key, [it.w, it.h]); else noteWas.current.delete(key);
          const next: BoardItem = { ...it, w: size[0], h: size[1] }; // open, it is in front of what it now reaches over
          commit(size === OPEN ? [...strokes.current.filter((_, k) => k !== i), next] : strokes.current.map((s, k) => (k === i ? next : s)));
          redraw();
        }
        if (size !== OPEN && !big) return;
        if (size && size !== OPEN) return;
        const to = readAt({ x: it.x, y: it.y, w: size?.[0] ?? it.w, h: size?.[1] ?? it.h }, cv, view.end, clear.current(), [300, 330]);
        if (to) go(to, 110);
      },
      tab: (t) => change({ tab: t }),
      menu: (r, title, rows) => { const b = wrapRef.current!.getBoundingClientRect(); setNoteMenu({ x: (r.left - b.left) / uiK, y: (r.bottom - b.top + 4) / uiK, model: { title, main: [{ k: "rows", items: rows }] } }); },
      page: (id) => void takeRef.current().then(() => { const i = pagesRef.current.findIndex((p) => p.id === id); if (i >= 0) { setNoteSheet(null); goPage(i, true); } }),
      taken: (e) => e.button !== 0 || spaceRef.current || presenting.current || replay.current !== null,
      grip: (e) => { const a = noteAt(key); if (a && !strokes.current[a[0]]!.lk && !readOnly.current && (tool === "select" || tool === "lasso")) { sel.current = [a[0]]; setSelN(1); byGrip.current = true; } flowNow.current(key).pass(e); byGrip.current = false; }, // the press goes to the board as one on its corner handle
      pass: (e) => flowNow.current(key).pass(e),
      leave: () => wrapRef.current?.focus({ preventScroll: true }),
    };
  };
  const noteNow = useRef(noteOps); noteNow.current = noteOps;
  /** The same for as long as the card is there, so it is not drawn again with the board: each call goes to this render's. */
  const noteBoards = useRef(new Map<string, NoteBoard>());
  const noteBoard = (key: string): NoteBoard => {
    const o = () => noteNow.current(key);
    let b = noteBoards.current.get(key);
    if (!b) noteBoards.current.set(key, b = { say: (m) => o().say(m), grow: (w, h) => o().grow(w, h), open: () => o().open(), tab: (t) => o().tab(t), menu: (...a) => o().menu(...a), page: (id) => o().page(id), taken: (e) => o().taken(e), grip: (e) => o().grip(e), pass: (e) => o().pass(e), leave: () => o().leave() });
    return b;
  };
  /** Every page's items, each with its page. */
  const everyItem = (): (BoardItem & { pg?: string })[] => { lists.current[cur.current] = strokes.current; return lists.current.flatMap((l, i) => l.map((it) => ({ ...it, pg: pagesRef.current[i]?.id }))); };
  /** To notebook `id`'s card, at a moment of its recording where `ms` says; filling the screen on a phone, or where it has no card here. */
  const toNote = (id: string, ms?: number) => {
    const cv = canvasRef.current, all = everyItem(), it = cardOf(all, id, pagesRef.current[cur.current]?.id), page = it ? pagesRef.current.findIndex((p) => p.id === it.pg) : -1;
    if (ms !== undefined) askFor(id, ms);
    if (!it || !cv || boardPhone()) { setNoteSheet(id); if (!it) return; }
    if (page >= 0 && page !== cur.current) goPage(page);
    const to = cv && readAt(it, cv, view.end, clear.current(), [Math.min(260, it.w), Math.min(120, it.h)]);
    if (to) go(land(to, it), 110);
    const i = strokes.current.findIndex((s) => s.t === "notebook" && s.id === it.id && s.x === it.x && s.y === it.y);
    if (i >= 0) { sel.current = [i]; setSelN(1); redraw(); }
  };
  /** An automation of `t`'s size on the board: as big as its steps need. */
  const autoSize = (t: Trigger) => flowSize(flowPlaces(fromTrigger(t)));
  /** A tap the board took: on a step of an automation it opens the step (a finger that moves the board opens one so), and
   * anywhere else it closes the one that is open. */
  const flowTap = (p: Pt, kind: string): boolean => {
    const r = canvasRef.current!.getBoundingClientRect(), el = kind === "touch" && fingerPans() ? document.elementFromPoint(p.x + r.left, p.y + r.top)?.closest<HTMLElement>("[data-node]") : null;
    let on = false;
    for (const F of flows.current.values()) {
      const s = F.get();
      if (el && F.root?.contains(el)) { on = true; F.set({ sel: el.dataset.node!, open: el.dataset.node!, adding: null }); }
      else if (s.open || s.sel || s.adding || s.link) { if (s.open) void F.save(); F.set({ open: null, sel: null, adding: null, link: null }); }
    }
    return on;
  };
  /** A tap or click on a card (not a drag): into it, with the tools that pick things (and a finger that moves the board). */
  const tapCard = (p: Pt, kind: string, mod: boolean) => {
    if (mod || presenting.current || replay.current !== null) return;
    const step = flowTap(p, kind); if (step) return;
    if (tool === "chat" && kind === "touch" && fingerPans()) { const [bx, by] = board(p); setStarter({ bx, by }); return; } // a finger that moves the board starts one with a tap
    const phone = kind === "touch" && boardPhone(); // too narrow to use a card in place: a finger's tap opens its chat, whatever is in hand
    if (!(tool === "select" || tool === "lasso" || (kind === "touch" && fingerPans()) || phone)) return;
    const [x, y] = board(p), hit = strokes.current[pickAt(x, y, true)];
    const card = hit?.t === "chat" || hit?.t === "window" ? hit : !hit || hit.t === "stroke" || hit.t === "goal" ? [...withCards()].reverse().find((it) => (it.t === "chat" || it.t === "window") && within(it, x, y, 0) && !cards.current?.summed(it)) ?? cards.current?.waitingAt(p.x, p.y) : undefined; // ink on a card is the card's surface; a goal frame's cards are in it; far out a waiting one is drawn bigger than its place
    const key = card && cards.current?.keyOf(card);
    const note = phone && !card ? (hit?.t === "notebook" ? hit : !hit || hit.t === "stroke" ? [...strokes.current].reverse().find((it): it is BoardNotebook => it.t === "notebook" && within(it, x, y, 0)) : undefined) : undefined;
    if (note) { if (tool === "pen" || tool === "highlighter") dropDots(strokes.current.indexOf(note), 1); setNoteSheet(note.notebook); return; } // too small to read here: it fills the screen
    const wg = looking.current && !card && (!hit || hit.t === "stroke" || hit.t === "widget") ? places.findIndex((p) => p.kind === "widget" && (p.item === hit || within(p.item, x, y, 0))) : -1; // ink on it is its surface too
    if (wg >= 0) { sel.current = []; setSelN(0); hopTo(wg); return; } // up to it; close up its own buttons take the taps
    const frame = !key && phone ? (hit?.t === "goal" || hit?.t === "auto" ? hit : !hit || hit.t === "stroke" ? [...strokes.current].reverse().find((it) => (it.t === "goal" || it.t === "auto") && within(it, x, y, 0)) : undefined) : undefined; // the pen's dot on it is not what was tapped; a note on it is
    if (frame?.t === "goal" || frame?.t === "auto") { // a goal or automation frame is too small to read: its list
      if (tool === "pen" || tool === "highlighter") dropDots(strokes.current.indexOf(frame), 1);
      if (frame.t === "goal") setGoalSheet(frame.goal); else setAutoSheet(frame.trigger);
      return;
    }
    if (!key) return;
    if (phone && (tool === "pen" || tool === "highlighter")) dropDots(strokes.current.indexOf(card.t === "chat" ? card.sub?.of ?? card : card), 1);
    enterKey(key);
  };
  /** Brings something just added into sight, big enough to read (gridCards.ts landingView); `chosen`: where it is was picked by hand. */
  const seeNew = (b: { x: number; y: number; w: number; h: number }, chosen = false) => {
    const cv = canvasRef.current, to = cv && landingView(b, cv.clientWidth, cv.clientHeight, view.end, { ...clear.current(), ...(addOpen && addMode === "sheet" ? { b: cv.clientHeight * SHEET } : {}) }, chosen, openZoom());
    if (!to) return;
    if (strokes.current.length <= 1) view.current = to; // alone on the board: nothing to keep your bearings by
    go(to, 110);
  };
  /** The Chat tool's box was sent: a new chat in that zone, its card where you tapped, its first message on its way. With
   * `at.ask` (Ask), what was selected is tied to the card by connected arrows and goes with that first message. */
  const startChat = async (text: string, zoneId: string | null, more: boolean, at: { bx: number; by: number; ask?: BoardItem[] }) => {
    const st = useApp.getState();
    try {
      const chat = await api.createChat(zoneId ?? st.appSettings.baseZoneId ?? null, projRef.current);
      await st.refreshChats();
      if (!more) cards.current?.enterSoon(chat.id);
      const asked = at.ask ?? [];
      putChat(chat.id, at.bx, at.by);
      if (asked.length) { commit(tieAsked(strokes.current, asked, strokes.current.length - 1)); await save(); }
      setTool(more ? "chat" : "select");
      if (more) { // the next one beside it
        const [bx, by] = freeSpot({ x: at.bx + 480, y: at.by, w: 440, h: 320 }, strokes.current);
        setStarter({ bx, by }); seeNew({ x: bx, y: by, w: 440, h: 320 });
      }
      const given = asked.length ? await handoverParts(chat.id) : { parts: [], sent: [] };
      if (given.sent.length) void api.markChatHandoverSent(chat.id, given.sent).catch(console.error);
      void api.sendMessage(chat.id, [{ type: "text", text }, ...given.parts]).catch((e) => setNote(`The chat started, but its message didn't go: ${e instanceof Error ? e.message : String(e)}`));
    } catch (e) {
      setNote(`Couldn't start the chat: ${e instanceof Error ? e.message : String(e)}`);
    }
  };
  /** Ask: a new chat about what is selected, its box beside it; what is selected goes with its first message. */
  const askAbout = () => {
    const ix = sel.current.filter((i) => askable(strokes.current[i]));
    const b = unionBox(ix.map((i) => strokes.current[i]));
    if (!b) { setNote("Select notes, text, pictures, a sketch or a chat to ask about"); return; }
    setStarter({ bx: b[2] + 80, by: b[1], ask: ix.map((i) => strokes.current[i]) });
  };
  /** Connect (the owner's yes) or disconnect the selected arrow into a chat card. */
  const connectSel = (on: boolean) => {
    const i = sel.current[0], [items] = on ? ensureId(strokes.current, i) : [strokes.current];
    commit(items.map((it, k) => { if (k !== i || it.t !== "shape") return it; if (on) return { ...it, cn: true }; const { cn: _c, ...rest } = it; return rest; }));
    sel.current = [i]; setSelN(1); redraw();
    toast(on ? "Connected: it goes with the chat's next message" : "Disconnected: it is just a line now");
  };
  /** Puts chat `chat` on the board as a card with its top-left at (x, y). */
  const putChat = (chat: string, x: number, y: number) => {
    const card: BoardItem = { t: "chat", chat, x: Math.round(x), y: Math.round(y), w: 440, h: 320 };
    commit([...strokes.current, card]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
    const title = useApp.getState().chats.find((c) => c.id === chat)?.title;
    toast(title && title !== "New chat" ? `"${title}" is on the board` : "The chat is on the board");
  };
  dropRef.current = (e) => {
    const d = (e as CustomEvent<{ chat: string; x: number; y: number }>).detail, [x, y] = board(at({ clientX: d.x, clientY: d.y }));
    putChat(d.chat, x - 220, y - 30);
    seeNew({ x: x - 220, y: y - 30, w: 440, h: 320 }, true);
  };
  /** Puts goal `goal` on the board in detail with its top-left at (x, y): a frame of its lead and sub-agents. */
  const putGoal = (g: GoalSummary, x: number, y: number) => {
    const [w, h] = goalSize(g.itemsTotal);
    commit([...strokes.current, { t: "goal", goal: g.id, x: Math.round(x), y: Math.round(y), w, h }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
    toast(`"${g.title}" is on the board`);
  };
  /** Puts automation `t` on the board with its top-left at (x, y): a frame of its nodes, read left to right. */
  const putAuto = (t: Trigger, x: number, y: number) => {
    const [w, h] = autoSize(t);
    commit([...strokes.current, { t: "auto", trigger: t.id, x: Math.round(x), y: Math.round(y), w, h }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
    toast(`"${t.name}" is on the board`);
  };
  /** A deleted automation was saved as a new one: that is what its frame shows now. */
  const renewAuto = (from: string, t: Trigger) => {
    commit(strokes.current.map((it) => (it.t === "auto" && it.trigger === from ? { ...it, trigger: t.id } : it)));
    toast("Saved as a new automation, switched off");
  };
  /** Puts a widget on the board with its top-left at (x, y): a list of chats, what needs you, today's spend or a goal's progress. */
  const putWidget = (kind: WidgetKind, filter: WidgetFilter | undefined, x: number, y: number) => {
    const [w, h] = WIDGET_SIZE[kind] ?? [380, 320];
    commit([...strokes.current, { t: "widget", kind, ...(filter ? { filter } : {}), x: Math.round(x), y: Math.round(y), w, h }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
  };
  /** Puts tab `tab` on the board as a window with its top-left at (x, y); `chat` is the chat a workspace section is about. */
  const putWindow = (tab: string, chat: string | null, x: number, y: number) => {
    if (tab.startsWith("chat:")) { putChat(tab.slice(5), x, y); return; }
    const [w, h] = WINDOW_SIZE;
    commit([...strokes.current, { t: "window", tab, ...(chat && sectionOf(tab) ? { chat } : {}), x: Math.round(x), y: Math.round(y), w, h }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
    toast(`${windowOf(tab)?.name ?? "The window"} is on the board: zoom in or click it to use it`);
  };
  /** A frame here that fills itself (The Grid, step 6): the server places it and its cards, and keeps them up to date. */
  const fillHere = (rule: "project" | "running", id: string | null, x: number, y: number, chosen: boolean) => {
    const page = pagesRef.current[cur.current]?.id;
    void api.fillBoardFrame(boardId, rule, id, { x: Math.round(x), y: Math.round(y), page: cur.current + 1 })
      .then(async (r) => {
        if (!r.made || r.item.t !== "frame") return r;
        await takeRef.current(); // it came from the server, so its undo step is made here: the page without the frame and the cards it brought
        if (pagesRef.current[cur.current]?.id !== page) return r;
        const made = r.item.id, now = strokes.current; // told by the frame's id, never by what else is there: something drawn meanwhile is not part of the step
        const was = now.filter((it) => !(it.t === "frame" && it.id === made) && !(it.t === "chat" && it.rf === made));
        if (was.length < now.length) { undo.current = [...undo.current, { b: was, a: now }]; redo.current = []; setHist({ u: undo.current.length, r: 0 }); }
        seeNew(r.item, chosen);
        return r;
      })
      .then((r) => toast(r.made ? `"${r.item.t === "frame" ? r.item.s : ""}" fills itself` : "That frame is on the board already"), (e) => setNote(plainError(e)));
  };
  /** "N need you": the next card waiting for you, brought into view at reading size, its first button ready for the keyboard. */
  const needAt = useRef(0);
  const nextNeeding = () => {
    const cv = canvasRef.current;
    if (!cv || !needs.length) return;
    const v = view.current, mid = toBoard(v, cv.clientWidth / 2, cv.clientHeight / 2), order = needsOrder(needs, mid), n = order[needAt.current++ % order.length]!;
    const b = cards.current?.reach(n.key) ?? n; // the card and its review cards beside it, or just the review card where both leave it too small
    go(land(fitClear([{ t: "chat", chat: n.chat, x: b.x, y: b.y, w: b.w, h: b.h }], cv.clientWidth, cv.clientHeight, clear.current(), 20, Math.max(openZoom(), v.z)), b, 0.7 * openZoom())); // a review card reads down to 70%
    window.setTimeout(() => cards.current?.focus(n.key), 450);
  };

  const at = (e: { clientX: number; clientY: number }): Pt => {
    const r = canvasRef.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const touchPair = () => {
    const [a, b] = [...pointers.current.values()];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, d: Math.hypot(a.x - b.x, a.y - b.y) || 1 };
  };
  const inkedAt = useRef(0);
  /** A move's samples go on the line being drawn, each once (a raw report comes again with the frame's move). */
  const takePoints = useRef<(e: PointerEvent, kind: string) => void>(() => {});
  takePoints.current = (e, kind) => {
    const s = draft.current;
    if (!s) return;
    const all = e.getCoalescedEvents?.() ?? [];
    for (const c of all.length ? all : [e]) {
      if (c.timeStamp <= penTime.current) continue;
      penTime.current = c.timeStamp;
      const q = at(c);
      penWay.current.push([q.x, q.y, c.timeStamp]);
      if (penWay.current.length > 32) penWay.current.splice(0, 16);
      addPoint(s, c, kind);
    }
  };
  const addPoint = (s: Stroke, e: { clientX: number; clientY: number; pressure: number }, kind: string) => {
    let p = at(e);
    const ss = stencilSnap.current, st = stencil.current;
    if (ss && st) { // begun on the stencil's edge: along it (round the protractor's curve, with the angle read out)
      const f = followEdge(st, view.current, ss.h, ss.off, p.x, p.y);
      p = { x: f.p[0], y: f.p[1] };
      stencilRead.current = f.deg === undefined ? null : { text: `${f.deg.toFixed(1)}°`, x: p.x, y: p.y };
    }
    let [x, y] = toBoard(view.current, p.x, p.y);
    const ed = edge.current;
    if (ed) { // a stroke begun on a ruler's edge runs straight along it
      const [dx, dy] = [ed[2] - ed[0], ed[3] - ed[1]], t = Math.max(0, Math.min(1, ((x - ed[0]) * dx + (y - ed[1]) * dy) / (dx * dx + dy * dy || 1)));
      [x, y] = [ed[0] + t * dx, ed[1] + t * dy];
    }
    // A line is steadied as it is drawn (a causal low-pass, so a long stroke never refilters), more the slower the pen goes, as the original does.
    const r = raw.current, n = r.length, z = view.current.z, pr = s.e ? 0.5 : pressOf(kind, e.pressure) // the original's: a pen without pressure 0.35, a finger 0.6;
    // A sample nearer the last than half a screen pixel, or than the nib can show, only takes the harder press.
    if (n >= 3 && Math.hypot(x - r[n - 3], y - r[n - 2]) < Math.max(0.55 / z, s.w * 0.065)) { r[n - 1] = Math.max(r[n - 1], pr); return; }
    r.push(x, y, pr);
    smoothStep(r, s.p, r.length > 3 ? liveAmount(prefs.current.boardSmoothing ?? 0.5, Math.hypot(x - r[n - 3], y - r[n - 2]) * z) : undefined);
    for (let i = s.p.length - 3; i < s.p.length; i++) s.p[i] = round(s.p[i], i % 3 === 2 ? 100 : 1000); // a thousandth of a board unit: a tenth shows as steps at 800%
  };
  const liftTimer = useRef(0);
  const clearHoldMenu = () => { const h = holdMenu.current; if (h) { window.clearTimeout(h.timer); holdMenu.current = null; redraw(); } };
  const armHoldMenu = (e: ReactPointerEvent<HTMLCanvasElement>, extra = 0) => {
    clearHoldMenu();
    const p = at(e), delay = (prefs.current.boardHoldDelay || 500) + extra;
    const h = { x: p.x, y: p.y, t0: performance.now(), delay, id: e.pointerId, slop: e.pointerType === "touch" ? 10 : 6, timer: 0 }, { clientX, clientY, pointerType } = e;
    h.timer = window.setTimeout(() => {
      if (holdMenu.current !== h || !pointers.current.has(h.id)) return;
      // What the press had started goes, leaving no trace: a dot of ink, a box, a move, a text box about to open.
      draft.current = snap.current = shapeDraft.current = null;
      marquee.current = null;
      stopHold();
      if (gesture.current === "erase" || gesture.current === "move" || gesture.current === "resize" || gesture.current === "crop") strokes.current = eraseBase.current;
      gesture.current = null;
      setGrabbing(false);
      guides.current = []; gaps.current = [];
      clearHoldMenu();
      if (pointerType === "touch") navigator.vibrate?.(8);
      openHeld(h.id, { x: h.x, y: h.y }, clientX, clientY, pointerType);
    }, delay);
    holdMenu.current = h;
    redraw();
  };
  /** The press that opened the menu by being held, still down: it slides to an item, which lights, and lets go on it. */
  const slide = useRef<{ id: number; x: number; y: number; px: number; py: number; slop: number; moved: boolean; hot: HTMLElement | null; raf: number; dwell: number } | null>(null);
  const openHeld = (id: number, p: Pt, x: number, y: number, kind: string) => {
    slide.current = { id, x, y, px: x, py: y, slop: kind === "touch" ? 12 : 7, moved: false, hot: null, raf: 0, dwell: 0 };
    openMenu(p, true);
    if (!ctxWanted.current) slide.current = null;
  };
  const heat = (el: HTMLElement | null) => {
    const s = slide.current;
    if (!s || s.hot === el) return;
    s.hot?.removeAttribute("data-hot");
    el?.setAttribute("data-hot", "");
    s.hot = el;
  };
  const slideTo = () => {
    const s = slide.current, menu = wrapRef.current?.querySelector<HTMLElement>("[data-board-menu]");
    if (!s || !menu) return;
    s.raf = 0;
    const el = document.elementFromPoint(s.px, s.py)?.closest<HTMLElement>("button:not(:disabled)") ?? null;
    const on = el && menu.contains(el) ? el : null;
    if (on !== s.hot) {
      heat(on);
      window.clearTimeout(s.dwell);
      if (on?.ariaHasPopup) s.dwell = window.setTimeout(() => { if (slide.current === s && s.hot === on) { heat(null); on.click(); } }, 350); // resting on "More…" opens it, the hand still down
    }
    const r = menu.getBoundingClientRect(), by = s.px < r.left || s.px > r.right ? 0 : s.py < r.top + 26 ? -7 : s.py > r.bottom - 26 ? 7 : 0, was = menu.scrollTop;
    if (by) { menu.scrollTop += by; if (menu.scrollTop !== was) s.raf = requestAnimationFrame(slideTo); } // a menu taller than the board scrolls at its ends
  };
  /** Let go: on an item, that; off the menu, nothing; without having moved, the menu stays for a tap. */
  const slideEnd = (cancelled: boolean) => {
    const s = slide.current;
    if (!s) return;
    cancelAnimationFrame(s.raf);
    window.clearTimeout(s.dwell);
    const { hot, moved } = s, menu = wrapRef.current?.querySelector("[data-board-menu]"), over = !!menu?.contains(document.elementFromPoint(s.px, s.py));
    heat(null);
    slide.current = null;
    if (cancelled) setCtx(null);
    else if (moved && hot) hot.click();
    else if (moved && !over) setCtx(null);
    else if (!moved) { // the browser can turn that same letting go into a click, on whatever row of the menu came up under the finger
      const eat = (e: Event) => { e.preventDefault(); e.stopPropagation(); };
      window.addEventListener("click", eat, true);
      window.setTimeout(() => window.removeEventListener("click", eat, true), 60);
    }
  };
  const stopHold = () => { window.clearTimeout(holdTimer.current); holdTimer.current = 0; };
  const startHold = () => {
    stopHold();
    if (prefs.current.boardHoldMs === 0) return; // snapping to a shape is off
    holdTimer.current = window.setTimeout(() => {
      const s = draft.current;
      const r = s && !s.e && recognise(raw.current); // the pen as it moved, not the steadied line, which rounds a barb away
      if (s && r) { snap.current = { t: "shape", c: s.c, w: s.w, ...r }; redraw(); }
    }, prefs.current.boardHoldMs || HOLD_MS);
  };

  const board = (p: Pt) => toBoard(view.current, p.x, p.y);
  /** The arc on chord a-b whose bulge reaches the board point q (to either side), as an unsaved stroke. */
  const arcThrough = (a: [number, number], b: [number, number], q: [number, number]): Stroke => {
    const ch = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1, sag = ((q[0] - (a[0] + b[0]) / 2) * (b[1] - a[1]) - (q[1] - (a[1] + b[1]) / 2) * (b[0] - a[0])) / ch;
    return { t: "stroke", c: colour, w: size, p: arcPoints(a, b, Math.max(-ch, Math.min(ch, sag)), Math.max(12, Math.round((ch * view.current.z) / 8))) };
  };
  /** The circle or ellipse (not turned) at a board point, topmost: its centre and radii. */
  const circleAt = (x: number, y: number): [number, number, number, number] | null => {
    const r = 8 / view.current.z;
    for (let i = strokes.current.length - 1; i >= 0; i--) {
      const it = strokes.current[i];
      if (it.t === "shape" && it.k === "ellipse" && !it.rot && (hits(it, x, y, r) || within(it, x, y, 0))) return [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, Math.abs(it.x2 - it.x1) / 2, Math.abs(it.y2 - it.y1) / 2];
    }
    return null;
  };
  /** The polyline drawn so far goes on the board, ending in a filled head as the original's does. */
  const finishPoly = () => {
    const pts = polyPend.current;
    polyPend.current = shapeDraft.current = null;
    setNote(null);
    if (polyKind.current !== "polyline") { // a measure: read out, nothing kept
      if (pts && pts.length >= 4) {
        const m = metaRef.current, len = pathLen(pts), n = pts.length / 2;
        setNote(polyKind.current === "mpath" ? `Length ${fmtLen(len, m)}  (${n - 1} segment${n > 2 ? "s" : ""})`
          : n >= 3 ? `Area ${fmtArea(polyArea(pts), m)}   Perimeter ${fmtLen(len + Math.hypot(pts[0] - pts[pts.length - 2], pts[1] - pts[pts.length - 1]), m)}` : "An area needs three corners or more.");
      }
      redraw();
      return;
    }
    if (pts && pts.length >= 4) { // its ends tied to what they touch, as the original's
      const all: BoardItem[] = [...strokes.current, { t: "shape", k: "arrow", he: "closed", c: colour, w: shapeW, x1: pts[0], y1: pts[1], x2: pts[pts.length - 2], y2: pts[pts.length - 1], ...(pts.length > 4 ? { pts } : {}), ...(dashIn ? { dash: dashIn } : {}), ...(opacity < 1 ? { o: opacity } : {}) }];
      commit(tie(all, all.length - 1));
    }
    redraw();
  };
  /** A point for the tools that snap, moved onto what it caught; the marker and its word show (`mark`) while the pen is down or hovers. */
  const sp = (t: Tool, pt: [number, number], mark = true): [number, number] => {
    const hit = SNAP_TOOLS.includes(t) && prefs.current.boardSnapPoints !== false ? snapAt(strokes.current, pt[0], pt[1], 8 / view.current.z) : null;
    snapMark.current = mark ? hit : null;
    return hit ? [hit.x, hit.y] : pt;
  };
  const chosen = () => sel.current.map((i) => strokes.current[i]).filter(Boolean);
  /**
   * The part the symbol tool lays, as the original's: a drag lays a two-terminal part from where it started to where it
   * ends (square to the page when nearly so); anything else, or a tap, drops one at its usual size where the drag ends,
   * a one-terminal part (ground, a support) with its terminal on the terminal it lands on.
   */
  const symbolAt = (kind: string, a: [number, number], b: [number, number] | null) => {
    if (b && defOf(kind).body) return spanning(kind, a, squareUp(a, b));
    const at = b ?? a, it = makeSymbol(kind, at[0], at[1]), pins = pinsOf(it);
    if (pins.length === 1 && strokes.current.some((x) => x.t === "symbol" && pinsOf(x).some((q) => Math.hypot(q.x - at[0], q.y - at[1]) < 0.5))) return { ...it, x: it.x + at[0] - pins[0]!.x, y: it.y + at[1] - pins[0]!.y };
    return it;
  };

  const finishEdit = (ed: Edit | null) => {
    if (!ed || !editNow.current) return; // none, or on the board already
    editNow.current = null;
    setEdit(null);
    editIdx.current = -1;
    const ctx = canvasRef.current?.getContext("2d");
    let item: BoardItem | null = null;
    const old = ed.i >= 0 ? strokes.current[ed.i] : null;
    if (old && ((old as { s?: string }).s ?? "") === ed.s) { redraw(); return; } // opened and left as it was: nothing to undo
    if (ed.kind === "label") {
      if (old?.t === "shape" || old?.t === "frame" || old?.t === "symbol") {
        const { s: _gone, ...rest } = old;
        const next = [...strokes.current];
        next[ed.i] = ed.s.trim() ? { ...rest, s: ed.s } : rest;
        commit(next);
      }
      redraw();
      return;
    }
    if (ed.s.trim()) {
      if (ed.kind === "math") item = old?.t === "math" ? { ...old, s: ed.s } : { t: "math", x: ed.x, y: ed.y, s: ed.s, c: colour, size: 24 };
      else if (ed.kind === "text") item = old?.t === "text" ? { ...old, s: ed.s } : { t: "text", x: ed.x, y: ed.y, s: ed.s, c: colour, size: textSize, ...(textFont ? { font: textFont } : {}), ...(textAl ? { al: textAl } : {}), ...(ed.fw ? { w: ed.fw } : {}) };
      else {
        if (ctx) ctx.font = `${NOTE_FONT}px sans-serif`;
        const lines = ctx ? wrap(ctx, ed.s, ed.w - 2 * NOTE_PAD).length : 1;
        const h = Math.max(ed.h, lines * NOTE_LINE + 2 * NOTE_PAD);
        item = old?.t === "note" ? { ...old, h, s: ed.s } : { t: "note", x: ed.x, y: ed.y, w: ed.w, h, s: ed.s, bg: noteBg.current };
      }
    }
    const next = [...strokes.current];
    if (ed.i < 0) { if (item) next.push(item); }
    else if (item) next[ed.i] = item;
    else next.splice(ed.i, 1);
    commit(next);
    redraw();
  };

  const addImage = (src: string, where?: [number, number]) => {
    const img = new Image(), page = pagesRef.current[cur.current]?.id, shown = canvasRef.current!;
    const [cx, cy] = where ?? board({ x: shown.clientWidth / 2, y: shown.clientHeight / 2 }); // where it was put, whatever is done while it is read and kept
    img.onerror = () => setNote("That picture can't be read here.");
    img.onload = () => {
      const k = Math.min(1, IMAGE_MAX / Math.max(img.naturalWidth, img.naturalHeight));
      let out = src;
      if (k < 1) {
        const c = document.createElement("canvas");
        c.width = Math.round(img.naturalWidth * k);
        c.height = Math.round(img.naturalHeight * k);
        c.getContext("2d")?.drawImage(img, 0, 0, c.width, c.height);
        out = c.toDataURL(/^data:image\/jpe?g/.test(src) ? "image/jpeg" : "image/png", 0.9);
      }
      const w = Math.min(img.naturalWidth, IMAGE_SHOWN) , h = (w * img.naturalHeight) / img.naturalWidth;
      // Kept beside the board first, so the item holds only its fingerprint; inline when that fails (or the board is a friend's).
      void (joined ? Promise.resolve(out) : api.putBoardPicture(boardId, out).then((p) => { knownPicture(p.src, out); return p.src; }, () => out)).then(async (at) => {
        await handsOff(); // a drag under way puts back the list it began with
        const it: BoardItem = { t: "image", x: cx - w / 2, y: cy - h / 2, w, h, src: at }, i = pagesRef.current.findIndex((p) => p.id === page);
        if (i >= 0 && i !== cur.current) { lists.current[i] = [...(lists.current[i] ?? []), ...(live.current ? withIds([it]) : [it])]; saveSoon(); return; } // another page was opened meanwhile
        commit([...strokes.current, it]);
        sel.current = [strokes.current.length - 1];
        setSelN(1);
        setTool("select");
        redraw();
      });
    };
    img.src = src;
  };
  /** A Mermaid flowchart becomes boxes and arrows below what is there; the board reloads from the change. */
  const [one] = useState(oneAtATime);
  const addFlowchart = (code: string) => one(async () => {
    try {
      if (saveTimer.current) await save();
      const page = cur.current, r = await api.addFlowchart(boardId, code, page + 1);
      await takeRef.current().catch(() => {}); // once the hand is off the board; it is on the board even if this read fails
      setFlow(null);
      lastFlow.current = NEW_FLOW;
      setNote(r.notCarriedOver.length ? `Left out of the flowchart: ${r.notCarriedOver.join("; ")}` : null);
      if (cur.current === page) view.current = fitView(strokes.current, canvasRef.current?.clientWidth ?? 0, canvasRef.current?.clientHeight ?? 0);
      redraw();
    } catch (e) { setFlow((f) => ({ code: f?.code ?? code, error: plainError(e) })); }
  });
  /** Pages of a PDF as pictures on the board to write over; the board reloads from the change. */
  const placePdf = async () => {
    if (!pdf?.path) return;
    setPdf({ ...pdf, busy: true, error: undefined });
    try {
      if (saveTimer.current) await save();
      const page = cur.current, r = await api.addPdfPages(boardId, pdf.path, pdf.pages || "1", page + 1);
      await takeRef.current().catch(() => {}); // once the hand is off the board; not read now, the news of the change reads it
      const added = strokes.current.filter((i) => i.t === "image").slice(-r.placed.length);
      if (cur.current === page && added.length) view.current = fitView(added, canvasRef.current?.clientWidth ?? 0, canvasRef.current?.clientHeight ?? 0);
      redraw();
      setPdf(null);
      toast(`Placed page${r.placed.length === 1 ? "" : "s"} ${r.placed.join(", ")} of ${r.pageCount}${r.truncated ? " (the rest were over the limit)" : ""}.`);
    } catch (e) { setPdf((p) => p && { ...p, busy: false, error: plainError(e) }); }
  };
  /** A picture of the selection (or the whole board) and what it says, into the chat being written. */
  const sendToChat = async () => {
    const items = sel.current.length ? chosen() : strokes.current;
    const cv = canvasRef.current;
    const png = cv && (await boardPng(items, metaRef.current.paper, metaRef.current.paperColor || getComputedStyle(cv).getPropertyValue("--color-bg").trim() || "#fff", inkOf(cv, metaRef.current.paperColor), metaRef.current));
    if (!png) { setNote("There is nothing on the board to send."); return; }
    const url = await new Promise<string>((res) => { const r = new FileReader(); r.onload = () => res(String(r.result)); r.readAsDataURL(png); });
    const ref: BoardRef = { id: boardId, title: titleRef.current, page: cur.current + 1, pages: pagesRef.current.length, selection: sel.current.length > 0 };
    const app = useApp.getState();
    const chatId = app.activeChatId;
    const chat = app.chats.find((c) => c.id === chatId);
    const zone = zoneById(app, chat?.zoneId ?? app.defaultZoneId);
    // A chat whose zone can't read boards gets the text, unseen, with the picture.
    const tools = !chat?.smartRouting && zoneHasBoards(zone?.toolsEnabled);
    const att = boardPending(ref, url, tools, tools ? "" : itemsText(items, metaRef.current));
    // The chat opens beside the board, which stays where it is.
    if (chatId) {
      app.updateTabLayout((l) => showBeside(l, chatTab(chatId), boardTab(boardId)));
      app.setComposerDraft("", "append", chatId, [att]);
    } else {
      app.triggerNewChat(undefined, { attachments: [att] });
      app.updateTabLayout((l) => showBeside(l, HOME_TAB, boardTab(boardId)));
    }
    toast(sel.current.length ? "The selection is in your message." : "The board is in your message.");
  };
  const pasteSpot = useRef<[number, number] | null>(null); // where Paste here was asked for, when only a Ctrl+V may read the clipboard
  const onPaste = (e: React.ClipboardEvent) => {
    if (elsewhere(e)) return;
    if ((e.target as HTMLElement).closest?.(".mz-gc-live, .mz-gc-start, .fe")) return; // into the chat in a card, or the Chat tool's box
    const words = e.clipboardData.getData("text/plain");
    if (isFlowchart(words) && !edit && !inField(e)) { e.preventDefault(); void addFlowchart(words); return; }
    const spot = pasteSpot.current ?? undefined;
    pasteSpot.current = null;
    const f = [...e.clipboardData.items].find((i) => i.type.startsWith("image/"))?.getAsFile();
    if (f) { e.preventDefault(); pasteImage(f, spot); return; }
    if (inField(e)) return; // a field in a panel: the words are its own
    if (words ? pasteWords(words, spot) : pasteClip(spot)) e.preventDefault();
  };
  const pasteImage = (f: Blob, where?: [number, number]) => {
    const r = new FileReader();
    r.onload = () => addImage(String(r.result), where);
    r.readAsDataURL(f);
  };
  /** Words off the clipboard: the items copied on a board, a flowchart, or (as the original) a text item. */
  const pasteWords = (words: string, where?: [number, number]) => {
    if (isOurs(words, clip.text)) return pasteClip(where);
    if (isFlowchart(words)) { void addFlowchart(words); return true; }
    const s = wrapWords(words);
    if (!s.trim()) return false;
    const cv = canvasRef.current!, [x, y] = where ?? board({ x: cv.clientWidth / 2, y: cv.clientHeight / 2 });
    commit([...strokes.current, { t: "text", c: "ink", x, y, s, size: 18 }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
    return true;
  };
  /** Paste from the menu: what Ctrl+V would bring, at that spot. */
  const pasteHere = async (where: [number, number]) => {
    const got = await readClip(navigator.clipboard);
    if (got.image) { pasteImage(got.image, where); return; }
    if (got.text && pasteWords(got.text, where)) return;
    // A keyboard's paste may always read it. What was copied on a board could be older than the screenshot, so it isn't pasted as if it were.
    if (got.blocked && !phoneNow()) { pasteSpot.current = where; setNote(`The menu can't read the clipboard here. Press ${MOD_KEY}V and it goes in this spot.`); return; }
    const pasted = pasteClip(where);
    if (got.blocked) toast(pasted ? "The clipboard can't be read here, so this is what you last copied on a board." : "This phone won't let the menu read the clipboard. Paste into a text box.");
    else if (!pasted) toast("The clipboard is empty.");
  };

  const copySelection = (cut: boolean) => {
    if (!sel.current.length) return;
    holdItems(chosen());
    if (cut) deleteSelection();
  };
  /** The copied items again, a step down and right each time, and selected. */
  const pasteClip = (where?: [number, number]) => {
    if (!clip.items.length) return false;
    const b = unionBox(clip.items), off = 24 * ++clip.n, [dx, dy] = where && b ? [where[0] - b[0], where[1] - b[1]] : [off, off];
    const copies = cloneItems(clip.items, strokes.current).map((it) => moveItem(it, dx, dy));
    const first = strokes.current.length;
    commit([...strokes.current, ...copies]);
    sel.current = copies.map((_, i) => first + i);
    setSelN(copies.length);
    setTool("select");
    redraw();
    return true;
  };
  /** Everything on the page in sight, clear of the bars, and the review cards beside their cards: all of them, or where that is too far out to draw any, the first, with the rest below it. */
  const fitAll = (margin: number, cap: number): View => {
    const w = canvasRef.current?.clientWidth ?? 0, h = canvasRef.current?.clientHeight ?? 0, revs = cards.current?.reviewItems() ?? [], fit = (l: BoardItem[]) => fitClear([...strokes.current, ...l], w, h, clear.current(), margin, cap);
    return [revs, revs.slice(0, 1)].map(fit).find((v) => cards.current?.reviewItems(v.z).length) ?? fit([]);
  };
  const fitNow = () => fitTo(sel.current.length > 0);
  const fitTo = (picked: boolean) => { // as the original's Shift+1: the selection if there is one, else everything, clear of the bars, at most 200%; an empty page goes to 100% where it is
    const w = canvasRef.current?.clientWidth ?? 0, h = canvasRef.current?.clientHeight ?? 0, these = picked ? chosen() : strokes.current;
    const margin = Math.min(48, w / 16);
    const b = picked && unionBox(these);
    go(b ? land(fitClear(these, w, h, clear.current(), margin, 2), { x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1] }) : these.length ? fitAll(margin, 2) : zoomAt(view.end, w / 2, h / 2, 1 / view.end.z));
  };
  /** A colour for the next note, and for the notes selected now. */
  const pickNoteColour = (bg: string) => {
    noteBg.current = bg;
    setNoteColour(bg);
    const picked = new Set(sel.current);
    if (picked.size && strokes.current.some((it, i) => picked.has(i) && it.t === "note")) {
      const keep = sel.current;
      commit(strokes.current.map((it, i) => (picked.has(i) && it.t === "note" ? { ...it, bg } : it)));
      sel.current = keep;
      setSelN(keep.length);
      redraw();
    }
  };
  const bindableSel = () => { const it = chosen()[0]; return !!it && bindable(it); };
  /** What hangs off the selected item, by connectors, laid out as a tree below it; the board reloads from the change. */
  const layoutTree = async () => {
    const i = sel.current[0];
    if (i === undefined) return;
    try {
      const [items, id] = ensureId(strokes.current, i);
      strokes.current = items;
      await save();
      const r = await api.layoutTree(boardId, id);
      await takeRef.current();
      sel.current = [];
      setSelN(0);
      toast(r.moved ? `Laid out ${r.moved} item${r.moved === 1 ? "" : "s"} as a tree.` : "Nothing is connected below that item.");
      redraw();
    } catch (e) { setNote(plainError(e)); }
  };
  /** While recording, remember what was erased and when, so the replay shows it until then. */
  const noteErased = (before: BoardItem[], after: BoardItem[]) => {
    if (recAt.current === null) return;
    const at = Math.round(performance.now() - recAt.current), left = new Set(after), page = pagesRef.current[cur.current].id;
    for (const item of before) if (!left.has(item)) recEvents.current.push({ at, k: "erase", page, item });
  };
  /** The chosen items replaced by `f` of them, still chosen. */
  const editChosen = (f: (items: BoardItem[]) => BoardItem[]) => {
    const keep = sel.current, mine = f(keep.map((i) => strokes.current[i])), at = new Map(keep.map((i, k) => [i, k]));
    commit(strokes.current.map((it, i) => (at.has(i) ? mine[at.get(i)!] : it)));
    sel.current = keep;
    setSelN(keep.length);
    redraw();
  };
  const flipSel = (axis: "x" | "y") => {
    const b = unionBox(chosen());
    if (!b) return;
    const ids = new Set(chosen().flatMap((it) => ("id" in it && it.id ? [it.id] : [])));
    editChosen((items) => flipItems(items.map((it) => { // a connector let go of what is not flipped with it
      if (it.t !== "shape" || !(it.a || it.b)) return it;
      const n = { ...it };
      if (n.a && !ids.has(n.a)) delete n.a;
      if (n.b && !ids.has(n.b)) delete n.b;
      return n;
    }), axis, b));
  };
  const arrangeSel = (to: "front" | "back") => {
    if (!sel.current.length) return;
    const r = reorder(strokes.current, sel.current, to);
    commit(r.items);
    sel.current = r.sel;
    setSelN(r.sel.length);
    redraw();
  };
  const groupSel = () => {
    if (!sel.current.length) return;
    const keep = sel.current;
    commit(toggleGroup(strokes.current, keep, Math.random().toString(36).slice(2, 8)));
    sel.current = keep;
    setSelN(keep.length);
    redraw();
  };
  const duplicateSel = () => {
    if (!sel.current.length) return;
    const copies = cloneItems(chosen(), strokes.current).map((it) => moveItem(it, 24, 24)), first = strokes.current.length;
    commit([...strokes.current, ...copies]);
    sel.current = copies.map((_, i) => first + i);
    setSelN(copies.length);
    redraw();
  };
  const frameSel = () => {
    const f = frameAround(chosen());
    if (!f) return;
    commit([f, ...strokes.current]); // under what it frames
    sel.current = [0];
    setSelN(1);
    redraw();
  };
  /** Tab and Enter on a box: a child below or a sibling beside, joined by an elbow, its label open to type. */
  const addTreeNode = (i: number, kind: "child" | "sibling") => {
    const r = growTree(strokes.current, i, kind);
    if (r.index < 0) return;
    commit(r.items);
    sel.current = [r.index]; setSelN(1);
    redraw();
    startEdit(r.index);
  };
  /** A colour picked from the palette, the any-colour well or the recent row: the pen comes back from the eraser or pan, and an any-colour pick is kept in the recent row. */
  /** A stroke with the pen's (or highlighter's) colour, width and look, no points yet. */
  const newStroke = (hl: boolean): Stroke => ({ t: "stroke" as const, c: colour, w: hl ? HIGHLIGHT[Math.max(0, SIZES.indexOf(size))]! : size, p: [], ...(hl ? { e: true, ...(markerO !== MARKER_O ? { o: markerO } : {}) } : nib === "chisel" ? { nib: "chisel" as const } : {}), ...(!hl && opacity < 1 ? { o: opacity } : {}), ...(recAt.current !== null ? { at: Math.round(performance.now() - recAt.current) } : {}) });
  /** Rub out from the last place to here (board units), along the way, so a fast rub leaves nothing between samples. */
  const rubTo = (x: number, y: number, r: number) => {
    const last = eraseLast.current, way: [number, number][] = [];
    const steps = last ? Math.min(60, Math.ceil(Math.hypot(x - last[0], y - last[1]) / (r * 0.6))) : 1;
    for (let k = 1; k <= steps; k++) way.push(last ? [last[0] + ((x - last[0]) * k) / steps, last[1] + ((y - last[1]) * k) / steps] : [x, y]);
    strokes.current = rubAlong(strokes.current, way, r, prefs.current.boardEraser === "partial");
    eraseLast.current = [x, y];
    redraw();
  };
  const rubEnd = () => {
    const after = strokes.current;
    strokes.current = eraseBase.current;
    noteErased(eraseBase.current, after);
    commit(after); // nothing erased: the same array, so no undo step and no save
  };
  const stripHost: StripHost = {
    items: () => strokes.current,
    ink: () => inkOf(canvasRef.current!, metaRef.current.paperColor),
    paper: () => metaRef.current.paperColor || getComputedStyle(canvasRef.current!).getPropertyValue("--color-bg").trim() || "#fff",
    units: () => metaRef.current,
    view: () => view.current,
    setView: (v) => { view.current = v; redraw(); },
    size: () => [canvasRef.current?.clientWidth ?? 0, canvasRef.current?.clientHeight ?? 0],
    stroke: () => newStroke(tool === "highlighter"),
    touchWrites: () => !fingerPans(),
    resting: (e) => resting(e),
    rubs: (e) => tool === "eraser" || isEraserEnd(e),
    rubAt: (x, y, px) => { endTrial(); eraseBase.current = trial.current = strokes.current; /* nothing is merged in under the rub */ eraseLast.current = null; rubTo(x, y, ERASER_PX * px); },
    rubTo: (x, y, px) => rubTo(x, y, ERASER_PX * px),
    rubEnd: () => rubEnd(),
    pressure: (e) => (tool === "highlighter" ? 0.5 : pressOf(e.pointerType, e.pressure)),
    add: (s, px) => { s.p = settle(s.p, undefined, relaxPx(prefs.current.boardSmoothing ?? 0.5) * px); commit([...strokes.current, s]); },
    redraw: () => redraw(),
  };
  const toggleStencil = (kind: StencilKind) => {
    const cv = canvasRef.current;
    if (stencil.current?.kind === kind || !cv) { stencil.current = null; setStencilOn(null); redraw(); return; }
    // The ruler's knob sits near its right end: on a narrow pane keep it clear of the style panel, so it can be turned.
    const panel = wrapRef.current?.querySelector('aside[aria-label="Style"]')?.getBoundingClientRect(), left = cv.getBoundingClientRect().left;
    const room = (panel?.width ? panel.left - left : cv.clientWidth) - KNOB_R - 16, kx = knobAt({ kind, x: 0, y: 0, ang: 0 })[0];
    const [x, y] = toBoard(view.current, Math.max(KNOB_R + 16 - kx, Math.min(cv.clientWidth / 2, room - kx)), cv.clientHeight / 2);
    stencil.current = stencil.current ? { ...stencil.current, kind } : { kind, x, y, ang: 0 };
    setStencilOn(kind); redraw();
  };
  const toggleStrip = () => {
    if (stripOn) { stripBox.current = null; setStripOn(false); redraw(); return; }
    const cv = canvasRef.current; if (!cv) return;
    stripBox.current = openBox(stripHost, cv.clientWidth - 16, Math.min(cv.clientHeight * 0.34, 220) - 36);
    setStripOn(true);
  };
  const pickColour = (c: string, kept = false) => {
    setColour(c);
    if (tool === "eraser" || tool === "pan") setTool("pen");
    if (kept) setRecent((r) => { const next = [c, ...r.filter((x) => x !== c)].slice(0, 9); try { localStorage.setItem("mz.board.recentColours", JSON.stringify(next)); } catch { /* private window */ } return next; });
  };
  const nudge = (dx: number, dy: number) => { if (sel.current.length) editChosen((items) => items.map((it) => moveItem(it, dx, dy))); };
  const grouped = selN > 0 && chosen().some((i) => i.g);
  const deleteSelection = () => {
    if (!sel.current.length) return;
    const gone = new Set(sel.current), off = chosen(), kept = off.filter((it) => it.t === "notebook" && noteOf(it.notebook).nb?.audioMs);
    noteErased(strokes.current, strokes.current.filter((_, i) => !gone.has(i)));
    commit(strokes.current.filter((_, i) => !gone.has(i)));
    const did = undo.current[undo.current.length - 1], from = pagesRef.current[cur.current]?.id;
    if (kept.length) toast(`Off the board. The recording${kept.length > 1 ? "s are" : " is"} kept: Undo, or Add, puts ${kept.length > 1 ? "them" : "it"} back.`, { label: "Undo", run: () => { // this, even if something was drawn since
      goPage(pagesRef.current.findIndex((p) => p.id === from)); // back on the page it left; a page deleted since is -1, which stays here
      if (undo.current[undo.current.length - 1] === did) step(true);
      else commit([...strokes.current, ...off.filter((it) => !strokes.current.includes(it))]);
    } });
    redraw();
  };


  // ---------------------------------------------------------------- right-click menu (the original's press menu)
  /** The topmost item under a board point, or -1. */
  const pickAt = (bx: number, by: number, filledOnly = false) => {
    const items = strokes.current, r = hitPx(ptrKind.current) / view.current.z; // the original's reach for each pointer
    // filledOnly: an empty shape is taken by its outline, a filled one anywhere inside (the original's hitTest), so a box can be drawn inside an empty one
    for (let i = items.length - 1; i >= 0; i--) { const it = items[i]; if (hits(it, bx, by, r) || (it.t === "shape" && bindable(it) && (!filledOnly || !!it.f) && within(it, bx, by, 0))) return i; }
    const low = cards.current?.grownAt(bx, by); // far out a card is drawn taller than its place
    return low ? items.indexOf(low) : -1;
  };
  /** Open the menu at screen point p: it picks what lies there (a group whole) unless that is already chosen, and lets go of the choice on bare paper. */
  const ctxWanted = useRef(false); // openMenu did open one
  const openMenu = (p: Pt, held = false) => {
    ctxWanted.current = false;
    if (presenting.current || replay.current !== null) return;
    ctxWanted.current = true;
    const [bx, by] = board(p), i = pickAt(bx, by), it = strokes.current[i], sb = unionBox(chosen());
    const inSel = !!sb && sel.current.length > 0 && bx >= sb[0] && bx <= sb[2] && by >= sb[1] && by <= sb[3];
    let locked: BoardItem | null = null;
    if (it?.lk) { locked = it; sel.current = []; }
    else if (it && !sel.current.includes(i)) sel.current = withGroups(strokes.current, [i]);
    else if (!it && !inSel) sel.current = [];
    setSelN(sel.current.length);
    setCtx({ x: p.x, y: p.y, bx, by, locked, held });
    redraw();
  };
  /** A held finger: the stroke it began is not wanted; the menu opens where it is. */
  const onContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    const n = e.nativeEvent as MouseEvent & { pointerType?: string };
    if (n.isTrusted && n.pointerType !== "touch") return; // a real right click is handled on press
    if (n.isTrusted && !pointers.current.size) return; // the browser's long press on a touch the board set aside (a palm): no menu
    if (prefs.current.boardHoldMenu === false || slide.current || (n.isTrusted && (holdMenu.current || rightAt.current || ctxOpen.current))) return; // our own hold timer has it
    const now = [...pointers.current.values()][0], d = downAt.current;
    if (now && d && Math.hypot(now.x - d.x, now.y - d.y) > 4) return; // drew, then held: that is the snap to a shape, not the menu
    draft.current = snap.current = null;
    marquee.current = null;
    stopHold();
    if (gesture.current === "erase" || gesture.current === "move" || gesture.current === "resize" || gesture.current === "crop") strokes.current = eraseBase.current;
    gesture.current = null;
    pointers.current.clear();
    guides.current = []; gaps.current = [];
    openMenu(at(e));
  };

  const pens = useMemo(() => cleanPens(penList), [penList]);
  /** Pick up a saved pen: its tool, colour and width, and, when it keeps them, the pen feel in Settings → Boards. */
  const usePen = (pen: BoardPen) => {
    setTool(pen.tool);
    setColour(pen.colour);
    setSize(SIZES[pen.size]);
    setNib(pen.nib ?? "round");
    const patch: Partial<AppSettings> = {};
    if (pen.pressure !== undefined) Object.assign(patch, pressurePatch(Number(pen.pressure === true ? PRESSURE_AMOUNT : pen.pressure)));
    if (pen.opacity !== undefined) (pen.tool === "highlighter" ? setMarkerO : setOpacity)(pen.opacity);
    if (pen.smoothing !== undefined) patch.boardSmoothing = pen.smoothing;
    if (pen.holdMs !== undefined) patch.boardHoldMs = pen.holdMs;
    if (Object.keys(patch).length) void useApp.getState().setAppSettings(patch);
    toast(`Pen: ${pen.name}`);
  };
  /** Keep the pen in hand as a setup. */
  const keepPen = () => {
    const pr = prefs.current, t = tool === "highlighter" ? "highlighter" : "pen", sz = Math.max(0, SIZES.indexOf(size)) as BoardPen["size"];
    if (pens.some((q) => isPen(q, t, colour, sz))) { toast("That pen is kept already."); return; }
    void useApp.getState().setAppSettings({ boardPens: savePen(pens, { name: `${t === "pen" ? "Pen" : "Highlighter"} ${pens.length + 1}`, tool: t, colour, size: sz, nib, pressure: pressureAmount(pr), opacity: t === "highlighter" ? markerO : opacity, smoothing: pr.boardSmoothing, holdMs: pr.boardHoldMs }) });
    toast(pens.length >= MAX_PENS ? "Kept; the oldest setup went to make room." : "Pen kept. Rename it in Settings → Boards.");
  };


  // ---------------------------------------------------------------- search, links, copy as a picture
  /** Where the last hit landed and the zoom it was looked for at: one too big for that is shown from further out, and the next is not. */
  const stepped = useRef<{ v: View; z: number } | null>(null);
  /** Take the view to hit `h` (page and place), all of it in sight, and choose it. */
  const goHit = (h: Hit) => {
    if (h.page !== cur.current) goPage(h.page);
    const it = strokes.current[h.i], cv = canvasRef.current;
    if (!it || !cv) return;
    const r = h.rects?.[0], b = r ? ([r[0], r[1], r[0] + r[2], r[1] + r[3]] as Box) : bounds(it), z = stepped.current?.v === view.end ? stepped.current.z : view.end.z;
    if (r) go({ z, x: cv.clientWidth / 2 - ((b[0] + b[2]) / 2) * z, y: cv.clientHeight / 2 - ((b[1] + b[3]) / 2) * z });
    else go(land(fitClear([it], cv.clientWidth, cv.clientHeight, clear.current(), 20, z), { x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1] }));
    stepped.current = { v: view.end, z };
    if (h.rects) { sel.current = []; setSelN(0); } // words in a picture are shown by their highlight, not by choosing the picture
    else { sel.current = [h.i]; setSelN(1); }
    redraw();
  };
  /** . and , : pick the next or previous item with no pointer, bring it to the middle and say what it is. */
  const [said, setSaid] = useState("");
  const stepItem = (d: number) => {
    const all = strokes.current, ids = all.flatMap((it, i) => (it.lk ? [] : [i]));
    if (!ids.length) return;
    const at = sel.current.length === 1 ? ids.indexOf(sel.current[0]!) : -1, n = at < 0 ? (d > 0 ? 0 : ids.length - 1) : (at + d + ids.length) % ids.length;
    const it = all[ids[n]!]!;
    setTool("select");
    goHit({ page: cur.current, i: ids[n]! } as Hit);
    setSaid(`${itemWords(it, it.t === "chat" ? useApp.getState().chats.find((c) => c.id === it.chat)?.title : undefined)}, ${n + 1} of ${ids.length}`);
  };
  /** Go to the item this board was opened at (a line of a transcript found in Everything), large enough to read. */
  const goWanted = () => {
    const at = placeWanted.get(boardId);
    if (!at || state !== "ready" || !canvasRef.current?.clientWidth) return;
    placeWanted.delete(boardId);
    const said = /^nb:([^:]+):(\d*)$/.exec(at.item);
    if (said) { // a line of a recording: in its card, at the line that says what was looked for
      const [, id, start] = said as unknown as [string, string, string], ms = start ? Number(start) : undefined, words = at.words;
      if (words?.length) void api.getNotebook(id).then((n) => toNote(id, saidAt(n.lines, words, ms)), () => toNote(id, ms));
      else toNote(id, ms);
      return;
    }
    lists.current[cur.current] = strokes.current;
    const h = placeOf(lists.current, at.item, at.words);
    if (!h) return; // gone since
    if (h.page !== cur.current) goPage(h.page);
    view.current = { ...view.current, z: Math.max(view.current.z, openZoom()) };
    goHit(h);
  };
  const goWantedRef = useRef(goWanted);
  goWantedRef.current = goWanted;
  useEffect(() => {
    const f = () => window.setTimeout(() => goWantedRef.current(), 60); // once its tab is in front and has its size
    f();
    window.addEventListener("mz-board-show", f);
    return () => window.removeEventListener("mz-board-show", f);
  }, [state]);
  /** Shift+. and Shift+, add the next or previous item to what is picked; Alt swaps the last one added for the one after it. */
  const addItem = (d: number, swap: boolean) => {
    const all = strokes.current, picked = [...sel.current];
    if (!picked.length) { stepItem(d); return; }
    const from = picked[picked.length - 1]!;
    if (swap && picked.length > 1) picked.pop();
    const ids = all.flatMap((it, i) => (it.lk && i !== from ? [] : [i])), at = ids.indexOf(from);
    const next = ids.map((_, k) => ids[(at + d * (k + 1) + ids.length * (k + 1)) % ids.length]!).find((i) => i !== from && !picked.includes(i));
    if (next === undefined) return;
    const it = all[next]!;
    goHit({ page: cur.current, i: next } as Hit); // brings it to the middle, and picks it alone
    sel.current = [...picked, next]; setSelN(sel.current.length); redraw();
    setSaid(`${itemWords(it, it.t === "chat" ? useApp.getState().chats.find((c) => c.id === it.chat)?.title : undefined)}, ${sel.current.length} chosen`);
  };
  /** Two picked things an arrow can hold: the one picked first points at the other, as a line dragged between their middles would. */
  const canJoin = () => sel.current.length === 2 && chosen().every((it) => bindable(it));
  const joinSel = () => {
    const keep = sel.current, [from, to] = chosen().map((it) => { const [x, y, x2, y2] = bounds(it); return [(x + x2) / 2, (y + y2) / 2] as const; });
    const all: BoardItem[] = [...strokes.current, { t: "shape", k: "arrow", he: "closed", c: colour, w: 2, x1: from![0], y1: from![1], x2: to![0], y2: to![1] }];
    commit(tie(all, all.length - 1));
    sel.current = keep; setSelN(keep.length); redraw();
    toast("Joined with an arrow");
  };
  /** Look for `q` on every page; the first hit at or after place `n` is shown. */
  const runFind = (q: string) => {
    lists.current[cur.current] = strokes.current;
    const seq = ++findSeq.current, hits = findText(lists.current, q);
    setFind({ q, n: 0, hits });
    if (hits.length) goHit(hits[0]);
    if (!q.trim()) return;
    // Words inside the PDF pages placed on the board come a moment later, from each page's text layer.
    void findInBoardPdfs(lists.current, q, () => seq !== findSeq.current).then((more) => {
      if (seq !== findSeq.current || !more.length) return;
      setFind((f) => { if (!f || f.q !== q) return f; const all = [...f.hits, ...more]; if (!f.hits.length) window.setTimeout(() => goHit(all[0]), 0); return { ...f, hits: all }; });
    });
  };
  /** The next hit (or the one before). */
  const stepFind = (d: number) => {
    if (!find?.hits.length) return;
    lists.current[cur.current] = strokes.current;
    const hits = hitsNow(find.hits, lists.current, find.q), k = nextHit(find.hits, find.n, d, hits);
    setFind({ ...find, hits, n: Math.max(0, k) }); // looked for again: what was deleted or added since moved the rest
    if (k >= 0) goHit(hits[k]!);
  };
  const openFind = () => setFind((f) => f ?? { q: "", n: 0, hits: [] });
  const closeFind = () => { setFind(null); wrapRef.current?.focus({ preventScroll: true }); };
  /** The board a linked item points to, and a way to open it beside this one. */
  const followLink = (id: string) => {
    if (id.startsWith("@")) { // another page of this board
      const pi = pagesRef.current.findIndex((pg) => pg.id === id.slice(1));
      if (pi < 0) { toast("That page is not on this board any more."); return; }
      const back = { page: cur.current, v: view.current };
      goPage(pi);
      toast(`Went to ${pageName(pagesRef.current[pi], pi)}`, { label: "Back", run: () => { goPage(back.page); view.current = back.v; redraw(); } });
      return;
    }
    if (id.startsWith("#")) { // a page (frame) on this board: go there, and Back comes back to this view
      lists.current[cur.current] = strokes.current;
      const pi = lists.current.findIndex((l) => l.some((it) => (it as { id?: string }).id === id.slice(1))), cv = canvasRef.current;
      if (pi < 0 || !cv) { toast("That page is not on this board any more."); return; }
      const back = { page: cur.current, v: view.current };
      goPage(pi);
      const f = strokes.current.find((it) => (it as { id?: string }).id === id.slice(1))!;
      view.current = fitView([f], cv.clientWidth, cv.clientHeight, 24, 4);
      redraw();
      toast(`Went to ${(f.t === "frame" && f.s) || "the page"}`, { label: "Back", run: () => { goPage(back.page); view.current = back.v; redraw(); } });
      return;
    }
    const to = useApp.getState().boards.find((b) => b.id === id);
    if (!to) { setNote("That board is gone."); return; }
    const was = isShowing(useApp.getState().tabLayout, boardTab(id));
    useApp.getState().updateTabLayout((l) => openBeside(l, boardTab(id)));
    toast(`Opened ${to.title || "the board"}`, { label: "Back", run: () => useApp.getState().updateTabLayout((l) => (was ? l : closeTab(l, boardTab(id)))) });
  };
  /** The picture of what is chosen (a frame: what it frames), and its size in board units. */
  const pictureOf = async () => {
    const cv = canvasRef.current;
    if (!cv) return null;
    const one = chosen().length === 1 ? chosen()[0] : null, items = one?.t === "frame" ? [one, ...insideFrames(strokes.current, sel.current).map((i) => strokes.current[i])] : chosen();
    const box = one?.t === "frame" ? ([one.x, one.y, one.x + one.w, one.y + one.h] as Box) : undefined;
    const png = await boardPng(items, metaRef.current.paper, metaRef.current.paperColor || getComputedStyle(cv).getPropertyValue("--color-bg").trim() || "#fff", inkOf(cv, metaRef.current.paperColor), metaRef.current, box ? { box, maxSide: 2400 } : undefined);
    const b = box ?? printBox(items);
    return png && b ? { png, w: b[2] - b[0], h: b[3] - b[1], name: (one?.t === "frame" && one.s) || titleRef.current } : null;
  };
  const copyPicture = async () => {
    try {
      const pic = await pictureOf();
      if (!pic) { setNote("There is nothing to copy."); return; }
      await navigator.clipboard.write([new ClipboardItem({ "image/png": pic.png })]);
      toast("Copied as a picture");
    } catch (e) { setNote(`Could not copy the picture: ${plainError(e)}`); }
  };
  /** The whole board as a PDF: a page for each of its pages, each as big as its drawing. */
  const saveBoardPdf = async () => {
    const cv = canvasRef.current;
    if (!cv) return;
    try {
      lists.current[cur.current] = strokes.current;
      const out = lists.current.flatMap((items) => { const b = printBox(items); return b ? [{ items, box: [b[0] - 24, b[1] - 24, b[2] + 24, b[3] + 24] as Box }] : []; });
      if (!out.length) { setNote("There is nothing on the board to save."); return; }
      if (await saveBytesFile(`${fileBase(titleRef.current, "board")}.pdf`, await boardPdf(out, { paper: metaRef.current.paper, background: "#ffffff", ink: "#111827", units: metaRef.current, dpi: prefs.current.boardExportDpi }), [{ name: "PDF", extensions: ["pdf"] }])) setNote(`Saved ${out.length} page${out.length === 1 ? "" : "s"}`);
    } catch (e) { reportError("Couldn't save the board")(e); }
  };
  /** Save what is chosen (a frame: what it frames) as a PNG, or a one-page PDF the size of the paper. */
  const savePicture = async (kind: "png" | "pdf") => {
    try {
      const pic = await pictureOf();
      if (!pic) { setNote("There is nothing to save."); return; }
      const base = fileBase(pic.name, "board");
      if (kind === "png") { if (await saveBytesFile(`${base}.png`, new Uint8Array(await pic.png.arrayBuffer()), [{ name: "PNG", extensions: ["png"] }])) toast("Saved"); return; }
      const bmp = await createImageBitmap(pic.png), c = document.createElement("canvas");
      c.width = bmp.width; c.height = bmp.height;
      const g = c.getContext("2d")!;
      g.fillStyle = "#fff"; g.fillRect(0, 0, c.width, c.height); g.drawImage(bmp, 0, 0);
      const jpg = await new Promise<Blob | null>((r) => c.toBlob(r, "image/jpeg", 0.92));
      if (!jpg) throw new Error("could not make the page");
      const pdf = pdfWithJpeg(new Uint8Array(await jpg.arrayBuffer()), c.width, c.height, +(pic.w * 0.75).toFixed(2), +(pic.h * 0.75).toFixed(2));
      if (await saveBytesFile(`${base}.pdf`, pdf, [{ name: "PDF", extensions: ["pdf"] }])) toast("Saved");
    } catch (e) { reportError("Couldn't save the board")(e); }
  };

  /** A text block whose lines are sums, each answered beside it; opened for typing. */
  const addCalcBlock = (x: number, y: number) => {
    commit([...strokes.current, { t: "text", c: "ink", x, y, s: "a = 2 m\nb = 3 m\na * b", size: 18, calc: true }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw(); startEdit(strokes.current.length - 1);
  };
  // ---------------------------------------------------------------- adding things (the menu's "Add here…", and the toolbar's Add panel)
  /** Everything that can go on this board, as it is now. */
  const addList = () => {
    const st = useApp.getState(), front = st.chats.find((x) => x.id === st.activeChatId);
    const tabs = [...new Set(allGroups(st.tabLayout).flatMap((g) => g.tabs))].filter((t) => windowOf(t) && !sectionOf(t) && t !== "goal:all" && t !== "@settings:automations");
    const name = (t: string) => { const g = goalOf(t); return g && g !== "all" ? goalRows.current.find((x) => x.id === g)?.title || "A goal" : windowOf(t)!.name; };
    return addGroups({ chats: liveChats(st.chats, st.projects), goals: goalRows.current, autos: autoRows.current, projects: liveProjects(st.projects), tabs: tabs.map((id) => ({ id, label: name(id) })), notes: addNotes.current, front: st.activeChatId ? { title: front?.title || "Untitled chat" } : null, joined: !!joined, standalone: phoneStandalone() });
  };
  /** How big one lands, in board units. */
  const addSize = (key: string, row?: string): [number, number] => {
    const auto = autoRows.current.find((t) => t.id === row), fills = key === "fill" && row ? Math.min(24, liveChats(useApp.getState().chats, useApp.getState().projects).filter((c) => c.projectId === row && !c.parentChatId).length) : 0; // two across, as the app fills it (src-tauri/src/grid.rs)
    return key === "new-notebook" || key === "notebook" ? FRESH : key === "note" ? [190, 190] : key === "graph" ? [320, 220] : key === "frame" ? [400, 280] : key === "calc" ? [140, 80] : key === "new-chat" ? [440, 320]
      : key === "window" && !row?.startsWith("chat:") ? WINDOW_SIZE : key === "goal" ? goalSize(goalRows.current.find((g) => g.id === row)?.itemsTotal ?? 0)
      : key === "auto" && auto ? autoSize(auto) : key === "new-auto" ? [620, 230] : key === "fill" ? [952, 24 + 344 * Math.max(1, Math.ceil(fills / 2))] : key.startsWith("w-") ? WIDGET_SIZE[key.slice(2)] ?? [380, 320] : [440, 320];
  };
  /** Puts one on the board at a board point (`how`: see landing), and brings the view to it if it can't be read from here. */
  const addThing = (key: string, row: string | undefined, p: readonly [number, number], how: "corner" | "grip" | "middle") => {
    const [w, h] = addSize(key, row), [x, y] = landing(p, [w, h], how, strokes.current);
    const put = (it: BoardItem) => { commit(it.t === "frame" ? [it, ...strokes.current] : [...strokes.current, it]); sel.current = [it.t === "frame" ? 0 : strokes.current.length - 1]; setSelN(1); setTool("select"); redraw(); };
    if (key === "new-chat") { setStarter({ bx: x, by: y }); setTool("chat"); }
    else if (key === "chat") putChat(row!, x, y);
    else if (key === "goal") { const g = goalRows.current.find((q) => q.id === row); if (g) putGoal(g, x, y); }
    else if (key === "new-auto") void api.upsertTrigger({ name: "New automation", kind: row as TriggerKind, prompt: "", config: blankConfig(row as TriggerKind), steps: [], enabled: false, maxPerHour: 20, unfinished: true })
      .then((t) => { autoRows.current = [t, ...autoRows.current]; putAuto(t, x, y); toast("A new automation, switched off: press a step to change it"); if (boardPhone()) setAutoSheet(t.id); }, reportError("Couldn't make the automation"));
    else if (key === "auto") { const t = autoRows.current.find((q) => q.id === row); if (t) putAuto(t, x, y); }
    else if (key === "new-notebook") void newNote(x, y);
    else if (key === "notebook") { putNote(row!, x, y); void save().then(() => api.updateNotebook(row!, { title: addNotes.current.find((n) => n.id === row)?.title })).catch(reportError("Couldn't read the notebook")); } // the app writes on the card what it carries
    else if (key === "fill") fillHere(row ? "project" : "running", row || null, x, y, how !== "middle");
    else if (key === "window") putWindow(row!, sectionOf(row!) ? useApp.getState().activeChatId : null, x, y);
    else if (key === "w-goal") putWidget("goal", { goal: row! }, x, y);
    else if (key.startsWith("w-")) putWidget(key.slice(2) as WidgetKind, undefined, x, y);
    else if (key === "note") { setTool("select"); setEdit({ i: -1, kind: "note", x, y, w: 190, h: 190, s: "" }); }
    else if (key === "calc") addCalcBlock(x, y);
    else if (key === "graph") put({ t: "graph", c: colour, x, y, w: 320, h: 220, fns: ["sin(x)"], x0: -10, x1: 10 });
    else if (key === "page") addPage();
    else if (key === "frame") put({ t: "frame", x, y, w: 400, h: 280 });
    if (key !== "page" && key !== "fill") seeNew({ x, y, w, h }, how !== "middle"); // a filling frame, once the app has placed it
  };
  /** What the menu offers for what is chosen (or, on bare paper, for the board). */
  const buildMenu = (c: { bx: number; by: number; locked: BoardItem | null; held?: boolean }): MenuModel => {
    const items = strokes.current, ix = sel.current, picked = ix.map((i) => items[i]).filter(Boolean);
    const A = (label: string, Icon: MenuItem["Icon"], run: () => void, extra: Partial<MenuItem> = {}): MenuItem => ({ label, Icon, run, ...extra });
    const redoUndo = { k: "tiles", items: [A("Undo", Undo2, () => step(true), { off: !hist.u }), A("Redo", Redo2, () => step(false), { off: !hist.r })] } as MenuSection;
    const lockedAll = items.filter((i) => i.lk).length;
    const unlockAll = lockedAll ? [A(lockedAll === 1 ? "Unlock the locked item" : `Unlock all ${lockedAll} locked`, LockOpen, () => commit(lockItems(strokes.current, strokes.current.flatMap((it, i) => (it.lk ? [i] : [])), false)))] : [];
    const held = c.locked;
    if (held) {
      return { title: "Locked", main: [
        { k: "title", text: "Locked in place" },
        { k: "rows", items: [A("Unlock this", LockOpen, () => { const i = indexOfItem(strokes.current, held); if (i >= 0) commit(lockItems(strokes.current, [i], false)); }), ...unlockAll.slice(lockedAll > 1 ? 0 : 1), A("Copy", Copy, () => { holdItems([held]); toast("Copied"); })] },
      ] };
    }
    if (picked.length) {
      const grp = isOneGroup(items, ix), one = picked.length === 1 ? picked[0] : null, units = unitsOf(items, ix).length;
      const edit = one && (one.t === "text" || one.t === "note" || one.t === "math" || one.t === "shape" || one.t === "frame") ? one : null;
      const sizeable = picked.some((i) => hasWidth(i) || hasText(i));
      const running = useApp.getState().streamingByChat, writing = picked.flatMap((i) => (i.t === "chat" && running[i.chat] ? [i.chat] : []));
      const main: MenuSection[] = [
        { k: "tiles", items: [A("Copy", Copy, () => { copySelection(false); toast("Copied"); }), A("Cut", Scissors, () => copySelection(true)), A("Duplicate", Copy, duplicateSel), A("Delete", Trash2, deleteSelection, { danger: true })] },
        { k: "tiles", items: [ // in the original's order (To front, To back, Turn, Flip, Group, Lock), then ours
          A("To front", BringToFront, () => arrangeSel("front")), A("To back", SendToBack, () => arrangeSel("back")),
          A("Turn 90°", RotateCw, () => applyAll((all, k) => turnItems(all, k)), { hint: "Shift+R" }),
          A("Flip ↔", FlipHorizontal2, () => flipSel("x")), A("Flip ↕", FlipVertical2, () => flipSel("y")),
          A(grp ? "Ungroup" : "Group", grp ? Ungroup : Group, groupSel, { off: !grp && picked.length < 2 }), A("Lock", Lock, () => commit(lockItems(items, ix, true))),
          A("Smaller", ZoomOut, () => scaleSel(0.8)), A("Bigger", ZoomIn, () => scaleSel(1.25)),
        ] },
      ];
      if (picked.some(hasInk)) main.push({ k: "swatches", label: "Colour", colours: darkUi ? COLOURS_DARK : COLOURS, value: sharedInk(items, ix), pick: (v) => applyAll((all, k) => recolour(all, k, v)) });
      if (picked.some((i) => i.t === "note")) main.push({ k: "swatches", label: "Paper", colours: NOTE_COLOURS, value: sharedInk(items, ix, true), pick: (v) => applyAll((all, k) => recolour(all, k, v, true)) });
      if (sizeable) main.push({ k: "sizes", label: "Size", pick: (i) => applyAll((all, k) => sizeTo(all, k, i)), thinner: () => applyAll((all, k) => thicken(all, k, 0.8)), thicker: () => applyAll((all, k) => thicken(all, k, 1.25)) });
      main.push(
        { k: "rows", items: [ // the original's first rows, in its order, then ours
          ...(writing.length ? [A(writing.length > 1 ? `Stop ${writing.length} chats` : "Stop the chat", CircleStop, () => writing.forEach((id) => void useApp.getState().stopChat(id).catch(reportError("Couldn't stop the chat"))))] : []),
          A("Paste here", ClipboardPaste, () => void pasteHere([c.bx, c.by])),
          A("Copy style", Pencil, () => { looks.held = lookOf(picked[0]); toast("Style copied"); }),
          A("Paste style", Pencil, () => applyAll((all, k) => paintLook(all, k, looks.held!)), { off: !looks.held }),
          { label: "Repeat…", Icon: Copy, sub: "repeat" } as MenuItem,
          ...(one ? [{ label: one.ln ? "Link: change…" : "Link to…", Icon: Link2, sub: "link" } as MenuItem] : []),
          ...(one && latexOf(one) ? [A("Copy as LaTeX", Sigma, () => { void navigator.clipboard.writeText(latexOf(one)!).then(() => toast("Copied as LaTeX"), () => setNote("Could not reach the clipboard")); }),
            A("Typeset beside it", Sigma, () => { const b = bounds(one); commit([...strokes.current, { t: "text", x: b[2] + 30, y: b[1], s: `$$${latexOf(one)!.replace(/\n/g, " ")}$$`, c: "ink", size: one.t === "text" ? one.size : 18 }]); sel.current = [strokes.current.length - 1]; setSelN(1); redraw(); })] : []),
          ...(one?.t === "notebook" ? cards.current?.noteOn(one)?.rows() ?? [] : []),
          ...(one && one.at !== undefined && sound.ms !== null ? [A("Play from here", Play, () => playSound(Math.max(0, one.at! - 2000)))] : []), // as the original's: the sound from a little before this was written
          ...(one?.t === "text" ? [A(one.calc ? "Stop calculating" : "Calculate each line", Calculator, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "text" ? { ...it, calc: !it.calc } : it))))] : []),
          ...(one?.t === "chat" && one.chat ? [A("Open the chat", MessageSquare, () => openChat(one.chat))] : []),
          ...(one && ix.length === 1 && intoCard(items, ix[0]) ? [intoCard(items, ix[0])!.connected
            ? A("Disconnect", Link2Off, () => connectSel(false), { hint: "Just a line" })
            : A("Connect", Link2, () => connectSel(true), { hint: "Hand it to the chat" })] : []),
          ...(picked.some(askable) ? [A("Ask a new chat about this", MessageSquarePlus, askAbout)] : []),
          ...(one?.t === "goal" && one.goal ? [A("Open the goal", Flag, () => openGoals(one.goal))] : []),
          ...(one?.t === "frame" && one.fill ? [A("Stop filling this frame", LayoutGrid, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "frame" ? (({ fill: _f, had: _h, ...rest }) => rest)(it) : it))), { hint: "Its cards stay" })] : []),
          ...(edit ? [A(edit.t === "shape" ? "Edit the label" : edit.t === "frame" ? "Name the frame" : "Edit the text", Pencil, () => startEdit(ix[0]))] : []),
          ...(units >= 2 ? [{ label: "Align and space…", Icon: AlignStartVertical, sub: "align" } as MenuItem] : []),
          ...(picked.length === 2 && picked.every(bindable) ? [A("Join with an arrow", ArrowUpRight, joinSel, { hint: "C" })] : []),
          A("Frame the selection", Frame, frameSel),
          ...(picked.some((i) => i.t === "shape" && i.k === "poly") ? [{ label: "Sides…", Icon: Square, sub: "sides" } as MenuItem] : []),
          ...(picked.some((i) => i.t === "shape" && (i.k === "line" || i.k === "arrow")) ? [{ label: "Line ends…", Icon: ArrowUpRight, sub: "ends" } as MenuItem] : []),
          ...(picked.some((i) => i.t === "shape" && i.k !== "line" && i.k !== "arrow") ? [A(picked.some((i) => i.t === "shape" && i.hatch) ? "Remove hatching" : "Hatch", Square, () => applyAll((all, k) => { const on = !picked.some((i) => i.t === "shape" && i.hatch); return all.map((it, i) => (k.includes(i) && it.t === "shape" && it.k !== "line" && it.k !== "arrow" ? { ...it, hatch: on || undefined } : it)); }))] : []),
          ...(one?.t === "image" && mayAsk(one.src) ? [
            A(`Show the picture from ${webSite(one.src) ?? "a guest"}`, ImageDown, () => showOnce(one.src)),
            ...(pictureRules().mode === "ask" && webSite(one.src) ? [A("Always show from this site", ImageDown, () => void useApp.getState().setAppSettings((now) => ({ webPictureSites: [...new Set([...now.webPictureSites, webSite(one.src)!])] })))] : []),
          ] : []),
          ...(one?.t === "image" ? [A("Crop by dragging the edges", Frame, () => setCropOn(true))] : []),
          ...(picked.some((i) => i.t === "image") ? [{ label: "Crop…", Icon: Frame, sub: "crop" } as MenuItem] : []),
          ...(one?.t === "frame" ? [{ label: "Paper size…", Icon: Frame, sub: "paper" } as MenuItem, { label: "Ruling…", Icon: Frame, sub: "rule" } as MenuItem] : []),
          ...(one?.ln ? [A("Follow the link", Link2, () => followLink(one.ln!)), A("Remove the link", Link2Off, () => applyAll((all, k) => all.map((it, i) => { if (!k.includes(i)) return it; const { ln: _l, ...rest } = it; return rest as BoardItem; })))] : []),
          A("Copy as a picture", ImageDown, () => void copyPicture()),
          A("Save as PNG…", ImageDown, () => void savePicture("png")),
          A("Save as PDF…", ImageDown, () => void savePicture("pdf")),
          A("Send to chat", MessageSquarePlus, () => void sendToChat()),
          ...(joined?.ended ? [A("Make an editable copy", Copy, () => void makeEditableCopy(boardId).then((b) => setNote(`Made "${b.title}", in a tab beside this one`), (e) => setNote(plainError(e))))] : []),
          ...(phoneStandalone() ? [] : [...(joined ? [] : [A("Share board…", Users, () => useApp.getState().openShare(`board:${boardId}`))]), A("Join a shared board…", Users, () => useApp.getState().openShare(JOIN))]),
        ] },
        redoUndo,
      );
      const al = (how: Align, label: string, Icon: MenuItem["Icon"], off = false) => A(label, Icon, () => applyAll((all, k) => alignItems(all, k, how)), { off });
      /** n copies a box's width (or height) apart along a direction, or a ring. */
      const rep = (n: number, st: { dx: number; dy: number } | { ringOf: number }) => {
        const bx = unionBox(picked)!, gap = 24;
        const step = "ringOf" in st ? st : { dx: st.dx * (bx[2] - bx[0] + gap), dy: st.dy * (bx[3] - bx[1] + gap) };
        const first = strokes.current.length;
        commit(repeatItems(strokes.current, ix, n, step, cloneItems));
        sel.current = strokes.current.map((_, i) => i).slice(first);
        setSelN(sel.current.length);
        redraw();
      };
      const boards = useApp.getState().boards.filter((b) => b.id !== boardId).slice(0, 14);
      const PAPERS_SIZE: [string, number, number][] = [["A4", 794, 1123], ["A3", 1123, 1587], ["A5", 559, 794], ["Letter", 816, 1056], ["Slide 16:9", 1280, 720], ["Slide 4:3", 1024, 768], ["Square", 800, 800]];
      const sized = (w: number, h: number) => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "frame" ? { ...it, w, h } : it)));
      return { title: "Selection", main, subs: {
        crop: [
          { k: "title", text: "Trim the picture by a tenth" },
          { k: "rows", items: [A("From the left", Frame, () => applyAll((all, k) => cropImages(all, k, 0, 0.1))), A("From the top", Frame, () => applyAll((all, k) => cropImages(all, k, 1, 0.1))), A("From the right", Frame, () => applyAll((all, k) => cropImages(all, k, 2, 0.1))), A("From the bottom", Frame, () => applyAll((all, k) => cropImages(all, k, 3, 0.1))), A("Show the whole picture", Frame, () => applyAll((all, k) => uncrop(all, k)), { off: !picked.some((i) => i.t === "image" && i.cr) })] },
        ],
        sides: [
          { k: "title", text: "Sides of the polygon" },
          { k: "rows", items: [3, 4, 5, 6, 7, 8, 10, 12].map((n) => A(`${n} sides`, Hexagon, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "shape" && it.k === "poly" ? { ...it, n } : it))))) },
        ],
        ends: [
          { k: "title", text: "Heads on a line" },
          { k: "rows", items: ([["No heads", "none", "none"], ["Open arrow at the end", "none", "open"], ["Filled arrow at the end", "none", "closed"], ["Arrows at both ends", "open", "open"], ["Filled at both ends", "closed", "closed"], ["Dot at the end", "none", "dot"], ["Dots at both ends", "dot", "dot"]] as const).map(([n, hs, he]) => A(n, ArrowUpRight, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "shape" && (it.k === "line" || it.k === "arrow") ? { ...it, hs, he } : it))))) },
        ],
        repeat: [
          { k: "title", text: "Repeat the selection" },
          { k: "rows", items: [3, 5].flatMap((n) => [
            A(`${n} more to the right`, Copy, () => rep(n, { dx: 1, dy: 0 })), A(`${n} more down`, Copy, () => rep(n, { dx: 0, dy: 1 })),
          ]).concat([A("In a ring of 6", Copy, () => rep(0, { ringOf: 6 })), A("In a ring of 12", Copy, () => rep(0, { ringOf: 12 }))]) },
        ],
        rule: [
          { k: "title", text: "Ruling on the sheet" },
          { k: "rows", items: [["Plain", undefined], ["Lined", "lined"], ["Grid", "grid"], ["Dots", "dots"]].map(([n, r]) => A(n as string, Frame, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) && it.t === "frame" ? (() => { const { rule: _r, ...rest } = it; return (r ? { ...rest, rule: r } : rest) as BoardItem; })() : it))), { on: (one as { rule?: string } | null)?.rule === r })) },
        ],
        paper: [
          { k: "title", text: "A frame's paper size (portrait)" },
          { k: "rows", items: [...PAPERS_SIZE.map(([n, w, h]) => A(n, Frame, () => sized(w, h), { hint: `${w}×${h}` })), A("Turn sideways", Frame, () => { const f = one as { w: number; h: number }; sized(f.h, f.w); })] },
        ],
        link: [
          ...(framesOf(strokes.current).filter((f) => f !== one).length || pagesRef.current.length > 1 ? [
            { k: "title", text: "A page on this board" } as MenuSection,
            { k: "rows", items: [
              ...pagesRef.current.flatMap((pg, i) => (i === cur.current ? [] : [A(pageName(pg, i), FileText, () => applyAll((all, k) => all.map((it, j) => (k.includes(j) ? { ...it, ln: `@${pg.id}` } : it))), { on: one?.ln === `@${pg.id}` })])),
              ...framesOf(strokes.current).filter((f) => f !== one).map((f, n) => A(f.s || `Frame ${n + 1}`, Frame, () => {
                const [withId, id] = ensureId(strokes.current, strokes.current.indexOf(f));
                strokes.current = withId;
                applyAll((all, k) => all.map((it, j) => (k.includes(j) ? { ...it, ln: `#${id}` } : it)));
              }, { on: !!one?.ln && one.ln === `#${(f as { id?: string }).id}` })),
            ] } as MenuSection,
          ] : []),
          { k: "title", text: "Another board" },
          { k: "rows", items: boards.length ? boards.map((b) => A(b.title || "Untitled", Link2, () => applyAll((all, k) => all.map((it, i) => (k.includes(i) ? { ...it, ln: b.id } : it))), { on: one?.ln === b.id })) : [A("No other boards yet", Link2, () => undefined, { off: true })] },
        ],
        align: [
        { k: "tiles", items: [al("left", "Left", AlignStartHorizontal), al("hcentre", "Centre", AlignCenterHorizontal), al("right", "Right", AlignEndHorizontal), al("hspace", "Space across", AlignHorizontalSpaceAround, units < 3)] },
        { k: "tiles", items: [al("top", "Top", AlignStartVertical), al("vcentre", "Middle", AlignCenterVertical), al("bottom", "Bottom", AlignEndVertical), al("vspace", "Space down", AlignVerticalSpaceAround, units < 3)] },
      ] } };
    }
    const t = tool === "highlighter" ? "highlighter" : "pen", sz = Math.max(0, SIZES.indexOf(size));
    const tl = (label: string, to: Tool, Icon: MenuItem["Icon"]): MenuItem => A(label, Icon, () => setTool(to), { on: tool === to });
    const fr = framesOf(strokes.current).slice(0, 16);
    const toFrame = (f: (typeof fr)[number]) => { const cv = canvasRef.current; if (cv) go(land(fitClear([f], cv.clientWidth, cv.clientHeight, clear.current(), 24, 4), f)); };
    const tools: MenuSection[] = [
      { k: "tiles", items: [tl("Pen", "pen", Pen), tl("Highlight", "highlighter", Highlighter), tl("Eraser", "eraser", Eraser), tl("Select", "select", MousePointer2)] },
      { k: "tiles", items: [tl("Laser", "laser", Crosshair), tl("Lasso", "lasso", Lasso), tl("Text", "text", Type), tl("Note", "note", StickyNote)] },
    ];
    if (c.held) { // one movement: what a hand reaches for while drawing, and the rest a step further
      const full = buildMenu({ ...c, held: false });
      // A ring round the pointer: the eight tools, Paste here and Add here a short slide away, colours over them, sizes under, and the rest (pen setups, …) in its middle.
      return { title: "Board", ring: true, subs: { ...full.subs, more: [full.main[0]!, ...full.main.filter((s) => s.k !== "tiles" && !(s.k === "title" && s.text === "Tool"))] }, main: [
        ...tools,
        { k: "tiles", items: [A("Paste here", ClipboardPaste, () => void pasteHere([c.bx, c.by])), { label: "Add here", Icon: Plus, sub: "add" }] }, // Paste was praised where it was: kept a slide away
        { k: "swatches", label: "Colour", colours: darkUi ? COLOURS_DARK : COLOURS, value: colour, pick: (v) => { pickColour(v); if (tool !== "pen" && tool !== "highlighter") setTool("pen"); } },
        { k: "sizes", label: "Size", of: SIZES.length, value: sz, pick: (i) => { setSize(SIZES[i]); if (tool !== "pen" && tool !== "highlighter") setTool("pen"); } },
        { k: "rows", items: [{ label: "More…", Icon: Ellipsis, sub: "more" }] },
      ] };
    }
    const add = addSections(addList(), (key, row) => addThing(key, row, [c.bx, c.by], "corner"));
    return { title: "Board", subs: { frames: [{ k: "title", text: "Go to a frame" }, { k: "rows", items: fr.map((f, n) => A(f.s || `Frame ${n + 1}`, Frame, () => toFrame(f), { hint: `${Math.round(f.w)}×${Math.round(f.h)}`, pic: () => frameThumb(f) })) }],
      ...add.subs, add: add.main,
      measure: [{ k: "rows", items: [
        A("Calculator", Calculator, () => { if (calc === null) toggleCalc(); }, { hint: "Ctrl+Shift+K" }),
        A("Measure from here", Ruler, () => { setTool("measure"); setNote("Drag from here to where to measure"); }),
        A("Set drawing scale…", Ruler, () => { setTool("measure"); setNote("Measure a length you know, then type its real length under Calibrate"); }),
      ] }],
      board: [{ k: "rows", items: [
        A("Search the board", Search, openFind, { hint: "Ctrl+F" }), A("Export…", ImageDown, () => setExportOn(true)), A("Save the board as PDF…", ImageDown, () => void saveBoardPdf()), A("Present", Presentation, () => startPresent(), { hint: "F5" }),
        A(shown.clear ? "Show the panels" : "Hide all panels", shown.clear ? PanelsTopLeft : Expand, () => setApp({ boardClear: !shown.clear }), { hint: `${MOD_KEY}\\` }),
        A("Board history…", History, () => setPanel("history"), { hint: "Ctrl+Shift+H" }), A("Board info…", Info, () => setPanel("info")),
        A("Record a meeting (notebook)", Mic, () => openNotebook()), A("Share as a pack…", Package, () => openPacks({ share: { boardIds: [boardId] } })), A(nib === "chisel" ? "Chisel nib (on)" : "Chisel nib", Pencil, () => setNib(nib === "chisel" ? "round" : "chisel"), { on: nib === "chisel" }),
      ] }] }, main: [
      { k: "tiles", items: [A("Paste here", ClipboardPaste, () => void pasteHere([c.bx, c.by])), A("Select all", BoxSelect, () => { sel.current = strokes.current.flatMap((it, i) => (it.lk ? [] : [i])); setSelN(sel.current.length); setTool("select"); redraw(); }, { off: !strokes.current.length }), A("Fit view", Maximize2, fitNow), A("Frame here", Frame, () => { const f: BoardItem = { t: "frame", x: c.bx - 200, y: c.by - 140, w: 400, h: 280 }; commit([f, ...strokes.current]); sel.current = [0]; setSelN(1); setTool("select"); redraw(); })] },
      ...(toolsOn ? [] : [{ k: "title", text: "Tool" } as MenuSection, ...tools]), // the toolbar has them, while it is shown
      { k: "rows", items: [
        { label: "Add here…", Icon: Plus, sub: "add" }, ...(framesOf(strokes.current).length ? [{ label: "Frames on this page…", Icon: Frame, sub: "frames" } as MenuItem] : []),
        { label: "Measure…", Icon: Ruler, sub: "measure" }, { label: "Board…", Icon: Info, sub: "board" }, ...unlockAll,
      ] },
      { k: "title", text: "Pen setups" },
      { k: "rows", items: [
        ...pens.map((q, n) => A(q.name, Bookmark, () => usePen(q), { on: isPen(q, t, colour, sz) && tool === q.tool, hint: n < 8 ? `Alt+${n + 1}` : undefined })),
        A("Keep this pen as a setup", BookmarkPlus, keepPen),
      ] },
      ...(topOn ? [] : [redoUndo]),
    ] };
  };
  /** Notebook `id`'s card with its top-left at (x, y). */
  const putNote = (id: string, x: number, y: number) => {
    commit([...strokes.current, { t: "notebook", notebook: id, x: Math.round(x), y: Math.round(y), w: FRESH[0], h: FRESH[1] }]);
    sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); redraw();
  };
  const newNote = (x: number, y: number) => api.createNotebook({ boardId, new: true, card: false }).then((n) => {
    putNote(n.id, x, y);
    if (boardPhone()) { sel.current = []; setSelN(0); redraw(); setNoteSheet(n.id); } // too small to record from there: it fills the screen, as when it is tapped
    else seeNew({ x, y, w: FRESH[0], h: FRESH[1] });
  }, (e) => setNote(plainError(e)));
  /** The board's notebook button: a new recording's card in the middle, or the one here nothing was recorded in yet. */
  const openNotebook = () => {
    setMoreOpen(false);
    const cv = canvasRef.current, empty = strokes.current.find((it): it is BoardNotebook => it.t === "notebook" && notes.some((n) => n.id === it.notebook && isEmptyNotebook(n) && n.status === "new"));
    if (empty) { toNote(empty.notebook); return; }
    if (cv) addThing("new-notebook", undefined, board({ x: cv.clientWidth / 2, y: cv.clientHeight / 2 }), "middle");
  };
  /** The chosen items scaled about their middle. */
  const scaleSel = (k: number) => applyAll((all, ix) => scaleBy(all, ix, k));
  /** The whole list changed by `f` (given the chosen indices); the same items stay chosen. */
  const applyAll = (f: (items: BoardItem[], ix: number[]) => BoardItem[]) => { const keep = sel.current; commit(f(strokes.current, keep)); sel.current = keep; setSelN(keep.length); redraw(); };

  /** Presenting: the pointer is a laser, or draws ink that fades; a swipe of a finger or pen turns the page. */
  const presentPointer = (e: ReactPointerEvent<HTMLCanvasElement>, kind: "down" | "move" | "up") => {
    const p = at(e);
    if (kind === "down") {
      e.currentTarget.setPointerCapture(e.pointerId);
      swipe.current = p;
      if (presentTool.current === "ink") trail.current.push({ pts: [[p.x, p.y]], end: 0 });
    } else if (kind === "move") {
      const t = trail.current[trail.current.length - 1];
      if (swipe.current && presentTool.current === "ink" && t && !t.end) t.pts.push([p.x, p.y]);
    } else {
      const s = swipe.current;
      swipe.current = null;
      const t = trail.current[trail.current.length - 1];
      if (t && !t.end) t.end = performance.now();
      if (s && presentTool.current === "laser" && e.pointerType !== "mouse" && Math.abs(p.x - s.x) > 60 && Math.abs(p.y - s.y) < Math.abs(p.x - s.x) / 2) presentStep(p.x < s.x ? 1 : -1);
    }
    laser.current = kind === "up" && e.pointerType !== "mouse" ? null : p;
    if (presentTool.current === "laser" && kind !== "up" && swipe.current) laserTrail.current.push([...toBoard(view.current, p.x, p.y), performance.now()]);
    redraw();
  };

  /** Two fingers tapped together undo, three redo (the original's way): all down within 160 ms, up within 320, none moved. A pinch that began the same way is put back. */
  const tapDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.pointerType !== "touch") { if (taps.current) taps.current.dead = true; return; }
    if (prefs.current.boardTapUndo === false) return;
    const t = performance.now(), s = (taps.current ??= { t0: t, fingers: new Map<number, Pt>(), live: 0, most: 0, moved: false, dead: false, view: { ...view.current } } as NonNullable<typeof taps.current>);
    if (t - s.t0 > 160) s.dead = true;
    s.fingers.set(e.pointerId, at(e));
    s.most = Math.max(s.most, ++s.live);
    if (s.live === 2 && !s.dead) { // two fingers held still keep undoing, faster and faster, as the original
      let gap = 280;
      const again = () => {
        if (taps.current !== s || s.moved || s.dead || s.live !== 2) return;
        s.held = true; view.current = s.view;
        if (!undo.current.length) { setNote("Nothing to undo"); redraw(); return; }
        step(true); setNote("Undo");
        s.timer = window.setTimeout(again, gap); gap = Math.max(90, gap * 0.82);
      };
      s.timer = window.setTimeout(again, 550);
    }
  };
  const tapMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const s = taps.current, f = s?.fingers.get(e.pointerId);
    if (s && f && Math.hypot(at(e).x - f.x, at(e).y - f.y) > 14) s.moved = true;
  };
  const tapUp = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const s = taps.current;
    if (!s || !s.fingers.delete(e.pointerId)) return;
    if (e.type === "pointercancel") s.dead = true;
    if (--s.live > 0) return;
    taps.current = null;
    window.clearTimeout(s.timer);
    if (s.held) { window.setTimeout(() => setNote((n) => (n === "Undo" || n === "Nothing to undo" ? null : n)), 900); return; }
    if (s.dead || s.moved || performance.now() - s.t0 > 320 || (s.most !== 2 && s.most !== 3)) return;
    view.current = s.view;
    const back = s.most === 2;
    if (back ? undo.current.length : redo.current.length) { step(back); setNote(back ? "Undo" : "Redo"); window.setTimeout(() => setNote((n) => (n === "Undo" || n === "Redo" ? null : n)), 900); }
    else { setNote(back ? "Nothing to undo" : "Nothing to redo"); redraw(); }
  };

  const panWay = useRef<[number, number, number][]>([]), coast = useRef<[number, number, number]>([0, 0, 0]); // a finger's last places while it pans; the speed it was let go at, and when
  const panned = (x: number, y: number, t: number) => keepTrail(panWay.current, x, y, t);
  const panSpeed = (t: number) => letGoSpeed(panWay.current, t);

  /** Whether one finger moves the board now: the setting, live; on "auto" once a pen has been used here, or the board was set to. */
  const fingerPans = () => { const t = prefs.current.boardTouch; return looking.current || readOnly.current || t === "pan" || (t !== "draw" && (metaRef.current.touch === "pan" || penSeen())); };
  const isPalm = (e: { width: number; height: number }) => Math.max(e.width, e.height) > 120; // css px: a palm is 30 mm and more; a pressed fingertip or thumb on a Surface at 150% is 70 to 100 px
  /** Whether this press or move is the hand resting; a pen's says a pen is here. */
  const resting = (e: ReactPointerEvent) => {
    if (e.pointerType !== "pen") return e.pointerType === "touch" && (performance.now() - (fingerPans() ? penOnAt : penAt).current < 1000 || isPalm(e));
    penAt.current = performance.now();
    if (e.buttons) { penOnAt.current = penAt.current; penSeen(true); }
    return false;
  };
  /** The fingers down have moved the board: a hand panning or zooming, not one resting. */
  const handMoved = () => { const g = gesture.current, v = view.current, f = touchFrom.current; return (g === "pan" || g === "pinch") && (Math.hypot(v.x - f.x, v.y - f.y) > 6 || Math.abs(Math.log(v.z / f.z)) > 0.02); };
  const touchFrom = useRef<View>({ x: 0, y: 0, z: 1 }); // the view before the fingers now down moved it
  const pickedFrom = useRef<{ sel: number[]; on: BoardItem[] }>({ sel: [], on: [] }); // and what was chosen, on which items: a pinch that begins on a card or a note doesn't pick it
  /** A pen has come, or a contact has spread: the touches down are the hand that holds it. What they had begun is undone. */
  const palmDown = (hover = false) => {
    if (hover && (gesture.current === "pan" || gesture.current === "pinch")) { clearHoldMenu(); return; } // pen in hand, a finger pans: a resting palm is taken when the pen touches down
    const ids = [...pointers.current.keys()].filter((id) => touchIds.current.has(id));
    if (!ids.length) return;
    for (const id of ids) { pointers.current.delete(id); touchIds.current.delete(id); palms.current.add(id); }
    clearHoldMenu(); stopHold();
    if (taps.current) { window.clearTimeout(taps.current.timer); taps.current = null; }
    oneTap.current = null;
    const g = gesture.current, v = view.current, f = touchFrom.current;
    if (g === "erase" || g === "move" || g === "resize" || g === "crop") strokes.current = eraseBase.current;
    if ((g === "pan" || g === "pinch") && Math.hypot(v.x - f.x, v.y - f.y) < 80) view.current = f; // a hand settling; a real pan before the pen came stays
    draft.current = snap.current = shapeDraft.current = null;
    marquee.current = null;
    guides.current = []; gaps.current = [];
    gesture.current = null;
    setGrabbing(false);
    redraw();
  };

  /** The line under the pen goes on the board as it is. Not for the few points a finger leaves before a pinch or a swipe of the system's: true when there was enough of it to be a line. */
  const keepLine = (): boolean => {
    const s = draft.current, way = penWay.current, shape = snap.current;
    if (!s || gesture.current !== "draw") return false;
    let long = 0;
    for (let i = 3; i + 2 < s.p.length; i += 3) long += Math.hypot(s.p[i] - s.p[i - 3], s.p[i + 1] - s.p[i - 2]);
    draft.current = snap.current = null;
    if (way.length < 2 || (ptrKind.current === "touch" && (performance.now() - drawnFrom.current < 300 || long * view.current.z < 24))) return false;
    if (!shape) s.p = settle(s.p, s.e ? undefined : raw.current.slice(-3), relaxPx(prefs.current.boardSmoothing ?? 0.5) / view.current.z);
    if (s.at !== undefined && recAt.current !== null) s.d = Math.max(1, Math.round(performance.now() - recAt.current) - s.at);
    commit([...strokes.current, shape ?? s]);
    return true;
  };
  const drawnFrom = useRef(0); // when the line under the pen was begun
  /** The pointer is gone and its lift never came (the window lost it: another app came forward, a dialog opened). What it was doing ends where it was. */
  const letGo = () => {
    const g = gesture.current;
    if (!pointers.current.size && !g) return;
    clearHoldMenu(); stopHold();
    if (g === "draw") keepLine();
    else if (g === "erase") rubEnd();
    else if (g === "shape" && shapeDraft.current && !TWO_STEP.includes(tool)) {
      const s = shapeDraft.current, [x0, y0, x1, y1] = bounds(s);
      if (Math.hypot(x1 - x0, y1 - y0) * view.current.z > 8) commit(s.t === "frame" ? [s, ...strokes.current] : [...strokes.current, s]);
    }
    else if ((g === "move" || g === "resize" || g === "crop") && drag.current) { const after = inHand(), keep = sel.current; strokes.current = drag.current.dupBase ?? eraseBase.current; if (drag.current.moved || g === "crop") { commit(after); sel.current = keep; setSelN(keep.length); } }
    draft.current = snap.current = null;
    if (!anglePend.current && !arcPend.current && !polyPend.current) shapeDraft.current = null;
    marquee.current = null;
    rightAt.current = null;
    guides.current = []; gaps.current = [];
    pointers.current.clear(); touchIds.current.clear(); palms.current.clear();
    gesture.current = null;
    setGrabbing(false);
    redraw();
  };
  const letGoRef = useRef(letGo);
  letGoRef.current = letGo;
  /** Before another page, presenting, the playback or the tab's end takes the board: whatever is half done is done here, on the page it was begun on. */
  const wrapUp = () => {
    endTrial();
    letGo();
    finishEdit(editNow.current);
    if (polyPend.current) finishPoly();
    anglePend.current = arcPend.current = shapeDraft.current = null;
    setMeasured(null);
    if (replay.current !== null) { // another page while it plays: the playback ends, and the view from before it is back
      sound.finish();
      if (preReplay.current) view.current = preReplay.current;
      preReplay.current = replayPg.current = null;
    }
  };
  const wrapUpRef = useRef(wrapUp);
  wrapUpRef.current = wrapUp;

  const onDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.pointerType !== "touch" && pointers.current.has(e.pointerId) && (e.buttons & (e.buttons - 1)) === 0) letGo(); // pressed again with no lift between
    if (slide.current) return; // another finger while one slides on the menu
    endTrial();
    setCtx(null);
    if (cards.current?.exit()) backTo.current = null; // a press on the board gives the keys back from the chat in a card
    if (starter) setStarter(null);
    view.current = view.current; // a press catches a board still gliding
    panWay.current = [];
    if (e.button === 3 || e.button === 4) { e.preventDefault(); step(e.button === 3); return; } // a mouse's side buttons step back and forward through the history
    if (e.pointerType === "pen") palmDown();
    if (resting(e)) { palms.current.add(e.pointerId); return; } // the original's palm rule: a touch within 1 s of the pen, or a wide one, is the hand resting
    if (e.pointerType === "touch") { if (!pointers.current.size) { touchFrom.current = view.current; pickedFrom.current = { sel: sel.current, on: strokes.current }; } touchIds.current.add(e.pointerId); if (touchIds.current.size > 12) touchIds.current = new Set([e.pointerId]); }
    tapDown(e);
    oneTap.current = pointers.current.size === 0 && e.button === 0 ? { id: e.pointerId, kind: e.pointerType, ...at(e), t0: performance.now(), t1: 0, moved: false } : null;
    if (presenting.current) { presentPointer(e, "down"); return; }
    if (replay.current !== null) return; // the drawing is being replayed: look, do not touch
    if (readOnly.current && e.button === 0 && e.pointerType !== "touch" && tool !== "pan" && !spaceRef.current) { setNote(ENDED); return; } // pan and zoom still work
    if (e.button === 0) { // a link's badge takes the tap before the tool does
      const p = at(e), it = linkedOf(strokes.current).find((it) => { const q = badgeAt(it, view.current); return q && Math.hypot(p.x - q[0], p.y - q[1]) <= BADGE_R + 5; });
      if (it?.ln) { followLink(it.ln); return; }
    }
    const zb = stripBox.current;
    if (zb && e.button === 0) { // the zoom pad box's tab drags the box
      const p = at(e), v = view.current, ax = zb.x * v.z + v.x, ay = zb.y * v.z + v.y;
      if (p.x >= ax - 28 && p.x <= ax + 4 && p.y >= ay - 28 && p.y <= ay + 4) { stripDrag.current = { id: e.pointerId, x: p.x, y: p.y, bx: zb.x, by: zb.y }; e.currentTarget.setPointerCapture(e.pointerId); return; }
    }
    const st = stencil.current;
    if (st && e.button === 0) { // the stencil: its knob turns it, its body moves it, the pen draws along its edges
      const p = at(e), h = stencilHit(st, view.current, p.x, p.y);
      stencilSnap.current = null;
      if (h?.what === "edge" && e.pointerType !== "touch" && (tool === "pen" || tool === "highlighter")) stencilSnap.current = { h, off: ((tool === "highlighter" ? HIGHLIGHT[Math.max(0, SIZES.indexOf(size))]! : size) * view.current.z) / 2 + 1 };
      else if (h) {
        const c = [st.x * view.current.z + view.current.x, st.y * view.current.z + view.current.y];
        stencilDrag.current = { id: e.pointerId, turn: h.what === "knob", sx: p.x, sy: p.y, x: st.x, y: st.y, ang: st.ang, a0: Math.atan2(p.y - c[1], p.x - c[0]) };
        e.currentTarget.setPointerCapture(e.pointerId);
        return;
      }
    }
    if (dropper) { // the colour of what is drawn there (the board's own pixels, so it works in every web view)
      setDropper(false);
      const cv = e.currentTarget, p = at(e), k = cv.width / cv.clientWidth, one = document.createElement("canvas");
      one.width = one.height = 1;
      const g = one.getContext("2d", { willReadFrequently: true }); // read from a copy: reading the board's own canvas would move it off the GPU
      g?.drawImage(cv, -Math.round(p.x * k), -Math.round(p.y * k));
      const d = g?.getImageData(0, 0, 1, 1).data;
      if (d && d[3] > 0) onColour("#" + [d[0], d[1], d[2]].map((v) => v.toString(16).padStart(2, "0")).join(""), true);
      return;
    }
    if (arcStep > 0 && e.button === 0 && sel.current.length === 1) { // drawing an arc on the selected graph: each tap sets a point (pen, finger or mouse)
      const g = strokes.current[sel.current[0]!];
      if (g?.t === "graph" && g.dim !== 3) {
        const [bx, by] = board(at(e)), P = GRAPH_PAD, [px, py, pw, ph] = [g.x + P.l, g.y + P.t, Math.max(10, g.w - P.l - P.r), Math.max(10, g.h - P.t - P.b)], { y0, y1 } = sampleGraph(g);
        if (bx < px || bx > px + pw || by < py || by > py + ph) { setNote("Tap inside the graph"); return; }
        arcPts.current = [...arcPts.current, [g.x0 + ((bx - px) / pw) * (g.x1 - g.x0), y1 - ((by - py) / ph) * (y1 - y0)]];
        if (arcPts.current.length < 3) { setArcStep(arcPts.current.length); setNote(arcPts.current.length === 1 ? "Tap a point the arc passes through" : "Tap where the arc ends"); return; }
        const fn = arcThrough3(...(arcPts.current as [[number, number], [number, number], [number, number]]));
        arcPts.current = []; setArcStep(0);
        if (!fn) { setNote("Those three points are in a line: an arc needs a bend"); return; }
        if (g.fns.length >= 6) { setNote("A graph holds 6 lines: remove one first"); return; }
        const keep = sel.current, next = [...strokes.current]; // the y range is pinned so the new arc does not shift the view
        next[keep[0]!] = { ...g, fns: [...g.fns, fn], y0, y1 }; commit(next); sel.current = keep; setSelN(1); setNote(null); redraw();
        return;
      }
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    wrapRef.current?.focus({ preventScroll: true });
    pointers.current.set(e.pointerId, at(e));
    downAt.current = at(e);
    ptrKind.current = e.pointerType;
    if (e.pointerType === "touch" && pointers.current.size >= 2) {
      clearHoldMenu();
      keepLine(); // a second finger: the dot the first one left was the start of a pinch; a line it had drawn stays
      draft.current = snap.current = null;
      marquee.current = null;
      stopHold();
      if (gesture.current === "erase" || gesture.current === "move" || gesture.current === "resize" || gesture.current === "crop") strokes.current = eraseBase.current;
      if (gesture.current !== "pinch") { if (pickedFrom.current.on === strokes.current) sel.current = pickedFrom.current.sel; /* else an agent changed the board in between, and the numbers mean other items */ setSelN(sel.current.length); }
      gesture.current = "pinch";
      redraw();
      return;
    }
    if (pointers.current.size > 1) { clearHoldMenu(); return; }
    // The bars follow what is chosen; for a finger a moment later, for it may be the first of two, and drawing them held up a pinch's first frame.
    const chose = () => { if (e.pointerType === "touch") window.setTimeout(() => setSelN(sel.current.length), 80); else setSelN(sel.current.length); };
    const holdable = (e.pointerType === "touch" || (e.pointerType === "pen" && prefs.current.boardHoldPen !== false)) && prefs.current.boardHoldMenu !== false;
    const pans = e.pointerType === "touch" && fingerPans();
    if (holdable && e.button === 0 && !spaceRef.current && (pans || (tool !== "eraser" && tool !== "pan")) && (e.buttons & 32) === 0) armHoldMenu(e);
    const rub = isEraserEnd(e);
    if (tool === "laser" && e.button !== 1 && !spaceRef.current && !pans && !rub) { laser.current = at(e); laserTrail.current.push([...toBoard(view.current, laser.current.x, laser.current.y), performance.now()]); redraw(); return; } // a pointer to show with, nothing is drawn
    const pen = e.pointerType === "pen";
    const [bx, by] = board(at(e));
    // The right button, or a pen's barrel button, does what Settings → Boards says; the middle button pans.
    let tl: Tool = rub ? "eraser" : tool; // the eraser end rubs out with any tool in hand, as the original's
    if (e.button === 2) {
      const act = prefs.current.boardRightClick ?? "menu";
      if (act === "none") return;
      if (act === "menu") { // a click opens the menu; held still it opens under the button, to slide and let go; a drag at once draws a selection
        const p = (rightAt.current = at(e)), { pointerId, clientX, clientY, pointerType } = e;
        window.setTimeout(() => { if (rightAt.current === p && pointers.current.has(pointerId)) { rightAt.current = null; openHeld(pointerId, p, clientX, clientY, pointerType); } }, 260);
        return;
      }
      tl = act === "erase" ? "eraser" : act === "pan" ? "pan" : "select";
    }
    if (tl === "chat" && e.button === 0 && !pans && !spaceRef.current) { setStarter({ bx, by }); pointers.current.delete(e.pointerId); return; } // the Chat tool: its box opens where you tapped
    if (e.button === 0 && tl !== "select" && tl !== "lasso" && tl !== "eraser" && sel.current.length) { // as the original: with another tool in hand, a press on the selection (or its handles) moves it; elsewhere the tool draws and it lets go
      const sb = unionBox(chosen()), z = view.current.z, th = sb && turnHandleAt(sb, z / ui.current, coarseNow());
      if (sb && ((bx >= sb[0] && bx <= sb[2] && by >= sb[1] && by <= sb[3]) || cornerAt(sb, bx, by, handlePx(e.pointerType) * ui.current / z) >= 0 || (th && Math.hypot(bx - th[0], by - th[1]) <= turnPx(e.pointerType) * ui.current / z))) tl = "select";
    }
    // With one finger set to pan, a finger on the selection still takes it, as the original's: with select, on a handle or a chosen item; with another tool, anywhere the block above carried it.
    let grab = e.button === 0 && tl === "select" && tool !== "select" && tool !== "lasso";
    if (!grab && e.button === 0 && (tl === "select" || tl === "lasso") && e.pointerType === "touch" && sel.current.length) {
      const sb = unionBox(chosen()), z = view.current.z, th = sb && turnHandleAt(sb, z / ui.current, coarseNow());
      grab = !!sb && (cornerAt(sb, bx, by, handlePx("touch") * ui.current / z) >= 0 || (!!th && Math.hypot(bx - th[0], by - th[1]) <= turnPx("touch") * ui.current / z) || sel.current.includes(pickAt(bx, by)));
    }
    if (e.button === 1 || tl === "pan" || spaceRef.current || (pans && !grab)) { gesture.current = "pan"; if (e.pointerType !== "touch") setGrabbing(true); /* only the cursor: a finger has none */ } // Workings' way: a finger pans, a pen draws
    else if (tl === "select" && cropRef.current && sel.current.length === 1 && (() => {
      const [x0, y0, x1, y1] = bounds(strokes.current[sel.current[0]]), r = 16 / view.current.z, inY = by >= y0 - r && by <= y1 + r, inX = bx >= x0 - r && bx <= x1 + r;
      const side = inY && Math.abs(bx - x0) <= r ? 0 : inX && Math.abs(by - y0) <= r ? 1 : inY && Math.abs(bx - x1) <= r ? 2 : inX && Math.abs(by - y1) <= r ? 3 : -1;
      if (side < 0) return false;
      cropSide.current = side as 0 | 1 | 2 | 3; return true;
    })()) {
      eraseBase.current = strokes.current;
      gesture.current = "crop";
    } else if (tl === "select" || tl === "lasso") {
      if (e.ctrlKey || e.metaKey) { // Ctrl or Cmd with a click follows a link
        const hit = strokes.current[pickAt(bx, by)];
        if (hit?.ln) { followLink(hit.ln); return; }
      }
      eraseBase.current = strokes.current;
      let sb = unionBox(chosen());
      const only = chosen().length === 1 ? chosen()[0] : undefined, z = view.current.z, r = endPx(e.pointerType) * ui.current / z; // the original's reach for each pointer: a line's ends, the turn handle, the eight handles
      const end = only?.t === "shape" && (only.k === "line" || only.k === "arrow") ? (Math.hypot(bx - only.x1, by - only.y1) <= r ? 1 : Math.hypot(bx - only.x2, by - only.y2) <= r ? 2 : bareLine(only) && Math.hypot(bx - bendPoint(only)[0], by - bendPoint(only)[1]) <= r ? 3 : undefined) : undefined; // 3: the bend
      const th = sb && !end && !cropRef.current && !bareLine(only) ? turnHandleAt(sb, z / ui.current, coarseNow()) : null;
      const corner = byGrip.current ? 2 : th && Math.hypot(bx - th[0], by - th[1]) <= turnPx(e.pointerType) * ui.current / z ? 8 : sb && !end && !bareLine(only) ? cornerAt(sb, bx, by, handlePx(e.pointerType) * ui.current / z) : -1; // 8: the turn handle; a straight line has only its ends
      // As the original: a press on an item takes it (Shift adds or drops it) and a drag moves it at once. A picture or PDF page is written on, so it is not (below).
      let took = false;
      if (!(sb && end) && !(sb && (corner >= 0 || (bx >= sb[0] && bx <= sb[2] && by >= sb[1] && by <= sb[3])))) {
        const hi = pickAt(bx, by, true), hit = strokes.current[hi];
        if (hit && hit.t !== "image" && !hit.lk) {
          const g = withGroups(strokes.current, [hi]);
          sel.current = !e.shiftKey ? g : sel.current.includes(hi) ? sel.current.filter((i) => !g.includes(i)) : [...sel.current, ...g];
          chose();
          sb = unionBox(chosen());
          took = true;
          if (!sb) { redraw(); return; } // Shift dropped the last one
        }
      }
      if (sb && end) { // a line's end: drag it off its item, or onto another
        gesture.current = "move";
        drag.current = { box: sb, corner: -1, from: [bx, by], moved: false, end };
      } else if (sb && (took || corner >= 0 || (bx >= sb[0] && bx <= sb[2] && by >= sb[1] && by <= sb[3]))) {
        gesture.current = corner >= 0 ? "resize" : "move";
        let dupBase: BoardItem[] | undefined;
        if (corner < 0 && e.altKey) { // Alt+drag carries off a copy and leaves the original, as the original app does
          dupBase = strokes.current;
          const copies = cloneItems(chosen(), strokes.current), first = strokes.current.length;
          strokes.current = eraseBase.current = [...strokes.current, ...copies];
          sel.current = copies.map((_, k) => first + k);
        }
        const carry = corner < 0 ? [...insideFrames(strokes.current, sel.current), ...onCards(strokes.current, sel.current)] : []; // a frame takes what is inside it along, and a chat card what is drawn on it
        drag.current = { box: sb, corner, from: [bx, by], moved: false, ...(carry.length ? { carry: new Set(carry) } : {}), ...(dupBase ? { dupBase } : {}) };
        if (holdMenu.current) armHoldMenu(e, GRAB_GRACE); // on what it can drag, the menu waits 300 ms more, so a hold then a drag is a drag
      } else {
        gesture.current = "marquee";
        marquee.current = { from: [bx, by], pts: [[bx, by]], lasso: tl === "lasso", ...(e.shiftKey && sel.current.length ? { keep: sel.current } : {}) }; // Shift adds to what is chosen
        sel.current = [];
        chose();
        // A picture or PDF page is what you write on: a quick drag over it gathers the ink, and holding still 300 ms picks the page up to move (the original's PICKUP_MS).
        const i = pickAt(bx, by), page = strokes.current[i], m0 = marquee.current, p0 = at(e), ev = e;
        if (page?.t === "image" && !page.lk) {
          window.clearTimeout(liftTimer.current);
          liftTimer.current = window.setTimeout(() => {
            if (gesture.current !== "marquee" || marquee.current !== m0 || !pointers.current.has(ev.pointerId)) return;
            const q = pointers.current.get(ev.pointerId)!;
            if (Math.hypot(q.x - p0.x, q.y - p0.y) > 6) return;
            marquee.current = null;
            sel.current = withGroups(strokes.current, [i]); setSelN(sel.current.length);
            gesture.current = "move";
            drag.current = { box: unionBox(chosen())!, corner: -1, from: [bx, by], moved: false };
            if (holdMenu.current) armHoldMenu(ev); // the menu waits 300 ms more on what was picked up, so a drag after the lift is a drag
            redraw();
          }, 300);
        }
      }
      redraw();
    } else if ((SHAPE_TOOLS as readonly string[]).includes(tl)) {
      sel.current = [];
      chose();
      if (tl === "arc" && arcPend.current) {
        const ap = arcPend.current, arc = arcThrough(ap.a, ap.b, [bx, by]);
        arcPend.current = shapeDraft.current = null;
        commit([...strokes.current, arc]);
        setNote(null);
        redraw();
        return;
      }
      if (tl === "angle" && anglePend.current) {
        // The second arm: where the pointer comes down closes the angle.
        const a = anglePend.current;
        anglePend.current = shapeDraft.current = null;
        commit([...strokes.current, { t: "angle", c: colour, w: 2, x: a.x, y: a.y, x1: a.x1, y1: a.y1, x2: bx, y2: by }]);
        redraw();
        return;
      }
      gesture.current = "shape";
      let [sx0, sy0] = sp(tl, [bx, by]);
      if (POLY_TOOLS.includes(tl)) { const pp = polyKind.current === tl ? polyPend.current : null; polyKind.current = tl; if (pp) [sx0, sy0] = [pp[pp.length - 2], pp[pp.length - 1]]; else polyPend.current = [sx0, sy0]; }
      const circ = tl === "radius" || tl === "diameter" ? circleAt(sx0, sy0) : null; // a radius or diameter is read off the circle pressed on // each corner is dragged out from the last
      drag.current = { box: [0, 0, 0, 0], corner: -1, from: [sx0, sy0], moved: false };
      const link = tl === "connector" || tl === "elbow" || tl === "arrow";
      const look = { ...(fillIn && BOX_TOOLS.includes(tl) ? { f: fillIn } : {}), ...(dashIn ? { dash: dashIn } : {}), ...(opacity < 1 ? { o: opacity } : {}) };
      makeDraft.current = ([x, y], [fx, fy] = [sx0, sy0]) => {
        if (tl === "node") return { t: "shape", k: "rect", rr: 12, c: colour, w: 2, size: 15, x1: fx, y1: fy, x2: x, y2: y, ...look, f: fillIn || "paper" }; // the original's process node: round corners, the paper's fill
        if (tl === "frame") return { t: "frame", x: Math.min(fx, x), y: Math.min(fy, y), w: Math.max(1, Math.abs(x - fx)), h: Math.max(1, Math.abs(y - fy)) };
        if (tl === "dim") return { t: "dim", c: colour, w: 2, x1: fx, y1: fy, x2: x, y2: y, off: -28 };
        if (tl === "measure") return { t: "dim", c: "#f0389b", w: 1.5, x1: fx, y1: fy, x2: x, y2: y, off: -22 };
        if (tl === "arc") return { t: "shape", k: "line", c: colour, w: 2, x1: fx, y1: fy, x2: x, y2: y };
        if (tl === "polygon" || tl === "triangle") return { t: "shape", k: "poly", n: tl === "triangle" ? 3 : 6, c: colour, w: shapeW, x1: fx, y1: fy, x2: x, y2: y, ...look };
        if (tl === "circle") return { t: "shape", k: "ellipse", c: colour, w: shapeW, x1: fx, y1: fy, x2: x, y2: y, ...look }; // from its centre (the drag keeps it round)
        if (tl === "line") return { t: "shape", k: "line", c: colour, w: shapeW, x1: fx, y1: fy, x2: x, y2: y, ...look };
        if (tl === "wire") return { t: "shape", k: "line", r: "elbow", c: colour, w: 2, x1: fx, y1: fy, x2: x, y2: y }; // tied at both ends to the parts it joins
        if (tl === "force") return { t: "shape", k: "arrow", he: "closed", c: colour, w: Math.max(4, Math.round(shapeW * 1.6)), x1: fx, y1: fy, x2: x, y2: y, ...look }; // the original's force preset: a heavy arrow
        if (tl === "moment") return momentArrow(fx, fy, x, y, { c: colour, w: shapeW, ...look });
        if (tl === "radius" || tl === "diameter") {
          const [cx, cy, rx, ry] = circ ?? [fx, fy, 0, 0], a = Math.atan2(y - cy, x - cx), [px, py] = circ ? [cx + rx * Math.cos(a), cy + ry * Math.sin(a)] : [x, y];
          return { t: "dim", k: tl === "radius" ? "r" : "d", c: colour, w: 2, x1: tl === "radius" ? cx : 2 * cx - px, y1: tl === "radius" ? cy : 2 * cy - py, x2: px, y2: py, off: 0 };
        }
        if (tl === "mpath" || tl === "marea") { const pend = polyPend.current ?? [fx, fy]; return { t: "shape", k: "line", c: "#f0389b", w: 1.5, x1: pend[0], y1: pend[1], x2: x, y2: y, pts: [...pend, x, y, ...(tl === "marea" ? pend.slice(0, 2) : [])] }; }
        if (tl === "polyline") { const pend = polyPend.current ?? [fx, fy]; return { t: "shape", k: "line", c: colour, w: shapeW, x1: pend[0], y1: pend[1], x2: x, y2: y, pts: [...pend, x, y], ...look }; }
        if (tl === "ruler") return { t: "ruler", c: colour, x1: fx, y1: fy, x2: x, y2: y };
        if (tl === "angle") return { t: "shape", k: "line", c: colour, w: 2, x1: fx, y1: fy, x2: x, y2: y };
        if (tl === "graph") return { t: "graph", c: colour, x: Math.min(fx, x), y: Math.min(fy, y), w: Math.max(160, Math.abs(x - fx)), h: Math.max(120, Math.abs(y - fy)), fns: ["sin(x)"], x0: -10, x1: 10 };
        if (tl === "symbol") return { ...symbolAt(symbol, [fx, fy], [x, y]), c: colour };
        // the original's arrow: the shapes' weight and a filled head; its connector 2 wide
        return { t: "shape", k: link ? "arrow" : (tl as "rect"), ...(link ? { he: "closed" as const } : {}), c: colour, w: link && tl !== "arrow" ? 2 : shapeW, x1: fx, y1: fy, x2: x, y2: y, ...(tl === "elbow" ? { r: "elbow" as const } : {}), ...(tl === "rect" && corners ? { rr: corners } : {}), ...look };
      };
      shapeDraft.current = makeDraft.current([bx, by]);
      redraw();
    } else if (tl === "text" || tl === "note" || tl === "math") {
      sel.current = [];
      chose();
      // The box opens when the pointer lifts: opening it now, the click's own focus change would close it at once.
      gesture.current = "place";
      drag.current = { box: [0, 0, 0, 0], corner: -1, from: [bx, by], moved: false };
    } else if (tl === "eraser") {
      sel.current = [];
      chose();
      gesture.current = "erase";
      eraseLast.current = null;
      eraseBase.current = strokes.current;
      onMove(e);
    } else {
      sel.current = [];
      chose();
      gesture.current = "draw";
      const hl = tl === "highlighter";
      draft.current = newStroke(hl);
      raw.current = [];
      penWay.current = [];
      penTime.current = e.timeStamp;
      drawnFrom.current = performance.now();
      snap.current = null;
      edge.current = null;
      if (!hl && prefs.current.boardSnapPoints !== false) for (const it of strokes.current) { // starting at a ruler's edge: draw along it
        if (it.t !== "ruler" && it.t !== "angle") continue;
        const r = 10 / view.current.z, q = it.t === "ruler" ? rulerGeometry(it) : null;
        const edges = it.t === "angle" ? [[[it.x, it.y], [it.x1, it.y1]], [[it.x, it.y], [it.x2, it.y2]]] : [[[it.x1, it.y1], [it.x2, it.y2]], [[q!.d[0], q!.d[1]], [q!.c[0], q!.c[1]]]];
        for (const [a, b] of edges as [number, number][][]) { // a ruler's two edges, a protractor's two arms
          const [dx, dy] = [b[0] - a[0], b[1] - a[1]], t = Math.max(0, Math.min(1, ((bx - a[0]) * dx + (by - a[1]) * dy) / (dx * dx + dy * dy || 1)));
          if (Math.hypot(bx - (a[0] + t * dx), by - (a[1] + t * dy)) <= r) edge.current = [a[0], a[1], b[0], b[1]];
        }
      }
      addPoint(draft.current, e, e.pointerType);
      holdAt.current = at(e);
      if (!hl) startHold();
      redraw();
    }
  };

  const onMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.pointerType === "pen") { penAt.current = performance.now(); if (e.buttons) penOnAt.current = penAt.current; palmDown(e.buttons === 0); } // hovering counts: the hand is down with it
    if (palms.current.has(e.pointerId)) return;
    const sl = slide.current;
    if (sl) {
      if (e.pointerId !== sl.id) return;
      sl.px = e.clientX; sl.py = e.clientY;
      if (!sl.moved && Math.hypot(sl.px - sl.x, sl.py - sl.y) > sl.slop) sl.moved = true;
      if (sl.moved && !sl.raf) slideTo();
      return;
    }
    if (e.pointerType === "touch" && pointers.current.has(e.pointerId) && isPalm(e) && !handMoved()) { palmDown(); return; } // it landed as a fingertip and spread: the hand (a finger that pans may spread as it presses)
    const sg = stencilDrag.current, stc = stencil.current;
    if (sg && sg.id === e.pointerId && stc) {
      const p = at(e), v = view.current;
      if (!sg.turn) { stc.x = sg.x + (p.x - sg.sx) / v.z; stc.y = sg.y + (p.y - sg.sy) / v.z; }
      else {
        stc.ang = snapTurn(sg.ang + Math.atan2(p.y - (stc.y * v.z + v.y), p.x - (stc.x * v.z + v.x)) - sg.a0);
        let deg = Math.round(((-stc.ang * 180) / Math.PI + 360) % 360);
        if (stc.kind === "ruler" && deg >= 180) deg -= 180; // a ruler reads the same either way round
        stencilRead.current = { text: `${deg}°`, x: p.x, y: p.y };
      }
      redraw();
      return;
    }
    const sd = stripDrag.current;
    if (sd && sd.id === e.pointerId && stripBox.current) { const p = at(e); stripBox.current.x = sd.bx + (p.x - sd.x) / view.current.z; stripBox.current.y = sd.by + (p.y - sd.y) / view.current.z; redraw(); return; }
    tapMove(e);
    const ot = oneTap.current;
    if (ot && ot.id === e.pointerId && Math.hypot(at(e).x - ot.x, at(e).y - ot.y) > tapSlop(e.pointerType)) ot.moved = true;
    sendCursor(at(e));
    if (presenting.current) { presentPointer(e, "move"); return; }
    if (tool === "laser") { laser.current = at(e); if (pointers.current.has(e.pointerId)) laserTrail.current.push([...toBoard(view.current, laser.current.x, laser.current.y), performance.now()]); redraw(); }
    if (e.pointerType !== "touch" && e.buttons === 0 && pointers.current.has(e.pointerId)) letGo();
    const last = pointers.current.get(e.pointerId);
    const rub = isEraserEnd(e);
    if (tool === "eraser" || rub || hoverAt.current?.rub) { hoverAt.current = !last && e.pointerType !== "touch" && (rub || tool === "eraser") ? { ...at(e), rub } : null; if (!last) redraw(); } // the pen's eraser end shows its size before it touches, whatever tool is in hand
    if (!last) {
      if (e.pointerType !== "touch" && SNAP_TOOLS.includes(tool)) { const had = snapMark.current; sp(tool, board(at(e))); if (had || snapMark.current) redraw(); } // the marker follows a hovering pen or mouse, as the original's
      const ap = arcPend.current;
      if (ap) { shapeDraft.current = arcThrough(ap.a, ap.b, board(at(e))); redraw(); return; }
      if (polyPend.current && POLY_TOOLS.includes(tool)) { const b = sp(tool, board(at(e))); shapeDraft.current = makeDraft.current(b, b); redraw(); return; }
      const a = anglePend.current;
      if (a) { const [x, y] = board(at(e)); shapeDraft.current = { t: "angle", c: colour, w: 2, x: a.x, y: a.y, x1: a.x1, y1: a.y1, x2: x, y2: y }; redraw(); }
      return;
    }
    const p = at(e);
    const hm = holdMenu.current;
    if (hm && e.pointerId === hm.id && Math.hypot(p.x - hm.x, p.y - hm.y) > hm.slop) clearHoldMenu();
    if (gesture.current === "pinch") {
      if (pointers.current.size < 2) return;
      const before = touchPair();
      pointers.current.set(e.pointerId, p);
      const after = touchPair();
      const v = zoomAt(view.current, before.x, before.y, after.d / before.d);
      view.current = { ...v, x: v.x + after.x - before.x, y: v.y + after.y - before.y };
      panned(after.x, after.y, e.timeStamp);
      redraw();
      return;
    }
    pointers.current.set(e.pointerId, p);
    if (rightAt.current && gesture.current === null) {
      if (Math.hypot(p.x - rightAt.current.x, p.y - rightAt.current.y) < dragSlop(e.pointerType)) return; // the original's: mouse 5, pen 10, finger 16
      const [fx, fy] = board(rightAt.current);
      rightAt.current = null;
      gesture.current = "marquee";
      marquee.current = { from: [fx, fy], pts: [[fx, fy]], lasso: false };
      sel.current = [];
      setSelN(0);
    }
    if (gesture.current === "pan") {
      view.current = { ...view.current, x: view.current.x + p.x - last.x, y: view.current.y + p.y - last.y };
      panned(p.x, p.y, e.timeStamp);
      redraw();
    } else if (gesture.current === "erase") {
      const [x, y] = toBoard(view.current, p.x, p.y);
      rubTo(x, y, ERASER_PX / view.current.z);
    } else if (gesture.current === "crop") {
      const [x, y] = board(p), im = eraseBase.current[sel.current[0]], side = cropSide.current;
      if (im?.t === "image") {
        const f = side === 0 ? (x - im.x) / im.w : side === 2 ? (im.x + im.w - x) / im.w : side === 1 ? (y - im.y) / im.h : (im.y + im.h - y) / im.h;
        strokes.current = eraseBase.current.map((it, i) => (i === sel.current[0] ? cropImages([im], [0], side, f)[0] : it));
        redraw();
      }
    } else if (gesture.current === "move" || gesture.current === "resize") {
      const [x, y] = board(p), d = drag.current, chosenSet = d.rigid ?? d.many ?? new Set(sel.current);
      if (gesture.current === "move" && d.carry && !d.rigid && !d.many) for (const i of d.carry) chosenSet.add(i);
      if (d.rigid === undefined) d.rigid = gesture.current === "move" && !d.end && carries(eraseBase.current, chosenSet) ? chosenSet : null;
      if (d.many === undefined) d.many = !d.rigid && !d.end && muchInk(eraseBase.current, chosenSet) ? chosenSet : null;
      if (!d.moved && downAt.current && Math.hypot(p.x - downAt.current.x, p.y - downAt.current.y) < MOVE_SLOP) return; // a click does not nudge it (or, on a handle, size it)
      d.moved = true;
      let mv: [number, number] = [x - d.from[0], y - d.from[1]];
      if (gesture.current === "move" && !d.end && e.shiftKey) mv = axisLock(mv[0], mv[1]); // Shift keeps to one axis, as the original
      guides.current = []; gaps.current = [];
      if (gesture.current === "move" && !d.end && !(e.ctrlKey || e.metaKey || e.altKey)) { // Ctrl or Alt places freely
        const gridded = prefs.current.boardSnapGrid && (metaRef.current.paper === "grid" || metaRef.current.paper === "dots");
        if (gridded) { const g = snapGrid(d.box, mv[0], mv[1], GRID_STEP); mv = [g.dx, g.dy]; }
        else if (prefs.current.boardGuides !== false) {
          const cv = canvasRef.current!, z = view.current.z;
          d.targets ??= guideTargets(strokes.current, chosenSet, [...toBoard(view.current, -cv.clientWidth / 2, -cv.clientHeight / 2), ...toBoard(view.current, cv.clientWidth * 1.5, cv.clientHeight * 1.5)] as Box);
          const g = snapMove(d.box, d.targets, mv[0], mv[1], (e.pointerType === "touch" ? 11 : e.pointerType === "pen" ? 9 : 6) / z);
          mv = [g.dx, g.dy];
          guides.current = g.guides;
          gaps.current = g.gaps;
        }
      }
      if (d.rigid) { strokes.move(eraseBase.current, d.rigid, mv[0], mv[1]); redraw(); return; }
      const ids = (d.ids ??= new Set([...chosenSet].flatMap((i) => { const it = eraseBase.current[i] as { id?: string } | undefined; return it?.id ? [it.id] : []; })));
      let m: Mat = [1, 0, 0, 1, mv[0], mv[1]];
      const f = gesture.current === "move" && d.end
        ? (it: BoardItem) => {
            if (it.t !== "shape") return it;
            if (d.end === 3) { const n = { ...it, cv: bendTo(it, x, y, (e.pointerType === "mouse" ? 10 : 16) / view.current.z) }; if (!n.cv) delete n.cv; return n; } // the bend: back on the chord, straight again
            const n = d.end === 1 ? { ...it, x1: x, y1: y } : { ...it, x2: x, y2: y };
            if (n.pts) n.pts = d.end === 1 ? [x, y, ...n.pts.slice(2)] : [...n.pts.slice(0, -2), x, y]; // a polyline's first or last point
            if (d.end === 1) delete n.a; else delete n.b;
            return n;
          }
        : gesture.current === "move"
        ? (it: BoardItem) => { // a connector moved without the items it is on lets go of them
            const m = moveItem(it, mv[0], mv[1]);
            if (m.t !== "shape" || !(m.a || m.b)) return m;
            const n = { ...m };
            if (n.a && !ids.has(n.a)) delete n.a;
            if (n.b && !ids.has(n.b)) delete n.b;
            return n;
          }
        : d.corner === 8
        ? (() => { // turn about the middle of the box as it was
            const [cx, cy] = [(d.box[0] + d.box[2]) / 2, (d.box[1] + d.box[3]) / 2];
            let a = Math.atan2(y - cy, x - cx) - Math.atan2(d.from[1] - cy, d.from[0] - cx);
            a = settleTurn(a, e.shiftKey); // settles near 15 degree steps, always with Shift, as the original
            const [c, s] = [Math.cos(a), Math.sin(a)];
            m = [c, s, -s, c, cx - cx * c + cy * s, cy - cx * s - cy * c];
            return (it: BoardItem) => rotateAbout(it, cx, cy, a);
          })()
        : (() => { const r = resizeBy(d.box, d.corner, x, y); m = [r.sx, 0, 0, r.sy, r.ox - r.ox * r.sx, r.oy - r.oy * r.sy]; return (it: BoardItem) => scaleItem(it, r.sx, r.sy, r.ox, r.oy); })();
      if (d.many) { strokes.turn(eraseBase.current, d.many, { to: f, m }); redraw(); return; }
      strokes.current = relink(eraseBase.current.map((it, i) => (chosenSet.has(i) ? f(it) : it)));
      redraw();
    } else if (gesture.current === "shape" && shapeDraft.current) {
      const [f, t] = constrainDrag(drag.current.from as [number, number], sp(tool, board(p)), !BOX_TOOLS.includes(tool), e.shiftKey || tool === "circle", e.altKey || tool === "circle");
      shapeDraft.current = makeDraft.current(t, f);
      redraw();
    } else if (gesture.current === "place" && (tool === "note" || tool === "text")) { // the note's box, or the text's width, as it is dragged
      const [fx, fy] = drag.current.from, [tx, ty] = board(p), top = fy - textSize * 0.68;
      shapeDraft.current = tool === "note"
        ? (Math.abs(tx - fx) >= 24 && Math.abs(ty - fy) >= 24 ? { t: "shape", k: "rect", c: "#9ca3af", w: 1 / view.current.z, x1: fx, y1: fy, x2: tx, y2: ty } : null)
        : Math.abs(tx - fx) > 12 ? { t: "shape", k: "rect", c: "#9ca3af", w: 1 / view.current.z, x1: fx, y1: top, x2: tx, y2: top + textSize * 1.25 } : null;
      redraw();
    } else if (gesture.current === "marquee" && marquee.current) {
      marquee.current.pts.push(board(p));
      redraw();
    } else if (gesture.current === "draw" && draft.current) {
      if (snap.current) return; // snapped: the shape stays as it is until the pen lifts
      const pen = e.pointerType === "pen";
      // A pen reports far more points than frames; keep them all for a smooth line.
      takePoints.current(e.nativeEvent, e.pointerType);
      if (Math.hypot(p.x - holdAt.current.x, p.y - holdAt.current.y) > HOLD_SLOP) { holdAt.current = p; if (!draft.current.e) startHold(); }
      redraw();
    }
  };

  const onUp = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    setGrabbing(false);
    snapMark.current = null;
    if (palms.current.delete(e.pointerId)) return;
    if (slide.current) {
      if (slide.current.id !== e.pointerId) return;
      pointers.current.delete(e.pointerId);
      oneTap.current = lastTap.current = null;
      if (taps.current) { window.clearTimeout(taps.current.timer); taps.current = null; }
      slideEnd(e.type === "pointercancel");
      return;
    }
    if (stencilDrag.current?.id === e.pointerId) { stencilDrag.current = null; stencilRead.current = null; redraw(); return; }
    if (stencilSnap.current) { stencilSnap.current = null; stencilRead.current = null; }
    if (stripDrag.current?.id === e.pointerId) { stripDrag.current = null; if (stripBox.current) stripBox.current.lineX = stripBox.current.x; return; }
    tapUp(e);
    const t1 = oneTap.current;
    if (t1 && t1.id === e.pointerId) {
      oneTap.current = null;
      const tap = { ...t1, t1: performance.now() };
      if (e.type === "pointercancel" || t1.moved || tap.t1 - tap.t0 > TAP_MS) lastTap.current = null;
      else if (isDoubleTap(lastTap.current, tap)) { lastTap.current = null; queueMicrotask(() => doubleAt(tap, tap.kind)); }
      else { lastTap.current = tap; const mod = e.shiftKey || e.ctrlKey || e.metaKey || e.altKey; queueMicrotask(() => tapCard(tap, tap.kind, mod)); } // a tap on a card goes into it, once the press has done its picking
    }
    clearHoldMenu();
    if (presenting.current) { presentPointer(e, "up"); return; }
    pointers.current.delete(e.pointerId);
    if (rightAt.current) { const p = rightAt.current; rightAt.current = null; if (e.type !== "pointercancel") openMenu(p); return; }
    const g = gesture.current;
    if (g === "pinch") {
      // Lifting one of two fingers ends the pinch; the one left does not start drawing.
      const t = e.timeStamp, up = e.type !== "pointercancel";
      if (pointers.current.size === 1) coast.current = up ? [...panSpeed(t), t] : [0, 0, 0];
      if (pointers.current.size === 0) { gesture.current = null; if (up && t - coast.current[2] < 90) { view.fling(coast.current[0], coast.current[1]); redraw(); } }
      return;
    }
    if (pointers.current.size > 0) return;
    gesture.current = null;
    stopHold();
    if (g === "draw" && e.type === "pointercancel") { gesture.current = g; keepLine(); gesture.current = null; redraw(); } // taken by the system: what was drawn stays
    else if (g === "draw" && draft.current) {
      const s = draft.current, shape = snap.current;
      draft.current = snap.current = null;
      if (inkLine.current && !shape) inkLine.current.left = 2; // the line under the pen stays until the board has been seen with it on
      if (!shape) s.p = settle(s.p, s.e ? undefined : raw.current.slice(-3), relaxPx(prefs.current.boardSmoothing ?? 0.5) / view.current.z); // steady the line as the original does, close the low-pass's lag
      if (s.at !== undefined && recAt.current !== null) s.d = Math.max(1, Math.round(performance.now() - recAt.current) - s.at);
      if (shape) {
        const all = [...strokes.current, shape];
        commit(tie(all, all.length - 1)); // an arrow drawn into a chat card hands it over
        if (shape.t === "shape") toast(`Snapped to ${shape.k === "poly" ? (shape.n === 3 ? "a triangle" : "a polygon") : shape.k === "rect" ? "a rectangle" : shape.k === "ellipse" ? "an ellipse" : `a${shape.k === "arrow" ? "n" : ""} ${shape.k}`}.`); // what it recognised
      }
      else if (!s.e && prefs.current.boardScribbleErase !== false && isScribble(s.p)) {
        // Scrubbing out: whatever the scribble crossed goes, and the scribble itself is not kept.
        const reach = 3 / view.current.z;
        const along = densify(xyOf(s.p), 6 / view.current.z);
        const left = strokes.current.filter((it) => it.lk || !along.some(([x, y]) => hits(it, x, y, reach)));
        const gone = strokes.current.length - left.length;
        if (gone) { commit(left); redraw(); toast(`Scribbled out ${gone === 1 ? "one item" : `${gone} items`}. Ctrl+Z brings ${gone === 1 ? "it" : "them"} back.`); } else commit([...strokes.current, s]);
      } else commit([...strokes.current, s]);
    } else if (g === "pan") {
      if (e.pointerType === "touch" && e.type !== "pointercancel") { view.fling(...panSpeed(e.timeStamp)); redraw(); }
      if (t1 && t1.id === e.pointerId && !t1.moved && e.type !== "pointercancel" && performance.now() - t1.t0 < TAP_MS && (tool === "select" || tool === "lasso")) { // a finger that pans still picks with a tap
        const i = pickAt(...board(at(e)), true), it = strokes.current[i];
        sel.current = it && !it.lk ? withGroups(strokes.current, [i]) : [];
        setSelN(sel.current.length);
        redraw();
      }
    } else if (g === "erase") {
      rubEnd();
    } else if (g === "crop") {
      const after = strokes.current, keep = sel.current;
      strokes.current = eraseBase.current;
      if (e.type !== "pointercancel") commit(after);
      sel.current = keep; setSelN(keep.length); redraw();
    } else if (g === "move" || g === "resize") {
      const after = inHand(), keep = sel.current, dup = drag.current.dupBase;
      strokes.current = dup ?? eraseBase.current;
      guides.current = []; gaps.current = [];
      if (e.type === "pointercancel" || !drag.current.moved) { if (dup) { sel.current = []; setSelN(0); } redraw(); return; }
      const ix = keep[0];
      commit(drag.current.end && drag.current.end !== 3 && keep.length === 1 ? tie(after, ix, drag.current.end === 1 ? "a" : "b") : after); // an end let go lands on what it was dropped on
      sel.current = keep; // the same items, moved or resized: still selected
      setSelN(keep.length);
      redraw();
    } else if (g === "shape") {
      const s = shapeDraft.current, from = drag.current.from, to = sp(tool, board(at(e)), false);
      shapeDraft.current = null;
      const far = Math.hypot(to[0] - from[0], to[1] - from[1]) * view.current.z > 8;
      if (e.type !== "pointercancel") {
        if (tool === "angle") {
          if (far) { anglePend.current = { x: from[0], y: from[1], x1: to[0], y1: to[1] }; shapeDraft.current = { t: "angle", c: colour, w: 2, x: from[0], y: from[1], x1: to[0], y1: to[1], x2: to[0], y2: to[1] }; }
        } else if (tool === "measure") { // a reading, not a drawing: it stays in view with Pin and Calibrate until cleared, as the original's
          if (far) { const [dx, dy] = [to[0] - from[0], to[1] - from[1]]; setMeasured([from[0], from[1], to[0], to[1]]); shapeDraft.current = s; setNote(`${fmtLen(Math.hypot(dx, dy), metaRef.current)}  at ${((Math.atan2(-dy, dx) * 180) / Math.PI).toFixed(1)}°   Δx ${fmtLen(Math.abs(dx), metaRef.current)}  Δy ${fmtLen(Math.abs(dy), metaRef.current)}`); }
        } else if ((tool === "radius" || tool === "diameter") && !far && s?.t === "dim" && circleAt(from[0], from[1])) { // a tap on a circle: its radius or diameter, at 45 degrees
          const [cx, cy] = circleAt(from[0], from[1])!, all = [...strokes.current, makeDraft.current([cx + 1, cy - 1], from)];
          commit(attachDim(all, all.length - 1, 8 / view.current.z));
        } else if (POLY_TOOLS.includes(tool)) { // lift for a corner; a tap back on the last point finishes it
          const pp = polyPend.current ?? [], last = [pp[pp.length - 2], pp[pp.length - 1]], tap = Math.hypot(to[0] - last[0], to[1] - last[1]) * view.current.z < 12;
          if (!tap) { polyPend.current = [...pp, to[0], to[1]]; shapeDraft.current = makeDraft.current(to, to); setNote("Drag to the next corner; tap the last point, or press Enter, to finish"); }
          else if (pp.length > 2) finishPoly();
          else setNote("Drag to the next corner; tap the last point, or press Enter, to finish");
        } else if (tool === "arc") { // the chord is set; the next click sets how far it bulges
          if (far) { arcPend.current = { a: from, b: to }; shapeDraft.current = arcThrough(from, to, [(from[0] + to[0]) / 2 + (to[1] - from[1]) * 0.3, (from[1] + to[1]) / 2 - (to[0] - from[0]) * 0.3]); setNote("Click where the arc should bulge"); }
        } else if (tool === "symbol") {
          const name = nextName(strokes.current, symbol); // named as placed: R1, R2, C1…
          commit([...strokes.current, { ...(far && s ? s : { ...symbolAt(symbol, from, null), c: colour }), ...(name ? { s: name } : {}) } as BoardItem]);
        } else if (tool === "node" && s?.t === "shape") { // as the original's: a tap (or a box under 20) places a 170 by 68 node; either way its label opens to type
          const n = Math.abs(s.x2 - s.x1) >= 20 && Math.abs(s.y2 - s.y1) >= 20 ? s : { ...s, x1: from[0] - 85, y1: from[1] - 34, x2: from[0] + 85, y2: from[1] + 34 };
          commit([...strokes.current, n]);
          setTool("select");
          startEdit(strokes.current.length - 1);
          return;
        } else if (s && far) {
          if (s.t === "frame") { commit([s, ...strokes.current]); sel.current = [0]; setSelN(1); setTool("select"); redraw(); return; } // under what it frames
          const all = [...strokes.current, s];
          const link = s.t === "shape" && (s.k === "arrow" || s.k === "line") && tool !== "moment"; // a moment is an arc about its centre, free as the original's
          commit(link ? tie(all, all.length - 1) : s.t === "dim" ? attachDim(all, all.length - 1, 8 / view.current.z) : all); // a dimension's ends stay on what they measure
          // A graph is always selected, so its window opens at once. The original keeps the tool in hand and selects nothing ("Keep drawing tool after each shape"); off, the new item is selected under the select tool.
          if (s.t === "graph" || (prefs.current.boardStickyTools === false && !(tool === "connector" || tool === "elbow"))) { sel.current = [strokes.current.length - 1]; setSelN(1); setTool("select"); }
        }
      }
      redraw();
    } else if (g === "place") {
      shapeDraft.current = null;
      if (e.type !== "pointercancel") {
        // As the original: a note is the box dragged, or 190 square centred on a tap; text sits with its first line on the tap. Then the select tool is in hand.
        const [fx, fy] = drag.current.from, [tx, ty] = board(at(e)), big = Math.abs(tx - fx) >= 24 && Math.abs(ty - fy) >= 24;
        editIdx.current = -1;
        if (tool === "note") setEdit(big ? { i: -1, kind: "note", x: Math.min(fx, tx), y: Math.min(fy, ty), w: Math.abs(tx - fx), h: Math.abs(ty - fy), s: "" } : { i: -1, kind: "note", x: fx - 95, y: fy - 95, w: 190, h: 190, s: "" });
        else if (tool === "text" && Math.abs(tx - fx) > 12) setEdit({ i: -1, kind: "text", x: Math.min(fx, tx), y: fy - textSize * 0.68, w: 160, h: 120, s: "", fw: Math.abs(tx - fx) }); // dragged: the words wrap to that width, as the original's
        else setEdit({ i: -1, kind: tool === "math" ? "math" : "text", x: fx, y: tool === "math" ? fy : fy - textSize * 0.68, w: 160, h: 120, s: "" });
        if (tool !== "math") setTool("select");
      }
      redraw();
    } else if (g === "marquee" && marquee.current) {
      const m = marquee.current, items = strokes.current;
      marquee.current = null;
      const end = m.pts[m.pts.length - 1];
      const tap = Math.hypot(end[0] - m.from[0], end[1] - m.from[1]) * view.current.z < 4;
      let found: BoardItem[];
      if (e.type === "pointercancel") found = [];
      else if (tap) {
        const top = [...items].reverse().find((it) => !it.lk && hits(it, m.from[0], m.from[1], 6 / view.current.z) || (it.t === "shape" && bindable(it) && within(it, m.from[0], m.from[1], 0)));
        found = top ? [top] : [];
      } else if (m.lasso) found = inLasso(items, m.pts);
      else found = inBox(items, [Math.min(m.from[0], end[0]), Math.min(m.from[1], end[1]), Math.max(m.from[0], end[0]), Math.max(m.from[1], end[1])]);
      const set = new Set(found.filter((it) => !it.lk)); // what is locked is not picked
      sel.current = withGroups(items, items.flatMap((it, i) => (set.has(it) || m.keep?.includes(i) ? [i] : []))); // a group is picked whole; Shift kept what was chosen
      setSelN(sel.current.length);
      redraw();
    }
  };

  /**
   * A double-click or double tap at screen point p. As the original: words are edited with any drawing tool out, at the
   * pointer's reach, and on bare board with select it starts a text box. The browser's dblclick and our own double tap
   * (Windows makes none for a finger, and not reliably for a pen) make one action per pair.
   */
  const doubleAt = (p: Pt, kind: string) => {
    if (tool === "eraser" || tool === "text" || tool === "note" || tool === "math" || tool === "laser" || tool === "pan") return;
    if (performance.now() - dblAt.current < DOUBLE_GUARD) return;
    const [x, y] = board(p), z = view.current.z, r = hitPx(kind) / z;
    const low = cards.current?.grownAt(x, y), card = [...withCards()].reverse().find((it) => (it.t === "chat" || it.t === "window") && (within(it, x, y, 0) || it === low) && !cards.current?.summed(it));
    const writes = (tool === "pen" || tool === "highlighter") && kind !== "mouse" && !(kind === "touch" && fingerPans()); // a finger that pans writes nothing; a pen writes on cards too
    if ((card?.t === "chat" || card?.t === "window") && !writes) { // a card: into its chat or window (a mouse's double-click with the pen too, its dots taken back)
      dblAt.current = performance.now();
      if (tool === "pen" || tool === "highlighter") dropDots(strokes.current.indexOf(card.t === "chat" ? card.sub?.of ?? card : card));
      const key = cards.current?.keyOf(card); if (key && !cards.current?.inKey) enterKey(key);
      return;
    }
    const note = !writes && !card && [...strokes.current].reverse().find((it) => it.t === "notebook" && within(it, x, y, 0) && !cards.current?.summed(it)), nk = note && noteHosts.find((h) => h.it === note)?.key;
    if (nk) { dblAt.current = performance.now(); if (tool === "pen" || tool === "highlighter") dropDots(strokes.current.indexOf(note)); noteBoard(nk).open(); return; }
    const far = !writes && !card && [...strokes.current].reverse().find((it): it is BoardGoal | BoardAuto | BoardWidget | BoardNotebook => (it.t === "goal" || it.t === "auto" || it.t === "widget" || it.t === "notebook") && (within(it, x, y, 0) || it === low) && !!cards.current?.summed(it)), cv = canvasRef.current;
    if (far && cv) { dblAt.current = performance.now(); if (tool === "pen" || tool === "highlighter") dropDots(strokes.current.indexOf(far)); sel.current = []; setSelN(0); go(land(fitClear([far], cv.clientWidth, cv.clientHeight, clear.current(), 20, openZoom()), far), 110); return; } // a summary: up to the thing itself, all of it
    const i = strokes.current.map((it) => !it.lk && (it.t === "text" || it.t === "note" || it.t === "math" || it.t === "frame" || it.t === "symbol" ? hits(it, x, y, r) : it.t === "shape" && (within(it, x, y, 0) || hits(it, x, y, r)))).lastIndexOf(true);
    if (i < 0 && tool !== "select") return; // nothing to do: a pen's two dots stay (that was a colon)
    dblAt.current = performance.now();
    if (tool === "pen" || tool === "highlighter") dropDots(i);
    if (i >= 0) startEdit(i);
    else { editIdx.current = -1; setEdit({ i: -1, kind: "text", x, y: y - textSize * 0.68, w: 160, h: 120, s: "" }); }
  };
  const onDoubleClick = (e: React.MouseEvent) => doubleAt(at(e), ptrKind.current);
  /** Open the words of item `i` (text, a note, a shape's label, a frame's name) for typing. */
  const startEdit = (i: number) => {
    const it = strokes.current[i];
    if (!it || (it.t !== "text" && it.t !== "note" && it.t !== "shape" && it.t !== "math" && it.t !== "frame" && it.t !== "symbol")) return;
    editIdx.current = it.t === "shape" || it.t === "frame" || it.t === "symbol" ? -1 : i; // a shape stays drawn while its label is typed over it
    sel.current = [];
    setSelN(0);
    if (it.t === "frame") setEdit({ i, kind: "label", x: it.x, y: it.y - 26, w: Math.min(it.w, 260), h: 24, s: it.s ?? "" });
    else if (it.t === "symbol") { // where its label stands (R1 = 4.7 kΩ)
      const [lx, ly] = labelAt(it, 14), [c, sn] = [Math.cos(it.rot ?? 0), Math.sin(it.rot ?? 0)], [cx, cy] = [it.x + it.w / 2, it.y + it.h / 2], [px, py] = [cx + (lx - cx) * c - (ly - cy) * sn, cy + (lx - cx) * sn + (ly - cy) * c];
      setEdit({ i, kind: "label", x: px - 80, y: py - 13, w: 160, h: 26, s: it.s ?? "" });
    }
    else if (it.t === "shape") {
      const [lx, ly] = labelPoint(it), closed = it.k !== "line" && it.k !== "arrow";
      const w = closed ? Math.abs(it.x2 - it.x1) - 12 : 140, h = closed ? Math.abs(it.y2 - it.y1) - 12 : 30; // inside the outline, so the box shows round the words being typed, as the original's
      setEdit({ i, kind: "label", x: lx - w / 2, y: ly - h / 2, w, h, s: it.s ?? "" });
    } else setEdit({ i, kind: it.t, x: it.x, y: it.y, w: it.t === "note" ? it.w : 0, h: it.t === "note" ? it.h : 0, s: it.s });
    redraw();
  };

  const setBoard = (patch: Partial<Meta>) => {
    metaRef.current = { ...metaRef.current, ...patch };
    theme.current = null;
    setMeta(metaRef.current);
    redraw();
    const unread = !agreed.current.rev; // the read on its way has the setting as it was
    api.updateBoard(boardId, patch, SOURCE).then(() => { if (unread) return takeRef.current(); }).catch((e) => setState(plainError(e)));
  };

  /** From a dialog opened here but drawn over the whole app: its keys reach here through React, and are not the board's. */
  const elsewhere = (e: React.SyntheticEvent) => !e.currentTarget.contains(e.target as Node);
  const onKey = (e: React.KeyboardEvent) => {
    if (elsewhere(e)) return;
    if ((e.target as HTMLElement).closest?.(".mz-gc-live, .mz-gc-start, .mz-rc, .mz-nb, .fe")) return; // the chat in a card (or a review card) has the keys until Esc
    if (e.key !== "Escape" && inField(e)) return; // typed in a panel's field: its own, whatever is held with it
    if (presenting.current) {
      const k = e.key;
      if ((k === "Enter" || k === " ") && (e.target as HTMLElement).closest("button")) return; // it presses the button it is on
      if (k === "Tab") return wrapTab(e as React.KeyboardEvent<HTMLElement>, wrapRef.current!); // the panes behind are out of sight
      if (["ArrowRight", "ArrowDown", "PageDown", " ", "Enter"].includes(k)) presentStep(1);
      else if (["ArrowLeft", "ArrowUp", "PageUp", "Backspace"].includes(k)) presentStep(-1);
      else if (k === "Home") goPage(0, true);
      else if (k === "End") goPage(pagesRef.current.length - 1, true);
      else if (k === "Escape") stopPresent();
      else if (k.toLowerCase() === "l" || k.toLowerCase() === "i") { presentTool.current = k.toLowerCase() === "l" ? "laser" : "ink"; setLaserOn(k.toLowerCase() === "l"); redraw(); }
      else return;
      e.preventDefault();
      return;
    }
    if (pointers.current.size && gesture.current && gesture.current !== "pan" && gesture.current !== "pinch" && !["Escape", "F5", "PageDown", "PageUp"].includes(e.key)) { // a line or a drag is under way: its end would undo, or be spoilt by, anything done to the board now
      if (e.ctrlKey || e.metaKey || e.key === "F10") e.preventDefault();
      return;
    }
    if (replay.current !== null && !edit && !(e.target as HTMLElement).closest("input, textarea, select, [contenteditable]")) { // the drawing is being played back: look, do not touch
      if (e.key === "Escape") { e.preventDefault(); sound.finish(); return; }
      if (!((e.ctrlKey || e.metaKey) && "0=+-\\".includes(e.key)) && e.key !== "PageDown" && e.key !== "PageUp" && e.key !== "F5") return;
    }
    if (e.key === " " && !edit && !(e.target as HTMLElement).closest("input, textarea, select, button, [contenteditable]")) { e.preventDefault(); if (!spaceRef.current) { spaceRef.current = true; setSpace(true); } return; }
    if ((e.key === "Delete" || e.key === "Backspace") && !edit) { e.preventDefault(); deleteSelection(); return; }
    if ((e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) && !edit && !(e.target as HTMLElement).closest("input, textarea, select, [contenteditable]")) { // the keyboard's way to the right-click menu, at the selection or the middle
      e.preventDefault();
      const cv = canvasRef.current, sb = unionBox(chosen()), z = view.current.z;
      if (cv) openMenu(sb ? { x: ((sb[0] + sb[2]) / 2) * z + view.current.x, y: ((sb[1] + sb[3]) / 2) * z + view.current.y } : { x: cv.clientWidth / 2, y: cv.clientHeight / 2 });
      return;
    }
    if (e.key === "Escape" && (gesture.current === "move" || gesture.current === "resize") && drag.current.moved) { // what is in the hand goes back where it was, still chosen
      e.preventDefault();
      const dup = drag.current.dupBase;
      strokes.current = dup ?? eraseBase.current;
      if (dup) { sel.current = []; setSelN(0); }
      gesture.current = null;
      setGrabbing(false);
      guides.current = []; gaps.current = [];
      redraw();
      return;
    }
    if (e.key === "Escape" && ctx) { setCtx(null); return; }
    if (e.key === "Escape" && find) { setFind(null); return; }
    if (e.key === "Escape" && cropOn) { setCropOn(false); redraw(); return; }
    if (e.key === "Escape" && cards.current?.inKey && !layerOpen()) { e.preventDefault(); leaveCard(true); return; } // a click on the chat's body (not its composer) leaves the keys with the board while the card is still open: Esc leaves it
    if (e.key === "Escape") { // one step at a time, as the original: drop what is in progress and the selection; with nothing to drop, back to select
      const had = sel.current.length || anglePend.current || arcPend.current || polyPend.current;
      sel.current = []; anglePend.current = arcPend.current = shapeDraft.current = polyPend.current = null; setSelN(0); setMeasured(null);
      if (!had && tool !== "select" && tool !== "lasso") setTool("select");
      redraw(); return;
    }
    const free = !edit && !(e.target as HTMLElement).closest("input, textarea, select, [contenteditable]");
    if (free && (e.shiftKey || e.altKey) && !e.ctrlKey && !e.metaKey && (e.code === "Period" || e.code === "Comma")) { e.preventDefault(); setTool("select"); addItem(e.code === "Period" ? 1 : -1, e.altKey); return; } // by the key's place: with Shift or Alt it types another character
    if (free && e.key === "c" && !e.ctrlKey && !e.metaKey && !e.altKey && canJoin()) { e.preventDefault(); joinSel(); return; } // otherwise C is the connector tool
    if (free && (e.key === "." || e.key === ",") && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); stepItem(e.key === "." ? 1 : -1); return; }
    if (free && sel.current.length) { // arranging the selection: arrows nudge (Shift: ten), ] and [ go front and back, Shift+H and V flip, Shift+F frames it
      const k = e.key.toLowerCase(), plain = !(e.ctrlKey || e.metaKey || e.altKey), n = e.shiftKey ? 10 : 1;
      const done = plain && (k === "arrowleft" ? (nudge(-n, 0), true) : k === "arrowright" ? (nudge(n, 0), true) : k === "arrowup" ? (nudge(0, -n), true) : k === "arrowdown" ? (nudge(0, n), true)
        : e.key === "]" ? (arrangeSel("front"), true) : e.key === "[" ? (arrangeSel("back"), true)
        : e.shiftKey && k === "r" ? (applyAll((all, ks) => turnItems(all, ks)), true) : e.shiftKey && k === "h" ? (flipSel("x"), true) : e.shiftKey && k === "v" ? (flipSel("y"), true) : e.shiftKey && k === "f" ? (frameSel(), true) : false);
      if (done) { e.preventDefault(); return; }
      if ((e.ctrlKey || e.metaKey) && k === "d") { e.preventDefault(); duplicateSel(); return; }
      if ((e.ctrlKey || e.metaKey) && k === "g") { e.preventDefault(); groupSel(); return; }
    }
    const typing = edit || (e.target as HTMLElement).closest("input, textarea, select, [contenteditable]");
    if (typing) return;
    const k = e.key.toLowerCase(), cv = canvasRef.current;
    if (e.key === "F5") { e.preventDefault(); startPresent(); return; }
    if (e.key === "Enter" && polyPend.current) { finishPoly(); return; }
    if (e.key === "F2" || (e.key === "Enter" && !e.ctrlKey && !e.metaKey && !(e.target as HTMLElement).closest("button"))) { // (Enter on a focused button presses it) // edit the one selected thing's words; Enter on a box adds a sibling below
      if (sel.current.length !== 1) return;
      e.preventDefault();
      const it = strokes.current[sel.current[0]];
      if (e.key === "Enter" && (it?.t === "chat" || it?.t === "window")) { const key = cards.current?.keyOf(it); if (key) enterKey(key); return; } // open the card and write in it; Esc leaves
      if (e.key === "Enter" && it?.t === "notebook") { toNote(it.notebook); const f = () => cards.current?.noteOn(strokes.current[sel.current[0]!] ?? it)?.focus(); if (cards.current?.summed(it)) window.setTimeout(f, 450); else f(); return; } // into its strip and buttons
      if (e.key === "Enter" && it?.t === "shape" && bindable(it) && it.k !== "line" && it.k !== "arrow") { addTreeNode(sel.current[0], "sibling"); return; }
      startEdit(sel.current[0]);
      return;
    }
    if (e.key === "Tab" && sel.current.length === 1) { // a box, diamond or ellipse: a child joined by an elbow, its label open
      const it = strokes.current[sel.current[0]];
      if (it?.t === "shape" && it.k !== "line" && it.k !== "arrow") { e.preventDefault(); addTreeNode(sel.current[0], "child"); }
      return;
    }
    if (e.key === "PageDown" || e.key === "PageUp") { e.preventDefault(); goPage(Math.max(0, Math.min(pagesRef.current.length - 1, cur.current + (e.key === "PageDown" ? 1 : -1)))); return; }
    if (e.ctrlKey || e.metaKey) {
      if (e.altKey && (k === "c" || k === "v")) { // copy and paste style
        e.preventDefault();
        if (k === "c" && sel.current.length) { looks.held = lookOf(chosen()[0]); toast("Style copied"); }
        else if (k === "v" && looks.held && sel.current.length) applyAll((all, ks) => paintLook(all, ks, looks.held!));
        return;
      }
      if (k === "f" && !e.shiftKey) { e.preventDefault(); openFind(); return; }
      if ((k === "c" || k === "x") && sel.current.length) { e.preventDefault(); copySelection(k === "x"); return; }
      if (k === "a") { e.preventDefault(); sel.current = strokes.current.flatMap((it, i) => (it.lk ? [] : [i])); setSelN(sel.current.length); setTool("select"); redraw(); return; }
      if (k === "r" && sel.current.length) { e.preventDefault(); applyAll((all, ks) => (e.shiftKey ? turnItems(turnItems(turnItems(all, ks), ks), ks) : turnItems(all, ks))); return; }
      if (k === "h" && e.shiftKey) { e.preventDefault(); setPanel((p) => (p ? null : "history")); return; }
      if (k === "k" && e.shiftKey) { e.preventDefault(); toggleCalc(); return; } // the original's Ctrl+K, with Shift: the app's Ctrl+K is its command palette
      if (k === "0") { e.preventDefault(); zoomMid(1 / view.end.z); return; }
      if (k === "=" || k === "+") { e.preventDefault(); zoomMid(1.25); return; }
      if (k === "-") { e.preventDefault(); zoomMid(0.8); return; }
      if (k === "'") { e.preventDefault(); setBoard({ paper: PAPERS[(PAPERS.indexOf(metaRef.current.paper) + 1) % PAPERS.length] }); return; }
      if (k === "\\") { e.preventDefault(); setApp({ boardClear: chrome }); return; }
      if (k === "z" || k === "y") { e.preventDefault(); step(k === "z" && !e.shiftKey); }
      if (k === "s") { e.preventDefault(); void save().then(() => { if (!saveTimer.current && !live.current?.offline) toast("Saved"); }); } // as the original; a board saves itself anyway. One that could not be saved is waiting to try again, and says so itself
      return;
    }
    // Alt+1 to 8: pen setups
    if (e.altKey && /^Digit[1-8]$/.test(e.code)) { const pen = pens[+e.code.slice(5) - 1]; if (pen) { e.preventDefault(); usePen(pen); } return; }
    if (e.altKey) return;
    if (e.key === "!" || (e.shiftKey && e.code === "Digit1")) { e.preventDefault(); fitNow(); return; }
    // 1 to 8: a colour, put on the selection when there is one
    if (/^[1-8]$/.test(e.key)) { const c = palette[+e.key - 1]; if (!c) return; e.preventDefault(); if (sel.current.length) applyAll((all, ks) => recolour(all, ks, c)); pickColour(c); return; }
    // The original's one-letter tools: V select, G lasso, P or B pen, H highlighter, E eraser, T text, K note, C connector, Q laser, F frame (its page tool),
    // R O D box, ellipse, diamond, L A line and arrow, Y graph, S symbols, M measure, N a flowchart node (Tab and Enter grow a tree from it).
    const to = ({ m: "measure", n: "node", v: "select", g: "lasso", p: "pen", b: "pen", h: "highlighter", e: "eraser", t: "text", k: "note", c: "connector", q: "laser", f: "frame", r: "rect", o: "ellipse", d: "diamond", l: "line", a: "arrow", y: "graph", s: "symbol", ...(joined ? {} : { j: "chat" }) } as Record<string, Tool>)[k];
    if (k === "w" && !e.shiftKey && (tool === "symbol" || tool === "wire")) { e.preventDefault(); setTool(tool === "wire" ? "symbol" : "wire"); return; } // W, while the parts are out: wires and parts
    if (to && !e.shiftKey) { e.preventDefault(); setTool(to); }
  };

  ctxOpen.current = !!ctx;
  if (ui.current !== uiK) { ui.current = uiK; redraw(); }
  findRef.current = find;
  cropRef.current = cropOn && selN === 1 && chosen()[0]?.t === "image";
  useEffect(() => refit.current(), [uiK]);
  // The app grew or shrank with a board open (its window went to another screen): what is on the board does too, as when it is opened there.
  const cardK = useApp((st) => Math.max(1, st.uiPx / 16)), hadK = useRef(cardK);
  useLayoutEffect(() => {
    setNamePx(12 * cardK);
    const k = cardK / hadK.current, by = (v: View): View => ({ x: v.x * k, y: v.y * k, z: v.z * k });
    hadK.current = cardK;
    if (k === 1) return;
    const was = view.current, now = by(was);
    views.current = views.current.map((v) => v && (v === was ? now : by(v))); // the same one still, or it would count as moved
    if (opened.current?.v === was) opened.current.v = now;
    if (!presenting.current) view.current = now;
    redraw();
  }, [cardK, redraw]);
  const darkUi = useApp((st) => st.theme.mode) === "dark";
  const palette = tool === "highlighter" ? HIGHLIGHTER_COLOURS : darkUi ? COLOURS_DARK : COLOURS;
  const barMode = useApp((st) => st.appSettings.boardActionBar) ?? "touch";
  const padMode = useApp((st) => st.appSettings.boardZoomPad) ?? "touch";
  const padOn = !present && (padMode === "always" || (padMode === "touch" && !phone && (coarse || narrow))); // a phone zooms with two fingers, and by its More
  const padLast = useRef<number | null>(null);
  const barOn = barMode === "always" || (barMode === "touch" && (coarse || narrow));
  const divider = <span className="mx-1 h-5 w-px bg-[var(--color-border)]" aria-hidden />;
  // Every bar's button is one cell (`.mz-board-bar`), so a bar's height, and where the things over it start, follow from that.
  const cell = coarse || touched ? 44 : 28, barH = cell + 10, EDGE = 8;
  // ── The original's chrome: a tool rail on the left, a style panel on the right, a zoom bar bottom left ──
  const railCls = (on: boolean) => `relative flex h-11 w-11 shrink-0 items-center justify-center rounded-full transition-colors ${on ? "mz-ink-on" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`;
  const GROUPS: Record<string, [Tool, string, typeof Pen][]> = {
    select: [["select", "Rectangle select (V)", MousePointer2], ["lasso", "Lasso select (G)", Lasso]],
    shapes: [["rect", "Rectangle (R)", Square], ["node", "Node (N): a process box; type its label", RectangleHorizontal], ["ellipse", "Ellipse (O)", Circle], ["circle", "Circle, from its centre", CircleDot], ["diamond", "Diamond (D)", Diamond], ["triangle", "Triangle", Triangle], ["polygon", "Polygon: sides in the right-click menu", Hexagon], ["line", "Line (L)", Slash], ["arrow", "Arrow (A)", MoveUpRight], ["polyline", "Polyline: drag to each corner; tap the last point, or Enter, to finish", Waypoints], ["force", "Force: a heavy arrow", ArrowBigRight], ["moment", "Moment: drag from the centre to where the head lands", RotateCcw], ["arc", "Arc: drag the chord, then click for the bulge", Spline]],
    link: [["connector", "Connector (C): drag from one item to another", ArrowUpRight], ["elbow", "Elbow connector", CornerDownRight]],
    measure: [["measure", "Measure (M): drag to read a length and angle; nothing is drawn", Ruler], ["dim", "Dimension: drag along what to measure; ends on a shape stay with it", MoveHorizontal], ["radius", "Radius: drag out from a circle, or tap one", CircleDot], ["diameter", "Diameter: drag across a circle, or tap one", Circle], ["mpath", "Measure a path: tap along it; tap the last point again, or Enter", Waypoints], ["marea", "Measure an area: tap round it; tap the last point again, or Enter", Hexagon], ["ruler", "Ruler: drag a ticked strip", Ruler], ["angle", "Protractor: drag one arm from the corner, then click for the other", DraftingCompass]],
    insert: [["graph", "Graph (Y): drag a box, then type the functions", Activity], ["math", "Typeset maths (TeX)", Sigma], ["symbol", "Symbols (S): circuits, logic, mechanics", Zap], ["wire", "Wire: drag from a part's terminal to another; dots mark where three meet", Cable], ["frame", "Frame (F): a named page that holds what is inside it", Frame]],
  };
  const pickTool = (t: Tool, g?: string) => { setTool(t); setFly(null); if (g) setGroupPick((p) => ({ ...p, [g]: t })); };
  const railTool = (t: Tool, label: string, Icon: typeof Pen) => (
    <button key={t} type="button" aria-label={label} title={label} aria-pressed={tool === t} onClick={() => pickTool(t)} className={railCls(tool === t)}><Icon size={20} strokeWidth={1.75} /></button>
  );
  const railGroup = (g: string, label: string) => {
    const list = GROUPS[g]!, inG = list.find(([t]) => t === tool), shown = inG ?? list.find(([t]) => t === groupPick[g]) ?? list[0]!;
    const open = (el: HTMLElement) => setFly((f) => { // over the strip, its middle over the button
      const b = el.getBoundingClientRect(), L = layerRef.current?.getBoundingClientRect();
      return f?.g === g || !L ? null : { g, x: (b.left + b.width / 2 - L.left) / uiK, y: (L.bottom - b.top) / uiK + 10 };
    });
    const Icon = shown[2];
    return (
      <button key={g} type="button" aria-label={`${label}: ${shown[1]}`} title={`${shown[1]} (again, a right click or a hold for the others)`} aria-haspopup="true" aria-expanded={fly?.g === g} aria-pressed={!!inG}
        onClick={(e) => { if (flyHeld.current) { flyHeld.current = false; return; } if (inG) open(e.currentTarget); else pickTool(shown[0], g); }}
        onContextMenu={(e) => { e.preventDefault(); open(e.currentTarget); }}
        onPointerDown={(e) => { const el = e.currentTarget; window.clearTimeout(flyHold.current); flyHold.current = window.setTimeout(() => { flyHeld.current = true; open(el); }, 420); }}
        onPointerUp={() => window.clearTimeout(flyHold.current)} onPointerLeave={() => window.clearTimeout(flyHold.current)}
        className={railCls(!!inG)}>
        <Icon size={20} strokeWidth={1.75} /><span aria-hidden className="absolute bottom-1.5 right-1.5 h-1.5 w-1.5 bg-current opacity-50 [clip-path:polygon(100%_0,100%_100%,0_100%)]" />
      </button>
    );
  };
  const flyBack = () => railRef.current?.querySelector<HTMLElement>('[aria-expanded="true"]')?.focus();
  const railGap = <span aria-hidden className="mx-1 h-6 w-px shrink-0 bg-[var(--color-border)]" />;
  // The Add panel: docked, it stands beside the board (or, with no room there, along its bottom) and stays; else it is a pop-up over the toolbar.
  const addMode = !shown.addDocked ? "pop" : roomy ? "side" : "sheet", addOpen = !present && (addMode === "side" ? chrome && shown.add : addHere), addByHand = useRef(false);
  addOn.current = addOpen;
  const underSheet = addOpen && addMode === "sheet" ? ("hidden" as const) : undefined; // what the Add sheet covers is not tapped or tabbed to
  useEffect(() => { cardsHost.current?.toggleAttribute("inert", !!underSheet); }, [underSheet]); // the cards under the sheet are out of the tab order while it is open
  const showAdd = (on: boolean) => {
    addByHand.current = on;
    if (addMode !== "side") setAddHere(on);
    if (addMode === "side" ? shown.add !== on : !on && shown.add && !shown.addDocked) setApp({ boardAddShown: on });
    if (!on) wrapRef.current?.focus({ preventScroll: true });
  };
  useBackDismiss(addOpen && addMode !== "side", () => showAdd(false)); // these two close on Escape by their own keys
  useBackDismiss(chatList && narrow, () => setChatList(false));
  const dockAdd = () => { addByHand.current = true; setAddHere(true); setApp({ boardAddDocked: !shown.addDocked, boardAddShown: true }); };
  const addWas = useRef(shown.add);
  useEffect(() => { // the setting changed (the API, or another window): a pop-up follows it on the board in front; one left open last time doesn't come back
    if (addWas.current === shown.add) return;
    addWas.current = shown.add;
    if (!shown.addDocked && inView) setAddHere(shown.add);
  }, [shown.add]); // eslint-disable-line react-hooks/exhaustive-deps -- when it changes
  const addPicked = (key: string, row: string | undefined, to?: { x: number; y: number }) => {
    const cv = canvasRef.current;
    if (!cv) return;
    if (addMode === "pop") showAdd(false);
    wrapRef.current?.focus({ preventScroll: true }); // Ctrl+Z is the board's again
    if (to) addThing(key, row, board(at({ clientX: to.x, clientY: to.y })), "grip");
    else addThing(key, row, board({ x: cv.clientWidth / 2, y: addMode === "sheet" ? (over * uiK + cv.clientHeight * (1 - SHEET)) / 2 : cv.clientHeight / 2 }), "middle"); // what the sheet leaves in view
  };
  const CHAT_TOOL: [Tool, string, typeof Pen] = ["chat", "Chat (J): tap a spot, pick a zone, type, Enter", MessageSquarePlus], TEXT_TOOLS: [Tool, string, typeof Pen][] = [["text", "Text (T)", Type], ["note", "Sticky note (K)", StickyNote], ...(joined ? [] : [CHAT_TOOL])];
  const LOOK_TOOLS: [Tool, string, typeof Pen][] = [["laser", "Laser pointer (Q): a red dot to point with, nothing is drawn", Crosshair], ["pan", "Pan (hold Space)", Hand]];
  /** A phone's every tool, by name, for its More; and the one in hand when the bar has no button of its own for it. */
  const toolSets: [string, [Tool, string, typeof Pen][], string?][] = [["Draw and select", [["highlighter", "Highlighter", Highlighter], ...GROUPS.select!]], ["Words", TEXT_TOOLS], ["Shapes and arrows", GROUPS.shapes!, "shapes"], ["Connectors", GROUPS.link!, "link"], ["Measuring", GROUPS.measure!, "measure"], ["Graphs, maths, symbols and frames", GROUPS.insert!, "insert"], ["Point and move", LOOK_TOOLS]];
  const handTool = ["pen", "highlighter", "eraser"].includes(tool) ? undefined : toolSets.flatMap(([, l]) => l).find(([t]) => t === tool);
  const toolLists = toolSets.map(([name, l, g]): [string, More[]] => [name, l.map(([t, label, Icon]) => ({ label: label.split(/ \(|:|,/)[0]!, Icon, run: () => pickTool(t, g), on: tool === t }))]);
  const railTools = <>
        {railGroup("select", "Select")}
        {railTool("pen", "Pen (P)", Pen)}
        {railTool("highlighter", "Highlighter (H)", Highlighter)}
        {railTool("eraser", "Eraser (E, or flip the pen)", Eraser)}
        {railGap}
        {railGroup("shapes", "Shapes and arrows")}
        {TEXT_TOOLS.map((t) => railTool(...t))}
        {railGroup("link", "Connectors")}
        {railGroup("measure", "Measuring")}
        {railGroup("insert", "Graphs, maths, symbols and frames")}
        {railGap}
        {LOOK_TOOLS.map((t) => railTool(...t))}
  </>;
  const railEl = ( // one pill along the bottom; where it is too narrow it scrolls, its ends fading
    <div role="toolbar" aria-label="Board tools" aria-orientation="horizontal" className="mz-ink pointer-events-auto flex min-w-0 max-w-full items-center rounded-full bg-[var(--color-panel)] p-1.5">
      <div ref={railRef} onScroll={(e) => ends(e.currentTarget)} className="mz-ink-scroll flex min-w-0 items-center gap-1 overflow-x-auto">
        {railTools}
      </div>
      {railGap}
      <button type="button" aria-label="Add to the board" title="Add: chats, goals, widgets, windows, notes, maths" aria-haspopup="dialog" aria-expanded={addOpen} onClick={() => showAdd(!addOpen)}
        className={`flex h-11 shrink-0 items-center justify-center gap-1.5 rounded-full text-xs font-medium ${narrow ? "w-11" : "px-3.5"} ${addOpen ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-panel-hover)] text-[var(--color-text)]"}`}><Plus size={18} strokeWidth={2} />{!narrow && "Add"}</button>
        <EdgeTab inline side="bottom" what="tools" open onToggle={() => setApp({ boardToolsShown: false })} className="h-11 w-7 rounded-full" /> {/* outside the scroll: always in view, under the zoom bar's own fold chevron */}
    </div>
  );
  const picked = selN ? chosen() : [];
  const pickedIx = selN ? sel.current : [];
  const lineTools: string[] = ["radius", "diameter", "line", "arrow", "wire", "polyline", "force", "moment", "connector", "elbow", "dim", "angle"];
  const shapeCtx = picked.length ? picked.some((i) => i.t === "shape") : BOX_TOOLS.includes(tool) || lineTools.includes(tool);
  const closedCtx = picked.length ? picked.some((i) => i.t === "shape" && i.k !== "line" && i.k !== "arrow") : BOX_TOOLS.includes(tool) && tool !== "graph" && tool !== "symbol" && tool !== "frame";
  const inkCtx = picked.length ? picked.some(hasInk) : !["eraser", "pan", "laser", "select", "lasso", "note", "frame", "measure", "mpath", "marea"].includes(tool); // measuring draws nothing
  const sizeCtx = picked.length ? picked.some((i) => i.t === "stroke" || i.t === "shape") : tool === "pen" || tool === "highlighter" || shapeCtx;
  const textCtx = picked.length ? picked.some((i) => i.t === "text") : tool === "text";
  const noteCtx = picked.length ? picked.some((i) => i.t === "note") : tool === "note";
  const firstShape = picked.find((i): i is BoardShape => i.t === "shape");
  const firstInk = picked.find((i): i is BoardShape | (BoardStroke & { t: "stroke" }) => i.t === "shape" || i.t === "stroke");
  const styles = picked.length ? placesOf(picked).length < picked.length : inkCtx || sizeCtx || textCtx || noteCtx || tool === "eraser"; // with nothing to style (cards and widgets have no ink) the panel is not there
  const penCtx = (tool === "pen" || tool === "highlighter") && !picked.length, markerCtx = firstInk ? firstInk.t === "stroke" && !!firstInk.e : tool === "highlighter";
  const opacityNow = firstInk ? firstInk.o ?? (markerCtx ? MARKER_O : 1) : markerCtx ? markerO : opacity;
  const colourNow = picked.length ? sharedInk(strokes.current, pickedIx) : colour;
  const onColour = (c: string, kept = false) => { if (picked.length) applyAll((all, k) => recolour(all, k, c)); pickColour(c, kept); };
  const onLook = (p: Look) => { if (picked.length) applyAll((all, k) => restyle(all, k, p)); };
  const FILLS = ["", "paper", "#eef1ff", "#e8f7ee", "#fff4e0", "#fde8e8", "#f3ebff", "ink"];
  const up = chrome && !present, phoneOn = up && phone && (shown.tools || shown.bottom), toolsOn = up && !phone && shown.tools, topOn = up && !phone && shown.top, bottomOn = up && !phone && shown.bottom;
  // The tool strip is at the bottom in the middle: between the zoom bar and the pages when the three fit on one line, else on a line of its own under them.
  // On a phone the pages go up under the top bar. `under` and `over`: how far the bars reach in from the bottom and the top.
  const soundOut = sound.ms !== null || sound.mode === "recording"; // there is something to stop, play or delete
  const toolH = 56, rowNow = toolsOn && bottomOn && inRow && !compact;
  const barsH = bottomOn ? (compact && !narrow ? barH * 2 + 6 : barH) : 0;
  const under = EDGE + (phoneOn ? toolH + (soundOut ? cell + 16 : 0) : rowNow ? Math.max(barsH, toolH) : barsH + (toolsOn ? toolH + (barsH ? 6 : 0) : 0)), over = phone ? EDGE : EDGE + barH + (narrow && bottomOn ? barH + 4 : 0);
  const inKey = cards.current?.inKey, inAsks = !!inKey && needs.some((r) => r.key === inKey) && inKey;
  useEffect(() => { // the card you are in starts to ask while its buttons are out of sight: it comes whole into view, once they are drawn
    if (!inAsks) return;
    const id = window.setTimeout(() => {
      const row = cardsHost.current?.querySelector('.mz-gc-live[data-in="1"] [data-approval-answer]');
      if (cards.current?.inKey === inAsks && !(row && reachable(row))) keepIn.current();
    }, 300);
    return () => window.clearTimeout(id);
  }, [inAsks]);
  const addPanel = addOpen && (
    <AddPanel key={addMode} groups={addList()} mode={addMode} focus={addByHand.current} onClose={() => showAdd(false)} onDock={dockAdd} onPick={(c, row, to) => addPicked(c.key, row?.id, to)}
      sizeOf={(c, row) => { const z = view.current.z, [w, h] = addSize(c.key, row?.id); return c.key === "page" ? null : { w: w * z, h: h * z, zoom: z }; }}
      style={addMode === "pop" ? { ...(tight && !phone && { left: "auto", right: EDGE, width: "min(368px, 48%)" }), /* beside what is on the board, where there is little of it */ bottom: under + 6, maxHeight: `min(${tight && !phone ? 640 : 480}px, calc(100% - ${under + over * uiK + 8}px))` } : addMode === "sheet" ? { height: `${SHEET * 100}%` } : uiK === 1 ? undefined : { zoom: uiK }} />
  );
  /** Which ends of the scrolling tool strip have more past them. */
  const ends = (el: HTMLElement) => { el.toggleAttribute("data-l", el.scrollLeft > 1); el.toggleAttribute("data-r", el.scrollLeft + el.clientWidth < el.scrollWidth - 1); };
  useEffect(() => { // the tool in hand is in sight on a strip that scrolls (a key or the ring may pick one that is not)
    const r = railRef.current, b = r?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (!r || !b || r.scrollWidth <= r.clientWidth) return;
    const R = r.getBoundingClientRect(), B = b.getBoundingClientRect(), by = B.left < R.left + 20 ? B.left - R.left - 24 : B.right > R.right - 20 ? B.right - R.right + 24 : 0;
    if (by) r.scrollBy({ left: by / uiK, behavior: smoothScroll() });
  }, [tool, uiK]);
  useEffect(() => { // whether the tool strip, the zoom bar and the pages fit on one line, measured as they change size
    const w = wrapRef.current;
    if (!w) return;
    const bars = () => [railRef.current, w.querySelector<HTMLElement>('[role="toolbar"][aria-label="Zoom"]'), narrow ? null : w.querySelector<HTMLElement>('[role="group"][aria-label="Pages"]')] as const;
    const check = () => {
      const [rail, zoom, pg] = bars(), W = w.clientWidth / ui.current - 16, t = rail ? rail.scrollWidth - rail.clientWidth + rail.parentElement!.offsetWidth - 12 : 0, /* the strip with its ends and Add */ side = Math.max(zoom?.scrollWidth ?? 0, pg?.scrollWidth ?? 0);
      setInRow(t + 12 + 2 * (side + 12) <= W);
      if (rail) ends(rail);
    };
    const ro = new ResizeObserver(check);
    for (const e of [w, ...bars()]) if (e) ro.observe(e);
    return () => ro.disconnect();
  }, [toolsOn, bottomOn, narrow, compact]);
  const panelOpen = up && styles && (compact ? styleHere : shown.style) && !(phone && !drawing && !picked.length);
  const detailsOn = shown.more && !detailsAway;
  const foldPanel = (open: boolean) => (compact ? setStyleHere(open) : setApp({ boardStyleShown: open }));
  const soundBit = sound.mode === "recording" ? (
          <button type="button" aria-label="Stop recording" title="Stop recording" onClick={sound.stop} className="flex items-center gap-1 rounded text-[var(--color-danger-ink,#e5484d)]"><Mic className="animate-pulse" /><span className="text-xs">Recording</span></button>
        ) : sound.ms === null ? (
          <button type="button" aria-label="Record sound" title="Record sound while you draw; playback replays the strokes in time with it" onClick={() => void sound.start()}
            className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Mic /></button>
        ) : (
          <span role="group" aria-label="Recording" className="flex items-center gap-0.5">
            <button type="button" aria-label={sound.mode === "playing" ? "Pause replay" : "Play the recording"} title={sound.mode === "playing" ? "Pause" : "Play the sound and replay the drawing"} onClick={() => (sound.mode === "playing" ? sound.pause() : playSound())}
              className="rounded text-[var(--color-accent)]">{sound.mode === "playing" ? <Pause /> : <Play />}</button>
            {sound.mode !== "idle" && (
              <>
                <input type="range" aria-label="Replay position" min={0} max={sound.ms} value={Math.min(sound.pos, sound.ms)} onChange={(e) => sound.seek(Number(e.target.value))} className="w-24" />
                <button type="button" aria-label="Stop the replay" title="Stop and show the whole board" onClick={sound.finish} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><X /></button>
              </>
            )}
            <span className="text-xs tabular-nums text-[var(--color-text-muted)]">{clock(sound.mode === "idle" ? sound.ms : sound.pos)}</span>
            <button type="button" aria-label="Delete the recording" title="Delete the recording (the strokes stay)" onClick={async () => { if (await askFirst({ name: "Recording", detail: "The sound can't be brought back. What you drew stays." })) void sound.remove(); }} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Trash2 /></button>
          </span>
        );
  const foldTop = <EdgeTab inline side="top" what="board actions" open onToggle={() => setApp({ boardTopShown: false })} className="" />;
  // One panel at a time where there is little room: what is opened puts away what was out.
  const out: BoardPanels = { style: panelOpen && detailsOn, paper: paperMenu, pdf: !!pdf, flowchart: !!flow, calc: calc !== null, side: !!panel, add: addOpen && addMode === "pop", find: !!find, more: !!moreOpen };
  const outWas = useRef(out), outKey = Object.values(out).join();
  useEffect(() => {
    const go = tight ? giveWay(outWas.current, out) : [];
    outWas.current = out;
    const shut: Record<keyof BoardPanels, () => void> = { style: () => setDetailsAway(true), paper: () => setPaperMenu(false), pdf: () => setPdf(null), flowchart: () => setFlow(null), calc: () => setCalc(null), side: () => setPanel(null), add: () => showAdd(false), find: () => setFind(null), more: () => setMoreOpen(false) };
    go.forEach((k) => shut[k]());
  }, [outKey, tight]); // eslint-disable-line react-hooks/exhaustive-deps -- when one opens or closes
  useEffect(() => { setDetailsAway(tight); }, [tight]); // set to show and little room: behind its button until asked for
  clear.current = () => {
    const at = up && wrapRef.current?.getBoundingClientRect();
    if (!at) return { l: 0, t: 0, r: 0, b: 0 };
    const reach = (q: string, f: (b: DOMRect) => number) => { const b = wrapRef.current!.querySelector(q)?.getBoundingClientRect(); return b?.width ? Math.max(0, f(b)) + 8 : 0; };
    const style = (f: (b: DOMRect) => number) => reach('aside[aria-label="Style"]', f); // at the right; on a phone across the bottom
    return { l: 0, t: (over + (needs.length && !narrow ? 34 : 0)) * uiK, r: phone ? 0 : style((b) => at.right - b.left), b: Math.max(under * uiK, phone ? style((b) => at.bottom - b.top) : 0) };
  };
  useEffect(() => reopen.current(), [up, under, over, needs.length > 0, narrow]); // eslint-disable-line react-hooks/exhaustive-deps -- a board that opened before the bars were measured opens clear of them
  const line = roomLine(room, refused);
  /** Raise the size limit to the next step that holds the board (0: the next step above this limit) and save what was refused. */
  const raiseNow = (to = line?.raise ?? 0) => {
    const next = to || raiseTo(room?.limit ?? 24, room?.bytes ?? 0);
    void useApp.getState().setAppSettings({ boardMaxMb: next }).then(() => { setRoom((r) => r && { ...r, limit: next }); setRefused(null); void save(); });
  };
  const roomBar = (line || slow) && (
    <p role="status" data-board-room className="mz-ink pointer-events-auto mb-1 max-w-full rounded-2xl bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text-muted)]">
      {line ? line.text : `Saving is slow: this board is ${mb(room?.bytes ?? 0)} MB.`}
      {line && <button type="button" className="ml-2 font-medium text-[var(--color-accent)]" onClick={() => raiseNow()}>{line.full && line.raise ? `Raise to ${line.raise} MB` : "Raise limit"}</button>}
      {!line && <button type="button" className="ml-2 font-medium text-[var(--color-accent)]" onClick={() => setPanel("info")}>Board info</button>}
    </p>
  );
  const pageStrip = (down = false) => <div className="min-w-0 max-w-full">{roomBar}<PageStrip brief={narrow || (tight && !compact)} down={down} pages={pages} cur={curN} hasItems={selN >= 0 && strokes.current.length > 0} onGo={(i) => goPage(i)} onAdd={() => addPage()} onRename={renamePage} onMove={movePage} onReorder={reorderPage} thumb={pageThumb} onDelete={deletePage} /></div>;
  const fewActions = tight; // the top bar's less used buttons sit behind More
  const act = (label: string, Icon: More["Icon"], run: () => void, more: Partial<More> = {}): More => ({ label, Icon, run, ...more });
  const boardMore: More[] = [ // the top bar's, by name
    act("Record a meeting", NotebookPen, openNotebook),
    act("Present", Presentation, () => startPresent(), { hint: "F5" }),
    act("Export", ImageDown, () => setExportOn(true)),
    ...(phoneStandalone() ? [] : [act("PDF pages", FileText, () => setPdf((p) => (p ? null : { path: "", pages: "1" })), { on: !!pdf })]),
    act("Flowchart", Workflow, () => toggleFlow(), { on: !!flow }),
    act("Calculator", Calculator, toggleCalc, { on: calc !== null }),
    ...(sound.ms === null && sound.mode !== "recording" ? [act("Record sound", Mic, () => void sound.start())] : []),
    act("History", History, () => setPanel((p) => (p ? null : "history")), { on: panel === "history" }),
  ];
  const zoomMore: More[] = [ // the zoom bar's
    act("Paper", Grid3x3, () => setPaperMenu((m) => !m), { on: paperMenu }),
    act("Ruler", Ruler, () => toggleStencil("ruler"), { on: stencilOn === "ruler" }),
    act("Protractor", Gauge, () => toggleStencil("protractor"), { on: stencilOn === "protractor" }),
    act("Write large", PenLine, toggleStrip, { on: stripOn }),
    act("Hide the panels", Expand, () => setApp({ boardClear: true }), { hint: `${MOD_KEY}\\` }),
  ];
  const canTouch = coarse || navigator.maxTouchPoints > 0, touchPans = shown.touch === "pan" || (shown.touch !== "draw" && fingerPans());
  const fingerTurn = () => { const boardTouch = touchPans ? "draw" : "pan"; setApp({ boardTouch }); setNote(boardTouch === "pan" ? "One finger moves the board now, and a pen draws" : "One finger draws now; two move the board"); };
  if (canTouch) zoomMore.splice(1, 0, act("Finger draws", Pointer, fingerTurn, { on: !touchPans }));
  const barMore = (where: "top" | "bottom", items: More[]) => (
    <div className="relative flex">
      <button type="button" aria-label="More" title={`More: ${items.map((x) => x.label.toLowerCase()).join(", ")}`} aria-haspopup="menu" aria-expanded={moreOpen === where} onClick={() => setMoreOpen((m) => (m === where ? false : where))}
        className={`rounded ${moreOpen === where || items.some((x) => x.on && x.label !== "Finger draws") ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><MoreHorizontal /></button>
      {moreOpen === where && <MoreMenu items={items} up={where === "bottom"} onClose={() => { setMoreOpen(false); wrapRef.current?.focus({ preventScroll: true }); }} />}
    </div>
  );
  const fingerWords = !narrow && (compact || !tight || !coarse);
  const head = (t: string) => <h4 className="mb-1.5 mt-3 text-2xs font-semibold text-[var(--color-text-muted)] first:mt-0">{t}</h4>;
  /** A slider as the original's: its name, its value, the track. One that changes what is chosen is a single undo step, taken as it is let go. */
  const slider = (label: string, shows: string, r: { min: number; max: number; step: number; value: number }, set: (v: number) => void) => (
    <label className="mt-3 flex flex-col gap-1 text-[var(--color-text-muted)]">
      <span className="flex justify-between">{label}<span className="tabular-nums">{shows}</span></span>
      <input type="range" aria-label={label} aria-valuetext={shows} {...r} onChange={(e) => set(Number(e.target.value))}
        onPointerUp={endTrial} />
    </label>
  );
  const tryLook = (p: Look) => tryOut(restyle(strokes.current, pickedIx, p));
  const check = (label: string, on: boolean, set: (on: boolean) => void) => (
    <label className="flex cursor-pointer items-center gap-2 py-1 coarse:min-h-9"><input type="checkbox" checked={on} onChange={(e) => set(e.target.checked)} />{label}</label>
  );
  /** The original's Calibrate: a length on the board is really … (a number, or with mm, cm, m or in) sets the board's scale. */
  const calibrateForm = (len: number, label: string) => {
    const m = metaRef.current;
    const set = (text: string) => {
      const u = calibrate(len, text, m);
      if (!u) { setNote("Type the length this line really is"); return; }
      setBoard(u); setNote(`Scale set: 1 board unit = ${+u.scale.toPrecision(4)} ${u.unit}`);
    };
    return (<>
      {head("Calibrate scale")}
      <form className="flex flex-col gap-1" onSubmit={(e) => { e.preventDefault(); set(new FormData(e.currentTarget).get("real") as string); }}>
        <input name="real" aria-label="Its real length" title="Its real length: a number, or with mm, cm, m or in" key={`${len}-${m.unit}-${m.scale}`} defaultValue={m.unit === "px" ? "" : fmtLen(len, m)} placeholder="e.g. 2.5 m"
          onKeyDown={(e) => e.stopPropagation()} className="w-24 min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
        <button type="submit" className="rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)]">{label}</button>
      </form>
    </>);
  };
  const swatch = (c: string, on: boolean, label: string, pick: () => void) => (
    <button key={c || "none"} type="button" aria-label={label} title={label} aria-pressed={on} onClick={pick}
      className={`h-5 w-5 shrink-0 rounded-full border-2 coarse:h-7 coarse:w-7 ${on ? "border-[var(--color-accent)]" : "border-transparent"}`}>
      <span className="block h-full w-full rounded-full border border-[var(--color-border)]" style={{ background: c === "ink" ? "var(--color-text)" : c === "paper" ? "var(--color-bg)" : c || "transparent", ...(c ? {} : { backgroundImage: "linear-gradient(135deg, transparent 45%, var(--color-danger,#e5484d) 45%, var(--color-danger,#e5484d) 55%, transparent 55%)" }) }} />
    </button>
  );
  /** A colour in the style column: the chosen one ringed in itself. */
  const inkDot = (c: string, on: boolean, label: string, pick: () => void) => (
    <button key={c} type="button" aria-label={label} title={label} aria-pressed={on} onClick={pick} className="group grid h-8 w-10 shrink-0 place-items-center rounded-full coarse:h-9">
      <span className={`block h-[22px] w-[22px] rounded-full transition-transform group-hover:scale-110 coarse:h-[26px] coarse:w-[26px] ${on ? "shadow-[0_0_0_2px_var(--color-panel),0_0_0_4px_var(--dot)]" : "shadow-[inset_0_0_0_1px_color-mix(in_srgb,var(--color-text)_18%,transparent)]"}`}
        style={{ background: "var(--dot)", "--dot": c === "ink" ? "var(--color-text)" : c } as React.CSSProperties} />
    </button>
  );
  const segCls = (on: boolean) => `flex-1 rounded-md px-1.5 py-1 coarse:min-h-9 ${on ? "bg-[var(--color-panel)] font-medium text-[var(--color-text)] shadow-[0_1px_2px_rgb(0_0_0/0.18),0_0_0_1px_color-mix(in_srgb,var(--color-border)_70%,transparent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`;

  return (
    <>
    <div className="flex min-h-0 flex-1"> {/* the board, and the Add panel when it is docked beside it */}
    <div ref={wrapRef} data-board-tab={boardId} tabIndex={0} role="group" aria-label={`Board ${titleRef.current}. Full stop and comma pick items; tools are above; all shortcuts are in the keyboard shortcuts list.`} onKeyDown={onKey} onPaste={onPaste}
      onPointerDownCapture={(e) => { const t = e.target as HTMLElement; if (ctx && !t.closest("[data-board-menu]")) setCtx(null); if (noteMenu && !t.closest("[data-board-menu]")) setNoteMenu(null); if (moreOpen && !t.closest('[data-board-more], [aria-label="More"]')) setMoreOpen(false); if (tight && detailsOn && t === canvasRef.current) setDetailsAway(true); if (chatList && t === canvasRef.current) setChatList(false); if (fly && !t.closest('[role="menu"], [aria-haspopup="true"]')) setFly(null); if (addOpen && addMode === "pop" && !t.closest('[data-board-add], [aria-haspopup="dialog"]')) showAdd(false); }}
      onKeyUp={(e) => { if (elsewhere(e) || (e.target as HTMLElement).closest?.(".mz-gc-live, .mz-gc-start, .mz-nb, .fe")) return; if (e.key === " " && spaceRef.current) { spaceRef.current = false; setSpace(false); } }}
      onBlur={() => { if (spaceRef.current) { spaceRef.current = false; setSpace(false); } }}
      onDragOver={(e) => { const t = e.dataTransfer.types; if (t.includes("text/plain") || t.includes("Files")) e.preventDefault(); }}
      onDrop={(e) => {
        if ((e.target as HTMLElement).closest?.(".mz-gc-live, .mz-gc-start, .fe")) return; // files dropped on the chat in a card are the chat's
        const w = e.dataTransfer.getData("text/plain");
        if (isFlowchart(w)) { e.preventDefault(); void addFlowchart(w); return; }
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        const [x, y] = board(at(e)), { files, paths } = splitDrop(e.dataTransfer); // pictures land where dropped, as the original
        const sound = files.find((f) => f.type.startsWith("audio/") || /\.(wav|mp3|m4a|aac|flac|ogg|opus)$/i.test(f.name)), onto = sound && [...strokes.current].reverse().find((it): it is BoardNotebook => it.t === "notebook" && within(it, x, y, 0));
        if (sound && onto) { cards.current?.noteOn(onto)?.take(sound); return; }
        if (sound) { setNote("To keep a recording here, drop it on a notebook's card: Add, New notebook puts one on the board."); return; }
        files.filter((f) => f.type.startsWith("image/")).forEach((f, k) => { const r = new FileReader(); r.onload = () => addImage(String(r.result), [x + k * 24, y + k * 24]); r.readAsDataURL(f); });
        const pdfs = files.some((f) => f.type === "application/pdf" || /\.pdf$/i.test(f.name));
        if (!pdfs && !files.some((f) => f.type.startsWith("image/"))) setNote("A board takes pictures and PDF files.");
        if (pdfs) void paths.then(({ paths: ps }) => { // a PDF: the pages panel opens with it, to pick which pages
          const p = ps.find((q) => /\.pdf$/i.test(q.path))?.path;
          if (p && !phoneStandalone()) setPdf({ path: p, pages: "1" }); else setNote("This window can't read where a dropped PDF lives: use the PDF button.");
        });
      }}
      style={{ "--cell": `${cell}px`, "--ink-now": colour === "ink" ? "var(--color-text)" : colour, "--on-ink": colour === "ink" ? "var(--color-bg)" : inkOn(colour), ...(meta.paperColor ? { background: meta.paperColor, "--ink-paper": meta.paperColor, "--paper-ink": inkOn(meta.paperColor) } : {}) } as React.CSSProperties}
      // Its outline and ring are written out: Tailwind's own set variables of theirs, and with one of those on it Chromium styles every card again (35 ms with 30) each time the keys come or go.
      className={`overflow-clip bg-[var(--color-bg)] [outline:none] focus-visible:[box-shadow:inset_0_0_0_1px_var(--color-accent)] ${present ? "fixed inset-0 z-[70] m-0 h-full w-full border-0 p-0 text-[var(--color-text)]" : "relative min-h-0 min-w-0 flex-1"}`}>
      <p role="status" className="sr-only" data-board-said>{said}</p>
      <canvas
        ref={canvasRef}
        aria-label="Drawing board"
        className="absolute left-0 top-0"
        style={{ touchAction: "none", cursor: dropper ? "copy" : present ? (laserOn ? "none" : "crosshair") : tool === "laser" ? "none" : grabbing ? "grabbing" : space || tool === "pan" ? "grab" : tool === "eraser" ? "none" : "default" }} // the original's plain arrow for every tool; its eraser ring and laser dot are the pointer
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onLostPointerCapture={(e) => { if (pointers.current.has(e.pointerId) && e.pointerType !== "touch") letGo(); }}
        onPointerLeave={() => { hoverAt.current = null; if (snapMark.current && !pointers.current.size) { snapMark.current = null; redraw(); } if ((presenting.current && !swipe.current) || tool === "laser" || tool === "eraser") { laser.current = null; redraw(); } }}
        onContextMenu={onContextMenu}
        onDoubleClick={onDoubleClick}
      />
      <div aria-hidden className="pointer-events-none absolute inset-0 overflow-hidden"><div ref={mathLayer} className="absolute left-0 top-0 origin-top-left" /></div>
      <div ref={cardsHost} className="mz-gc-host" onFocus={focusSeen} />
      {askDialog}
      <div ref={emptyHost} aria-hidden className="pointer-events-none absolute left-0 top-0" />
      <canvas ref={overCv} aria-hidden className="pointer-events-none absolute left-0 top-0" width={0} height={0} />
      {liveCards.map((l) => createPortal( // the real chat in each card that has one ready; Esc gives the keys back (and glides back)
        <div className="mz-gc-live-in" onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented && !layerOpen()) { e.preventDefault(); e.stopPropagation(); leaveCard(true); } }}>
          {l.tab ? <WindowInCard tab={l.tab} chat={l.chat} /> : <ChatInCard chatId={l.chat} />}
        </div>, l.body, l.key))}
      {flowHosts.map((h) => createPortal(<BoardFlow host={h} board={flowBoard} openChat={openChat} renewed={renewAuto} made={(k, F) => { if (F) flows.current.set(k, F); else flows.current.delete(k); }} />, h.body, h.key))}
      {noteHosts.map((h) => createPortal(<NotebookCard host={h} board={noteBoard(h.key)} />, h.body, h.key))}
      {reviewCards.map((r) => createPortal( // the chat's own approval, question or review queue, or the goal's card; Esc gives the keys back
        <div className="mz-rc-in" onKeyDown={(e) => { if (e.key === "Escape" && !e.defaultPrevented && !layerOpen()) { e.preventDefault(); e.stopPropagation(); wrapRef.current?.focus({ preventScroll: true }); } }}>
          <ReviewBody kind={r.kind} chat={r.chat} card={r.card} settled={() => { if (r.chat) restage(r.chat); }} />
        </div>, r.body, r.key))}
      <canvas ref={inkCv} aria-hidden className="pointer-events-none absolute left-0 top-0" />
      <div ref={layerRef} data-board-controls className="mz-own-scale pointer-events-none absolute inset-0 z-10" style={uiK === 1 ? undefined : { zoom: uiK }}>
      {needs.length > 0 && !present && !narrow && ( // chats on the board waiting for you: each in turn, nearest first
        <button type="button" onClick={nextNeeding} {...asks} className="mz-gc-needs pointer-events-auto" title="Go to the next chat that needs you" aria-live="polite">
          <span aria-hidden className="mz-gc-needs-dot" /><NeedCount n={needs.length} asks={asks} />
        </button>
      )}
      {narrow && !phone && cardRows.length > 0 && !present && ( // a phone: a corner of its own opens the list of the board's chats
        <button type="button" onClick={() => setChatList((o) => !o)} {...asks} aria-expanded={chatList} className="mz-gc-needs mz-gc-corner pointer-events-auto" style={{ visibility: underSheet }} title="The chats on this board" aria-live="polite">
          {needs.length > 0 && <span aria-hidden className="mz-gc-needs-dot" />}{needs.length ? <NeedCount n={needs.length} asks={asks} /> : cardRows.length === 1 ? "1 chat" : `${cardRows.length} chats`}
        </button>
      )}
      {goalSheet && <GoalSheet goal={goalSheet} rows={cardRows} onClose={() => setGoalSheet(null)} onOpen={(c) => { setGoalSheet(null); openChat(c); }} />}
      {autoSheet && <FlowSheet key={autoSheet} id={autoSheet} renewed={(from, to) => { renewAuto(from, to); setAutoSheet(to.id); }} onClose={() => setAutoSheet(null)} onOpen={(c) => { setAutoSheet(null); openChat(c); }} />}
      {needSheet && <NeedsSheet chat={needSheet.chat} title={needSheet.title} onClose={() => setNeedSheet(null)} onOpen={() => { const c = needSheet.chat; setNeedSheet(null); openChat(c); }} />}
      {noteSheet && <Sheet title="Notebook" onClose={() => { setNoteSheet(null); wrapRef.current?.focus({ preventScroll: true }); }}><NotebookView id={noteSheet} it={strokes.current.find((it): it is BoardNotebook => it.t === "notebook" && it.notebook === noteSheet)} w={(wrapRef.current?.clientWidth ?? 390) / uiK - 16} h={(wrapRef.current?.clientHeight ?? 800) / uiK - 60} tier={2} board={noteBoard(noteHosts.find((h) => h.it.notebook === noteSheet)?.key ?? "")} sheet /></Sheet>}
      {noteMenu && <BoardMenu key={`${noteMenu.x},${noteMenu.y}`} x={noteMenu.x} y={noteMenu.y} model={noteMenu.model} big={coarseNow()} onClose={() => setNoteMenu(null)} />}
      <NotebookNow notes={notes} style={{ top: topOn || phone ? over + 8 : EDGE + 14, right: EDGE }} onGo={toNote} say={setNote} />
      {chatList && narrow && (() => { // needs you, working, the rest; a tap opens the chat full screen, Back comes back here
        const g = chatsByState(cardRows), row = (r: CardRow) => (
          <button key={r.key} type="button" data-state={r.state} className="mz-gc-row" onClick={() => { setChatList(false); if (r.chat && r.state === "needs" && (useApp.getState().pendingApprovalByChat[r.chat]?.length || useApp.getState().questionsByChat[r.chat]?.length)) setNeedSheet({ chat: r.chat, title: r.title }); else if (r.chat && r.state !== "gone") openChat(r.chat); else setNote(r.state === "gone" ? (phoneStandalone() ? "This chat is on your computer" : "This chat was deleted") : "A private chat: only its owner can open it"); }}>
            <span aria-hidden className="mz-gc-dot" /><span className="mz-gc-row-title">{r.title}</span><span className="mz-gc-row-word">{r.word}</span>
          </button>
        );
        return (
          <div role="dialog" aria-label="Chats on this board" className="mz-gc-list pointer-events-auto" style={phone ? { bottom: under + 6 } : undefined} onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape") setChatList(false); }}>
            {g.needs.length > 0 && <><div className="mz-gc-list-h">Needs you</div>{g.needs.map(row)}</>}
            {g.working.length > 0 && <><div className="mz-gc-list-h">Working</div>{g.working.map(row)}</>}
            {g.rest.length > 0 && <><div className="mz-gc-list-h">{g.needs.length || g.working.length ? "The rest" : "Chats"}</div>{g.rest.map(row)}</>}
            {places.some((p) => p.kind !== "chat") && <><div className="mz-gc-list-h">On this board</div>{places.map((p, i) => p.kind !== "chat" && (
              <button key={i} type="button" className="mz-gc-row" onClick={() => { setChatList(false); hopTo(i); }}><span aria-hidden className="mz-gc-dot" /><span className="mz-gc-row-title">{placeName(p)}</span><span className="mz-gc-row-word">{{ notebook: "Notebook", goal: "Goal", auto: "Automation", widget: "Widget", window: "Window", chat: "" }[p.kind]}</span></button>
            ))}</>}
          </div>
        );
      })()}
      {starter && (() => { // the Chat tool: a zone, a message, Enter
        const v = view.end, cv = canvasRef.current, W = (cv?.clientWidth ?? 800) / uiK, H = (cv?.clientHeight ?? 600) / uiK;
        const px = (starter.bx * v.z + v.x) / uiK, py = (starter.by * v.z + v.y) / uiK, x = Math.max(8, Math.min(px, W - 352));
        const y = py + 230 > H - 110 ? Math.max(8, py - 230) : py; // below the tap, or above it near the tools at the bottom
        return <ChatStarter key={`${starter.bx},${starter.by}`} x={x} y={y} narrow={narrow} with={starter.ask && askedWords(starter.ask)} onClose={() => { setStarter(null); wrapRef.current?.focus({ preventScroll: true }); }}
          onStart={(text, zone, more) => { const at = starter; setStarter(null); void startChat(text, zone, more, at); }} />;
      })()}
      {ctx && <BoardMenu key={`${ctx.x},${ctx.y}`} x={ctx.x / uiK} y={ctx.y / uiK} model={buildMenu(ctx)} held={ctx.held} big={coarseNow()} onClose={() => setCtx(null)} />}
      {addMode !== "side" && addPanel}
      {up && !toolsOn && !phoneOn && <EdgeTab side="bottom" what="tools" open={false} onToggle={() => setApp({ boardToolsShown: true })} style={{ bottom: under - EDGE }} className="left-1/2 -ml-6" />}
      {fly && toolsOn && (
        <div role="menu" aria-label="More tools" onPointerDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => {
            rovingKeyDown(e, "button");
            if (e.key !== "Escape" && e.key !== "Tab") return;
            e.stopPropagation();
            if (e.key === "Escape") flyBack();
            setFly(null);
          }}
          onClick={() => lastPress.key && flyBack()}
          ref={(el) => { flyRef.current = el; if (el) el.style.left = `${Math.max(8, Math.min(el.offsetParent!.clientWidth - el.offsetWidth - 8, fly.x - el.offsetWidth / 2))}px`; }}
          style={{ bottom: fly.y, "--pop-from": "50% 100%" } as React.CSSProperties}
          className="mz-ink mz-ink-pop pointer-events-auto absolute z-40 flex max-w-[min(480px,calc(100%-16px))] flex-wrap justify-center gap-1 rounded-[25.6px] bg-[var(--color-panel)] p-1.5">
          {GROUPS[fly.g]!.map(([t, label, Icon]) => (
            <button key={t} type="button" role="menuitemradio" aria-checked={tool === t} aria-label={label} title={label} onClick={() => pickTool(t, fly.g)} className={railCls(tool === t)}><Icon size={20} strokeWidth={1.75} /></button>
          ))}
          {fly.g === "link" && (
            <button type="button" role="menuitem" aria-label="Lay out as a tree" title="Lay out the selected item as a tree (Tab adds a child, Enter a sibling)" disabled={selN !== 1 || !bindableSel()} onClick={() => { setFly(null); void layoutTree(); }}
              className={`${railCls(false)} disabled:opacity-40`}><Network size={20} strokeWidth={1.75} /></button>
          )}
          {fly.g === "insert" && (
            <button type="button" role="menuitem" aria-label="Calc block" title="Calc block: text whose lines are sums, each answered beside it" onClick={() => { setFly(null); const cv = canvasRef.current!, [cx, cy] = board({ x: cv.clientWidth / 3, y: cv.clientHeight / 3 }); addCalcBlock(cx, cy); }}
              className={railCls(false)}><Equal size={20} strokeWidth={1.75} /></button>
          )}
        </div>
      )}
      {up && styles && !phone && !panelOpen && <EdgeTab side="right" what="style panel" open={false} onToggle={() => foldPanel(true)} className="right-0 top-1/2 -mt-6" />}
      {paperMenu && (
        <div role="group" aria-label="Paper" style={{ left: EDGE, right: phone ? EDGE : undefined, bottom: under + 6, "--pop-from": "0 100%" } as React.CSSProperties}
          className="mz-ink mz-ink-pop pointer-events-auto absolute z-20 flex max-w-[calc(100%-16px)] flex-col gap-1.5 rounded-2xl bg-[var(--color-panel)] p-3 text-xs">
          <div className="-mt-1 flex items-center justify-between"><p className="font-semibold text-[var(--color-text)]">Paper</p>
            <button type="button" aria-label="Close" onClick={() => setPaperMenu(false)} className="-mr-1 grid h-7 w-7 place-items-center rounded-lg text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:h-11 coarse:w-11"><X size={15} /></button></div>
          <div className="flex items-center gap-1">
            <span className="w-16 shrink-0 text-[var(--color-text-muted)]">Pattern</span>
            {PAPERS.map((p) => (
              <button key={p} type="button" aria-pressed={meta.paper === p} onClick={() => setBoard({ paper: p })}
                className={`rounded px-2 py-0.5 coarse:min-h-11 capitalize ${meta.paper === p ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{p}</button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-16 shrink-0 text-[var(--color-text-muted)]">Colour</span>
            {PAPER_COLOURS.map((c) => (
              <button key={c || "theme"} type="button" aria-label={c ? `Paper colour ${c}` : "Theme paper colour"} aria-pressed={meta.paperColor === c} onClick={() => setBoard({ paperColor: c })}
                className={`h-5 w-5 coarse:h-9 coarse:w-9 rounded-full border-2 ${meta.paperColor === c ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`} style={{ background: c || "var(--color-bg)" }} />
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-16 shrink-0 text-[var(--color-text-muted)]">Units</span>
            {(["px", "mm", "cm", "in"] as const).map((u) => (
              <button key={u} type="button" aria-pressed={meta.unit === u} onClick={() => setBoard({ unit: u, scale: +UNIT_PER_PX[u].toPrecision(6) })}
                className={`rounded px-2 py-0.5 coarse:min-h-11 ${meta.unit === u ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{u}</button>
            ))}
            {meta.unit !== "px" && (
              <label className="flex items-center gap-1 text-[var(--color-text-muted)]">1 unit =
                <input aria-label="Scale: board units to the unit" type="number" min="0" step="any" defaultValue={meta.scale} key={`${meta.unit}-${meta.scale}`}
                  onKeyDown={(e) => e.stopPropagation()} onBlur={(e) => { const v = Number(e.target.value); if (v > 0 && v !== meta.scale) setBoard({ scale: v }); }}
                  className="w-20 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 text-[var(--color-text)] outline-none focus:border-[var(--color-accent)]" />
                {meta.unit}
              </label>
            )}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-16 shrink-0 text-[var(--color-text-muted)]">One finger</span>
            {(["auto", "draw", "pan"] as const).map((t) => (
              <button key={t} type="button" aria-pressed={shown.touch === t} onClick={() => setApp({ boardTouch: t })} title={t === "auto" ? "Draws until you use a pen here, then pans" : undefined}
                className={`rounded px-2 py-0.5 coarse:min-h-11 ${shown.touch === t ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{t === "draw" ? "Draws" : t === "pan" ? "Pans" : "Automatic"}</button>
            ))}
          </div>
          <div className="flex items-center gap-1">
            <span className="w-16 shrink-0 text-[var(--color-text-muted)]" title="How widgets, windows, goals and automations look, on every board">Cards</span>
            {GRID_LOOKS.map(([k, name, what]) => (
              <button key={k} type="button" aria-pressed={cardsLook === k} title={what} onClick={() => useApp.getState().setTheme({ gridCards: k })}
                className={`rounded px-2 py-0.5 coarse:min-h-11 ${cardsLook === k ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}>{name}</button>
            ))}
          </div>
        </div>
      )}
      {panelOpen && (
        <div style={phone ? { left: EDGE, right: EDGE, bottom: under + 6 } : { top: over + (padOn ? 76 : 6), bottom: under + (padOn ? 76 : 6), right: EDGE }} className={`absolute z-10 flex items-center${phone ? " mz-ph-style" : ""}`}>
        <aside aria-label="Style" onKeyDown={(e) => e.stopPropagation()}
          onClick={(e) => { if (e.detail && (e.target as HTMLElement).matches('input[type="range"], input[type="checkbox"]')) wrapRef.current?.focus({ preventScroll: true }); }} // set by hand: the board's own keys go on working
          className={`pointer-events-none flex h-full min-h-0 items-center gap-2 text-xs`}>
        <div className={phone ? "contents" : "mz-ink pointer-events-auto flex max-h-full min-h-0 rounded-[26px] bg-[var(--color-panel)]"}>
        {detailsOn && (
        <div role="group" aria-label="Style details" style={{ "--pop-from": "100% 50%" } as React.CSSProperties} className={`mz-ink-pop pointer-events-auto flex max-h-full w-56 flex-col overflow-y-auto p-3 coarse:w-64 ${phone ? "mz-ink rounded-2xl bg-[var(--color-panel)]" : "border-r border-[var(--color-border)] pl-4"}`}>
          <p className="mb-2 text-xs font-semibold text-[var(--color-text)]">{picked.length ? (picked.length === 1 ? "Selected" : `${picked.length} selected`) : ({ pen: "Pen", highlighter: "Highlighter", eraser: "Eraser", text: "Text", note: "Sticky note", select: "Select", lasso: "Lasso", laser: "Laser pointer", pan: "Pan", measure: "Measure" } as Record<string, string>)[tool] ?? (shapeCtx ? "Shape" : "Style")}</p>
          {inkCtx && recent.length > 0 && (<>{head("Colours picked before")}<div className={FIVE} aria-label="Colours picked before">{recent.map((c) => swatch(c, colourNow === c, `Colour ${c}`, () => onColour(c)))}</div></>)}
          {closedCtx && (<>
            {head("Fill")}
            <div className={FIVE}>{FILLS.map((f) => swatch(f, (picked.length ? firstShape?.f ?? "" : fillIn) === f, f ? (f === "ink" ? "Fill with ink" : f === "paper" ? "Fill with the paper" : `Fill ${f}`) : "No fill", () => { setFillIn(f); onLook({ f }); }))}</div>
          </>)}
          {sizeCtx && slider("Opacity", `${Math.round(opacityNow * 100)}%`, { min: 0.1, max: 1, step: 0.05, value: opacityNow }, (v) => { (markerCtx ? setMarkerO : setOpacity)(v); if (picked.length) tryLook({ o: v }); })}
          {penCtx && (<>
            {tool === "pen" && slider("Pressure", percentOr(shown.pressure, "Off"), { min: 0, max: 0.95, step: 0.05, value: shown.pressure }, (v) => setApp(pressurePatch(v)))}
            {tool === "pen" && shown.pressure > 0 && (
              <div role="group" aria-label="How hard you press, on this board" title="How hard you press, on this board" className="mt-1.5 flex rounded-lg bg-[var(--color-bg)] p-0.5">
                {PRESSURES.map((p) => <button key={p} type="button" aria-pressed={meta.pressure === p} onClick={() => setBoard({ pressure: p })} className={`capitalize ${segCls(meta.pressure === p)}`}>{p}</button>)}
              </div>
            )}
            {slider("Smoothing", percentOr(shown.smooth, "Off"), { min: 0, max: 1, step: 0.05, value: shown.smooth }, (boardSmoothing) => setApp({ boardSmoothing }))}
          </>)}
          {penCtx && tool === "pen" && (<>
            {head("Behaviour")}
            {check("Hold to snap shapes", shown.hold > 0, (on) => { if (!on) holdWas.current = shown.hold; setApp({ boardHoldMs: on ? holdWas.current : 0 }); })}
            {check("Scribble to erase", shown.scribble, (boardScribbleErase) => setApp({ boardScribbleErase }))}
            {check("Chisel nib", nib === "chisel", (on) => setNib(on ? "chisel" : "round"))}
          </>)}
          {shapeCtx && (<>
            {head("Line")}
            <div className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([0, 1, 2, 3, 4] as const).map((d) => (
                <button key={d} type="button" aria-label={["Solid", "Dashed", "Dotted", "Centre line", "Hidden line"][d]} title={["Solid", "Dashed", "Dotted", "Centre line (dash-dot)", "Hidden line"][d]} aria-pressed={(picked.length ? firstShape?.dash ?? 0 : dashIn) === d}
                  onClick={() => { setDashIn(d); onLook({ dash: d }); }} className={segCls((picked.length ? firstShape?.dash ?? 0 : dashIn) === d)}>
                  <svg viewBox="0 0 24 8" className="h-2 w-full" aria-hidden><line x1="1" y1="4" x2="23" y2="4" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeDasharray={["", "5 3.5", "0.1 4", "8 3 0.1 3", "2.5 3"][d]} /></svg>
                </button>
              ))}
            </div>
          </>)}
          {picked.length > 0 && firstShape && firstShape.k !== "line" && firstShape.k !== "arrow" && (<>
            {head("Hatching")}
            <div role="radiogroup" aria-label="Hatching" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]", { select: true })} className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([[false, "No hatching", ""], [true, "Hatched", "M4 12l8-8M4 20L20 4M12 20l8-8"], ["back", "Hatched the other way", "M12 4l8 8M4 4l16 16M4 12l8 8"], ["cross", "Cross-hatched", "M4 12l8-8M4 20L20 4M12 20l8-8M12 4l8 8M4 4l16 16M4 12l8 8"]] as const).map(([v, label, d]) => (
                <button key={String(v)} type="button" role="radio" aria-label={label} title={label} aria-checked={(firstShape.hatch ?? false) === v} tabIndex={(firstShape.hatch ?? false) === v ? 0 : -1} onClick={() => onLook({ hatch: v })} className={segCls((firstShape.hatch ?? false) === v)}>
                  <svg viewBox="0 0 24 24" className="mx-auto h-4 w-4" fill="none" stroke="currentColor" aria-hidden><rect x="4" y="4" width="16" height="16" rx="1.5" strokeWidth="1.6" />{d && <path d={d} strokeWidth="1.3" />}</svg>
                </button>
              ))}
            </div>
          </>)}
          {picked.length > 0 && firstShape && (firstShape.k === "line" || firstShape.k === "arrow") && (firstShape.k === "arrow" ? firstShape.he !== "none" || (firstShape.hs ?? "none") !== "none" : (firstShape.he ?? "none") !== "none" || (firstShape.hs ?? "none") !== "none") && (<>
            {head("Head size")}
            <div role="radiogroup" aria-label="Head size" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]", { select: true })} className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([[0.7, "S"], [1, "M"], [1.4, "L"], [2, "XL"]] as const).map(([v, label], i, all) => (
                <button key={v} type="button" role="radio" aria-label={`Head size ${label}`} aria-checked={(firstShape.hz ?? 1) === v} tabIndex={rovingTab((firstShape.hz ?? 1) === v, i, all.some(([x]) => x === (firstShape.hz ?? 1)))} onClick={() => onLook({ hz: v })} className={segCls((firstShape.hz ?? 1) === v)}>{label}</button>
              ))}
            </div>
          </>)}
          {picked.some((it) => it.t === "shape" && it.cv) && ( // as the original's: a bent line straightens again
            <button type="button" className="mt-3 w-full rounded-lg bg-[var(--color-bg)] px-2 py-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              onClick={() => applyAll((all, ix) => all.map((it, i) => (ix.includes(i) && it.t === "shape" && it.cv ? { ...it, cv: undefined } : it)))}>Straighten</button>
          )}
          {(picked.length ? firstShape?.k === "rect" : tool === "rect") && (() => { const v = picked.length ? firstShape?.rr ?? 0 : corners; return slider("Corners", `${v}`, { min: 0, max: 40, step: 1, value: v }, (rr) => { setCorners(rr); if (picked.length) tryLook({ rr }); }); })()}
          {textCtx && (<>
            {head("Text size")}
            <div className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([[14, "S"], [20, "M"], [30, "L"], [46, "XL"]] as const).map(([v, l]) => {
                const on = (picked.length ? (picked.find((i) => i.t === "text") as { size?: number } | undefined)?.size : textSize) === v;
                return <button key={v} type="button" aria-label={`Text size ${l}`} aria-pressed={on} onClick={() => { setTextSize(v); if (picked.length) applyAll((all, k) => all.map((it, n) => (k.includes(n) && it.t === "text" ? { ...it, size: v } : it))); }} className={segCls(on)}>{l}</button>;
              })}
            </div>
            {head("Font")}
            <div className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([[undefined, "Clean"], ["hand", "Hand"]] as const).map(([v, l]) => {
                const on = (picked.length ? (picked.find((i) => i.t === "text") as { font?: string } | undefined)?.font : textFont) === v;
                return <button key={l} type="button" aria-pressed={on} style={v ? { fontFamily: HAND_FONT } : undefined} onClick={() => { setTextFont(v); if (picked.length) applyAll((all, k) => all.map((it, n) => { if (!k.includes(n) || it.t !== "text") return it; const { font: _f, ...rest } = it; return v ? { ...rest, font: v } : rest; })); }} className={segCls(on)}>{l}</button>;
              })}
            </div>
            {head("Align")}
            <div className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([[undefined, "Left"], ["c", "Centre"], ["r", "Right"]] as const).map(([v, l]) => {
                const on = (picked.length ? (picked.find((i) => i.t === "text") as { al?: string } | undefined)?.al : textAl) === v;
                return <button key={l} type="button" aria-pressed={on} onClick={() => { setTextAl(v); if (picked.length) applyAll((all, k) => all.map((it, n) => { if (!k.includes(n) || it.t !== "text") return it; const { al: _a, ...rest } = it; return v ? { ...rest, al: v } : rest; })); }} className={segCls(on)}>{l}</button>;
              })}
            </div>
          </>)}
          {noteCtx && (<>
            {head("Note")}
            <div className="flex flex-wrap gap-1">
              {NOTE_COLOURS.map((c) => (
                <button key={c} type="button" aria-label={`Note colour ${c}`} aria-pressed={noteColour === c} onClick={() => pickNoteColour(c)}
                  className={`h-5 w-5 rounded-md border-2 ${noteColour === c ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`} style={{ background: c }} />
              ))}
            </div>
          </>)}
          {!picked.length && tool === "measure" && measured && (() => { // the original's measure panel: the reading, Pin to board, Clear, and Calibrate from it
            const [x1, y1, x2, y2] = measured, m = metaRef.current, len = Math.hypot(x2 - x1, y2 - y1);
            const clear = () => { setMeasured(null); shapeDraft.current = null; setNote(null); redraw(); };
            return (<>
              {head("Result")}
              <div className="flex flex-col gap-0.5"><b className="text-sm">{fmtLen(len, m)}</b><span className="text-[var(--color-text-muted)]">at {((Math.atan2(-(y2 - y1), x2 - x1) * 180) / Math.PI).toFixed(1)}°</span></div>
              <div className="mt-1.5 flex gap-1">
                <button type="button" onClick={() => { commit(attachDim([...strokes.current, { t: "dim", c: "ink", w: 1.5, x1, y1, x2, y2, off: -22 }], strokes.current.length, 8 / view.current.z)); clear(); }} className="rounded bg-[var(--color-accent-fill)] px-2 py-0.5 text-[var(--color-on-accent)]">Pin to board</button>
                <button type="button" onClick={clear} className="rounded border border-[var(--color-border)] px-2 py-0.5">Clear</button>
              </div>
              {calibrateForm(len, "Set scale from this reading")}
            </>);
          })()}
          {picked.length === 1 && ((picked[0]!.t === "shape" && (picked[0]!.k === "line" || picked[0]!.k === "arrow") && !picked[0]!.r && !picked[0]!.cv) || picked[0]!.t === "dim") && (() => { // the original's Calibrate: this line is really … (not a bent one, as there)
            const it = picked[0] as { x1: number; y1: number; x2: number; y2: number };
            return calibrateForm(Math.hypot(it.x2 - it.x1, it.y2 - it.y1), "Set scale from this line");
          })()}
          {picked.length === 1 && picked[0]!.t === "symbol" && (() => { // the original's symbol panel: its label, and Change to
            const it = picked[0] as Extract<BoardItem, { t: "symbol" }>;
            return (<>
              {head(defOf(it.kind).label)}
              <button type="button" onClick={() => startEdit(sel.current[0]!)} className="rounded border border-[var(--color-border)] px-2 py-1 text-left hover:bg-[var(--color-panel-hover)]">{it.s || "Add a label"}</button>
              {head("Change to")}
              {SYM_GROUPS.map(([g, , title]) => (
                <div key={g} role="group" aria-label={title} className="mb-1 flex flex-wrap gap-0.5">
                  {ORDER.filter((k) => SYMBOLS[k]!.group === g).map((k) => <SymbolButton key={k} kind={k} on={defOf(it.kind) === SYMBOLS[k]} onPick={() => applyAll((all, ks) => all.map((x, n) => (ks.includes(n) && x.t === "symbol" ? swapKind(x, k) : x)))} />)}
                </div>
              ))}
            </>);
          })()}
          {penCtx && (<>
            {head("Pen setups")}
            <div className="flex flex-col gap-0.5">
              {pens.map((q, n) => (
                <button key={q.id} type="button" aria-pressed={isPen(q, tool, colour, Math.max(0, SIZES.indexOf(size)))} onClick={() => usePen(q)}
                  className="flex items-center gap-2 rounded px-1.5 py-1 text-left coarse:min-h-10 hover:bg-[var(--color-panel-hover)] aria-pressed:text-[var(--color-accent)]">
                  <span className="h-3.5 w-3.5 shrink-0 rounded-full border border-[var(--color-border)]" style={{ background: q.colour === "ink" ? "var(--color-text)" : q.colour }} />
                  <span className="min-w-0 flex-1 truncate">{q.name}</span><span className="text-[var(--color-text-muted)]">Alt+{n + 1}</span>
                </button>
              ))}
              <button type="button" aria-label="Keep this pen" onClick={keepPen} className="flex items-center gap-2 rounded px-1.5 py-1 text-left coarse:min-h-10 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"><BookmarkPlus size={14} />Keep this pen</button>
            </div>
          </>)}
          {tool === "eraser" && !picked.length && (<>
            {head("Eraser")}
            <div className="flex rounded-lg bg-[var(--color-bg)] p-0.5">
              {([["object", "Whole strokes"], ["partial", "Part of a stroke"]] as const).map(([v, l]) => (
                <button key={v} type="button" aria-pressed={(shown.eraser ?? "object") === v} onClick={() => void useApp.getState().setAppSettings({ boardEraser: v })} className={segCls((shown.eraser ?? "object") === v)}>{l}</button>
              ))}
            </div>
          </>)}
          {picked.length > 0 && (() => { // the original's W, H, X, Y: type a size or a place for the selection
            const put = strokes.landed?.made === strokes.current ? scene.current?.heldBox(strokes.landed) : null, b = put ?? unionBox(picked)!, cur = { W: b[2] - b[0], H: b[3] - b[1], X: b[0], Y: b[1] };
            const set = (k: keyof typeof cur, v: number) => {
              const b = unionBox(picked)!;
              if (!Number.isFinite(v) || Math.round(v) === Math.round(cur[k]) || ((k === "W" || k === "H") && v < 1)) return;
              applyAll((all, ix) => all.map((it, n) => !ix.includes(n) ? it
                : k === "X" ? moveItem(it, v - b[0], 0) : k === "Y" ? moveItem(it, 0, v - b[1])
                : scaleItem(it, k === "W" ? v / (b[2] - b[0]) : 1, k === "H" ? v / (b[3] - b[1]) : 1, b[0], b[1])));
            };
            return (<>
              {head("Size and place")}
              <div className="grid grid-cols-4 gap-1">
                {(Object.keys(cur) as (keyof typeof cur)[]).map((k) => (
                  <label key={k} className="flex flex-col text-2xs text-[var(--color-text-muted)]">{k}
                    <input key={Math.round(cur[k])} type="number" aria-label={{ W: "Width", H: "Height", X: "Left", Y: "Top" }[k]} defaultValue={Math.round(cur[k])}
                      onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") e.currentTarget.blur(); }} onBlur={(e) => set(k, Number(e.currentTarget.value))}
                      className="w-full rounded bg-[var(--color-bg)] px-1 py-0.5 text-xs text-[var(--color-text)] outline-none" />
                  </label>
                ))}
              </div>
            </>);
          })()}
          {picked.length > 0 && (<>
            {head("Arrange")}
            <div className="grid grid-cols-5 gap-0.5">
              {([
                ["Bring to front (])", BringToFront, () => arrangeSel("front")],
                ["Send to back ([)", SendToBack, () => arrangeSel("back")],
                ["Duplicate (Ctrl+D)", Copy, duplicateSel],
                [grouped ? "Ungroup (Ctrl+G)" : "Group (Ctrl+G)", grouped ? Ungroup : Group, groupSel],
                ["Lock in place", Lock, () => commit(lockItems(strokes.current, sel.current, true))],
                ["Flip left to right (Shift+H)", FlipHorizontal2, () => flipSel("x")],
                ["Flip top to bottom (Shift+V)", FlipVertical2, () => flipSel("y")],
                ["Turn 90° (Ctrl+R)", RotateCw, () => applyAll((all, k) => turnItems(all, k))],
                ["Frame the selection (Shift+F)", Frame, frameSel],
                ["Delete (Del)", Trash2, deleteSelection],
              ] as [string, typeof Copy, () => void][]).map(([label, Icon, run]) => (
                <button key={label} type="button" aria-label={label} title={label} onClick={run}
                  className="flex h-8 items-center justify-center rounded-md coarse:h-10 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"><Icon size={15} /></button>
              ))}
            </div>
          </>)}
          {!inkCtx && !picked.length && !noteCtx && tool !== "eraser" && !(tool === "measure" && measured) && <p className="pr-4 text-[var(--color-text-muted)]">{tool === "select" || tool === "lasso" ? "Pick something to style it. Double-click bare board for text." : tool === "laser" ? "A red dot to point with; nothing is drawn." : tool === "measure" ? ("Drag between two points. To scale a PDF or picture, measure a known length, then type it under Calibrate.") : tool === "mpath" ? "Tap along the path; tap the last point again, or press Enter, to finish." : tool === "marea" ? "Tap round the outline; tap the last point again, or press Enter, to finish." : "Nothing to set for this tool."}</p>}
        </div>
        )}
        {/* The colours and sizes, always in reach, in a slim column at the edge */}
        <div role="group" aria-label="Colour and size" className={`pointer-events-auto flex max-h-full min-h-0 w-[52px] shrink-0 flex-col items-center py-2 coarse:w-14 ${phone ? "mz-ink bg-[var(--color-panel)]" : ""}`}>
          <div data-ring-in="" className="flex min-h-0 flex-col items-center gap-0.5 overflow-y-auto [scrollbar-width:none]">
          {inkCtx && (<>
            {palette.map((c) => inkDot(c, colourNow === c, c === "ink" ? "Ink colour" : `Colour ${c}`, () => onColour(c)))}
            <label title="Any colour" className="mz-focus-wrap relative grid h-8 w-10 shrink-0 cursor-pointer place-items-center coarse:h-9">
              <span aria-hidden className="block h-[22px] w-[22px] rounded-full coarse:h-[26px] coarse:w-[26px]" style={{ background: "conic-gradient(red, yellow, lime, cyan, blue, magenta, red)" }} />
              <input type="color" aria-label="Any colour" value={/^#[0-9a-f]{6}$/i.test(colourNow ?? "") ? colourNow! : "#4f6bff"} ref={(el) => { if (el) el.onchange = () => { endTrial(); pickColour(el.value, true); }; /* the picker closed: this is the one */ }} onChange={(e) => { if (picked.length) tryOut(recolour(strokes.current, pickedIx, e.target.value)); pickColour(e.target.value); }} className="absolute inset-0 cursor-pointer opacity-0" />
            </label>
            <button type="button" aria-label="Pick a colour from the board" title="Pick a colour from the board" aria-pressed={dropper} onClick={() => setDropper((d) => !d)}
              className={`grid h-8 w-8 shrink-0 place-items-center rounded-full coarse:h-11 coarse:w-11 ${dropper ? "mz-ink-on" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}><Pipette size={15} /></button>
          </>)}
          {inkCtx && sizeCtx && <span aria-hidden className="my-1.5 h-px w-6 shrink-0 bg-[var(--color-border)]" />}
          {sizeCtx && SIZES.map((w, i) => {
            const on = !picked.length && size === w;
            return (
              <button key={w} type="button" aria-label={`Size ${i + 1}`} aria-pressed={on} title={`Size ${i + 1}`} onClick={() => { setSize(w); if (picked.length) applyAll((all, k) => sizeTo(all, k, i)); }}
                className="group grid h-7 w-10 shrink-0 place-items-center rounded-full hover:bg-[var(--color-panel-hover)] coarse:h-8">
                <span className={`block w-6 rounded-full ${on ? "bg-[var(--ink-now)] shadow-[0_0_0_1px_color-mix(in_srgb,var(--color-text)_14%,transparent)]" : "bg-[var(--color-text-muted)] group-hover:bg-[var(--color-text)]"}`} style={{ height: Math.max(1.5, Math.min(12, w)) }} />
              </button>
            );
          })}
          </div>
          {(inkCtx || sizeCtx) && <span aria-hidden className="my-1.5 h-px w-6 shrink-0 bg-[var(--color-border)]" />}
          <button type="button" aria-label="More style" title={detailsOn ? "Fewer style settings" : "More style settings: opacity, pressure, fill, arrange…"} aria-pressed={detailsOn} aria-expanded={detailsOn} onClick={() => { setDetailsAway(false); setApp({ boardStyleMore: !detailsOn }); }}
            className={`grid h-9 w-9 shrink-0 place-items-center rounded-full coarse:h-11 coarse:w-11 ${detailsOn ? "bg-[var(--color-panel-hover)] text-[var(--color-text)]" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"}`}><SlidersHorizontal size={16} /></button>
          <EdgeTab inline side="right" what="style panel" open onToggle={() => foldPanel(false)} className="grid h-7 w-9 shrink-0 place-items-center rounded-full hover:bg-[var(--color-panel-hover)]" />
        </div>
        </div>
        </aside>
        </div>
      )}
      {up && !phone && !bottomOn && <EdgeTab side="bottom" what="zoom bar and pages" open={false} onToggle={() => setApp({ boardBottomShown: true })} className="bottom-0 left-14" />}
      {!present && (shown.clear || (!bottomOn && !phoneOn)) && (
        <button type="button" aria-label={shown.clear ? "Show the panels" : "Hide the panels"} title={`${shown.clear ? "Bring the panels back" : "Put every panel away"} (${MOD_KEY}\\)`} onClick={() => setApp({ boardClear: !shown.clear })} style={{ width: barH, height: barH }}
          className="pointer-events-auto absolute bottom-2 left-2 z-30 grid place-items-center mz-ink rounded-2xl bg-[var(--color-panel)] text-[var(--color-text-muted)] opacity-70 hover:text-[var(--color-text)] hover:opacity-100 focus-visible:opacity-100">{shown.clear ? <PanelsTopLeft size={17} /> : <Expand size={17} />}</button>
      )}
      {phoneOn && ( // a phone: one bar, for looking or for drawing
        <div className="pointer-events-none absolute inset-x-2 z-30 flex flex-col items-center gap-1.5" style={{ bottom: stripOn ? "calc(min(34%, 220px) + 16px)" : EDGE, visibility: underSheet }}>
          {roomBar}
          {soundOut && <div role="toolbar" aria-label="Sound recording" className="mz-board-bar mz-ink pointer-events-auto flex items-center rounded-full bg-[var(--color-panel)]">{soundBit}</div>}
          <div role="toolbar" aria-label={drawing ? "Board tools" : "Board"} className="mz-ph mz-ink pointer-events-auto">
            {drawing ? <>
              <button type="button" className="mz-ph-done" onClick={() => { setTool("select"); setStyleHere(false); setDrawing(false); }}><Check size={18} aria-hidden />Done</button>
              <div className="flex min-w-0 flex-1 items-center justify-center gap-0.5">{railTool("pen", "Pen", Pen)}{handTool ? railTool(...handTool) : railTool("highlighter", "Highlighter", Highlighter)}{railTool("eraser", "Eraser", Eraser)}</div>
              {styles && <button type="button" aria-label="Colour and style" aria-expanded={panelOpen} onClick={() => foldPanel(!panelOpen)}><span aria-hidden className="block h-[22px] w-[22px] rounded-full bg-[var(--ink-now)] shadow-[inset_0_0_0_1px_color-mix(in_srgb,var(--color-text)_18%,transparent)]" /></button>}
              <button type="button" aria-label="Undo" disabled={!hist.u} onClick={() => step(true)}><Undo2 size={18} /></button>
              <button type="button" aria-label="More tools" aria-expanded={!!moreOpen} onClick={() => setMoreOpen((m) => (m ? false : "bottom"))}><MoreHorizontal size={20} /></button>
            </> : (
              <LookBar at={Math.min(hop, places.length - 1)} n={places.length} name={places.length ? placeName(places[Math.min(hop, places.length - 1)]!) : ""} needs={needs.length} asks={asks} list={chatList} more={!!moreOpen}
                onHop={(d) => { setChatList(false); hopTo((hop + d + places.length) % places.length); }} onList={() => { setMoreOpen(false); setChatList((o) => !o); }} onAll={() => fitTo(false)}
                onDraw={() => setTool(lastDraw.current)} onAdd={() => showAdd(true)} onMore={() => { setChatList(false); setMoreOpen((m) => (m ? false : "bottom")); }} />
            )}
          </div>
        </div>
      )}
      {phoneOn && moreOpen && (
        <MoreSheet zoom={Math.round(view.current.z * 100)} onZoom={zoomMid} onFit={fitNow} onClose={() => setMoreOpen(false)} pages={<>
          {joined && !phoneStandalone() && <span onClick={(e) => { if ((e.target as Element).closest("[data-joined-ask]")) setMoreOpen(false); }}><JoinedBadge boardId={boardId} joined={joined} /></span>}
          {pageStrip()}
        </>}
          groups={[
            ...(drawing ? toolLists : []),
            ["Board", [act("Undo", Undo2, () => step(true), { disabled: !hist.u }), act("Redo", Redo2, () => step(false), { disabled: !hist.r }), act("Search", Search, () => openFind()),
              act("Send to chat", MessageSquarePlus, () => void sendToChat()), ...(phoneStandalone() || joined ? [] : [act("Share", Users, () => useApp.getState().openShare(`board:${boardId}`))]), ...boardMore, ...zoomMore]],
          ]} />
      )}
      {(toolsOn || bottomOn) && ( // zoom at the left, the tools in the middle, the pages at the right; the tools take a line of their own at the bottom when the three do not fit
        <div className="pointer-events-none absolute inset-x-2 z-30 flex flex-col gap-1.5" style={{ bottom: stripOn ? "calc(min(34%, 220px) + 16px)" : EDGE, visibility: addOpen && addMode === "sheet" ? "hidden" : undefined }}> {/* the Add sheet covers them: not to be tabbed to */}
        {bottomOn && (
        <div className={`grid items-end ${compact ? "grid-cols-1 gap-1.5" : "grid-cols-[auto_minmax(0,1fr)] gap-3"}`}>
        <div role="toolbar" aria-label="Zoom" className="mz-board-bar mz-ink-bare pointer-events-auto flex w-max max-w-full items-center gap-0.5 text-xs">
          <button type="button" aria-label="Zoom out" title="Zoom out (Ctrl+-)" onClick={() => zoomMid(0.8)} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Minus /></button>
          <button type="button" aria-label="Zoom to 100%" title="Back to 100% (Ctrl+0)" ref={zoomText} onClick={() => zoomMid(1 / view.end.z)} style={{ minWidth: "3.25rem" }} className="rounded px-1 tabular-nums text-[var(--color-text)] hover:bg-[var(--color-panel-hover)]">{Math.round(view.current.z * 100)}%</button>
          <button type="button" aria-label="Zoom in" title="Zoom in (Ctrl+=)" onClick={() => zoomMid(1.25)} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Plus /></button>
          {!fewActions && <>
          {canTouch && (
            <button type="button" aria-label={`One finger ${fingerPans() ? "pans" : "draws"}`} aria-pressed={fingerPans()} title={fingerPans() ? "One finger moves the board; a pen draws. Press for a finger that draws." : "One finger draws. Press for a finger that moves the board, with a pen to draw."}
              onClick={fingerTurn}
              className={`flex items-center gap-1 rounded px-1.5 ${fingerPans() ? "bg-[color-mix(in_srgb,var(--color-accent)_18%,transparent)] text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Pointer />{fingerWords && <span className="whitespace-nowrap">{fingerPans() ? "Finger pans" : "Finger draws"}</span>}</button>
          )}
          <button type="button" aria-label="Ruler stencil" title="Ruler: draw along its edge; drag it to move, the knob to turn" aria-pressed={stencilOn === "ruler"} onClick={() => toggleStencil("ruler")} className={`rounded ${stencilOn === "ruler" ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Ruler /></button>
          <button type="button" aria-label="Protractor stencil" title="Protractor: draw round its edge for an arc; drag it to move, the knob to turn" aria-pressed={stencilOn === "protractor"} onClick={() => toggleStencil("protractor")} className={`rounded ${stencilOn === "protractor" ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Gauge /></button>
          <button type="button" aria-label="Zoom pad" title="Zoom pad: write large in a strip, it lands small on the board" aria-pressed={stripOn} onClick={toggleStrip} className={`rounded ${stripOn ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><PenLine /></button>
          <span aria-hidden className="mx-0.5 h-4 w-px bg-[var(--color-border)]" />
          </>}
          <button type="button" aria-label="Fit to content" title="Fit the view to everything on the board (Shift+1)" onClick={fitNow} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Maximize2 /></button>
          {!fewActions && <button type="button" aria-label="Paper" title="Paper, units, one finger, cards (Ctrl+' steps the paper)" aria-pressed={paperMenu} onClick={() => setPaperMenu((m) => !m)} className={`rounded ${paperMenu ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Grid3x3 /></button>}
          <button type="button" aria-label="Search the board" title="Search the board (Ctrl+F)" aria-pressed={!!find} onClick={() => (find ? setFind(null) : openFind())} className={`rounded ${find ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Search /></button>
          {fewActions ? barMore("bottom", zoomMore) : <button type="button" aria-label="Hide the panels" title={`Put every panel away (${MOD_KEY}\\)`} onClick={() => setApp({ boardClear: true })} className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Expand /></button>}
          <EdgeTab inline side="bottom" what="zoom bar and pages" open onToggle={() => setApp({ boardBottomShown: false })} className="" />
        </div>
        {!narrow && <div className={`min-w-0 max-w-full ${compact ? "" : "justify-self-end"}`}>{pageStrip()}</div>}
        </div>
        )}
        {toolsOn && <div className={rowNow ? "absolute bottom-0 left-1/2 flex w-max -translate-x-1/2" : "flex min-w-0 justify-center"}>{railEl}</div>}
        </div>
      )}
      {up && !phone && !topOn && <EdgeTab side="top" what="board actions" open={false} onToggle={() => setApp({ boardTopShown: true })} className="left-1/2 top-0 -ml-6" />}
      <div className={`pointer-events-none absolute left-2 top-2 flex w-max max-w-[calc(100%-16px)] flex-col items-start gap-1${present ? " hidden" : ""}`}>
      {topOn && (
      <div className="relative">
      <div role="toolbar" aria-label="Board actions"
        className="mz-board-bar mz-ink-bare pointer-events-auto flex flex-wrap items-center justify-center gap-0.5">
        <button type="button" aria-label="Undo" title="Undo (Ctrl+Z)" disabled={!hist.u} onClick={() => step(true)}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40"><Undo2 /></button>
        <button type="button" aria-label="Redo" title="Redo (Ctrl+Shift+Z)" disabled={!hist.r} onClick={() => step(false)}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-40"><Redo2 /></button>
        {divider}
        <button type="button" aria-label="Send to chat" title={selN ? "Send the selection to the chat" : "Send the board to the chat"} onClick={() => void sendToChat()}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><MessageSquarePlus /></button>
        {!phoneStandalone() && (joined ? <JoinedBadge boardId={boardId} joined={joined} /> : <BoardShareButton boardId={boardId} onShare={onShare} />)}
        {fewActions && <>{soundOut && soundBit}{barMore("top", boardMore)}{foldTop}</>}
        {!fewActions && <>
        {!phoneStandalone() && <button type="button" aria-label="Place PDF pages" title="Put pages of a PDF on the board to write over" aria-pressed={!!pdf} onClick={() => setPdf((p) => (p ? null : { path: "", pages: "1" }))}
          className={`rounded ${pdf ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><FileText /></button>}
        <button type="button" aria-label="Add a flowchart" title="Add a Mermaid flowchart" aria-pressed={!!flow} onClick={() => toggleFlow()}
          className={`rounded ${flow ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Workflow /></button>
        <button type="button" aria-label="Export" title="Export: PDF, PNG or SVG, with a look first" onClick={() => setExportOn(true)}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><ImageDown /></button>
        {divider}
        <button type="button" aria-label="Units calculator" title="Units calculator" aria-pressed={calc !== null} onClick={toggleCalc}
          className={`rounded ${calc !== null ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><Calculator /></button>
        {soundBit}
        <button type="button" aria-label="Record a meeting" title="Record a meeting: a notebook's card on this board" onClick={openNotebook}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><NotebookPen /></button>
        <button type="button" aria-label="History" title="Versions of this board: step back, restore (Ctrl+Shift+H)" aria-pressed={panel === "history"} onClick={() => setPanel((p) => (p ? null : "history"))}
          className={`rounded ${panel === "history" ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}><History /></button>
        <button type="button" aria-label="Present" title="Present this page full-window (F5; Esc leaves)" onClick={() => startPresent()}
          className="rounded text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><Presentation /></button>
        {foldTop}
        </>}
      </div>
      </div>
      )}
      {narrow && bottomOn && pageStrip(true)}
      {panel && ( // clear of the tools at the left and the fold tab above
      <div ref={sideRef} className="flex flex-col"
        onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); setPanel(null); wrapRef.current?.focus({ preventScroll: true }); } }}>
      {panel === "info" && <BoardInfo boardId={boardId} raise={raiseNow} />}
      {panel === "history" && <HistoryPanel boardId={boardId} onBefore={async () => { if (saveTimer.current) await save(); }} onRestored={(b) => {
        setBoardAs(b);
        undo.current = []; redo.current = []; setHist({ u: 0, r: 0 });
        setNote("Restored. The board as it was a moment ago is in History too.");
        redraw();
      }} onCopied={(b) => { useApp.getState().updateTabLayout((l) => openTab(l, boardTab(b.id), true)); setNote(`Made "${b.title}", in a tab beside this one`); }} />}
      </div>
      )}
      {selN === 1 && chosen()[0]?.t === "graph" && layerRef.current && createPortal(
        <div ref={(el) => { winRef.current = el; if (el) requestAnimationFrame(() => draw()); }} role="dialog" aria-label="Graph window" onPointerDown={(e) => e.stopPropagation()}
          style={{ position: "absolute", left: 0, top: 0, visibility: "hidden" }} className="pointer-events-auto z-30 flex max-w-[calc(100%-16px)] flex-col">
          <div data-graph-grip title="Drag to move this window" className="mz-ink flex cursor-grab touch-none items-center justify-center rounded-t-2xl bg-[var(--color-panel)] py-1 text-[var(--color-text-muted)] active:cursor-grabbing"
            onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); }}
            onPointerMove={(e) => { if (e.buttons) { winOff.current = { dx: winOff.current.dx + e.movementX, dy: winOff.current.dy + e.movementY }; redraw(); } }}>
            <GripHorizontal size={16} aria-hidden />
          </div>
          <GraphPanel key={JSON.stringify({ ...chosen()[0], az: 0, el: 0 })} /* its view is turned in place: made anew, the slider would leave the hand */ g={chosen()[0] as BoardGraph} arcStep={arcStep}
            onArc={() => { arcPts.current = []; const on = arcStep === 0; setArcStep(on ? 1 : 0); setNote(on ? "Tap where the arc starts, on the graph" : null); }}
            onPreview={(g) => { const next = [...strokes.current]; next[sel.current[0]!] = g; tryOut(next); }} onLetGo={endTrial}
            onApply={(g) => { const i = sel.current[0]!, keep = sel.current; const next = [...strokes.current]; next[i] = g; commit(next); sel.current = keep; setSelN(1); redraw(); }} />
        </div>
      , layerRef.current)}
      {regionPick && canvasRef.current && wrapRef.current && createPortal(<RegionPick canvas={canvasRef.current} view={view} redraw={redraw} done={regionPick} />, wrapRef.current)}
      {calc !== null && <CalcPanel text={calc} onText={setCalc} onClose={() => { setCalc(null); wrapRef.current?.focus({ preventScroll: true }); }} onPlace={(s) => {
        const cv = canvasRef.current!, [cx, cy] = board({ x: cv.clientWidth / 3, y: cv.clientHeight / 3 });
        commit([...strokes.current, { t: "text", x: cx, y: cy, s, c: colour, size: 18 }]);
        redraw();
      }} />}
      {(tool === "symbol" || tool === "wire") && layerRef.current && createPortal(
        <div role="toolbar" aria-label="Parts" onPointerDown={(e) => e.stopPropagation()}
          style={{ bottom: under + 20 }} className="pointer-events-auto absolute left-1/2 z-20 flex max-w-[calc(100%-16px)] -translate-x-1/2 items-center gap-0.5 overflow-x-auto mz-ink rounded-2xl bg-[var(--color-panel)] px-1 py-1 text-xs">
          <button type="button" aria-pressed={tool === "wire"} title="Wire: drag from a terminal to a terminal (W)" onClick={() => setTool(tool === "wire" ? "symbol" : "wire")}
            className={`flex shrink-0 items-center gap-1 rounded-lg px-1.5 py-1 ${tool === "wire" ? "bg-[color-mix(in_srgb,var(--color-accent)_22%,transparent)] text-[var(--color-accent)]" : "hover:bg-[var(--color-panel-hover)]"}`}>
            <svg viewBox="0 0 32 32" width={24} height={24} aria-hidden><path d="M4 22h10V10h14" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" /><circle cx={4} cy={22} r={2.6} fill="currentColor" /><circle cx={28} cy={10} r={2.6} fill="currentColor" /></svg>Wire
          </button>
          <span className="mx-0.5 h-6 w-px shrink-0 bg-[var(--color-border)]" />
          {STRIP[symGroup].map((k) => <SymbolButton key={k} kind={k} on={tool === "symbol" && symbol === k} onPick={() => { setSymbol(k); setTool("symbol"); }} />)}
          <span className="mx-0.5 h-6 w-px shrink-0 bg-[var(--color-border)]" />
          <div role="group" aria-label="Kind of part" className="flex shrink-0 rounded-lg bg-[var(--color-bg)] p-0.5">
            {SYM_GROUPS.map(([g, short, title]) => <button key={g} type="button" title={`${title} parts`} aria-pressed={g === symGroup} onClick={() => { if (g !== symGroup) { setSymGroup(g); setSymbol(STRIP[g][0]!); setTool("symbol"); } }} className={segCls(g === symGroup)}>{short}</button>)}
          </div>
        </div>
      , layerRef.current)}
      {pdf && (
        <div role="group" aria-label="Place PDF pages" className="pointer-events-auto flex w-80 max-w-full flex-col gap-1.5 mz-ink rounded-2xl bg-[var(--color-panel)] p-2 text-xs">
          <div className="flex items-center gap-1.5">
            <button type="button" onClick={() => void pickFile({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] }).then((p) => typeof p === "string" && setPdf((c) => c && { ...c, path: p }))}
              className="shrink-0 rounded border border-[var(--color-border)] px-2 py-0.5">Choose a PDF</button>
            <span className="min-w-0 flex-1 truncate text-[var(--color-text-muted)]" title={pdf.path}>{pdf.path.split(/[\\/]/).pop() || "none chosen"}</span>
          </div>
          <label className="flex items-center gap-1.5">Pages
            <input aria-label="Pages" value={pdf.pages} onChange={(e) => setPdf({ ...pdf, pages: e.target.value })} onKeyDown={(e) => e.stopPropagation()} placeholder="1, 2-4 or all"
              className="w-28 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
          </label>
          {pdf.error && <p role="alert" className="text-[var(--color-danger-ink,#e5484d)]">{pdf.error}</p>}
          <button type="button" disabled={!pdf.path || pdf.busy} onClick={() => void placePdf()}
            className="self-end rounded bg-[var(--color-accent-fill)] px-2.5 py-1 text-[var(--color-on-accent)] disabled:opacity-50">{pdf.busy ? "Placing…" : "Place on the board"}</button>
        </div>
      )}
      {flow && (
        <div role="group" aria-label="Add a flowchart" className="pointer-events-auto flex w-80 max-w-full flex-col gap-1.5 mz-ink rounded-2xl bg-[var(--color-panel)] p-2 text-xs">
          <textarea aria-label="Mermaid flowchart" value={flow.code} rows={6} spellCheck={false}
            onChange={(e) => setFlow({ code: e.target.value })} onKeyDown={(e) => { e.stopPropagation(); if (isModEnter(e)) { e.preventDefault(); void addFlowchart(flow.code); } }}
            className="resize-y rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-1.5 font-mono outline-none focus:border-[var(--color-accent)]" />
          {flow.error && <p role="alert" className="text-[var(--color-danger-ink,#e5484d)]">{flow.error}</p>}
          <button type="button" onClick={() => void addFlowchart(flow.code)}
            className="self-end rounded bg-[var(--color-accent-fill)] px-2.5 py-1 text-[var(--color-on-accent)]">Add to the board</button>
        </div>
      )}
      {padOn && layerRef.current && createPortal(
        <div role="slider" aria-label="Zoom pad" aria-orientation="vertical" aria-valuemin={5} aria-valuemax={2400} aria-valuenow={Math.round(view.current.z * 100)} aria-valuetext={`${Math.round(view.current.z * 100)}%`} title="Zoom pad: drag up to zoom in, down to zoom out; double-tap to fit" tabIndex={0}
          style={{ touchAction: "none", bottom: under + 6, visibility: underSheet }}
          onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); padLast.current = e.clientY; }}
          onPointerMove={(e) => {
            if (padLast.current === null) return;
            const cv = canvasRef.current!, dy = padLast.current - e.clientY;
            padLast.current = e.clientY;
            view.current = zoomAt(view.current, cv.clientWidth / 2, cv.clientHeight / 2, Math.exp(dy * 0.01));
            redraw();
          }}
          onPointerUp={() => { padLast.current = null; }} onPointerCancel={() => { padLast.current = null; }}
          onDoubleClick={fitNow}
          onKeyDown={(e) => { if (e.key === "ArrowUp" || e.key === "ArrowDown") { zoomMid(e.key === "ArrowUp" ? 1.15 : 1 / 1.15); e.preventDefault(); e.stopPropagation(); } }}
          className="pointer-events-auto absolute right-3 z-10 flex h-16 w-16 select-none flex-col items-center justify-between mz-ink rounded-full bg-[var(--color-panel)] py-1.5 text-[var(--color-text-muted)] opacity-90">
          <ZoomIn size={14} /><span className="h-px w-6 bg-[var(--color-border)]" /><ZoomOut size={14} />
        </div>
      , layerRef.current)}
      {selN > 0 && !present && barOn && layerRef.current && createPortal(
        <div ref={(el) => { barRef.current = el; if (el) requestAnimationFrame(() => draw()); }} role="toolbar" aria-label="Selection actions" style={{ position: "absolute", left: 0, top: 0, visibility: "hidden" }}
          className="mz-ink pointer-events-auto z-20 flex max-w-[calc(100%-16px)] items-center gap-0.5 overflow-x-auto rounded-full bg-[var(--color-panel)] p-1 [scrollbar-width:none] coarse:narrow:grid coarse:narrow:grid-cols-5 coarse:narrow:rounded-2xl">
          {([
            ["Copy", Copy, () => { copySelection(false); toast("Copied"); }],
            ["Cut", Scissors, () => copySelection(true)],
            ["Duplicate", Copy, duplicateSel],
            ["Delete", Trash2, deleteSelection],
            ["Bring to front", BringToFront, () => arrangeSel("front")],
            ["Send to back", SendToBack, () => arrangeSel("back")],
            ["Turn 90°", RotateCw, () => applyAll((all, k) => turnItems(all, k))],
            ["Flip left to right", FlipHorizontal2, () => flipSel("x")],
            [grouped ? "Ungroup" : "Group", grouped ? Ungroup : Group, groupSel],
            ...(selN === 1 && ["text", "note", "math", "shape", "frame"].includes(chosen()[0]?.t) ? [["Edit the text", Pencil, () => startEdit(sel.current[0])] as [string, typeof Copy, () => void]] : []),
          ] as [string, typeof Copy, () => void][]).map(([label, Icon, run]) => (
            <button key={label} type="button" aria-label={label} title={label} onClick={run}
              className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-full hover:bg-[var(--color-panel-hover)] coarse:h-11 coarse:w-11 ${label === "Delete" ? "text-[var(--color-danger-ink,#e5484d)]" : "text-[var(--color-text)]"}`}><Icon size={18} /></button>
          ))}
        </div>
      , layerRef.current)}
      {joined?.tooBig && !joined.ended && (
        <p role="status" data-board-too-big className="mz-ink pointer-events-auto max-w-full rounded-2xl bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-danger-ink,#e5484d)]">
          {joined.tooBig} Until then you see it as it was.</p>
      )}
      {offline && joined && !joined.ended && (
        <p role="status" data-board-offline className="mz-ink pointer-events-auto max-w-full rounded-2xl bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-danger-ink,#e5484d)]">
          {joined.unread ? "macOS didn't let MultiZone read the sign-in for this board. Your changes are sent once it does: press Ask again in Settings → Secrets." : <>Offline: your changes will be sent when {(() => { try { return new URL(joined.host).hostname; } catch { return "the host"; } })()} is back.</>}</p>
      )}
      {note && (
        <p role="status" className="mz-ink pointer-events-auto max-w-full rounded-2xl bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text-muted)]" onClick={() => setNote(null)}>{note}
          {noteAct && <button type="button" className="ml-2 font-medium text-[var(--color-accent)]" onClick={(e) => { e.stopPropagation(); setNote(null); noteAct.run(); }}>{noteAct.label}</button>}</p>
      )}
      {find && (
        <div role="search" aria-label="Search the board" className="pointer-events-auto flex w-80 max-w-full items-center gap-1 mz-ink rounded-2xl bg-[var(--color-panel)] px-2 py-1 text-xs">
          <Search size={14} className="shrink-0 text-[var(--color-text-muted)]" />
          <input autoFocus aria-label="Search the board" placeholder="Find words on this board" value={find.q}
            onChange={(e) => runFind(e.target.value)}
            onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Enter") { e.preventDefault(); stepFind(e.shiftKey ? -1 : 1); } else if (e.key === "Escape") closeFind(); }}
            className="min-w-0 flex-1 bg-transparent py-1 outline-none" />
          <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">{find.q.trim() ? (find.hits.length ? `${find.n + 1} of ${find.hits.length}` : "none") : ""}</span>
          <button type="button" aria-label="Previous match" disabled={!find.hits.length} onClick={() => stepFind(-1)} className="rounded p-1 disabled:opacity-40"><ChevronLeft size={14} /></button>
          <button type="button" aria-label="Next match" disabled={!find.hits.length} onClick={() => stepFind(1)} className="rounded p-1 disabled:opacity-40"><ChevronRight size={14} /></button>
          <button type="button" aria-label="Close search" onClick={closeFind} className="rounded p-1"><X size={14} /></button>
        </div>
      )}
      </div>
      </div>
      {present && (
        <div role="toolbar" aria-label="Presenting"
          className="mz-board-bar pointer-events-auto absolute bottom-4 left-1/2 flex max-w-[calc(100%-16px)] -translate-x-1/2 items-center gap-1 mz-ink rounded-full bg-[var(--color-panel)] text-xs opacity-70 transition-opacity focus-within:opacity-100 hover:opacity-100">
          <button type="button" aria-label="Previous page" disabled={curN === 0 && frameN <= 0} onClick={() => presentStep(-1)} className="rounded-full disabled:opacity-40"><ChevronLeft /></button>
          <span aria-live="polite" className="max-w-40 truncate px-1 tabular-nums">{pageName(pages[curN] ?? pages[0], curN)} · {curN + 1} / {pages.length}{frameN >= 0 && ` · frame ${frameN + 1} / ${framesOf(strokes.current).length}`}</span>
          <button type="button" aria-label="Next page" disabled={curN >= pages.length - 1 && (frameN < 0 || frameN >= framesOf(strokes.current).length - 1)} onClick={() => presentStep(1)} className="rounded-full disabled:opacity-40"><ChevronRight /></button>
          {divider}
          <button type="button" aria-label="Laser pointer" title="Laser pointer (L)" aria-pressed={laserOn} onClick={() => { presentTool.current = "laser"; setLaserOn(true); }}
            className={`rounded-full ${laserOn ? "text-[var(--color-accent)]" : ""}`}><Crosshair /></button>
          <button type="button" aria-label="Ink that fades" title="Ink that fades (I)" aria-pressed={!laserOn} onClick={() => { presentTool.current = "ink"; setLaserOn(false); }}
            className={`rounded-full ${!laserOn ? "text-[var(--color-accent)]" : ""}`}><Pen /></button>
          {divider}
          <button type="button" aria-label="Leave Present mode" title="Leave (Esc)" onClick={stopPresent} className="rounded-full"><X /></button>
        </div>
      )}
      {stripOn && !present && <WritingStrip host={stripHost} box={stripBox} repaint={stripPaint} onClose={toggleStrip} />}
      {edit && (
        <textarea
          autoFocus
          aria-label={edit.kind === "note" ? "Note text" : edit.kind === "label" ? "Label" : edit.kind === "math" ? "Maths (TeX)" : "Text"}
          placeholder={edit.kind === "math" ? "TeX, e.g. x = \\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}" : undefined}
          value={edit.s}
          onChange={(e) => setEdit({ ...edit, s: e.target.value })}
          onFocus={(e) => e.currentTarget.setSelectionRange(edit.s.length, edit.s.length)} // go on from the end, not the start
          onMouseDown={(e) => { if (performance.now() - dblAt.current < 400) e.preventDefault(); }} // a finger's double tap opened this: its own mouse press would mark a word, and typing would replace it
          onBlur={() => finishEdit(edit)}
          onKeyDown={(e) => { e.stopPropagation(); if (e.key === "Escape" || isModEnter(e)) { e.preventDefault(); const n = strokes.current.length; e.currentTarget.blur(); wrapRef.current?.focus({ preventScroll: true });
            if (tool === "select" && strokes.current.length > n) { sel.current = [n]; setSelN(1); redraw(); } } }} // the board keeps the keys: N or T goes on at once, and the arrows move what was just put down
          className="absolute resize-none overflow-hidden border border-dashed border-[var(--color-accent)] bg-transparent text-center outline-none"
          style={edit.kind === "label"
            ? { left: edit.x * view.current.z + view.current.x, top: edit.y * view.current.z + view.current.y, width: edit.w * view.current.z, height: edit.h * view.current.z, fontSize: 15 * view.current.z, lineHeight: 1.25, color: "var(--color-text)", background: "var(--color-bg)" }
            : edit.kind === "math"
            ? { left: edit.x * view.current.z + view.current.x, top: edit.y * view.current.z + view.current.y, width: 300 * view.current.z, height: 90 * view.current.z, fontSize: 14 * view.current.z, fontFamily: "monospace", textAlign: "left", color: "var(--color-text)", background: "var(--color-bg)" }
            : edit.kind === "note"
            ? { left: edit.x * view.current.z + view.current.x, top: edit.y * view.current.z + view.current.y, width: edit.w * view.current.z, height: edit.h * view.current.z, textAlign: "left", background: (strokes.current[edit.i] as { bg?: string } | undefined)?.bg ?? noteBg.current, color: "#1f2937", padding: NOTE_PAD * view.current.z, fontSize: NOTE_FONT * view.current.z, lineHeight: `${NOTE_LINE * view.current.z}px` }
            : (() => { // the text's own size, font and alignment (a new one: the panel's)
                const t = strokes.current[edit.i] as { t?: string; size?: number; font?: string; al?: string; w?: number } | undefined, own = t?.t === "text" ? t : undefined, fs = own?.size ?? textSize, al = own ? own.al : textAl, fw = own ? own.w : edit.fw;
                const rows = fw ? wrapText(edit.s, fw, (q) => q.length * fs * 0.6).length : edit.s.split("\n").length; // a set width wraps the words, as on the board
                return { left: edit.x * view.current.z + view.current.x, top: edit.y * view.current.z + view.current.y, ...(fw ? { width: fw * view.current.z } : { minWidth: 120 * view.current.z }), height: Math.max(1, rows) * fs * 1.25 * view.current.z, fontSize: fs * view.current.z, lineHeight: 1.25, fontFamily: (own ? own.font : textFont) === "hand" ? HAND_FONT : undefined, textAlign: al === "c" ? "center" : al === "r" ? "right" : "left", color: colour === "ink" ? "var(--color-text)" : colour } as const;
              })()}
        />
      )}
      {state === "ready" && up && !edit && !starter && !strokes.current.length && ( // a clean page says how to begin, and goes with the first stroke
        <div aria-hidden className="mz-ink-pop pointer-events-none absolute inset-0 grid place-items-center text-center">
          <div className={`flex ${coarse ? "max-w-[272px] px-2" : "max-w-[152px] px-1"} flex-col items-center gap-1 text-balance`}>
            <p className="text-sm font-medium text-[var(--color-text-muted)]">{coarse ? "Write or draw anywhere" : "Draw anywhere"}</p>
            <p className="text-xs text-[var(--color-text-muted)]">{coarse ? "Hold a finger or the pen still for the ring of tools" : "Hold the pen still for the ring of tools; right-click for everything"}</p>
          </div>
        </div>
      )}
      {state === NOT_OPENED ? ( // over the whole board: nothing is drawn on one that isn't open
        <div role="alert" className="absolute inset-0 z-20 flex flex-col items-center justify-center gap-3 bg-[var(--color-bg)] p-6 text-center text-sm text-[var(--color-text)]">
          <p>{state}</p>
          <button type="button" className="rounded-md border border-[var(--color-border)] px-3 py-1.5 text-xs hover:bg-[var(--color-panel-hover)] coarse:min-h-11" onClick={() => { setState("loading"); void loadRef.current(); }}>Try again</button>
        </div>
      ) : state !== "ready" && (
        state === "loading" ? <p className="absolute inset-x-0 top-14 text-center text-xs text-[var(--color-text-muted)]">Loading the board…</p>
          : <p role="alert" className={`pointer-events-none absolute left-1/2 z-20 ${needs.length && !present && !narrow ? "top-28" : "top-16"} max-w-[min(512px,90%)] -translate-x-1/2 rounded-lg border border-[var(--color-danger)] bg-[var(--color-panel)] px-3 py-2 text-sm text-[var(--color-text)] shadow-md`}>{state}</p>
      )}
    </div>
    {addMode === "side" && addPanel}
    </div>
      {/* beside the board, not in it: its keys, pastes and drops are not the board's */}
      {exportOn && canvasRef.current && (() => {
        const cv = canvasRef.current, v = view.current, [x0, y0] = toBoard(v, 0, 0), [x1, y1] = toBoard(v, cv.clientWidth, cv.clientHeight);
        lists.current[cur.current] = strokes.current;
        return <ExportDialog onClose={() => setExportOn(false)} say={setNote} host={{ pages: lists.current, current: cur.current, selection: chosen(), view: [x0, y0, x1, y1], title: titleRef.current,
          paper: metaRef.current.paper, background: metaRef.current.paperColor || getComputedStyle(cv).getPropertyValue("--color-bg").trim() || "#fff", ink: inkOf(cv, metaRef.current.paperColor), units: metaRef.current,
          pickRegion: () => new Promise<Box | null>((done) => setRegionPick(() => (b: Box | null) => { setRegionPick(null); done(b); })), dress: dressCard }} />;
      })()}
    </>
  );
}

let fingerSeen = false; // a finger has touched a board since the app opened
let foldKeys: { id: string; board: HTMLElement | null } | null = null; // pressed from the keyboard: the tab that comes in its place takes it on (the setting is saved first, so it comes a moment later)
/** The handle on a panel's inner edge: folds it away, and stays at the board's edge to bring it back. */
function EdgeTab({ side, what, open, onToggle, className, style, id = side, icon, inline, hint }: { /** more than its name says, for its tooltip while open */ hint?: string; side: "left" | "right" | "top" | "bottom"; what: string; open: boolean; onToggle: () => void; className: string; style?: React.CSSProperties; /** a second one on a side has its own name, and a picture of what it brings */ id?: string; icon?: React.ReactNode; /** open, it is the last button of its own bar rather than a tab on the bar's edge */ inline?: boolean }) {
  const flat = side === "top" || side === "bottom", label = `${open ? "Hide" : "Show"} the ${what}`;
  const Icon = { left: open ? ChevronLeft : ChevronRight, right: open ? ChevronRight : ChevronLeft, top: open ? ChevronUp : ChevronDown, bottom: open ? ChevronDown : ChevronUp }[side];
  const shape = { left: "rounded-r-xl", right: "rounded-l-xl", top: "rounded-b-xl", bottom: "rounded-t-xl" }[side];
  const me = useRef<HTMLButtonElement>(null), boardOfMe = () => me.current?.closest<HTMLElement>("[data-board-tab]") ?? null;
  useEffect(() => { if (foldKeys && foldKeys.id === id && foldKeys.board === boardOfMe()) { foldKeys = null; me.current?.focus({ preventScroll: true }); } }, [id]);
  const toggle = (e: React.MouseEvent) => { // the folded tab is another button in another place: the keyboard goes on from it, and after a click the board's own keys still work
    const board = boardOfMe();
    if (e.detail) board?.focus({ preventScroll: true }); else foldKeys = { id, board };
    onToggle();
  };
  if (inline && open) return (
    <button ref={me} type="button" data-edge-tab={id} style={style} aria-expanded aria-label={label} title={hint ?? label} onPointerDown={(e) => e.stopPropagation()} onClick={toggle}
      className={`shrink-0 text-[var(--color-text-muted)] opacity-70 hover:text-[var(--color-text)] hover:opacity-100 ${className}`}>{icon ?? <Icon size={14} />}</button>
  );
  return (
    <button ref={me} type="button" data-edge-tab={id} style={style} aria-expanded={open} aria-label={label} title={label} onPointerDown={(e) => e.stopPropagation()} onClick={toggle}
      className={`mz-ink pointer-events-auto absolute z-10 grid place-items-center bg-[var(--color-panel)] text-[var(--color-text-muted)] after:absolute after:-inset-1.5 coarse:after:-inset-3 after:content-[''] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] ${flat ? "h-4 w-12" : `h-12 ${!open && icon ? "w-6" : "w-4"}`} ${shape} ${className}`}>{!open && icon ? icon : <Icon size={13} />}</button>
  );
}

const clock = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;

/** A part's picture for a button, drawn from the same parts as the board. */
function SymbolButton({ kind, on, onPick }: { kind: string; on: boolean; onPick: () => void }) {
  const S = SYMBOLS[kind]!, px = 30, k = Math.min((px - 2) / Math.max(S.W, S.H), 0.9);
  return (
    <button type="button" aria-label={S.label} title={S.label} aria-pressed={on} onClick={onPick}
      className={`shrink-0 rounded-lg border p-0.5 ${on ? "border-[var(--color-accent)] bg-[color-mix(in_srgb,var(--color-accent)_14%,transparent)]" : "border-transparent hover:border-[var(--color-border)]"}`}>
      <svg viewBox={`${-(px / k - S.W) / 2} ${-(px / k - S.H) / 2} ${px / k} ${px / k}`} width={px} height={px} fill="none" stroke="currentColor" strokeWidth={1.6 / k} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        {S.parts.map((p, i) => <PartSvg key={i} part={p} k={k} />)}
      </svg>
    </button>
  );
}

/** One drawing part of a symbol as SVG, in the symbol's own box; marks too small to read at button size are left out, as the original's. */
function PartSvg({ part, k }: { part: Part; k: number }) {
  const [t, ...v] = part as [string, ...number[]];
  if (t === "t") return 14 * k >= 6 ? <text x={v[0]} y={v[1]} fontSize={14} fontWeight={600} textAnchor="middle" dominantBaseline="middle" fill="currentColor" stroke="none">{String(part[3])}</text> : null;
  if (t === "o" && 14 * k < 6) return null;
  if (t === "c" || t === "d") return <circle cx={v[0]} cy={v[1]} r={v[2]} fill={t === "d" ? "currentColor" : "none"} />;
  if (t === "a") {
    const [cx, cy, r, a, b] = v as number[], pt = (d: number) => `${cx! + r! * Math.cos((d * Math.PI) / 180)},${cy! + r! * Math.sin((d * Math.PI) / 180)}`;
    return <path d={`M${pt(a!)} A${r},${r} 0 ${Math.abs(b! - a!) > 180 ? 1 : 0} 1 ${pt(b!)}`} />;
  }
  return <path d={v.reduce((d, n, i) => d + (i % 2 === 0 ? `${i ? "L" : "M"}${n}` : `,${n} `), "") + (t === "p" || t === "f" ? "Z" : "")} fill={t === "f" ? "currentColor" : "none"} />;
}

/** The original's keypad, a tab at a time: each key's text goes in at the caret, `|` is where the caret lands (a selection goes there). */
const CALC_KEYS: Record<string, [string, string][]> = {
  Basic: [["π", "π"], ["√", "√(|)"], ["x²", "²"], ["xʸ", "^"], ["7", "7"], ["8", "8"], ["9", "9"], ["÷", "÷"], ["4", "4"], ["5", "5"], ["6", "6"], ["×", "×"], ["1", "1"], ["2", "2"], ["3", "3"], ["−", "−"], ["0", "0"], [".", "."], ["×10ⁿ", "e"], ["+", "+"], ["ans", "ans"], ["( )", "(|)"], ["x =", " = "], [",", ", "]],
  Func: [["sin", "sin(|)"], ["cos", "cos(|)"], ["tan", "tan(|)"], ["ln", "ln(|)"], ["sin⁻¹", "asin(|)"], ["cos⁻¹", "acos(|)"], ["tan⁻¹", "atan(|)"], ["log₁₀", "log10(|)"], ["eˣ", "exp(|)"], ["|x|", "abs(|)"], ["x⁻¹", "⁻¹"], ["°", "°"], ["i", "i"], ["∠", "∠"], ["re", "re(|)"], ["im", "im(|)"], ["arg", "arg(|)"], ["conj", "conj(|)"], ["round", "round(|)"], ["e", "e"]],
  Calc: [["d/dx", "d/dx(|)"], ["∫", "int(|, x, 0, 1)"], ["lim", "lim(|, x = 0)"], ["solve", "solve(| = 0, x)"], ["=", " = "], ["∞", "inf"], ["x", "x"], ["y", "y"], ["t", "t"], [",", ", "], ["[ ]", "[|]"], ["mean", "mean([|])"], ["std", "std([|])"], ["median", "median([|])"], ["sum", "sum([|])"], ["min", "min([|])"], ["max", "max([|])"], ["π", "π"]],
  Matrix: [["[ ]", "[|]"], [",", ", "], [";", "; "], ["Aᵀ", "ᵀ"], ["det", "det(|)"], ["inv", "inv(|)"], ["A\\b", " \\ "], ["trace", "trace(|)"], ["A", "A"], ["B", "B"], ["b", "b"], ["=", " = "]],
  Units: [["mm", " mm"], ["m", " m"], ["km", " km"], ["in", " in"], ["N", " N"], ["kN", " kN"], ["kg", " kg"], ["Pa", " Pa"], ["kPa", " kPa"], ["MPa", " MPa"], ["J", " J"], ["W", " W"], ["kW", " kW"], ["s", " s"], ["V", " V"], ["A", " A"], ["Ω", " Ω"], ["kΩ", " kΩ"], ["µF", " µF"], ["mH", " mH"], ["Hz", " Hz"], ["to", " to "]],
};

/** The units calculator: a worksheet whose lines answer as you type, with the original's keypad for a pen; "Put on the board" places them as text. */
/** The export's region (the original's pickRegion): a veil over the board takes a drag; the wheel and a middle- or right-drag
 *  still move the board, so a region bigger than the window can be framed first. Esc or Back lets go of it. */
function RegionPick({ canvas, view, redraw, done }: { canvas: HTMLCanvasElement; view: { current: View }; redraw: () => void; done: (b: Box | null) => void }) {
  const [rect, setRect] = useState<Box | null>(null);
  const drag = useRef<{ x: number; y: number; pan: boolean } | null>(null);
  const local = (e: { clientX: number; clientY: number }) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top] as const; };
  useEffect(() => {
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); done(null); } };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [done]);
  return (
    <div className="pointer-events-auto absolute inset-0 z-30 cursor-crosshair" style={{ background: "rgba(0,0,0,0.12)" }} onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => canvas.dispatchEvent(new WheelEvent("wheel", { clientX: e.clientX, clientY: e.clientY, deltaX: e.deltaX, deltaY: e.deltaY, deltaMode: e.deltaMode, ctrlKey: e.ctrlKey, metaKey: e.metaKey, shiftKey: e.shiftKey, cancelable: true }))}
      onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); const [x, y] = local(e); drag.current = { x, y, pan: e.button === 1 || e.button === 2 }; if (!drag.current.pan) setRect([x, y, x, y]); }}
      onPointerMove={(e) => {
        const d = drag.current; if (!d) return;
        const [x, y] = local(e);
        if (d.pan) { view.current = { ...view.current, x: view.current.x + x - d.x, y: view.current.y + y - d.y }; d.x = x; d.y = y; redraw(); } else setRect([d.x, d.y, x, y]);
      }}
      onPointerUp={(e) => {
        const d = drag.current; drag.current = null;
        if (!d || d.pan) return;
        const [x, y] = local(e);
        setRect(null);
        if (Math.abs(x - d.x) < 8 || Math.abs(y - d.y) < 8) return; // a tap: try again
        const [ax, ay] = toBoard(view.current, Math.min(x, d.x), Math.min(y, d.y)), [bx, by] = toBoard(view.current, Math.max(x, d.x), Math.max(y, d.y));
        done([ax, ay, bx, by]);
      }}
      onPointerCancel={() => { drag.current = null; setRect(null); }}>
      {rect && <div className="pointer-events-none absolute border-2 border-dashed border-[var(--color-accent)] bg-[var(--color-accent)]/10" style={{ left: Math.min(rect[0], rect[2]), top: Math.min(rect[1], rect[3]), width: Math.abs(rect[2] - rect[0]), height: Math.abs(rect[3] - rect[1]) }} />}
      <div className="absolute left-1/2 top-3 flex w-max max-w-[90%] -translate-x-1/2 items-center gap-3 mz-ink rounded-2xl bg-[var(--color-panel)] px-3 py-1.5 text-xs" onPointerDown={(e) => e.stopPropagation()}>
        <span className="flex flex-col"><span>Drag over the part of the board to export</span><span className="text-[var(--color-text-muted)]">Wheel or middle-drag to move the board · Esc to go back</span></span>
        <button type="button" onClick={() => done(null)} className="rounded border border-[var(--color-border)] px-2 py-0.5">Back</button>
      </div>
    </div>
  );
}

function CalcPanel({ text, onText, onPlace, onClose }: { text: string; onText: (s: string) => void; onPlace: (s: string) => void; onClose: () => void }) {
  const lines = calcLines(text);
  const ta = useRef<HTMLTextAreaElement>(null);
  const walk = useRef<number | null>(null); // Up/Down through the lines above, on the line being typed
  const [tab, setTab] = useState<string | null>("Basic");
  /** Type `ins` at the caret (wrapping a selection where it has `|`), or work the caret: back, left, right, a new line. */
  const key = (ins: string) => {
    const el = ta.current; if (!el) return;
    let [a, b] = [el.selectionStart, el.selectionEnd], next = text, at = a;
    if (ins === "⌫") { if (a === b && a > 0) a--; next = text.slice(0, a) + text.slice(b); at = a; }
    else if (ins === "←" || ins === "→") at = Math.max(0, Math.min(text.length, (ins === "←" ? a - 1 : b + 1)));
    else { const [pre, post = ""] = ins.split("|"), sel = text.slice(a, b); next = text.slice(0, a) + pre + sel + post + text.slice(b); at = a + pre.length + sel.length + (ins.includes("|") && !sel ? 0 : post.length); }
    onText(next);
    requestAnimationFrame(() => { el.focus(); el.setSelectionRange(at, at); });
  };
  const keyCls = "h-8 rounded border border-[var(--color-border)] bg-[var(--color-bg)] font-mono hover:border-[var(--color-accent)]";
  const vals = new Map(lines.flatMap((l) => { const m = /^\s*([A-Za-z_]\w*)\s*=(?!=)/.exec(l.src); return m && l.out ? [[m[1]!, l.out] as const] : []; }));
  const names = [...vals.keys()];
  const placed = lines.filter((l) => l.out).map((l) => { const name = /^\s*([A-Za-z_]\w*)\s*=/.exec(l.src); return `${name ? name[1] : l.src.trim()} = ${l.out}`; }).join("\n");
  return (
    <div role="group" aria-label="Units calculator" onKeyDownCapture={(e) => { if (e.key === "Escape") { e.stopPropagation(); onClose(); } }} className="pointer-events-auto flex w-96 max-w-full flex-col gap-1.5 mz-ink rounded-2xl bg-[var(--color-panel)] p-2 text-xs">
      <div className="flex gap-2">
        <textarea ref={ta} autoFocus aria-label="Calculator lines" value={text} rows={Math.max(3, lines.length)} spellCheck={false} onChange={(e) => { walk.current = null; onText(e.target.value); }} onKeyDown={(e) => {
            e.stopPropagation();
            if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === "k") { e.preventDefault(); onClose(); return; }
            const el = e.currentTarget, cut = text.lastIndexOf("\n") + 1;
            if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !(e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) && el.selectionStart >= cut && (walk.current !== null || !text.slice(cut).trim())) {
              const w = walkLines(text, walk.current, e.key === "ArrowUp");
              if (!w) return;
              e.preventDefault(); walk.current = w.walk; onText(w.text);
              requestAnimationFrame(() => el.setSelectionRange(w.text.length, w.text.length));
            }
          }}
          className="min-w-0 flex-1 resize-none rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-1.5 font-mono leading-5 outline-none focus:border-[var(--color-accent)]" />
        <ol aria-label="Answers" className="min-w-[112px] font-mono leading-5" onPointerDown={(e) => e.preventDefault() /* the caret stays in the lines */}>
          {lines.map((l, i) => <li key={i} className={`whitespace-pre ${l.err ? "text-[var(--color-danger-ink,#e5484d)]" : "text-[var(--color-accent)]"}`} title={l.err}>
            {l.err ? "error" : l.out ? <button type="button" title="Use this answer" onClick={() => key(/^[A-Za-z_]\w* = /.test(l.out) ? l.out.split(" = ")[1]!.split(", ")[0]! : l.out)} className="rounded px-0.5 hover:bg-[var(--color-panel-hover)]">{l.out}</button> : "\u00a0"}</li>)}
        </ol>
      </div>
      {names.length > 0 && ( // the variables set above, as the original's chips: a tap types the name
        <div role="group" aria-label="Variables" className="flex flex-wrap gap-1" onPointerDown={(e) => e.preventDefault()}>
          {names.map((n) => <button key={n} type="button" title={`${n} = ${vals.get(n) ?? ""}`} onClick={() => key(n)} className="rounded-full border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-0.5 font-mono hover:border-[var(--color-accent)]">{n}</button>)}
        </div>
      )}
      <p className="text-[var(--color-text-muted)]">Units work: <code>5 km + 300 m</code>, <code>1 h to min</code>, <code>F = 2 kN</code> then <code>F*3 m</code>. So do <code>3+4i</code>, <code>[1, 2; 3, 4]</code> and <code>int(x^2, x, 0, 3)</code>. Tap an answer to use it; on a new line, Up and Down bring back the lines above. Ctrl+Shift+K opens and closes this.</p>
      <div role="tablist" aria-label="Keypad" onKeyDown={(e) => rovingKeyDown(e, '[role="tab"]', { select: true })} className="flex gap-1">
        {[...Object.keys(CALC_KEYS), "Hide"].map((t) => <button key={t} type="button" role="tab" aria-selected={tab === t || (t === "Hide" && !tab)} tabIndex={tab === t || (t === "Hide" && !tab) ? 0 : -1} onClick={() => setTab(t === "Hide" ? null : t)}
          className={`rounded px-2 py-0.5 ${tab === t ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>{t}</button>)}
      </div>
      {tab && (
        <div aria-label={`${tab} keys`} className="grid grid-cols-6 gap-1" onPointerDown={(e) => e.preventDefault() /* the caret stays in the lines */}>
          {CALC_KEYS[tab]!.map(([label, ins]) => <button key={label + ins} type="button" aria-label={label} onClick={() => key(ins)} className={keyCls}>{label}</button>)}
          {[["⌫", "Delete"], ["←", "Caret left"], ["→", "Caret right"], ["↵", "New line"]].map(([k, name]) => <button key={k} type="button" aria-label={name} title={name} onClick={() => key(k === "↵" ? "\n" : k!)} className={keyCls}>{k}</button>)}
        </div>
      )}
      <button type="button" disabled={!placed} onClick={() => onPlace(placed)} className="self-end rounded bg-[var(--color-accent-fill)] px-2.5 py-1 text-[var(--color-on-accent)] disabled:opacity-50">Put on the board</button>
    </div>
  );
}

/** What a selected graph plots: its functions, one a line, and its ranges (a blank y range follows the curves). */
function GraphPanel({ g, onApply, onPreview, onLetGo, onArc, arcStep }: { g: BoardGraph; onApply: (g: BoardGraph) => void; onPreview: (g: BoardGraph) => void; onLetGo: () => void; onArc: () => void; arcStep: number }) {
  const three = g.dim === 3, rad = Math.PI / 180;
  // The original's 2D / 3D switch: a 3D graph starts on a square floor, with z following the surface.
  const setDim = (d: 2 | 3) => {
    if ((d === 3) === three) return;
    if (d === 2) { const { dim: _d, z0: _a, z1: _b, az: _c, el: _e, y0: _f, y1: _g, ...rest } = g; onApply(rest); return; }
    const [x0, x1] = g.x0 === -10 && g.x1 === 10 ? [-2 * Math.PI, 2 * Math.PI] : [g.x0, g.x1]; // ±10 is a lot of waves in 3D
    onApply({ ...g, dim: 3, x0: +x0.toFixed(4), x1: +x1.toFixed(4), y0: +x0.toFixed(4), y1: +x1.toFixed(4), fns: g.fns.length === 1 && /^\s*sin\(x\)\s*$/.test(g.fns[0]!) ? ["sin(x)*cos(y)"] : g.fns });
  };
  const turn = (k: "az" | "el", label: string, min: number, max: number) => {
    return (
      <label className="flex items-center gap-1.5">{label}
        <input type="range" aria-label={label} min={min} max={max} step={1} value={Math.round((g[k] ?? VIEW3[k]) / rad)} className="flex-1"
          onChange={(e) => onPreview({ ...g, [k]: +e.target.value * rad })} onPointerUp={onLetGo} />
      </label>
    );
  };
  const num = (v: FormDataEntryValue | null) => { const n = typeof v === "string" && v.trim() !== "" ? Number(v) : NaN; return Number.isFinite(n) ? n : undefined; };
  const field = "w-16 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1 py-0.5 outline-none focus:border-[var(--color-accent)]";
  return (
    <form role="group" aria-label="Graph" className="pointer-events-auto flex w-80 max-w-full flex-col gap-1.5 mz-ink rounded-b-2xl bg-[var(--color-panel)] p-2 pt-0 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        const f = new FormData(e.currentTarget);
        const fns = String(f.get("fns") ?? "").split("\n").map((s) => s.trim()).filter(Boolean);
        const [x0, x1, y0, y1, z0, z1] = ["x0", "x1", "y0", "y1", "z0", "z1"].map((k) => num(f.get(k)));
        const { y0: _a, y1: _b, deg: _c, z0: _d, z1: _e, ...rest } = g;
        onApply({ ...rest, fns: fns.length ? fns : g.fns, x0: x0 ?? g.x0, x1: x1 !== undefined && x1 > (x0 ?? g.x0) ? x1 : g.x1, ...(y0 !== undefined && y1 !== undefined && y1 > y0 ? { y0, y1 } : {}), ...(three && z0 !== undefined && z1 !== undefined && z1 > z0 ? { z0, z1 } : {}), ...(f.get("deg") ? { deg: true } : {}) });
      }}>
      <div role="radiogroup" aria-label="Dimensions" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]", { select: true })} className="flex gap-1">
        {([[2, "2D", "y = f(x), a curve"], [3, "3D", "z = f(x, y), a surface"]] as const).map(([d, l, t]) => <button key={d} type="button" role="radio" aria-checked={(d === 3) === three} tabIndex={(d === 3) === three ? 0 : -1} title={t} onClick={() => setDim(d)}
          className={`rounded px-2 py-0.5 ${(d === 3) === three ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}>{l}</button>)}
      </div>
      <label className="flex flex-col gap-0.5">{three ? "z = (one function of x and y a line)" : "y = (one a line; arcs: arc(x, y, r, from°, to°))"}
        <textarea name="fns" aria-label="Functions" defaultValue={g.fns.join("\n")} rows={Math.min(5, g.fns.length + 1)} spellCheck={false} onKeyDown={(e) => { e.stopPropagation(); if (isModEnter(e)) { e.preventDefault(); e.currentTarget.form?.requestSubmit(); } }}
          className="resize-y rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-1.5 font-mono outline-none focus:border-[var(--color-accent)]" />
      </label>
      <div className="flex flex-wrap items-center gap-1.5" onKeyDown={(e) => e.stopPropagation()}>
        x <input name="x0" aria-label="x from" type="number" step="any" defaultValue={g.x0} className={field} /> to <input name="x1" aria-label="x to" type="number" step="any" defaultValue={g.x1} className={field} />
        y <input name="y0" aria-label="y from" type="number" step="any" placeholder="auto" defaultValue={g.y0} className={field} /> to <input name="y1" aria-label="y to" type="number" step="any" placeholder="auto" defaultValue={g.y1} className={field} />
        {three && <>z <input name="z0" aria-label="z from" type="number" step="any" placeholder="auto" defaultValue={g.z0} className={field} /> to <input name="z1" aria-label="z to" type="number" step="any" placeholder="auto" defaultValue={g.z1} className={field} /></>}
      </div>
      {three && <>{turn("az", "Turn", -180, 180)}{turn("el", "Tilt", 0, 90)}</>}
      <label className="flex items-center gap-1.5"><input name="deg" type="checkbox" defaultChecked={!!g.deg} /> sin, cos and tan take degrees</label>
      <div className="flex items-center justify-end gap-1.5">
        {!three && <button type="button" aria-pressed={arcStep > 0} title="Tap three points on the graph: where the arc starts, one it passes through, where it ends. Or type arc(centre x, centre y, radius, from°, to°)" onClick={onArc}
          className={`rounded px-2.5 py-1 ${arcStep > 0 ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "bg-[var(--color-bg)] hover:bg-[var(--color-panel-hover)]"}`}>{arcStep > 0 ? `Arc: tap point ${arcStep} of 3` : "Draw an arc"}</button>}
        <button type="submit" className="rounded bg-[var(--color-accent-fill)] px-2.5 py-1 text-[var(--color-on-accent)]">Plot</button>
      </div>
    </form>
  );
}

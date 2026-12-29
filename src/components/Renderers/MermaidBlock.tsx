import { mayReachWeb, pictureRules, showOnce, usePictureRules, wasShown } from "@/lib/webPictures";
import { HeldBack } from "./WebPicture";
import { useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { contentKey, useKept } from "@/lib/kept";
import { createPortal } from "react-dom";
import type { Mermaid } from "mermaid";
import {
  Loader2, GitBranch, Wand2, ZoomIn, ZoomOut, RotateCcw, Move,
  ChevronsUpDown, ChevronsDownUp, Maximize2, Minimize2, Shrink,
} from "lucide-react";
import { useApp } from "@/store/app";
import { usePaneChatId } from "@/lib/paneChat";
import { StillWriting, useSettledValue } from "@/lib/useSettledValue";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { useDialogFocus } from "@/lib/useDialogFocus";
import * as api from "@/lib/tauri";
import { CHROME_QUIET } from "@/lib/chrome";
import { edgeStroke, edgeSegments, itemBoxes, segmentPath, type Box, type Segments, type Side } from "@/lib/edgeSegments";
import { whenAway } from "@/lib/appActivity";
import { maxZoom } from "@/lib/diagramZoom";
import { useChartTheme } from "./ChartBlock";

const MIN_ZOOM = 0.4;
const ZOOM_STEP = 1.2;
/** The viewport's `px-3`, in px — the frame's inner box excludes it. */
const VIEWPORT_PADDING = 12;
/** Its top and bottom (`pt-10 pb-6`, `coarse:pt-16`): room for the zoom toolbar above the
 *  drawing and the "drag to pan" hint below it, which otherwise sat on the top
 *  and bottom nodes — on a phone, over their labels. A finger's buttons are 44px tall. */
const paddingY = () => (matchMedia("(pointer: coarse)").matches ? 64 : 40) + 24;
/** The SVG's drawn parts, whose boxes say where the drawing really is — not its viewBox. */
const DRAWN = "rect, circle, ellipse, polygon, polyline, path, line, text, foreignObject, image";

/** Ceiling on the "taller" canvas, as a fraction of the window. Deliberately
 *  short of the whole thing: this is still a block in a conversation, and
 *  fullscreen is one button away. */
const TALL_VIEWPORT_FRACTION = 0.7;
/** How far "taller" will magnify a diagram that is shorter than that ceiling.
 *  The mode fills its height, and for a wide, short diagram — a sequence
 *  diagram especially — filling 70vh unopposed means 3–4x and both edges off
 *  screen. Two is enough to read labels by while most of the width stays put. */
const TALL_MAX_SCALE = 2;

// Cache rendered SVGs by source and colours (`drawnAs`) so remounts reuse the
// result immediately without re-invoking the mermaid renderer.
const svgCache = new Map<string, string>();
/**
 * Diagrams kept. A long session drew every diagram it ever showed into this and
 * held them all; a big one is hundreds of KB of SVG. Past the cap the oldest go,
 * and a remount of one of those simply renders again.
 */
const SVG_CACHE_MAX = 64;
whenAway(() => svgCache.clear());
function cacheSvg(key: string, svg: string) {
  svgCache.delete(key);
  svgCache.set(key, svg);
  if (svgCache.size > SVG_CACHE_MAX) {
    const oldest = svgCache.keys().next().value;
    if (oldest !== undefined) svgCache.delete(oldest);
  }
}

/**
 * Broken source → the repaired source the model returned for it. Remounts and
 * re-groups reuse the known fix instead of paying for another repair request,
 * and it keeps a fix applied while the store still holds stale messages.
 *
 * Repairs are only ever started by the user now (0.12.5) — see
 * `MermaidErrorView`. A diagram that fails to render says so and waits.
 */
const fixCache = new Map<string, string>();

/**
 * Reads the current theme variables from CSS so Mermaid follows whatever
 * scheme the app is in (dark / light / custom accent).
 */
function readThemeVars() {
  const cs = getComputedStyle(document.documentElement);
  const get = (name: string, fallback: string) =>
    cs.getPropertyValue(name).trim() || fallback;
  return {
    bg: get("--color-bg", "#0b0d10"),
    panel: get("--color-panel", "#14171c"),
    panelHover: get("--color-panel-hover", "#1b1f25"),
    border: get("--color-border", "#262b33"),
    text: get("--color-text", "#e4e6eb"),
    textMuted: get("--color-text-muted", "#8b929e"),
    accent: get("--color-accent", "#4f9cf9"),
  };
}

/** What a drawing depends on beside its source: the colours and text size are written into the SVG. */
const paintKey = () => [...Object.values(readThemeVars()), document.documentElement.style.fontSize].join("|");
const drawnAs = (source: string, paint = paintKey()) => `${paint}\n${source}`;

/**
 * mermaid is ~2.9 MB minified — the largest thing in the app. Fetched on the
 * first diagram rather than at startup, so a session that never draws one never
 * parses it (and never holds it in memory).
 */
let mermaidLoad: Promise<Mermaid> | null = null;
function loadMermaid(): Promise<Mermaid> {
  mermaidLoad ??= import("mermaid").then((m) => m.default);
  return mermaidLoad;
}

function initializeMermaid(mermaid: Mermaid) {
  const t = readThemeVars();
  mermaid.initialize({
    startOnLoad: false,
    theme: "base",
    themeVariables: {
      background: "transparent",
      primaryColor: t.panel,
      primaryTextColor: t.text,
      primaryBorderColor: t.border,
      secondaryColor: t.panelHover,
      tertiaryColor: t.bg,
      lineColor: t.textMuted,
      textColor: t.text,
      mainBkg: t.panel,
      nodeBorder: t.border,
      clusterBkg: t.bg,
      clusterBorder: t.border,
      edgeLabelBackground: t.panel,
      fontFamily: 'Inter, -apple-system, "Segoe UI", sans-serif',
      fontSize: `${0.8125 * (parseFloat(document.documentElement.style.fontSize) || 16)}px`, // px is all mermaid measures in
      // Mind maps, timelines and journeys colour by cScale, which "base" derives
      // from the panel colour and then darkens by 25: black on a dark theme.
      // Mid-tone hues (darkened to ~37% lightness) with white labels read on both.
      ...Object.fromEntries(Array.from({ length: 12 }, (_, i) => [
        [`cScale${i}`, `hsl(${(215 + i * 30) % 360}, 55%, 62%)`],
        [`cScaleLabel${i}`, "#ffffff"],
      ]).flat()),
      // A mind map's root is drawn in git0, also black by the same derivation.
      git0: t.accent,
      gitBranchLabel0: "#ffffff",
    },
    flowchart: { useMaxWidth: true, htmlLabels: true, curve: "basis" },
    sequence: { useMaxWidth: true },
    gantt: { useMaxWidth: true },
    securityLevel: "antiscript", // a diagram is a model's words; still draws HTML labels
  });
}

let drawings = 0;
let initialized = false;
let lastThemeKey = "";

async function ensureInitialized(): Promise<Mermaid> {
  const mermaid = await loadMermaid();
  const key = paintKey();
  if (!initialized || key !== lastThemeKey) {
    initializeMermaid(mermaid);
    initialized = true;
    lastThemeKey = key;
  }
  return mermaid;
}

/** Mermaid's SVG as the app shows it: no background of its own, and all of it in view. */
function finished(svg: string): string {
  const plain = svg
    .replace(/(<svg[^>]*?)\s+style="[^"]*background[^"]*"/i, "$1")
    .replace(/background-color:\s*[^;"]+;?/gi, "");
  if (!/<a[\s>]/.test(plain)) return plain;
  // Mermaid measures a node with a link as if it stood at the top left, and cuts the drawing short by that much.
  const host = document.createElement("div");
  host.style.cssText = "position:fixed;left:-10000px;top:0;width:1000px;";
  host.innerHTML = plain;
  document.body.append(host);
  const el = host.querySelector("svg")!;
  const { x, y, width, height } = el.getBBox();
  if (width > 0 && height > 0) {
    el.setAttribute("viewBox", `${x - 8} ${y - 8} ${width + 16} ${height + 16}`);
    if (el.style.maxWidth) el.style.maxWidth = `${width + 16}px`;
  }
  host.remove();
  return el.outerHTML;
}

/**
 * Render Mermaid source to a standalone SVG string outside React — used by the
 * PDF export so diagrams appear in the document as diagrams rather than as a
 * blob of source. Shares the component's cache and theme initialization, and
 * returns null instead of throwing when the source doesn't parse.
 */
export async function renderMermaidSvg(source: string): Promise<string | null> {
  const clean = source.trim();
  // An export keeps a held diagram as its source.
  if (!clean || (pictureRules().mode !== "show" && !wasShown(clean) && mayReachWeb(clean))) return null;
  const key = drawnAs(clean);
  const cached = svgCache.get(key);
  if (cached) return cached;
  const id = "mermaid-export-" + Math.random().toString(36).slice(2, 10);
  try {
    const mermaid = await ensureInitialized();
    const { svg } = await mermaid.render(id, clean);
    const cleaned = finished(svg);
    cacheSvg(key, cleaned);
    return cleaned;
  } catch {
    return null;
  } finally {
    document.querySelectorAll(`[id^="d${id}"]`).forEach((n) => n.remove());
  }
}

// Diagrams render one at a time, a frame apart: a fast scroll through a long
// chat brings several near at once, and each is tens of milliseconds of layout.
let turn: Promise<void> = Promise.resolve();
function inTurn<T>(job: () => Promise<T>): Promise<T> {
  const run = turn.then(() => new Promise<void>((r) => requestAnimationFrame(() => r()))).then(job);
  turn = run.then(() => {}, () => {});
  return run;
}

/**
 * Identifies the stored `draw_diagram` call behind this block (0.9.8).
 *
 * Only affects whether a repair is written back to disk: with both ids the
 * corrected source replaces the stored call and survives a reload, without them
 * `fix_diagram` returns the correction for display only. Either way the repair
 * itself works, so a diagram from a fenced code block is repaired the same way
 * as one from a tool call — it just doesn't persist.
 */
export interface MermaidAutoFix {
  chatId: string;
  messageId?: string | null;
  toolCallId?: string | null;
}

/**
 * True once `ref` has come within about a screen of the viewport, and from then
 * on. Rendering a diagram is mermaid laying out text in the DOM — tens of
 * milliseconds each — and a long chat holds hundreds of them, nearly all off
 * screen: rendered eagerly, opening a 2000-message chat kept the page busy for
 * minutes.
 */
function useNearViewport(ref: React.RefObject<HTMLElement | null>): boolean {
  const [near, setNear] = useState(() => typeof IntersectionObserver === "undefined");
  useEffect(() => {
    const el = ref.current;
    if (near || !el) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setNear(true);
      },
      { rootMargin: "1000px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [near, ref]);
  return near;
}

export function MermaidBlock({
  source,
  onRenderError,
  autoFix,
}: {
  source: string;
  onRenderError?: () => void;
  autoFix?: MermaidAutoFix;
}) {
  const [svg, setSvg] = useState<string>("");
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const holderRef = useRef<HTMLDivElement>(null);
  const near = useNearViewport(holderRef);
  const originalSource = source.trim();
  // A repair already known for this source is applied before the first render,
  // so a remount never shows the broken diagram or re-asks the model.
  const [repaired, setRepaired] = useState<string | null>(
    () => fixCache.get(originalSource) ?? null,
  );
  const [repairing, setRepairing] = useState(false);
  // Set when a repair came back no better, so the error view can say so. It
  // still offers to retry: the old one-attempt guard existed because repairs
  // fired on their own and could loop, which they no longer do.
  const [repairFailed, setRepairFailed] = useState(false);
  // Held back until the source stops changing: while a diagram streams in, an
  // unclosed fence is already a code block, so every intermediate length would
  // otherwise be handed to `mermaid.render` and fail to parse (0.16.1).
  const cleanSource = useSettledValue(repaired ?? originalSource);
  const writing = useContext(StillWriting);
  useChartTheme(); // draws this block again when the colours or the text size change
  const paint = paintKey();
  const shown = useRef("");
  // Held in a ref so a fresh object identity from the parent doesn't re-run the
  // render effect on every re-render.
  const autoFixRef = useRef(autoFix);
  autoFixRef.current = autoFix;
  // Mermaid fetches while it draws (an image node, a label, a style), so a diagram that could is held whole.
  const rules = usePictureRules();
  const held = rules.mode !== "show" && !wasShown(cleanSource) && mayReachWeb(cleanSource);

  // A new diagram in the same slot starts over from whatever is known about it.
  useEffect(() => {
    setRepairing(false);
    setRepairFailed(false);
    setRepaired(fixCache.get(originalSource) ?? null);
  }, [originalSource]);

  // The chat whose model does the repairing. The block's own tool call names it
  // when there is one; a fenced diagram belongs to whatever chat is on screen.
  const activeChatId = usePaneChatId();
  const repairChatId = autoFix?.chatId ?? activeChatId;

  /**
   * Ask the model to correct this source and swap the result in place.
   *
   * The whole repair stays out of the conversation: `fix_diagram` puts the
   * broken source and the parser error to the model on their own, forces one
   * `draw_diagram` call, and writes the answer back over the stored call. No
   * turn is added, nothing is sent as if the user had typed it.
   *
   * Only ever reached from the button in the error view. Until 0.12.5 this ran
   * by itself the moment a diagram failed to parse, which meant a render error
   * silently spent a model request the user hadn't asked for and couldn't
   * decline — and on a chat full of broken diagrams, one per block.
   */
  const requestRepair = useCallback(async (renderError: string) => {
    const target = autoFixRef.current;
    const chatId = target?.chatId ?? repairChatId;
    if (!chatId) return;
    setRepairing(true);
    setRepairFailed(false);
    try {
      // The ids are optional: with them the fix is persisted over the stored
      // tool call, without them it is returned for this session only.
      const fix = await api.fixDiagram({
        chatId,
        messageId: target?.messageId ?? null,
        toolCallId: target?.toolCallId ?? null,
        source: originalSource,
        error: renderError,
      });
      fixCache.set(originalSource, fix.source);
      setRepaired(fix.source);
    } catch (e) {
      // Surface the original error again rather than leaving the user staring
      // at a stalled progress bar.
      console.error("diagram repair failed", e);
      setRepairFailed(true);
    } finally {
      setRepairing(false);
    }
  }, [originalSource, repairChatId]);

  useEffect(() => {
    if (!cleanSource || held) {
      setSvg("");
      setLoading(!!cleanSource);
      return;
    }

    // Serve from cache immediately — no spinner, no re-render flicker.
    const key = drawnAs(cleanSource, paint);
    const cached = svgCache.get(key);
    if (cached) {
      shown.current = cleanSource;
      setSvg(cached);
      setError(null);
      setLoading(false);
      return;
    }

    // Off screen: the placeholder holds the slot until it scrolls near. A block
    // that mounted from the cache never showed it, so nothing was watching:
    // show it now, or a changed source would wait behind the old diagram for good.
    if (!near) {
      setSvg("");
      setLoading(true);
      return;
    }

    let cancelled = false;
    // Never one used before: the same drawing in another tab has its id too, and Mermaid would draw into that one.
    const renderId = `mermaid-${++drawings}`;
    // In new colours, the old drawing stays up until the new one is there.
    if (shown.current !== cleanSource) setLoading(true);
    setError(null);
    (async () => {
      try {
        const out = await inTurn(async () => (cancelled ? null : (await ensureInitialized()).render(renderId, cleanSource)));
        if (out && !cancelled) {
          const { svg } = out;
          const cleaned = finished(svg);
          cacheSvg(key, cleaned);
          shown.current = cleanSource;
          setSvg(cleaned);
          setLoading(false);
        }
      } catch (e: any) {
        const message = String(e?.message || e);
        document.querySelectorAll(`[id^="d${renderId}"]`).forEach((n) => n.remove());
        if (cancelled) return;
        // Say what went wrong and stop. Correcting it is the user's call — see
        // `requestRepair`.
        setError(message);
        setLoading(false);
        onRenderError?.();
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [cleanSource, originalSource, near, held, paint]);

  if (repairing) {
    return <MermaidRepairingView />;
  }

  if (held) {
    return (
      <div ref={holderRef} className="my-2">
        <HeldBack what="This diagram links to the web" onShow={rules.mode === "ask" ? () => showOnce(cleanSource) : undefined} />
        <pre className="mt-1 overflow-x-auto rounded border border-[var(--color-border)] p-2 text-xs">{cleanSource}</pre>
      </div>
    );
  }

  if (error && !writing) {
    return (
      <MermaidErrorView
        error={error}
        source={cleanSource}
        canRepair={!!repairChatId}
        onRepair={() => void requestRepair(error)}
        repairFailed={repairFailed}
      />
    );
  }

  // While it is written, what is drawn so far stays up until the next drawing is there.
  if ((loading && !writing) || !svg) {
    return (
      <div ref={holderRef} className="my-2 flex items-center gap-3 rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-4 text-xs text-[var(--color-text-muted)]">
        <div className="relative flex h-9 w-9 items-center justify-center">
          <GitBranch
            size={16}
            className="absolute text-[var(--color-text-muted)] opacity-60"
          />
          {/* Spins only while rendering: a placeholder still waiting to scroll near would spin all day. */}
          <Loader2
            size={32}
            className={`absolute text-[var(--color-accent)] opacity-40 ${near ? "animate-spin" : ""}`}
          />
        </div>
        <div>
          <div className="font-medium text-[var(--color-text)]">
            Rendering diagram…
          </div>
          <div>First render of each diagram type loads its definitions.</div>
        </div>
      </div>
    );
  }

  return <MermaidViewport svg={svg} source={cleanSource} />;
}

/** The zoom cap for the drawing as laid out now (the transform doesn't count). */
function zoomCap(content: HTMLElement | null) {
  const svg = content?.querySelector("svg");
  return maxZoom(svg?.viewBox?.baseVal?.width ?? 0, svg?.clientWidth ?? 0);
}

/**
 * Holds the rendered Mermaid SVG and provides zoom (mouse wheel + buttons)
 * and pan (drag) inside the viewport. Resetting returns to fit-to-width.
 *
 * The viewport comes in three sizes. Inline it is short enough to stay a part
 * of the conversation rather than taking it over; "taller" trades that for room
 * when a diagram genuinely needs it; fullscreen gives the diagram the window,
 * which is the only thing that helps a wide sequence diagram — extra height
 * does nothing for one. All three are the same component instance, so zoom and
 * pan survive the switch: opening fullscreen keeps whatever the user had
 * already framed instead of throwing it away.
 */
function MermaidViewport({ svg, source }: { svg: string; source: string }) {
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [expanded, setExpanded] = useKept(`diagram:${useMemo(() => contentKey(source), [source])}`, false);
  const [fullscreen, setFullscreen] = useState(false);
  // The height the block occupied in the thread, held while it is fullscreen.
  const slotRef = useRef<HTMLDivElement>(null);
  const [slotHeight, setSlotHeight] = useState<number | null>(null);
  // Escape leaves fullscreen — through the shared layer stack, so a diagram
  // opened from inside a modal closes itself first and leaves the modal up.
  useDismissOnEscape(fullscreen, () => setFullscreen(false));
  const overlayRef = useRef<HTMLDivElement>(null);
  useDialogFocus(overlayRef, fullscreen);

  const toggleFullscreen = useCallback(() => {
    if (!fullscreen) setSlotHeight(slotRef.current?.offsetHeight ?? null);
    setFullscreen(!fullscreen);
  }, [fullscreen]);
  // Live state. Refs are used for state that doesn't drive layout — drag origin,
  // active pointers (for pinch detection), the current pinch snapshot — so we
  // can avoid re-rendering on every pointer-move event.
  const dragRef = useRef<{
    startX: number;
    startY: number;
    panX: number;
    panY: number;
  } | null>(null);
  const pointersRef = useRef<Map<number, { x: number; y: number }>>(new Map());
  const pinchRef = useRef<{
    startDist: number;
    startZoom: number;
    startPan: { x: number; y: number };
    centerX: number;
    centerY: number;
  } | null>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  // Kept: React 19 sets the HTML again for a new object with the same text, and a diagram's own style sheet then restyles the whole page.
  const html = useMemo(() => ({ __html: svg }), [svg]);
  // Height of the taller canvas, in px — sized to the diagram it is showing
  // (see `applyBaseline`). Null until the mode has been opened once.
  const [tallHeight, setTallHeight] = useState<number | null>(null);
  // Inline, a diagram wider than the column opens at its own size rather than
  // shrunk to fit (30 Nov review, BC); this is the box height that view needs.
  const [inlineHeight, setInlineHeight] = useState<number | null>(null);
  // Where each side of the frame shows its edge: only along what lies past it.
  const [edges, setEdges] = useState<{ segs: Segments; w: number; h: number; r: number } | null>(null);
  // The drawn parts' boxes as fractions of the SVG's own box, per rendered SVG:
  // pan and zoom move them all together, so they're measured once.
  const boxesRef = useRef<{ svg: string; boxes: Box[] } | null>(null);
  const frameRef = useRef<HTMLDivElement>(null);
  // Laid-out width ÷ own width: the label reads 100% at the diagram's own size.
  const [ratio, setRatio] = useState(1);

  /**
   * The view this mode starts in — what "Reset view" returns to, and what
   * opening a bigger canvas snaps to.
   *
   * Inline, 1 already means "all of it": Mermaid renders responsively, so the
   * SVG has laid itself out to the column width. A bigger canvas is only worth
   * opening if the diagram grows into it, and the two canvases grow it
   * differently because their constraints differ:
   *
   * - Fullscreen has width to spare, so the diagram scales until whichever edge
   *   meets the frame first and all of it stays on screen.
   * - Taller keeps the column's width. Fitting both edges there can only ever
   *   return 1 — the diagram is already exactly as wide as the column — which
   *   is why raising the height cap alone did nothing at all. So it fills the
   *   height instead: a tall diagram shrinks until all of it shows, a short one
   *   magnifies (up to `TALL_MAX_SCALE`) and overflows into a sideways pan.
   *   The canvas is then trimmed to whatever that produced, so the mode never
   *   opens a tall box with the diagram floating in the middle of it.
   */
  const applyBaseline = useCallback(() => {
    const set = (next: number) => {
      setZoom((z) => (Math.abs(z - next) < 0.001 ? z : next));
      setPan((p) => (p.x === 0 && p.y === 0 ? p : { x: 0, y: 0 }));
    };
    const v = viewportRef.current;
    const c = contentRef.current;
    if (!fullscreen && !expanded) {
      // 100% is the SVG's own width (its viewBox); the column shrank it to
      // `clientWidth`. Scale back up and pin the top-left corner in view.
      const svgEl = c?.querySelector("svg");
      const natural = svgEl?.viewBox?.baseVal?.width ?? 0;
      const shown = svgEl?.clientWidth ?? 0;
      const z = c && svgEl && shown > 0 && natural > shown * 1.05 ? Math.min(natural / shown, zoomCap(c)) : 1;
      if (z === 1 || !c || !svgEl) {
        set(1);
        setInlineHeight(null);
        return;
      }
      setZoom(z);
      // The transform scales about the centre, so the top-left moved out by (z-1)/2 of each side.
      setPan({ x: ((z - 1) * c.offsetWidth) / 2, y: ((z - 1) * c.offsetHeight) / 2 });
      setInlineHeight(Math.min(37.5 * useApp.getState().uiPx, Math.round(svgEl.clientHeight * z + paddingY())));
      return;
    }
    if (!v || !c) return;
    // Layout sizes — the transform we are about to change doesn't affect them,
    // so this doesn't compound across calls. The SVG's, not the full-width box's.
    const svgEl = c.querySelector("svg");
    const cw = svgEl?.clientWidth || c.offsetWidth;
    const ch = svgEl?.clientHeight || c.offsetHeight;
    if (cw <= 0 || ch <= 0) return;

    if (fullscreen) {
      const boxW = v.clientWidth - VIEWPORT_PADDING * 2;
      const boxH = v.clientHeight - paddingY();
      if (boxW <= 0 || boxH <= 0) return;
      set(clamp(Math.min(boxW / cw, boxH / ch), MIN_ZOOM, zoomCap(c)));
      return;
    }

    // Measured against the ceiling rather than the box's current height, so the
    // height this sets can't feed back into the next measurement.
    const ceiling = window.innerHeight * TALL_VIEWPORT_FRACTION - paddingY();
    if (ceiling <= 0) return;
    const scale = clamp(Math.min(TALL_MAX_SCALE, ceiling / ch), MIN_ZOOM, zoomCap(c));
    setTallHeight(Math.round(Math.min(ceiling, ch * scale) + paddingY()));
    set(scale);
  }, [fullscreen, expanded]);

  // The frame resizes in the same commit that flips the mode, so measure on the
  // next frame, once layout has settled around the new box. Re-runs for a new
  // diagram too: a different SVG wants its own starting view.
  useEffect(() => {
    const id = requestAnimationFrame(applyBaseline);
    return () => cancelAnimationFrame(id);
  }, [applyBaseline, svg]);

  const reset = applyBaseline;
  /** Inline: the whole diagram in the column, as it used to open. */
  const fitInline = useCallback(() => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setInlineHeight(null);
  }, []);

  // After every move, where the frame still hides part of the diagram: on the
  // next frame (a drag has no transition), and again once the 80ms transform
  // transition has settled.
  useEffect(() => {
    const measure = () => {
      const v = viewportRef.current?.getBoundingClientRect();
      const svgEl = contentRef.current?.querySelector("svg");
      const d = svgEl?.getBoundingClientRect();
      if (!v || !d || !svgEl || d.width <= 0 || d.height <= 0) return;
      if (boxesRef.current?.svg !== svg) {
        const boxes: Box[] = [];
        const lines: Box[] = [];
        svgEl.querySelectorAll(DRAWN).forEach((el) => {
          if (el.closest("defs, marker")) return;
          const b = el.getBoundingClientRect();
          if (b.width <= 0 && b.height <= 0) return;
          const f = { left: (b.left - d.left) / d.width, right: (b.right - d.left) / d.width, top: (b.top - d.top) / d.height, bottom: (b.bottom - d.top) / d.height };
          // Connectors (edges, lifelines, frames drawn as strokes) aren't items: the line faces the boxes they join.
          const stroked = el.matches("line, polyline") || (el.matches("path, rect, polygon") && getComputedStyle(el).fill === "none");
          (stroked ? lines : boxes).push(f);
        });
        boxesRef.current = { svg, boxes: boxes.length > 0 ? itemBoxes(boxes) : lines };
      }
      const at = (f: Box): Box => ({ left: d.left + f.left * d.width, right: d.left + f.right * d.width, top: d.top + f.top * d.height, bottom: d.top + f.bottom * d.height });
      const next = {
        segs: edgeSegments(v, boxesRef.current.boxes.map(at)),
        w: Math.round(v.width),
        h: Math.round(v.height),
        r: frameRef.current ? parseFloat(getComputedStyle(frameRef.current).borderTopLeftRadius) || 0 : 0,
      };
      setEdges((e) => (e && JSON.stringify(e) === JSON.stringify(next) ? e : next));
    };
    const raf = requestAnimationFrame(measure);
    const id = window.setTimeout(() => {
      measure();
      const svgEl = contentRef.current?.querySelector("svg");
      const natural = svgEl?.viewBox?.baseVal?.width ?? 0;
      setRatio(svgEl && natural > 0 && svgEl.clientWidth > 0 ? svgEl.clientWidth / natural : 1);
    }, 120);
    return () => {
      cancelAnimationFrame(raf);
      window.clearTimeout(id);
    };
  }, [zoom, pan, svg, expanded, fullscreen, inlineHeight]);
  /** Bring more of the diagram in from that side: most of a viewport's worth. */
  const panToward = (side: Side) => {
    const v = viewportRef.current;
    if (!v) return;
    const dx = side === "left" ? 1 : side === "right" ? -1 : 0;
    const dy = side === "top" ? 1 : side === "bottom" ? -1 : 0;
    setPan((p) => ({ x: p.x + dx * v.clientWidth * 0.6, y: p.y + dy * v.clientHeight * 0.6 }));
  };

  /**
   * Zoom to `next` while keeping the screen point (clientX, clientY) anchored
   * to the same diagram coordinate. Caller passes the zoom/pan that should be
   * treated as the reference — for wheel/button zoom this is the current
   * state, for pinch it's the state captured at the start of the pinch (so
   * cumulative pinch movement stays stable as the user's fingers slide).
   */
  const applyZoomAround = useCallback(
    (
      next: number,
      clientX: number,
      clientY: number,
      fromZoom: number,
      fromPan: { x: number; y: number },
    ) => {
      const v = viewportRef.current;
      if (!v || next === fromZoom) {
        setZoom(next);
        return;
      }
      const rect = v.getBoundingClientRect();
      const cx = clientX - rect.left - rect.width / 2;
      const cy = clientY - rect.top - rect.height / 2;
      setZoom(next);
      setPan({
        x: cx - ((cx - fromPan.x) * next) / fromZoom,
        y: cy - ((cy - fromPan.y) * next) / fromZoom,
      });
    },
    [],
  );

  const zoomBy = useCallback(
    (factor: number, clientX?: number, clientY?: number) => {
      const v = viewportRef.current;
      const rect = v?.getBoundingClientRect();
      const targetX = clientX ?? (rect ? rect.left + rect.width / 2 : 0);
      const targetY = clientY ?? (rect ? rect.top + rect.height / 2 : 0);
      const next = clamp(zoom * factor, MIN_ZOOM, zoomCap(contentRef.current));
      applyZoomAround(next, targetX, targetY, zoom, pan);
    },
    [zoom, pan, applyZoomAround],
  );

  // Ctrl/cmd + wheel = zoom. Plain wheel scrolls the outer thread. Listened for
  // by hand: React's is passive, so the whole window zoomed as well.
  const wheelRef = useRef(zoomBy);
  wheelRef.current = zoomBy;
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      wheelRef.current(e.deltaY < 0 ? ZOOM_STEP : 1 / ZOOM_STEP, e.clientX, e.clientY);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [fullscreen]);

  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      // Captured, a press on one of the diagram's links would never click it.
      if ((e.target as Element).closest("a")) return;
      // Track every active pointer so we can pivot between drag and pinch
      // as fingers come down and up.
      pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      try {
        (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
      } catch {}
      if (pointersRef.current.size === 2) {
        // Second finger — switch to pinch. Cancel any single-pointer drag.
        const [a, b] = [...pointersRef.current.values()];
        pinchRef.current = {
          startDist: distance(a, b),
          startZoom: zoom,
          startPan: pan,
          centerX: (a.x + b.x) / 2,
          centerY: (a.y + b.y) / 2,
        };
        dragRef.current = null;
      } else if (pointersRef.current.size === 1 && e.button === 0) {
        dragRef.current = {
          startX: e.clientX,
          startY: e.clientY,
          panX: pan.x,
          panY: pan.y,
        };
      }
    },
    [pan, zoom],
  );

  const onPointerMove = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      if (!pointersRef.current.has(e.pointerId)) return;
      pointersRef.current.set(e.pointerId, { x: e.clientX, y: e.clientY });
      const pinch = pinchRef.current;
      if (pinch && pointersRef.current.size >= 2) {
        const [a, b] = [...pointersRef.current.values()];
        const dist = distance(a, b);
        if (pinch.startDist <= 0) return;
        const next = clamp(
          (pinch.startZoom * dist) / pinch.startDist,
          MIN_ZOOM,
          zoomCap(contentRef.current),
        );
        applyZoomAround(
          next,
          pinch.centerX,
          pinch.centerY,
          pinch.startZoom,
          pinch.startPan,
        );
        return;
      }
      const d = dragRef.current;
      if (d && pointersRef.current.size === 1) {
        setPan({
          x: d.panX + (e.clientX - d.startX),
          y: d.panY + (e.clientY - d.startY),
        });
      }
    },
    [applyZoomAround],
  );

  const onPointerUp = useCallback((e: React.PointerEvent<HTMLDivElement>) => {
    pointersRef.current.delete(e.pointerId);
    try {
      (e.currentTarget as HTMLDivElement).releasePointerCapture(e.pointerId);
    } catch {}
    if (pointersRef.current.size < 2) pinchRef.current = null;
    if (pointersRef.current.size === 0) dragRef.current = null;
  }, []);

  // Either canvas the user opened deliberately, as opposed to the block's
  // resting size in the thread.
  const framed = fullscreen || expanded;

  const frame = (
    <div
      ref={frameRef}
      className={
        fullscreen
          ? "relative flex h-full w-full flex-col overflow-hidden rounded-lg bg-[var(--color-panel)]"
          : "relative rounded"
      }
      style={fullscreen ? undefined : { background: "transparent" }}
    >
      <div
        ref={viewportRef}
        className={`flex justify-center overflow-hidden px-3 pb-6 pt-10 coarse:pt-16 select-none [&_svg]:mx-auto [&_svg]:block [&_svg]:max-w-full [&_svg]:!bg-transparent ${
          // Inline, the content keeps the drawing's height rather than stretching to the box,
          // so scaling about its centre and pinning the top-left agree (BC).
          framed ? "items-center" : "items-start"
        } ${fullscreen ? "min-h-0 flex-1" : ""}`}
        style={{
          // In the thread a finger going up or down scrolls the chat; sideways and two fingers move the diagram.
          touchAction: fullscreen ? "none" : "pan-y",
          cursor: dragRef.current ? "grabbing" : "grab",
          // Taller is an explicit height, not a larger cap. A cap does nothing
          // at all for a diagram that is already shorter than it — which is
          // most of them, since the SVG lays itself out to the column width —
          // so raising it was the reason the button appeared to be dead.
          height: expanded && !fullscreen && tallHeight != null ? tallHeight : !framed && inlineHeight != null ? inlineHeight : undefined,
          maxHeight: framed ? undefined : "600px",
        }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {/* Full width: Mermaid's SVG is width="100%" with a max-width of its own
            size, and in a shrink-to-fit box that percentage has nothing to
            resolve against, so every diagram drew at the 300px default. */}
        <div
          ref={contentRef}
          className="w-full"
          style={{
            transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
            transformOrigin: "center center",
            transition: dragRef.current ? "none" : "transform 80ms linear",
          }}
          dangerouslySetInnerHTML={html}
        />
      </div>
      <div className="absolute right-2 top-2 flex max-w-[calc(100%-1rem)] items-center gap-1 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)]/90 p-0.5 text-[var(--color-text-muted)] backdrop-blur">
        <ZoomButton title="Zoom out" onClick={() => zoomBy(1 / ZOOM_STEP)}>
          <ZoomOut size={12} />
        </ZoomButton>
        <span className={`px-1 font-mono text-2xs tabular-nums ${fullscreen ? "" : "coarse:hidden"}`}>
          {Math.round(zoom * ratio * 100)}%
        </span>
        <ZoomButton title="Zoom in" onClick={() => zoomBy(ZOOM_STEP)}>
          <ZoomIn size={12} />
        </ZoomButton>
        <ZoomButton title={framed ? "Reset view" : "Back to 100%"} onClick={reset}>
          <RotateCcw size={12} />
        </ZoomButton>
        {!framed && (
          <ZoomButton title="Fit the whole diagram" onClick={fitInline}>
            <Shrink size={12} />
          </ZoomButton>
        )}
        <span className="mx-0.5 h-4 w-px bg-[var(--color-border)]" />
        {/* Height is only worth offering while the diagram is in the thread —
            fullscreen is already as tall as the window goes. */}
        {!fullscreen && (
          <ZoomButton
            title={expanded ? "Shorter view" : "Taller view"}
            onClick={() => setExpanded((v) => !v)}
          >
            {expanded ? <ChevronsDownUp size={12} /> : <ChevronsUpDown size={12} />}
          </ZoomButton>
        )}
        <ZoomButton
          title={fullscreen ? "Exit fullscreen (Esc)" : "Fullscreen"}
          onClick={toggleFullscreen}
        >
          {fullscreen ? <Minimize2 size={12} /> : <Maximize2 size={12} />}
        </ZoomButton>
      </div>
      {edges && <EdgeSegments {...edges} onPan={panToward} />}
      <div className="pointer-events-none absolute bottom-1.5 left-2 flex items-center gap-1 text-2xs text-[var(--color-text-muted)]">
        <Move size={10} /> drag to pan · <span className="coarse:hidden">ctrl+wheel or </span>pinch to zoom
        {fullscreen && <span className="coarse:hidden"> · esc to exit</span>}
      </div>
    </div>
  );

  return (
    <>
      {/* Fullscreen moves the diagram out of the thread, so the slot it leaves
          behind holds its height. Otherwise every message below it slides up
          while the user is looking at something else, and slides back down when
          they close it. */}
      <div
        ref={slotRef}
        className="my-2"
        style={fullscreen && slotHeight != null ? { height: slotHeight } : undefined}
      >
        {!fullscreen && frame}
      </div>
      {/* Portalled to the body: the thread is contained, and that
          would otherwise pin this to the message list rather than
          the window (see `.mz-thread`). */}
      {fullscreen &&
        createPortal(
          <div
            ref={overlayRef}
            role="dialog"
            aria-modal="true"
            aria-label="Diagram"
            tabIndex={-1}
            className="mz-safe-overlay fixed inset-0 z-50 flex bg-black/70 p-4 outline-none backdrop-blur-sm"
            onClick={(e) => {
              // Click the backdrop to leave; a click that lands on the frame
              // (including a pan that ends outside it) does not.
              if (e.target === e.currentTarget) setFullscreen(false);
            }}
          >
            {frame}
          </div>,
          document.body,
        )}
    </>
  );
}

/**
 * The frame's edge, drawn only where more of the diagram lies past it. Each
 * piece pans toward what it marks, like the chips it replaced.
 */
function EdgeSegments({ segs, w, h, r, onPan }: { segs: Segments; w: number; h: number; r: number; onPan: (side: Side) => void }) {
  // Read each render: the segments re-render as the diagram pans, and a window moved to another screen changes it.
  const stroke = edgeStroke(window.devicePixelRatio || 1);
  return (
    <svg className="pointer-events-none absolute left-0 top-0 overflow-visible" width={w} height={h}>
      {(Object.keys(segs) as Side[]).flatMap((side) =>
        segs[side].map((span) => {
          const d = segmentPath(side, span, w, h, r, stroke);
          const label = `Show more to the ${side}`;
          return (
            <g
              key={`${side}${span[0]}`}
              role="button"
              tabIndex={0}
              aria-label={label}
              className="group cursor-pointer outline-none"
              style={{ pointerEvents: "stroke" }}
              onClick={() => onPan(side)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  onPan(side);
                }
              }}
            >
              <title>{label}</title>
              {/* A wider invisible stroke to hit. */}
              <path d={d} fill="none" stroke="transparent" strokeWidth={10} />
              <path
                d={d}
                fill="none"
                strokeWidth={stroke}
                strokeLinecap="round"
                className="stroke-[color-mix(in_srgb,var(--color-border),var(--color-text-muted)_45%)] transition-[stroke] group-hover:stroke-[var(--color-text-muted)] group-focus-visible:stroke-[var(--color-accent)]"
              />
            </g>
          );
        }),
      )}
    </svg>
  );
}

function ZoomButton({
  title,
  onClick,
  children,
}: {
  title: string;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      title={title}
      onClick={onClick}
      className={`flex h-5 w-5 items-center justify-center rounded coarse:min-w-0! coarse:w-11 coarse:shrink ${CHROME_QUIET}`}
    >
      {children}
    </button>
  );
}

function clamp(n: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, n));
}

function distance(a: { x: number; y: number }, b: { x: number; y: number }): number {
  const dx = a.x - b.x;
  const dy = a.y - b.y;
  return Math.sqrt(dx * dx + dy * dy);
}

/** Shown in place of the diagram while a repair the user asked for is in flight. */
function MermaidRepairingView() {
  return (
    <div className="my-2 rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-4">
      <div className="flex items-center gap-3 text-xs">
        <div className="relative flex h-9 w-9 items-center justify-center">
          <GitBranch size={16} className="absolute text-[var(--color-text-muted)] opacity-60" />
          <Wand2
            size={12}
            className="absolute -bottom-0.5 -right-0.5 animate-pulse text-[var(--color-accent)]"
          />
        </div>
        <div>
          <div className="font-medium text-[var(--color-text)]">Tidying up the diagram…</div>
          <div className="text-[var(--color-text-muted)]">
            The model is correcting the syntax. This takes a moment.
          </div>
        </div>
      </div>
      <div className="mt-3 h-1 w-full overflow-hidden rounded-full bg-[var(--color-border)]">
        <div className="mz-indeterminate h-full w-1/3 rounded-full bg-[var(--color-accent)]" />
      </div>
    </div>
  );
}

/**
 * A diagram that didn't parse, and the offer to do something about it.
 *
 * Nothing here happens on its own, and nothing it does appears in the
 * conversation. The button runs the same quiet `fix_diagram` request the
 * renderer used to fire by itself: the model is shown one broken source and one
 * parser error, and its answer replaces the diagram. It never posts a turn on
 * the user's behalf — a repair is a thing the app does to a diagram, not
 * something the user is made to have said.
 */
function MermaidErrorView({
  error,
  source,
  canRepair,
  onRepair,
  repairFailed,
}: {
  error: string;
  source: string;
  canRepair: boolean;
  onRepair: () => void;
  repairFailed: boolean;
}) {
  return (
    <div className="my-2 rounded border border-[var(--color-danger)] bg-[var(--color-panel)] p-3 text-xs">
      <div className="mb-1 flex items-center justify-between gap-2">
        <span className="text-[var(--color-danger-ink)]">This diagram couldn't be drawn — its source has a mistake</span>
        {canRepair && (
          <button
            onClick={onRepair}
            title="Ask the model to correct this diagram. Nothing is added to the chat."
            className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
          >
            <Wand2 size={11} /> {repairFailed ? "Try again" : "Ask model to fix"}
          </button>
        )}
      </div>
      {repairFailed && (
        <div className="mb-1.5 text-[var(--color-text-muted)]">
          The model couldn't correct this one. Trying again asks it fresh.
        </div>
      )}
      <details className="mt-2">
        <summary className="cursor-pointer text-[var(--color-text-muted)]">
          Details
        </summary>
        <pre className="mt-1 whitespace-pre-wrap text-[var(--color-text-muted)]">{error}</pre>
      </details>
      <details className="mt-1">
        <summary className="cursor-pointer text-[var(--color-text-muted)]">
          Source
        </summary>
        <pre className="mt-1 whitespace-pre-wrap">{source}</pre>
      </details>
    </div>
  );
}

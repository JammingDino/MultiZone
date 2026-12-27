import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { PhysicalPosition } from "@tauri-apps/api/dpi";
import { Check, GripVertical, LayoutTemplate, Minus, Square, X, Maximize2 } from "lucide-react";
import { useApp } from "@/store/app";
import { Popover } from "@/components/common/Popover";
import { isLocalBrowser } from "@/lib/remote/transport";
import { MOD_KEY } from "@/lib/shortcuts";

/**
 * How long after a touch/pen press we treat an incoming `mousedown` as the
 * compatibility event for that same press. Chromium synthesizes it once the
 * gesture is recognised, which is after the contact lifts.
 */
const COMPAT_MOUSE_MS = 900;

/** Double-*tap* thresholds: time between taps, and how far the second may land
 *  from the first. A finger is less precise than a mouse, hence the 24px. */
const DOUBLE_TAP_MS = 400;
const DOUBLE_TAP_PX = 24;

/** How far a finger or pen moves before it is dragging. Until then nothing is touched: a tap on a maximised window's bar leaves it maximised. */
const DRAG_PX = 8;

/**
 * Window dragging by touch or stylus (0.11.3).
 *
 * `data-tauri-drag-region` is implemented by a script Tauri injects into every
 * webview, and that script listens for exactly one event: `mousedown`. A finger
 * or a pen never produces one *while it is down* — Chromium synthesizes the
 * compatibility mouse events only after it has decided the gesture was a tap,
 * which is after the contact has already lifted. Two consequences, and the
 * second is the one that makes the bar feel broken rather than merely inert:
 *
 * 1. Dragging the window is impossible. There is no mousedown during the drag,
 *    so nothing ever calls `start_dragging`.
 * 2. A *tap* is worse. The synthesized mousedown does arrive, a beat late, and
 *    Tauri starts a drag from it — which on Windows is `ReleaseCapture()` plus
 *    a posted `WM_NCLBUTTONDOWN`, i.e. the OS's modal window-move loop. It is
 *    entered with nothing held down, so the release that would end it has
 *    already happened, and the title bar stops responding.
 *
 * So this handles non-mouse pointers itself, starting the drag on `pointerdown`
 * while the contact is still down (which is what the move loop needs), and then
 * swallows the late compatibility `mousedown` in the capture phase so Tauri's
 * own listener — which is on `document`, in the bubble phase — never sees it
 * and cannot start the second, stuck drag. Mouse input is left entirely alone:
 * the injected script already handles it correctly, including its own
 * double-click-to-maximize.
 */
/** A touch/pen drag in progress: where the contact started, where the window was,
 *  and the latest position waiting to be applied on the next frame. */
interface TouchDrag {
  pointerId: number;
  /** Screen coordinates of the contact when it went down, in CSS px. */
  from: { x: number; y: number };
  /** Where along the window the contact went down, 0 to 1: it stays under the finger when dragging restores a maximised window. */
  along: number;
  /** Moved past DRAG_PX, so the window's place has been asked for. */
  asked: boolean;
  /** The window's physical position when the drag began. Null until the async
   *  read resolves — moves before that are ignored rather than queued. */
  origin: { x: number; y: number } | null;
  scale: number;
  /** Latest physical position not yet sent, coalesced to one write per frame. */
  pending: { x: number; y: number } | null;
  frame: number | null;
}

function useTouchDragRegion(onToggleMaximize: () => void) {
  const appWindow = useRef(getCurrentWindow()).current;
  const suppressMouseUntil = useRef(0);
  const lastTap = useRef({ at: 0, x: 0, y: 0 });
  const drag = useRef<TouchDrag | null>(null);

  useEffect(() => {
    function swallowCompatMouseDown(e: MouseEvent) {
      if (Date.now() > suppressMouseUntil.current) return;
      const onDragRegion = e
        .composedPath()
        .some((el) => el instanceof HTMLElement && el.hasAttribute("data-tauri-drag-region"));
      if (!onDragRegion) return;
      // Capture phase on `window` runs before the bubble-phase listener on
      // `document`, and stopping propagation here means it never runs at all.
      e.stopPropagation();
      e.preventDefault();
    }
    window.addEventListener("mousedown", swallowCompatMouseDown, true);
    return () => window.removeEventListener("mousedown", swallowCompatMouseDown, true);
  }, []);

  // Every drag ends by cancelling whatever is still in flight, whichever way it
  // ended (lift, cancel, or the capture being taken away).
  function endDrag() {
    const st = drag.current;
    if (!st) return;
    if (st.frame != null) cancelAnimationFrame(st.frame);
    drag.current = null;
  }

  useEffect(() => endDrag, []);

  function onPointerDown(e: React.PointerEvent<HTMLElement>) {
    if (e.pointerType === "mouse") return; // already handled, correctly
    // Only a press on the drag surface itself, never one that landed on a
    // control inside it — the same rule the injected script applies to a bare
    // `data-tauri-drag-region`.
    if (e.target !== e.currentTarget) return;

    suppressMouseUntil.current = Date.now() + COMPAT_MOUSE_MS;

    const now = Date.now();
    const prev = lastTap.current;
    const doubleTap =
      now - prev.at < DOUBLE_TAP_MS &&
      Math.hypot(e.clientX - prev.x, e.clientY - prev.y) < DOUBLE_TAP_PX;
    lastTap.current = doubleTap
      ? { at: 0, x: 0, y: 0 } // consumed, so a third tap starts over
      : { at: now, x: e.clientX, y: e.clientY };

    if (doubleTap) {
      onToggleMaximize();
      return;
    }

    // Move the window ourselves rather than asking the OS to.
    //
    // `startDragging()` is what a mouse uses and it cannot work from a finger: on
    // Windows it is `ReleaseCapture()` plus a posted `WM_NCLBUTTONDOWN`, which
    // enters the OS's modal window-move loop, and that loop follows *mouse*
    // messages. Touch is only promoted to mouse messages after the gesture has
    // been recognised — i.e. after the contact lifts — so the loop is entered with
    // nothing to track and the window never moves. 0.11.3 fixed the stuck-drag
    // half of this and left the drag itself still inert.
    //
    // So the pointer is captured here and the window is repositioned from the
    // contact's own movement. Screen coordinates, not client ones: the window
    // follows the finger, so relative to the window the finger barely moves.
    endDrag();
    e.currentTarget.setPointerCapture(e.pointerId);
    const st: TouchDrag = {
      pointerId: e.pointerId,
      from: { x: e.screenX, y: e.screenY },
      along: e.clientX / window.innerWidth,
      asked: false,
      origin: null,
      scale: 1,
      pending: null,
      frame: null,
    };
    drag.current = st;
  }

  async function grab(st: TouchDrag) {
    try {
      const [at, size, scale, maximized] = await Promise.all([appWindow.outerPosition(), appWindow.outerSize(), appWindow.scaleFactor(), appWindow.isMaximized()]);
      let x = at.x;
      // Dragging a maximized window restores it first, as everywhere else, under the finger.
      if (maximized) {
        await appWindow.unmaximize();
        x += st.along * (size.width - (await appWindow.outerSize()).width);
      }
      if (drag.current !== st) return; // lifted while we were asking
      st.origin = { x, y: at.y };
      st.scale = scale;
    } catch {
      // No window handle (or not in the Tauri shell) — the drag simply does
      // nothing, which is what it did before.
      if (drag.current === st) endDrag();
    }
  }

  function onPointerMove(e: React.PointerEvent<HTMLElement>) {
    const st = drag.current;
    if (!st || st.pointerId !== e.pointerId) return;
    if (!st.asked && Math.hypot(e.screenX - st.from.x, e.screenY - st.from.y) > DRAG_PX) { st.asked = true; void grab(st); }
    if (!st.origin) return;
    // CSS px of screen space → physical px, which is what setPosition takes.
    st.pending = {
      x: Math.round(st.origin.x + (e.screenX - st.from.x) * st.scale),
      y: Math.round(st.origin.y + (e.screenY - st.from.y) * st.scale),
    };
    // One write per frame. A pen reports far faster than the window can be moved,
    // and an unthrottled call per event queues IPC until the drag lags behind the
    // contact by half a second.
    if (st.frame == null) {
      st.frame = requestAnimationFrame(() => {
        st.frame = null;
        const next = st.pending;
        st.pending = null;
        if (next && drag.current === st) {
          appWindow.setPosition(new PhysicalPosition(next.x, next.y)).catch(() => {});
        }
      });
    }
  }

  function onPointerUp(e: React.PointerEvent<HTMLElement>) {
    if (drag.current?.pointerId === e.pointerId) endDrag();
  }

  // `touch-action: none` keeps the webview from claiming the gesture as a pan
  // or a zoom before we see it — there is nothing to scroll up here anyway.
  return {
    onPointerDown,
    onPointerMove,
    onPointerUp,
    onPointerCancel: onPointerUp,
    onLostPointerCapture: onPointerUp,
    style: { touchAction: "none" as const },
  };
}

export function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  const accent = useApp((s) => s.theme.accent);
  const closeToTray = useApp((s) => s.appSettings.closeToTray);
  const mode = useApp((s) => s.theme.titleBar ?? "shown");
  // Lifted out of the layout menu so an open menu can hold a hidden bar open.
  const [menuOpen, setMenuOpen] = useState(false);
  // Create the window handle once and keep it stable across renders
  const appWindow = useRef(getCurrentWindow()).current;

  function toggleMaximize() {
    (maximized ? appWindow.unmaximize() : appWindow.maximize()).catch(() => {});
  }

  const dragProps = useTouchDragRegion(toggleMaximize);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    appWindow.isMaximized().then(setMaximized).catch(() => {});
    appWindow
      .onResized(() => {
        appWindow.isMaximized().then(setMaximized).catch(() => {});
      })
      .then((fn) => { unlisten = fn; })
      .catch(() => {});
    return () => { unlisten?.(); };
  }, []);

  const buttons = (
    <>
      <LayoutMenu open={menuOpen} setOpen={setMenuOpen} />
      {/* A browser tab has the browser's own; these would do nothing. */}
      {!isLocalBrowser() && <>
      <WinBtn title="Minimise" onClick={() => { appWindow.minimize().catch(() => {}); }}>
        <Minus size={12} />
      </WinBtn>
      <WinBtn title={maximized ? "Restore" : "Maximise"} onClick={toggleMaximize}>
        {maximized ? <Square size={11} /> : <Maximize2 size={11} />}
      </WinBtn>
      <WinBtn title={closeToTray ? "Close to tray" : "Close"} onClick={() => { appWindow.close().catch(() => {}); }} danger>
        <X size={12} />
      </WinBtn>
      </>}
    </>
  );

  const bar = (
    <div
      data-tauri-drag-region
      data-overlay={mode === "autohide" ? "" : undefined}
      {...dragProps}
      className={`mz-titlebar flex h-9 w-full coarse:h-11 shrink-0 items-center select-none ${mode === "autohide" ? "mz-chrome-reveal" : ""}`}
    >
      <div className="h-full w-1 shrink-0" style={{ background: accent }} />
      <div
        data-tauri-drag-region
        {...dragProps}
        className="flex flex-1 items-center gap-2 px-3 text-xs font-semibold tracking-wide"
        style={{ ...dragProps.style, color: "var(--color-text-muted)" }}
      >
        <span className="pointer-events-none flex items-center">
          <span style={{ color: "var(--color-accent-ink)" }} className="font-bold">Multi</span>
          <span>Zone</span>
        </span>
      </div>
      <div className="flex h-full items-stretch">{buttons}</div>
    </div>
  );

  if (mode === "shown") return bar;

  // Auto-hide and hidden (0.20): over the panes, revealed from the top edge —
  // see "Title bar: auto-hide and hidden" in styles.css. The buttons stay in
  // the tab order, so the keyboard reaches them too: focusing one reveals it.
  return (
    <div className="mz-chrome" data-pinned={menuOpen ? "" : undefined}>
      <div data-tauri-drag-region {...dragProps} className="mz-chrome-edge" title="Drag to move · double-click to maximise" />
      {mode === "autohide" ? bar : (
        <div className="mz-chrome-cluster mz-chrome-reveal select-none">
          {/* Nothing else is left to hold the window by. */}
          <div
            data-tauri-drag-region
            {...dragProps}
            className="flex w-7 coarse:w-10 cursor-grab items-center justify-center text-[var(--color-text-muted)]"
            title="Drag to move · double-click to maximise"
          >
            <GripVertical size={12} className="pointer-events-none" />
          </div>
          {buttons}
        </div>
      )}
    </div>
  );
}

/**
 * The sidebar and the workspace are panes of the layout (0.21.0) and can be
 * closed, moved or floated anywhere; this brings them back, and puts them back
 * where they started. One button, not three, beside the window's own.
 */
function LayoutMenu({ open, setOpen }: { open: boolean; setOpen: (v: boolean) => void }) {
  const sidebarOpen = useApp((s) => s.sidebarOpen);
  const workspaceOpen = useApp((s) => s.workspaceOpen);
  const anchor = useRef<HTMLDivElement>(null);
  const s = useApp.getState();
  const items: { label: string; on?: boolean; hint?: string; run: () => void }[] = [
    { label: "Sidebar", on: sidebarOpen, hint: `${MOD_KEY}B`, run: () => s.setSidebarOpen(!sidebarOpen) },
    { label: "Workspace", on: workspaceOpen, run: () => s.setWorkspaceOpen(!workspaceOpen) },
    { label: "Reset layout", run: s.resetPanels },
  ];
  return (
    <div ref={anchor} className="flex h-full">
      <WinBtn title="Layout: sidebar, workspace, reset" onClick={() => setOpen(!open)}>
        <LayoutTemplate size={12} />
      </WinBtn>
      <Popover
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={anchor}
        align="end"
        className="min-w-[11.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 text-xs shadow-lg"
      >
        <div>
          {items.map((i) => (
            <button
              key={i.label}
              aria-pressed={i.on}
              onClick={() => { setOpen(false); i.run(); }}
              className="flex w-full items-center gap-2 px-3 py-1.5 text-left coarse:min-h-10 hover:bg-[var(--color-panel-hover)]"
            >
              <Check size={12} className={i.on ? "" : "invisible"} />
              <span className="flex-1">{i.label}</span>
              {i.hint && <span className="text-[var(--color-text-muted)] coarse:hidden">{i.hint}</span>}
            </button>
          ))}
        </div>
      </Popover>
    </div>
  );
}

function WinBtn({
  title, onClick, danger, children,
}: {
  title: string; onClick: () => void; danger?: boolean; children: React.ReactNode;
}) {
  const [hovered, setHovered] = useState(false);
  const bg = hovered ? (danger ? "var(--color-danger)" : "var(--color-panel-hover)") : "transparent";
  const color = hovered && danger ? "white" : "var(--color-text-muted)";

  return (
    <button
      title={title}
      data-ring-in=""
      onClick={(e) => { e.stopPropagation(); onClick(); }}
      onPointerEnter={(e) => setHovered(e.pointerType !== "touch")}
      onPointerLeave={() => setHovered(false)}
      style={{
        background: bg,
        color,
        border: "none",
        filter: "none",
        // No double-tap-to-zoom delay before the tap counts as a click.
        touchAction: "manipulation",
      }}
      className="flex h-full w-10 items-center justify-center transition-colors outline-none focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-[var(--color-accent)]"
    >
      {children}
    </button>
  );
}

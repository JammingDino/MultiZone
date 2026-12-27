import { useEffect, useRef, useState } from "react";
import { AppWindow, ArrowLeft, EyeOff, Globe, Hand, Undo2, X } from "lucide-react";
import { EmptyState } from "@/components/common/EmptyState";
import { browserClose, browserInput, browserTakeOver, browserView, browserWindow, onBrowserChanged, type BrowserInput, type BrowserView } from "@/lib/tauri";
import { readBrowserState } from "@/lib/browserState";
import { reportError } from "@/lib/reportError";
import { onComputer } from "@/lib/remote/transport";
import { useApp } from "@/store/app";
import { usePoll } from "@/lib/usePoll";
import { useInFront } from "@/lib/paneChat";

const BTN = "flex shrink-0 items-center gap-1 rounded border px-2 py-1 text-xs coarse:min-h-11 coarse:px-3 disabled:opacity-60";
const PLAIN = `${BTN} border-[var(--color-border)] hover:bg-[var(--color-panel-hover)]`;
const MAIN = `${BTN} border-transparent bg-[var(--color-accent-fill)] font-medium text-[var(--color-on-accent)] hover:brightness-110`;

/**
 * The one thing to press about the browser's window: open it, or, while you
 * have it there, hand it back. The window is on the computer running MultiZone,
 * so from anywhere else the button says so.
 */
export function BrowserWindowButton({ chatId, view, main }: { chatId: string; view: BrowserView; main?: boolean }) {
  const [busy, setBusy] = useState(false);
  const here = onComputer();
  if (view.shown && view.takenOver)
    return (
      <button onClick={() => void browserTakeOver(chatId, false).catch(reportError("Couldn't hand the browser back"))} title="Let the agent carry on" className={MAIN}>
        <Undo2 size={12} /> Hand back
      </button>
    );
  if (view.shown || !view.canShow) return null;
  return (
    <button
      disabled={busy}
      onClick={() => {
        setBusy(true);
        void browserWindow(chatId, true).catch(reportError("Couldn't open the browser's window")).finally(() => setBusy(false));
      }}
      title={here ? "Open this browser in a real window and use it yourself. The agent waits." : "Opens on the computer running MultiZone, not on this device"}
      className={main ? MAIN : PLAIN}
    >
      <AppWindow size={12} /> {busy ? "Opening…" : here ? "Open window" : "Open window on the computer"}
    </button>
  );
}

/** The same picture this many times in a row: the page stands still, and is looked at every STILL_MS until it moves. */
const STILL_AFTER = 10, STILL_MS = 3000;

/**
 * The agent's browser, live (docs/BROWSER.md): what it sees about once a
 * second while it moves, who has it, and the ways to use it yourself: in its own window, or
 * here on the picture.
 */
export function BrowserPanel({ chatId }: { chatId: string }) {
  const [view, setView] = useState<BrowserView | null>(null);
  const [text, setText] = useState("");
  const [closed, setClosed] = useState<string | null>(null);
  const busy = useRef(false), last = useRef(""), same = useRef(0);
  const [still, setStill] = useState(false);
  const moves = () => { same.current = 0; setStill(false); };

  async function refresh() {
    if (busy.current) return;
    busy.current = true;
    try {
      const v = await browserView(chatId), j = JSON.stringify(v);
      if (j !== last.current) { last.current = j; moves(); setView(v); } // the same answer draws nothing
      else if (++same.current === STILL_AFTER) setStill(true);
    } catch {
      /* the next tick tries again */
    } finally {
      busy.current = false;
    }
  }

  useEffect(() => { last.current = ""; setView(null); }, [chatId]);
  // Behind another tab of its pane nobody is watching; it reads again when shown.
  const inFront = useInFront();
  useEffect(() => {
    if (!inFront) return;
    void refresh();
    const un = onBrowserChanged((id) => { if (id === chatId) { moves(); void refresh(); } });
    return () => void un.then((f) => f());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId, inFront]);
  // The page itself moves without saying so; with no browser open, the event above says when there is one.
  usePoll(refresh, !view?.open ? 10_000 : still ? STILL_MS : 1000, inFront);

  // True once the page took it, so what was typed is only cleared then.
  const send = (input: BrowserInput) =>
    browserInput(chatId, input).then(
      () => (moves(), void refresh(), true),
      (e) => (reportError("The browser didn't take that")(e), false),
    );
  const takeOver = (on: boolean) => browserTakeOver(chatId, on).then(refresh).catch(reportError(on ? "Couldn't take over the browser" : "Couldn't hand the browser back"));

  if (!view) return <p className="text-2xs text-[var(--color-text-muted)]">Loading…</p>;
  if (!view.open)
    return (
      <EmptyState icon={<Globe size={16} />} title="No browser open" className="h-full" /* centred, as the other sections' empty states are */>
        {closed ?? "A zone with browser tools opens one when it needs it. Watch it here, take over, or open its window."}
      </EmptyState>
    );

  // Yours, and here on the picture (in the window it is used there).
  const control = view.takenOver && !view.shown;
  const where = onComputer() ? "in its own window" : "in a window on the computer running MultiZone, not on this device";
  return (
    <div className="flex flex-col gap-2" data-testid="browser-pane">
      <div className="flex items-center gap-1.5">
        <span className="min-w-0 flex-1 truncate text-xs text-[var(--color-text-muted)]" title={view.url}>
          {view.tabs > 1 ? `${view.tabs} tabs · ` : ""}
          {view.title ? `${view.title} · ` : ""}
          {view.url}
        </span>
        <button
          onClick={() =>
            browserClose(chatId)
              .then((r) => setClosed(r.profileDeleted ? "Closed. The throwaway profile was deleted." : "Closed."))
              .then(refresh)
              .catch(reportError("Couldn't close the browser"))
          }
          title="Close the browser and delete its profile"
          aria-label="Close the browser"
          className="flex shrink-0 items-center justify-center rounded p-1 coarse:h-11 coarse:w-11 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
        >
          <X size={14} />
        </button>
      </div>
      <div className={`flex flex-wrap items-center gap-1.5 rounded border px-2 py-1.5 ${view.takenOver ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"}`} data-testid="browser-who">
        <p className="w-full text-xs" aria-live="polite">
          <span className="font-medium">{view.takenOver ? "You have the browser" : "The agent has the browser"}</span>
          <span className="text-[var(--color-text-muted)]">
            {view.takenOver ? `${view.shown ? `, ${where}` : ""}. The agent waits.` : view.shown ? `, ${where}. Click or type there to take it.` : ". Use it yourself:"}
          </span>
        </p>
        {/* Yours in the window: the button hands back. Not in a window yet: it opens one. */}
        {control ? (
          <button onClick={() => takeOver(false)} title="Let the agent carry on" className={MAIN}>
            <Undo2 size={12} /> Hand back
          </button>
        ) : (
          <BrowserWindowButton chatId={chatId} view={view} main />
        )}
        {control && <BrowserWindowButton chatId={chatId} view={view} />}
        {!view.takenOver && (
          <button onClick={() => takeOver(true)} title={view.shown ? "Pause the agent and use the window yourself" : "Pause the agent and use the page on the picture below"} className={PLAIN}>
            <Hand size={12} /> {view.shown ? "Take over" : "Take over here"}
          </button>
        )}
        {view.shown && (
          <button onClick={() => browserWindow(chatId, false).then(refresh).catch(reportError("Couldn't put the window away"))} title="Take the window away. The browser stays open here, and the agent carries on" className={PLAIN}>
            <EyeOff size={12} /> Hide window
          </button>
        )}
      </div>
      {view.shown && view.takenOver && (
        <div className="flex flex-col items-center gap-1.5 rounded border border-dashed border-[var(--color-border)] px-3 py-8 text-center" data-testid="browser-in-window">
          <AppWindow size={20} className="text-[var(--color-accent)]" />
          {view.reason && <p className="text-xs font-medium">The agent asks: {view.reason}</p>}
          <p className="text-xs text-[var(--color-text-muted)]">
            The page is {where}. What you type there is not shown to the agent. Hand back or close the window when you are done.
          </p>
        </div>
      )}
      {view.image && (
        <div className="group relative">
          <img
            src={view.image}
            alt={`What the agent's browser shows: ${view.title || view.url}`}
            className={`block w-full rounded border ${control ? "cursor-pointer border-[var(--color-accent)]" : "border-[var(--color-border)]"}`}
            onClick={(e) => {
              if (!control) return;
              const r = e.currentTarget.getBoundingClientRect();
              // The picture is one page pixel to a pixel.
              const scale = e.currentTarget.naturalWidth / r.width;
              void send({ kind: "click", x: (e.clientX - r.left) * scale, y: (e.clientY - r.top) * scale });
            }}
            onWheel={(e) => control && void send({ kind: "scroll", dy: e.deltaY })}
          />
          {/* Clicking the picture is what people try first: it takes over, and the next click reaches the page. */}
          {!view.takenOver && !view.shown && (
            <button
              onClick={() => takeOver(true)}
              aria-label="Take over on the picture"
              className="absolute inset-0 flex items-center justify-center rounded opacity-0 transition-opacity group-hover:bg-black/30 group-hover:opacity-100 focus-visible:bg-black/30 focus-visible:opacity-100"
            >
              <span className="flex items-center gap-1.5 rounded bg-[var(--color-panel)] px-2.5 py-1.5 text-xs text-[var(--color-text)] shadow">
                <Hand size={13} /> Click to take over here
              </span>
            </button>
          )}
        </div>
      )}
      {control && (
        <form
          className="flex flex-wrap gap-1"
          onSubmit={(e) => {
            e.preventDefault();
            if (text) void send({ kind: "type", text }).then((ok) => ok && setText((t) => (t === text ? "" : t)));
          }}
        >
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Type into the page (click a field first)"
            aria-label="Type into the page"
            className="min-w-[12rem] flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs coarse:min-h-11"
          />
          {(["Enter", "Tab", "Backspace"] as const).map((k) => (
            <button key={k} type="button" onClick={() => void send({ kind: "key", key: k })} className="rounded border border-[var(--color-border)] px-1.5 text-xs coarse:min-h-11 coarse:px-3 hover:bg-[var(--color-panel-hover)]">
              {k}
            </button>
          ))}
          <button type="button" onClick={() => void send({ kind: "back" })} aria-label="Back" title="Back" className="rounded border border-[var(--color-border)] px-1.5 coarse:min-h-11 coarse:px-3 hover:bg-[var(--color-panel-hover)]">
            <ArrowLeft size={12} />
          </button>
        </form>
      )}
      <p className="text-xs text-[var(--color-text-muted)]">
        {view.browser} · {/[\\/]zone-[^\\/]*$/.test(view.profile) ? "this zone's own profile: logins stay after it closes" : "throwaway profile, deleted when the browser closes"}
      </p>
    </div>
  );
}

/** The first time a chat's browser opens, show the Browser pane, once per chat; and when its window opens, for Hand back. */
const revealed = new Set<string>();
const inWindow = new Set<string>();
export function useRevealBrowser(chatId: string | null) {
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  useEffect(() => {
    if (!chatId) return;
    const un = onBrowserChanged((id) => {
      if (id !== chatId || useApp.getState().activeChatId !== id) return;
      if (!revealed.has(id)) {
        revealed.add(id);
        focusWorkspace("browser");
      }
      void readBrowserState(id).then((v) => {
        if (!v?.shown) inWindow.delete(id);
        else if (!inWindow.has(id)) {
          inWindow.add(id);
          focusWorkspace("browser");
        }
      });
    });
    return () => void un.then((f) => f());
  }, [chatId, focusWorkspace]);
}

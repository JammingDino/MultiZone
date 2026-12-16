import { useEffect, useRef, useState } from "react";
import { ArrowLeft, Hand, Undo2, X } from "lucide-react";
import { browserClose, browserInput, browserTakeOver, browserView, onBrowserChanged, type BrowserInput, type BrowserView } from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { useApp } from "@/store/app";
import { usePoll } from "@/lib/usePoll";
import { useInFront } from "@/lib/paneChat";

/** The page is 1280 px wide (browser.rs WIDTH); a click on the picture is scaled to it. */
const PAGE_WIDTH = 1280;

/**
 * The agent's browser, live (docs/BROWSER.md): what it sees about once a
 * second, with Take over (the agent's next step waits; clicks and typing here
 * go to the page) and Hand back.
 */
export function BrowserPanel({ chatId }: { chatId: string }) {
  const [view, setView] = useState<BrowserView | null>(null);
  const [text, setText] = useState("");
  const [closed, setClosed] = useState<string | null>(null);
  const busy = useRef(false);

  async function refresh() {
    if (busy.current) return;
    busy.current = true;
    try {
      setView(await browserView(chatId));
    } catch {
      /* the next tick tries again */
    } finally {
      busy.current = false;
    }
  }

  useEffect(() => setView(null), [chatId]);
  // Behind another tab of its pane nobody is watching; it reads again when shown.
  const inFront = useInFront();
  useEffect(() => {
    if (!inFront) return;
    void refresh();
    const un = onBrowserChanged((id) => id === chatId && void refresh());
    return () => void un.then((f) => f());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId, inFront]);
  // The page itself moves without saying so; with no browser open, the event above says when there is one.
  usePoll(refresh, view ? 1000 : 10_000, inFront);

  const send = (input: BrowserInput) => browserInput(chatId, input).then(refresh).catch(reportError);
  const takeOver = (on: boolean) => browserTakeOver(chatId, on).then(refresh).catch(reportError);

  if (!view) return <p className="text-[11px] text-[var(--color-text-muted)]">Loading…</p>;
  if (!view.open)
    return (
      <p className="text-[11px] text-[var(--color-text-muted)]">
        {closed ?? "No browser is open in this chat. A zone with the “Use a browser” tools opens one in a throwaway profile when it needs it, and you can watch it here."}
      </p>
    );

  const control = view.takenOver;
  return (
    <div className="flex flex-col gap-2" data-testid="browser-pane">
      <div className="flex items-center gap-1.5">
        <span className="min-w-0 flex-1 truncate text-[11px] text-[var(--color-text-muted)]" title={view.url}>
          {view.tabs > 1 ? `${view.tabs} tabs · ` : ""}
          {view.title ? `${view.title} · ` : ""}
          {view.url}
        </span>
        {control ? (
          <button onClick={() => takeOver(false)} className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-accent)] px-2 py-1 text-[11px] text-[var(--color-accent)]">
            <Undo2 size={12} /> Hand back
          </button>
        ) : (
          <button onClick={() => takeOver(true)} title="Pause the agent's browsing and use the page yourself" className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 text-[11px] hover:bg-[var(--color-panel-hover)]">
            <Hand size={12} /> Take over
          </button>
        )}
        <button
          onClick={() =>
            browserClose(chatId)
              .then((r) => setClosed(r.profileDeleted ? "Closed. The throwaway profile was deleted." : "Closed."))
              .then(refresh)
              .catch(reportError)
          }
          title="Close the browser and delete its profile"
          aria-label="Close the browser"
          className="shrink-0 rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
        >
          <X size={14} />
        </button>
      </div>
      {control && <p className="text-[11px] text-[var(--color-accent)]">You have the controls. The agent waits until you hand back.</p>}
      {view.image && (
        <img
          src={view.image}
          alt={`What the agent's browser shows: ${view.title || view.url}`}
          className={`block w-full rounded border border-[var(--color-border)] ${control ? "cursor-pointer" : ""}`}
          onClick={(e) => {
            if (!control) return;
            const r = e.currentTarget.getBoundingClientRect();
            const scale = PAGE_WIDTH / r.width;
            void send({ kind: "click", x: (e.clientX - r.left) * scale, y: (e.clientY - r.top) * scale });
          }}
          onWheel={(e) => control && void send({ kind: "scroll", dy: e.deltaY })}
        />
      )}
      {control && (
        <form
          className="flex gap-1"
          onSubmit={(e) => {
            e.preventDefault();
            if (text) void send({ kind: "type", text }).then(() => setText(""));
          }}
        >
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Type into the page (click a field first)"
            aria-label="Type into the page"
            className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-[11px]"
          />
          {(["Enter", "Tab", "Backspace"] as const).map((k) => (
            <button key={k} type="button" onClick={() => void send({ kind: "key", key: k })} className="rounded border border-[var(--color-border)] px-1.5 text-[11px] hover:bg-[var(--color-panel-hover)]">
              {k}
            </button>
          ))}
          <button type="button" onClick={() => void send({ kind: "back" })} aria-label="Back" title="Back" className="rounded border border-[var(--color-border)] px-1.5 hover:bg-[var(--color-panel-hover)]">
            <ArrowLeft size={12} />
          </button>
        </form>
      )}
      <p className="text-[10px] text-[var(--color-text-muted)]">
        {view.browser} · throwaway profile, deleted when the browser closes
      </p>
    </div>
  );
}

/** The first time a chat's browser opens, show the Browser pane, once per chat. */
const revealed = new Set<string>();
export function useRevealBrowser(chatId: string | null) {
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  useEffect(() => {
    if (!chatId) return;
    const un = onBrowserChanged((id) => {
      if (id !== chatId || useApp.getState().activeChatId !== id || revealed.has(id)) return;
      revealed.add(id);
      focusWorkspace("browser");
    });
    return () => void un.then((f) => f());
  }, [chatId, focusWorkspace]);
}

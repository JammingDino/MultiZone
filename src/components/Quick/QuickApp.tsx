import { giveToBox } from "@/lib/drafts";
import { useEffect, useRef, useState, useLayoutEffect } from "react";
import { Zap, Plus, ExternalLink, X } from "lucide-react";
import { MessageThread } from "@/components/Chat/MessageThread";
import { InputBar } from "@/components/Chat/InputBar";
import { ErrorToasts } from "@/components/common/ErrorToasts";
import { PaneChat } from "@/lib/paneChat";
import { readList, useApp } from "@/store/app";
import { useRemote } from "@/lib/remote/useRemote";
import { isLocalBrowser } from "@/lib/remote/transport";
import { layerOpen } from "@/lib/useDismissOnEscape";
import { errorText } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { CHROME_QUIET } from "@/lib/chrome";
import { useChangesElsewhere } from "@/lib/useAppData";
import * as api from "@/lib/tauri";

/**
 * The quick assistant's window (0.22.2): a composer and the answer, on the base
 * zone. The system-wide shortcut (`quick.rs`) shows it; Esc puts it away. Each
 * quick chat is an ordinary chat tagged Quick, so it is in the sidebar and
 * "Open in main window" continues it there. The thread and the composer are
 * the main window's own components; this only lays them out small.
 */
export function QuickApp() {
  const remote = useRemote();
  // A browser tab (the harness drives `#quick` in browser mode) signs in first.
  const ready = !isLocalBrowser() || !!remote.session;
  const [chatId, setChatId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const shown = useRef(false);
  const hasMessages = useApp((s) => !!chatId && (s.messagesByChat[chatId]?.length ?? 0) > 0);

  const focusComposer = () => {
    const box = rootRef.current?.querySelector("textarea");
    box?.focus();
    box?.setSelectionRange(box.value.length, box.value.length);
  };
  // Typed while a chat is on its way (the first one, or Ctrl+N's): it goes to that chat's box.
  const [early, setEarly] = useState("");
  const typed = useRef("");
  const current = useRef<string | null>(null);
  const starting = useRef(false);
  const type = (words: string) => { typed.current = words; setEarly(words); };
  useLayoutEffect(() => { if (chatId) focusComposer(); }, [chatId]); // in the same commit as the box, or letters are lost between

  async function start() {
    if (starting.current) return; // one at a time, or the words go to a chat that is then replaced
    starting.current = true;
    const before = current.current;
    try {
      setError(null);
      setChatId(null);
      const chat = await api.quickChat();
      const s = useApp.getState();
      await s.refreshChats();
      // Set directly, not through setActiveChat: that one moves the main
      // window's tab layout, which this window must leave alone.
      useApp.setState({ activeChatId: chat.id });
      if (typed.current) { giveToBox(chat.id, typed.current); type(""); }
      current.current = chat.id;
      setChatId(chat.id);
      shown.current = true;
      await s.loadMessages(chat.id).catch(() => {}); // it is there, and its thread asks again
    } catch (e) {
      // Back to the chat that was there, with what was typed since.
      if (before) { if (typed.current) { giveToBox(before, typed.current); type(""); } setChatId(before); }
      setError(errorText(e));
      if (shown.current) reportError("Couldn't start a new chat")(e); // the line above is only drawn before the first one
    } finally {
      starting.current = false;
    }
  }

  useEffect(() => {
    if (!ready) return;
    const s = useApp.getState();
    void readList("theme", s.loadThemeFromBackend);
    void readList("app_settings", s.loadAppSettings);
    void s.refreshProviders();
    void s.refreshZones();
    void s.refreshTags();
    void start();
  }, [ready]);

  // Kept open and hidden for days: a new theme, zone or setting reaches it as it does the main window.
  useChangesElsewhere();

  // The answer streams in place: the same events the main window applies.
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    api.onStream((env) => useApp.getState().applyStreamEvent(env.chatId, env.event, env.perspectiveZoneId)).then((u) => {
      if (gone) u();
      else off = u;
    });
    const back = api.onQuickShown(focusComposer);
    return () => {
      gone = true;
      off?.();
      void back.then((u) => u());
    };
  }, []);

  // Esc puts the window away, unless a menu or popover is up: the shared layer
  // stack (registered first, so it runs first) closes that and preventDefaults.
  // Not a layer itself, so `layerOpen()` stays meaningful in here.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented && !layerOpen()) {
        e.preventDefault();
        void api.quickWindow("hide").catch(() => {});
      } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "n") {
        e.preventDefault();
        void start();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div
      ref={rootRef}
      className="flex h-full w-full flex-col overflow-hidden bg-[var(--color-bg)] text-[var(--color-text)]"
      data-testid="quick-app"
    >
      <div
        data-tauri-drag-region
        className="flex shrink-0 items-center gap-2 whitespace-nowrap border-b border-[var(--color-border)] px-3 py-1.5 text-xs"
      >
        <Zap size={13} className="text-amber-500" data-tauri-drag-region />
        <span className="font-medium" data-tauri-drag-region>
          Quick
        </span>
        <span className="text-[var(--color-text-muted)] coarse:narrow:hidden" data-tauri-drag-region>
          Esc to hide
        </span>
        <div className="ml-auto flex items-center gap-1">
          <button
            onClick={() => void start()}
            disabled={!hasMessages}
            className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET} disabled:opacity-40`}
            title="A new quick chat (Ctrl/⌘+N)"
          >
            <Plus size={12} /> New
          </button>
          <button
            onClick={() => chatId && void api.quickOpenInMain(chatId).catch(reportError("Couldn't open it in the main window"))}
            disabled={!hasMessages}
            className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET} disabled:opacity-40`}
            title="Continue this chat in the main window"
          >
            <ExternalLink size={12} /> Open in main window
          </button>
          <button
            onClick={() => void api.quickWindow("hide").catch(() => {})}
            className={`rounded p-0.5 ${CHROME_QUIET}`}
            title="Hide (Esc)"
            aria-label="Hide"
          >
            <X size={13} />
          </button>
        </div>
      </div>
      {chatId ? (
        <PaneChat.Provider value={chatId}>
          <div className="relative flex min-h-0 flex-1 flex-col">
            <MessageThread key={chatId} chatId={chatId} />
            <div className="shrink-0">
              <InputBar key={chatId} chatId={chatId} />
            </div>
          </div>
        </PaneChat.Provider>
      ) : (
        <>
          <div className="flex flex-1 items-center justify-center p-4 text-center text-xs text-[var(--color-text-muted)]">
            {error ?? (ready ? "Opening…" : "Signing in…")}
          </div>
          <textarea autoFocus aria-label="Message" placeholder="Message" rows={2} value={early} onChange={(e) => type(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) e.preventDefault(); }} // nothing to send to yet
            className="input m-2 shrink-0 resize-none text-sm" />
        </>
      )}
      <ErrorToasts />
    </div>
  );
}

/** Whether this page is the quick window: its Tauri label, or `#quick` in a browser. */
export function isQuickWindow(): boolean {
  if (typeof window === "undefined") return false;
  if (window.location.hash === "#quick") return true;
  try {
    return (window as any).__TAURI_INTERNALS__?.metadata?.currentWindow?.label === "quick";
  } catch {
    return false;
  }
}

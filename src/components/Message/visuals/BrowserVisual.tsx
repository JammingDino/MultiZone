import { useEffect, useState } from "react";
import { Globe, MonitorPlay } from "lucide-react";
import { browserShot } from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useBrowserState } from "@/lib/browserState";
import { usePaneChatId } from "@/lib/paneChat";
import { onComputer } from "@/lib/remote/transport";
import { BrowserWindowButton } from "@/components/Workspace/BrowserPanel";

/**
 * A browser step (docs/BROWSER.md): where the page ended up and what it looked
 * like after the step, so a run can be checked afterwards. The picture is the
 * step's own screenshot, kept with the chat; the live view is the Browser pane.
 */
export function BrowserVisual({ name, args, result }: { name: string; args: any; result: Record<string, unknown> }) {
  const shotId = typeof result.shot === "string" ? result.shot : null;
  const [src, setSrc] = useState<string | null>(null);
  const focusWorkspace = useApp((s) => s.focusWorkspace);
  const chatId = usePaneChatId();
  const browser = useBrowserState(chatId);
  useEffect(() => {
    if (!shotId) return;
    let live = true;
    browserShot(shotId).then((s) => live && setSrc(s)).catch(() => {});
    return () => {
      live = false;
    };
  }, [shotId]);

  const url = typeof result.url === "string" ? result.url : "";
  const title = typeof result.title === "string" ? result.title : "";
  const elements = Array.isArray(result.elements) ? result.elements.length : null;
  const what =
    result.skipped ? "Not done: you had the browser" :
    name === "browser_show" ? (onComputer() ? "Opened the browser in its own window" : "Opened the browser window on the computer running MultiZone") :
    name === "browser_hide" ? "Hid the browser window" :
    name === "browser_click" ? `Clicked ${quote(result.clicked ?? args?.text ?? (args?.ref != null ? `[${args.ref}]` : ""))}` :
    name === "browser_type" ? `Typed ${quote(result.typed)}${args?.enter ? " and pressed Enter" : ""}` :
    name === "browser_key" ? `Pressed ${args?.key ?? ""}` :
    name === "browser_look" ? `Looked: ${elements ?? 0} elements` :
    name === "browser_read" ? "Read the page text" :
    name === "browser_scroll" ? `Scrolled ${args?.direction ?? "down"}` :
    name === "browser_wait" ? (result.found ? `Saw ${quote(result.found)}` : "Waited") :
    name === "browser_back" ? "Went back" :
    name === "browser_tabs" ? `${Array.isArray(result.tabs) ? result.tabs.length : 0} tab(s)` :
    name === "browser_upload" ? `Uploaded ${Array.isArray(result.uploaded) ? result.uploaded.join(", ") : "files"}` :
    name === "browser_close" ? (result.profile_deleted ? "Closed; the profile was deleted" : "Closed") :
    "Opened";

  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)] text-xs" data-testid="browser-step">
      <div className="flex flex-wrap items-center gap-1.5 border-b border-[var(--color-border)] px-2 py-1.5">
        <Globe size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <span className="max-w-[calc(100%-1.25rem)] truncate font-medium" title={what}>{what}</span>
        {url && <span className="min-w-0 flex-[1_1_6rem] truncate text-[var(--color-text-muted)]" title={url}>{title || url}</span>}
        {name !== "browser_close" && (
          <span className="ml-auto flex shrink-0 items-center gap-1">
            {chatId && browser?.open && <BrowserWindowButton chatId={chatId} view={browser} />}
            <button
              onClick={() => focusWorkspace("browser")}
              title="Watch the browser live and take over"
              className="flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            >
              <MonitorPlay size={12} /> Live
            </button>
          </span>
        )}
      </div>
      {name === "browser_show" && (
        <p className="px-2 py-1.5" data-testid="browser-window-step">
          {typeof args?.reason === "string" && args.reason.trim() && <span className="mb-0.5 block font-medium">The agent asks: {args.reason}</span>}
          <span className="text-[var(--color-text-muted)]">
            {!browser?.shown
              ? "The window is closed now."
              : browser.takenOver
                ? "You have the browser, and the agent waits. Press Hand back when you are done, or close the window."
                : "The agent has the browser. Click or type in its window to take it."}
          </span>
        </p>
      )}
      {src && <img src={src} alt={`The page after this step: ${title || url}`} className="block w-full max-w-md" />}
      {typeof result.new_tab === "string" && <p className="px-2 py-1 text-[var(--color-text-muted)]">{result.new_tab}</p>}
      {Array.isArray(result.tabs) && (
        <ul className="px-2 py-1 text-[var(--color-text-muted)]">
          {(result.tabs as { n: number; title: string; url: string; current: boolean }[]).map((t) => (
            <li key={t.n} className={t.current ? "font-medium text-[var(--color-text)]" : ""}>{t.n}. {t.title || t.url}{t.current ? " (current)" : ""}</li>
          ))}
        </ul>
      )}
      {Array.isArray(result.downloads) && (result.downloads as { name: string; size: number }[]).map((d) => (
        <p key={d.name} className="px-2 py-1" data-testid="browser-download">Downloaded {d.name} ({fmtBytes(d.size)}), saved in this chat's files</p>
      ))}
      {Array.isArray(result.downloads_refused) && (result.downloads_refused as { name: string; why: string }[]).map((d) => (
        <p key={d.name} className="px-2 py-1 text-[var(--color-text-muted)]">Did not keep {d.name}: {d.why}</p>
      ))}
      {typeof result.dialog === "string" && <p className="px-2 py-1 text-[var(--color-text-muted)]">{result.dialog}</p>}
    </div>
  );
}

function fmtBytes(n: number): string {
  return n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`;
}

function quote(v: unknown): string {
  const s = typeof v === "string" ? v : "";
  return s ? `“${s}”` : "";
}

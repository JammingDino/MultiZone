import { useState } from "react";
import { Copy, Gauge, Loader2 } from "lucide-react";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";

/** The speed report (lib/speed.ts), to read and to copy. */
export function SpeedSection() {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const button = "flex items-center gap-1.5 self-start rounded border border-[var(--color-border)] px-3 py-1.5 coarse:min-h-10 text-xs hover:bg-[var(--color-panel-hover)] disabled:opacity-50";

  async function run() {
    setBusy(true);
    setCopied(false);
    try {
      setText(await api.speedReport(true));
    } catch (e) {
      reportError("Couldn't make the speed report")(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section>
      <h3 className="mb-3 text-sm font-medium">Speed report</h3>
      <div className="flex flex-col gap-3 rounded border border-[var(--color-border)] px-3 py-3">
        <p className="text-xs text-[var(--color-text-muted)]">
          How fast MultiZone starts and draws on this computer, and how much processor, graphics and memory it has used
          while open, with the computer's processor, graphics card and screens, as text to copy. It scrolls the open chat for
          two seconds to time it. It holds no chats, names or file paths, and nothing is sent anywhere.
        </p>
        <div className="flex gap-2">
          <button onClick={() => void run()} disabled={busy} className={button}>
            {busy ? <Loader2 size={13} className="animate-spin" /> : <Gauge size={13} />}
            {busy ? "Measuring…" : "Make a speed report"}
          </button>
          {text && (
            <button
              onClick={() => void navigator.clipboard.writeText(text).then(() => setCopied(true), reportError("Couldn't copy the report"))}
              className={button}
            >
              <Copy size={13} /> {copied ? "Copied" : "Copy"}
            </button>
          )}
        </div>
        {text && (
          <pre className="max-h-80 select-text overflow-auto whitespace-pre-wrap rounded border border-[var(--color-border)] px-2.5 py-2 text-[11px]">{text}</pre>
        )}
      </div>
    </section>
  );
}

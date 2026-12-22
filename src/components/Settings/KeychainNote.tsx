import { useEffect, useState } from "react";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { usePoll } from "@/lib/usePoll";
import { BTN } from "./AutomationSource";

/** Saved secrets macOS keeps shut (after an update it asks anew): said once, with the one button that makes it ask again. */
export function KeychainNote() {
  const [s, setS] = useState<api.KeychainStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const load = () => api.keychainStatus().then(setS).catch(() => {}); // an older computer has no such answer
  useEffect(() => void load(), []);
  usePoll(load, 3000, !!s?.waiting);
  if (!s || (!s.refused && !s.waiting)) return null;
  const ask = () => {
    setBusy(true);
    void api.askKeychain().then(setS).catch(reportError("Couldn't ask macOS")).finally(() => setBusy(false));
  };
  return (
    <div role="status" data-testid="keychain-note" className="rounded border border-[var(--color-accent)] p-3 text-xs">
      <p className="mb-1 text-sm font-medium">Some saved passwords can't be read</p>
      <p className="mb-2 text-[var(--color-text-muted)]">
        {s.waiting
          ? "macOS is asking whether MultiZone may use its keychain. In that window, on the computer MultiZone runs on, choose Always Allow."
          : `They are still saved: macOS didn't let MultiZone read ${s.refused === 1 ? "one" : `${s.refused} of them`} from the keychain. It asks again after an update. Choose Always Allow when it does.`}
      </p>
      {!s.waiting && <button type="button" className={BTN} disabled={busy} onClick={ask}>{busy ? "Look for the macOS window…" : "Ask again"}</button>}
    </div>
  );
}

import { useEffect, useState } from "react";
import { More } from "@/components/common/ClampText";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { usePoll } from "@/lib/usePoll";
import type { GoogleStatus } from "@/lib/types";
import { BTN, INPUT } from "../AutomationSource";

function Out({ href, children }: { href: string; children: React.ReactNode }) {
  return <a href={href} target="_blank" rel="noreferrer" className="text-[var(--color-accent)] hover:underline">{children}</a>;
}

/** Gmail and Calendar: your own OAuth client, then one Connect (docs/GOOGLE.md). */
export function GoogleSection({ pasted, onConnected }: { pasted?: string; onConnected?: (on: boolean) => void }) {
  const client = useApp((s) => s.appSettings.googleOAuthClient ?? "");
  const drafts = useApp((s) => s.appSettings.googleDrafts ?? false);
  const [status, setStatus] = useState<GoogleStatus | null>(null);
  const [text, setText] = useState(pasted ?? client);
  useEffect(() => { if (!pasted) setText(client); }, [client, pasted]);
  const on = !!status?.connected;
  useEffect(() => onConnected?.(on), [on]); // eslint-disable-line react-hooks/exhaustive-deps

  const load = () => api.googleStatus().then(setStatus).catch(() => {});
  // What there is to do hangs on this, so nothing is drawn before it: the steps unfolded a moment late and pushed the rest down.
  useEffect(() => void api.googleStatus().catch(() => ({ configured: false, connected: false, signingIn: false })).then(setStatus), []);
  // A sign-in finishes in the browser; look again until it does.
  usePoll(load, 3000, !!status?.signingIn); // only while a sign-in is open: polling a Google that is simply not connected woke the page every 3 s

  return (
    <section>
      <p className="mb-2 text-xs text-[var(--color-text-muted)]">
        Starts automations on new mail or events, and lets zones read Gmail and Calendar. Nothing is ever sent.
      </p>
      {status && <>
      {!status.connected && <>
      <details className="mb-3 rounded border border-[var(--color-border)] px-3 py-2 text-xs" open={!status.configured && !pasted}>
        <summary className="cursor-pointer coarse:py-2">First, make a Google client (5 minutes, once)</summary>
        <ol className="ml-4 mt-2 list-decimal space-y-1.5 text-[var(--color-text-muted)]">
          <li><Out href="https://console.cloud.google.com/projectcreate">Create a Google project</Out>, with any name.</li>
          <li>Turn on the <Out href="https://console.cloud.google.com/apis/library/gmail.googleapis.com">Gmail API</Out> and the <Out href="https://console.cloud.google.com/apis/library/calendar-json.googleapis.com">Calendar API</Out>.</li>
          <li><Out href="https://console.cloud.google.com/auth/overview">Set up the sign-in page</Out>: choose <b>External</b>, give it a name and your email, then <b>Publish app</b> under Audience. Without that, Google signs you out after 7 days.</li>
          <li><Out href="https://console.cloud.google.com/auth/clients">Create a client</Out> of type <b>Desktop app</b>, and <b>Download JSON</b>.</li>
          <li>Choose that file below and press Connect. Google warns that the app isn't verified: it is your own, so pick Advanced, then Go to (your app).</li>
        </ol>
      </details>
      <div className="mb-1 flex items-center justify-between gap-2">
        <span className="text-xs text-[var(--color-text-muted)]">Your Google client</span>
        <label className={`mz-focus-wrap cursor-pointer ${BTN}`}>
          Choose the JSON file
          <input type="file" accept=".json,application/json" className="sr-only" onChange={(e) => { void e.target.files?.[0]?.text().then(setText); e.target.value = ""; }} />
        </label>
      </div>
      <textarea aria-label="Google client" className={`${INPUT} mb-2 min-h-[3.75rem] font-mono text-xs`} value={text} onChange={(e) => setText(e.target.value)}
        onBlur={() => text !== client && void useApp.getState().setAppSettings({ googleOAuthClient: text.trim() })} placeholder="Or paste its text, or just the client ID" />
      </>}
      <label className="flex items-start gap-2 text-xs">
        <input type="checkbox" className="mt-0.5" checked={drafts} onChange={(e) => void useApp.getState().setAppSettings({ googleDrafts: e.target.checked })} />
        <span>
          Let zones draft Gmail, each draft for your approval
          {status.connected && drafts !== !!status.canDraft && <b> Disconnect and connect Google again for this to take effect.</b>}
        </span>
      </label>
      <More className="mb-3 ml-5">MultiZone never sends mail. Google has no drafts-only permission, so turning this on gives MultiZone a permission that could also send.</More>
      {status.connected ? (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          <span>Connected{status.email ? ` as ${status.email}` : ""}{status.services?.length ? ` (${status.services.join(", ")})` : ""}.</span>
          {status.unread && <span className="w-full text-xs text-[var(--color-danger-ink)]">{status.unread}</span>}
          <button className={BTN} onClick={() => api.googleDisconnect().then(() => api.googleStatus().then(setStatus)).catch(reportError("Couldn't disconnect"))}>Disconnect</button>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <button className={`rounded px-3 py-1.5 coarse:min-h-10 text-sm ${PRIMARY_ACTION}`} disabled={!status.configured && !text.trim()}
            onClick={async () => {
              if (text !== client) await useApp.getState().setAppSettings({ googleOAuthClient: text.trim() });
              await api.googleConnect().catch(reportError("Couldn't start the Google sign-in"));
              void api.googleStatus().then(setStatus);
            }}>
            {status.signingIn ? "Waiting for the browser…" : status.needsReconnect ? "Reconnect Google" : "Connect Google"}
          </button>
          {status.error && <span className="text-xs text-[var(--color-danger-ink)]">{status.error}</span>}
        </div>
      )}
      </>}
    </section>
  );
}

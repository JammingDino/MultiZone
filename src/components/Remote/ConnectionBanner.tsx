/**
 * "The desktop is asleep", said out loud (0.17.2).
 *
 * This is the honest failure mode of a remote client and it belongs in the UI
 * as a stated reason rather than a spinner. A phone whose desktop has gone to
 * sleep looks exactly like a phone whose app has hung — same empty list, same
 * unresponsive send button — and the difference is entirely in whether anyone
 * says which it is.
 *
 * Deliberately not offering to work offline: there is no local copy to serve
 * from, by design. What it offers instead is the truth and a retry.
 */

import { CloudOff, Loader2, RefreshCw, Wifi } from "lucide-react";
import { useEffect, useState } from "react";
import { activeConnection } from "@/lib/remote/connections";
import { isPhoneApp, wakeComputer } from "@/lib/remote/phone";
import { browserRemoteOrigin, currentSession, disconnect, isLocalBrowser, retryNow } from "@/lib/remote/transport";
import { OWN_AWAY } from "@/lib/unreachable";
import type { ConnectionState } from "@/lib/remote/transport";

export function ConnectionBanner({ state }: { state: ConnectionState }) {
  const session = currentSession();

  // A moment's grace before crying wolf. The stream drops on every Wi-Fi
  // handover and reconnects in under a second, and a banner that flashes on
  // each one trains people to ignore it.
  const [settled, setSettled] = useState(false);
  const [woke, setWoke] = useState<"idle" | "sending" | "sent" | "failed">("idle");
  useEffect(() => {
    if (state === "live") {
      setSettled(false);
      setWoke("idle");
      return;
    }
    const id = setTimeout(() => setSettled(true), 2500);
    return () => clearTimeout(id);
  }, [state]);

  if (state === "live" || !settled || !session) return null;

  const asleep = state === "offline";
  const mac = isPhoneApp() ? activeConnection()?.mac : undefined;

  return (
    <div
      className={`flex flex-wrap items-center gap-2.5 px-3.5 py-2.5 text-sm ${
        asleep
          ? "bg-[var(--color-danger)]/10 text-[var(--color-text)]"
          : "bg-[var(--color-accent)]/10 text-[var(--color-text)]"
      }`}
    >
      {asleep ? (
        <CloudOff size={15} className="shrink-0 text-[var(--color-danger-ink)]" />
      ) : (
        <Loader2 size={15} className="shrink-0 animate-spin text-[var(--color-accent)]" />
      )}
      <div className="min-w-[12rem] flex-1">
        {asleep ? (
          <>
            <div>{isLocalBrowser() ? `${OWN_AWAY.headline}.` : "Can't reach your computer."}</div>
            <div className="text-xs text-[var(--color-text-muted)]">
              {isLocalBrowser()
                ? OWN_AWAY.hint
                : "It may be asleep or on another network. What you see is from before. Messages you send go when it's back."}
            </div>
          </>
        ) : (
          <div>Reconnecting…</div>
        )}
      </div>
      {asleep && (
        <div className="flex shrink-0 gap-1.5 narrow:basis-full narrow:pl-[1.5625rem]">
          {/* The reconnect loop backs off to thirty seconds, which is right for
              a sleeping desktop and wrong for somebody who has just woken it and
              is holding the phone. Nothing is re-entered: the token is still
              saved, this only stops the waiting. */}
          <button
            onClick={() => retryNow()}
            className="mz-tap flex items-center gap-1.5 rounded border border-[var(--color-border-strong)] px-2.5 py-1.5 text-xs transition hover:border-[var(--color-accent)]"
          >
            <RefreshCw size={12} /> Try again
          </button>
          {mac && (
            <button
              disabled={woke === "sending"}
              onClick={() => {
                setWoke("sending");
                wakeComputer(mac).then(() => setWoke("sent"), () => setWoke("failed"));
              }}
              className="mz-tap rounded border border-[var(--color-border-strong)] px-2.5 py-1.5 text-xs transition hover:border-[var(--color-accent)]"
              title="Same network only; needs Wake-on-LAN"
            >
              {woke === "sent" ? "Wake sent" : woke === "failed" ? "Wake failed" : "Wake computer"}
            </button>
          )}
          {/* Disconnect, not sign out: every token is kept, and this drops back
              to the list of computers so switching to the laptop is one tap.
              A browser has no list: its page came from this one computer. */}
          {!isLocalBrowser() && !browserRemoteOrigin() && (
            <button
              onClick={() => disconnect()}
              className="mz-tap rounded border border-[var(--color-border-strong)] px-2.5 py-1.5 text-xs transition hover:border-[var(--color-accent)]"
            >
              Switch
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** The "connected to <machine>" line, for a settings screen on the phone. */
export function ConnectedTo() {
  const session = currentSession();
  if (!session) return null;
  return (
    <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
      <Wifi size={12} /> Connected to <span className="font-mono">{session.baseUrl}</span> as{" "}
      {session.deviceName}
    </div>
  );
}

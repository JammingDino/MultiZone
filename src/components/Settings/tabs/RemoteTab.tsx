import { HelpLink } from "@/components/common/HelpModal";
import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { RemoteAccess } from "@/components/Settings/RemoteAccess";
import { ErrorNote } from "@/components/common/ErrorNote";
import { ToggleRow } from "@/components/common/Toggle";
import { isLocalBrowser, isRemote } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import { isPhoneApp, phoneMode, phoneStandalone, setPhoneMode } from "@/lib/remote/phone";

/**
 * Its own tab as of 0.17.3.
 *
 * It shipped as a section inside the API panel because that is where it was
 * built — same socket, same `apply`. That is not where anyone looks for it.
 * Somebody connecting a phone is not thinking about REST endpoints, and burying
 * the feature under a developer heading made it findable only by people who did
 * not need it.
 *
 * It still drives the same `apply`, because the LAN bind and the API server are
 * one restart. The tab is a place to stand, not a second mechanism.
 */
export function RemoteTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function apply(next: {
    apiEnabled?: boolean;
    apiLan?: boolean;
    apiBindAddress?: string;
    apiDiscovery?: boolean;
  }) {
    const merged = { ...appSettings, ...next };
    setBusy(true);
    setError(null);
    try {
      // Turning on remote access turns on the server it needs. The alternative
      // is an error telling somebody to go and flip a switch on another tab,
      // which is the app refusing to do the obvious thing.
      if (merged.apiLan) merged.apiEnabled = true;
      if (merged.apiEnabled && !merged.apiToken) {
        merged.apiToken = await api.generateApiToken();
      }
      await api.applyApiSettings(
        merged.apiEnabled,
        merged.apiPort,
        merged.apiToken,
        merged.apiLan,
        merged.apiBindAddress,
        merged.apiDiscovery,
      );
      await setAppSettings({
        apiEnabled: merged.apiEnabled,
        apiPort: merged.apiPort,
        apiToken: merged.apiToken,
        apiLan: merged.apiLan,
        apiBindAddress: merged.apiBindAddress,
        apiDiscovery: merged.apiDiscovery,
      });
    } catch (e: any) {
      setError(e?.message || String(e));
      // A refused bind must not leave the switch reading "on the network".
      if (next.apiLan) await setAppSettings({ apiLan: false });
      if (next.apiEnabled) await setAppSettings({ apiEnabled: false });
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex flex-col gap-6">
      {error && (
        <div className="flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
          <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger)]" />
          <ErrorNote error={error} className="min-w-0" />
        </div>
      )}
      {isPhoneApp() && <PhoneMode />}
      {phoneStandalone() && <PhoneSync />}
      {/* The computer's own switches: nothing to set on a phone on its own. */}
      {!phoneStandalone() && (
        <>
          <OpenIn />
          <RemoteAccess apply={apply} busy={busy} />
          <LiveSharing />
        </>
      )}
    </div>
  );
}

/**
 * The phone's one big switch (0.24, docs/PHONE_STANDALONE.md). Off, the phone
 * works on its own: chat, the web, memory, knowledge, plans and research, with
 * its own API-key providers. On, it is a remote for the computer, paired as
 * before. Also `PUT /api/settings/phone_mode` on the phone's own API.
 */
function PhoneMode() {
  const on = phoneMode() === "computer";
  return (
    <section className="rounded-lg border border-[var(--color-border)] p-3">
      <h3 className="mb-1 text-base font-medium">Connect to my computer <HelpLink topic="phone-and-pairing" openHelp={(t) => useApp.getState().openHelp(t)} /></h3>
      <ToggleRow
        label={on ? "On: this phone is a remote for your computer" : "Off: this phone works on its own"}
        description={
          on
            ? "Chats, files and tools are the computer's, over your network or Tailscale. Turn off to use the phone on its own."
            : "Chat, web search, memory, knowledge, plans and research run here, with API-key providers saved on this phone. Files, the shell, MCP servers and CLI providers need the computer."
        }
        checked={on}
        onChange={(v) => void setPhoneMode(v ? "computer" : "standalone")}
      />
    </section>
  );
}

/**
 * Sync with the paired computer (phase B, docs/PHONE_STANDALONE.md): chats,
 * messages, tags, memories and plans, only while the phone reaches it. Also
 * `POST /api/sync/now`, `GET /api/sync/status`, and `phoneSync` in app_settings.
 */
function PhoneSync() {
  const enabled = useApp((s) => s.appSettings.phoneSync);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [st, setSt] = useState<api.SyncStatus | null>(null);
  useEffect(() => {
    let live = true;
    const load = () => void api.syncStatus().then((v) => live && setSt(v)).catch(() => {});
    load();
    const t = setInterval(load, 3000);
    return () => { live = false; clearInterval(t); };
  }, [enabled]); // re-read on a switch, or "Sync is off." lingers up to 3 s after turning it on
  const when = (ms: number | null) => (ms ? new Date(ms).toLocaleString() : "never");
  const line = !st ? "" : st.running ? "Syncing…" : st.blocked && enabled
    ? st.blocked
    : st.lastError ? `Last try ${when(st.lastAttempt)}: ${st.lastError}` : `Last synced ${when(st.lastOk)}`;
  return (
    <section className="rounded-lg border border-[var(--color-border)] p-3">
      <h3 className="mb-1 text-base font-medium">Sync with my computer</h3>
      <ToggleRow
        label="Sync chats"
        description="When this phone can reach your paired computer (same network or Tailscale), chats, tags, memories and plans are copied both ways. Nothing goes through anyone else's servers. Providers and keys stay on each device."
        checked={enabled}
        onChange={(v) => void setAppSettings({ phoneSync: v })}
      />
      {enabled && (
        <div className="mt-2 flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
          <span className="min-w-0 flex-1" data-testid="sync-status">{line}</span>
          <button
            disabled={st?.running}
            onClick={() => void api.syncNow().then(setSt).catch(reportError("Couldn't sync"))}
            className="mz-tap rounded border border-[var(--color-border)] px-3 py-1.5 text-xs"
          >
            Sync now
          </button>
        </div>
      )}
    </section>
  );
}

/**
 * Open in the browser (0.21). Its own loopback socket, separate from the API
 * and the LAN switch below, so it never puts anything on the network.
 */
function OpenIn() {
  const openIn = useApp((s) => s.appSettings.openIn);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const inBrowser = isLocalBrowser();
  // A paired device: how the computer starts is the computer's to change.
  const readOnly = isRemote() && !inBrowser;
  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Open MultiZone in</h3>
      <ToggleRow
        label="Your browser"
        description={readOnly ? "Change this on the computer itself." : "Starts in the tray without the window and opens a tab in your default browser, signed in for this computer only. Takes effect the next time MultiZone starts. The tray icon can open the app window at any time."}
        checked={openIn === "browser"}
        onChange={(v) => { if (!readOnly) void setAppSettings({ openIn: v ? "browser" : "window" }); }}
      />
      {/* A paired device can't ask for it: the sign-in link is window-only (GuiOnly). */}
      {!isRemote() && (
        <button
          onClick={() => void api.browserLoginUrl().catch(reportError("Couldn't open the browser"))}
          className="mz-tap mt-2 rounded border border-[var(--color-border)] px-3 py-1.5 text-xs"
        >
          Open in browser now
        </button>
      )}
      {inBrowser && (
        <p className="mt-2 text-[11px] text-[var(--color-text-muted)]">
          Some things need the app window: unlocking locked chats, setting up local dictation, and the API and remote-access switches below.
        </p>
      )}
    </section>
  );
}

/** What every shared chat starts with (docs/LIVE_SHARING.md); each share has its own limit too. */
const GUEST_SAFE: { id: string; label: string }[] = [
  { id: "smart_search", label: "Web search" },
  { id: "web_search", label: "Web search (simple)" },
  { id: "get_current_datetime", label: "Date and time" },
  { id: "render_chart", label: "Charts" },
  { id: "plot_function", label: "Function plots" },
  { id: "draw_diagram", label: "Diagrams" },
];

function LiveSharing() {
  const cap = useApp((s) => s.appSettings.shareGuestDailyCapUsd);
  const tools = useApp((s) => s.appSettings.guestTools);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [draft, setDraft] = useState(String(cap));
  useEffect(() => setDraft(String(cap)), [cap]);
  const save = () => {
    const n = Number(draft);
    if (draft.trim() !== "" && Number.isFinite(n) && n >= 0 && n !== cap) void setAppSettings({ shareGuestDailyCapUsd: n });
    else setDraft(String(cap));
  };
  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Live sharing</h3>
      <p className="mb-2 text-xs text-[var(--color-text-muted)]">
        Share a chat from its header or its pane menu: guests on your network or Tailscale open a link and join it live. You pay for their messages, up to a daily limit each (a spending cap). The Share dialog also has a public link, off by default, for friends without Tailscale. While a chat is shared, its agent only gets the tools ticked here, never files, commands, the browser, MCP servers, memories or settings.
      </p>
      <label className="flex items-center gap-2 text-xs">
        Daily limit per guest, $
        <input value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={save} onKeyDown={(e) => e.key === "Enter" && save()} inputMode="decimal"
          aria-label="Daily limit per guest in dollars" className="w-20 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs" />
      </label>
      <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1">
        {GUEST_SAFE.map((t) => (
          <label key={t.id} className="flex items-center gap-1.5 text-xs">
            <input type="checkbox" checked={tools.includes(t.id)}
              onChange={(e) => void setAppSettings({ guestTools: e.target.checked ? [...tools, t.id] : tools.filter((x) => x !== t.id) })} />
            {t.label}
          </label>
        ))}
      </div>
    </section>
  );
}

// ─── Data ─────────────────────────────────────────────────────────────────────

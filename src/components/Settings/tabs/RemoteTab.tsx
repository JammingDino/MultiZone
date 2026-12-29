import { GiveBack } from "@/components/SyncGiveBack";
import { HelpLink } from "@/components/common/HelpModal";
import { More } from "@/components/common/ClampText";
import { useEffect, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { RemoteAccess } from "@/components/Settings/RemoteAccess";
import { applyApi } from "./ApiTab";
import type { ApiChange } from "@/lib/applyApi";
import { rawError } from "@/lib/errors";
import { ErrorNote } from "@/components/common/ErrorNote";
import { ToggleRow } from "@/components/common/Toggle";
import { isLocalBrowser, isRemote } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import { usePoll } from "@/lib/usePoll";
import { GUEST_SAFE } from "@/lib/zoneGuestSandbox";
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
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function apply(next: ApiChange) {
    setBusy(true);
    setError(null);
    try {
      // Turning on remote access turns on the server it needs. The alternative
      // is an error telling somebody to go and flip a switch on another tab,
      // which is the app refusing to do the obvious thing.
      await applyApi(next.apiLan ?? useApp.getState().appSettings.apiLan ? { ...next, apiEnabled: true } : next);
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mz-set-cards flex flex-col gap-4">
      {error && (
        <div className="flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
          <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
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
    <section className="rounded-lg border border-[var(--color-border)] p-3" data-search="api-key|cli providers|local mcp">
      <h3 className="mb-1 text-base font-medium">Connect to my computer <HelpLink topic="phone-and-pairing" openHelp={(t) => useApp.getState().openHelp(t)} /></h3>
      <ToggleRow
        label={on ? "On: use your computer from this phone" : "Off: this phone works on its own"}
        description={
          on
            ? "Chats, files and tools come from the computer. Off: the phone works alone."
            : "Chat, search, memory, knowledge and MCP servers on the web work here. Files, commands, MCP servers that start a program, and Claude Code or Codex need the computer."
        }
        checked={on}
        onChange={(v) => void setPhoneMode(v ? "computer" : "standalone")}
      />
    </section>
  );
}

/**
 * Sync with the paired computer (phase B, docs/PHONE_STANDALONE.md): chats,
 * messages with what was added to them, boards and more (`TABLES` in sync.rs), only while the phone reaches it. Also
 * `POST /api/sync/now`, `GET /api/sync/status`, and `phoneSync` in app_settings.
 */
function PhoneSync() {
  const enabled = useApp((s) => s.appSettings.phoneSync);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [st, setSt] = useState<api.SyncStatus | null>(null);
  const load = () => void api.syncStatus().then(setSt).catch(() => {});
  usePoll(load, 3000);
  useEffect(load, [enabled]); // re-read on a switch, or "Sync is off." lingers up to 3 s after turning it on
  const when = (ms: number | null) => (ms ? new Date(ms).toLocaleString() : "never");
  const line = !st ? "" : st.running ? "Syncing…" : st.blocked && enabled
    ? st.blocked
    : st.lastError ? `Last try ${when(st.lastAttempt)}: ${st.lastError}` : `Last synced ${when(st.lastOk)}`;
  return (
    <section className="rounded-lg border border-[var(--color-border)] p-3">
      <h3 className="mb-1 text-base font-medium">Sync with my computer</h3>
      <ToggleRow
        label="Sync chats"
        description="Chats with the pictures and files you added to them, tags, memories, plans, boards, pins, reminders and goals copy both ways when your computer is reachable. Deleting something on one deletes it on the other too. Nothing goes through anyone else's servers."
        checked={enabled}
        onChange={(v) => void setAppSettings({ phoneSync: v })}
      />
      <More className="mt-1">Not copied: files a chat made on your computer (the chat names them), locked chats, providers and keys, zones, projects, notebooks, study sets, settings, and a board's sound and earlier versions.</More>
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
      {enabled && st && st.held.chats + st.held.boards + st.held.other > 0 && !st.give && (
        <div className="mt-3 rounded border border-[var(--color-border)] p-3 [&>div]:text-xs"><GiveBack st={st} onDone={setSt} /></div>
      )}
      {enabled && st && ([["here", "this phone"], ["there", "your computer"]] as const).map(([side, where]) => st.tooBig[side].length > 0 && (
        <p key={side} data-testid={`sync-too-big-${side}`} className="mt-2 text-xs text-[var(--color-text-muted)]">
          Too big to sync, so what you change stays on {where}: {st.tooBig[side].map((t) => `“${t}”`).join(", ")}.
        </p>
      ))}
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
        description={readOnly ? "Change this on the computer itself." : "Starts in the tray and opens a browser tab signed in on your computer only. Applies at next start."}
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
        <p className="mt-2 text-2xs text-[var(--color-text-muted)]">
          The app window is needed to unlock chats, set up dictation and change the switches below.
        </p>
      )}
    </section>
  );
}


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
    <section data-search="funnel|public link|spending cap|daily limit|guest tools">
      <h3 className="mb-1 text-sm font-medium">Live sharing</h3>
      <p className="text-xs text-[var(--color-text-muted)]">Guests join a chat live from its link. You pay for their messages, up to one daily limit for all guests of a share together.</p>
      <More className="mb-2 mt-1">Share from a chat's header. Guests on your network or Tailscale can join; a public link is off by default.</More>
      <label className="flex items-center gap-2 text-xs">
        Daily limit for a share's guests, $
        <input value={draft} onChange={(e) => setDraft(e.target.value)} onBlur={save} onKeyDown={(e) => e.key === "Enter" && save()} inputMode="decimal"
          aria-label="Daily limit for a share's guests, in dollars" className="w-20 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs" />
      </label>
      <div className="mt-3 text-xs font-medium">Tools for guests</div>
      <p className="mb-1 text-xs text-[var(--color-text-muted)]">A shared chat gets only these: never files, commands, the browser, MCP, memories or settings.</p>
      <div className="flex flex-wrap gap-x-4 gap-y-1">
        {GUEST_SAFE.map((t) => (
          <label key={t.id} className="flex items-center gap-1.5 text-xs coarse:min-h-10">
            <input type="checkbox" checked={tools.includes(t.id)}
              onChange={(e) => { const on = e.target.checked; void setAppSettings((s) => ({ guestTools: [...s.guestTools.filter((x) => x !== t.id), ...(on ? [t.id] : [])] })); }} />
            {t.label}
          </label>
        ))}
      </div>
    </section>
  );
}

// ─── Data ─────────────────────────────────────────────────────────────────────

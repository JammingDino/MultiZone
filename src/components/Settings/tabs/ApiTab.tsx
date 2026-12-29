import { wholeNumber } from "@/lib/wholeNumber";
import { useEffect, useState } from "react";
import { X, RefreshCw, AlertTriangle, Loader2, Copy, Check } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { Toggle, ToggleRow } from "@/components/common/Toggle";
import type { ApiBindState } from "@/lib/types";
import { errorText } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { currentSession, isLocalBrowser } from "@/lib/remote/transport";
import { isRemoteShell } from "@/lib/remote/useRemote";
import { apiApplier, type ApiChange } from "@/lib/applyApi";

/** Settings → API and Phone & remote change the same server: the network address and the port are one restart. */
export const applyApi = apiApplier({
  now: () => useApp.getState().appSettings,
  save: (s) => useApp.getState().setAppSettings(s),
  token: api.generateApiToken,
  run: (s) => api.applyApiSettings(s.apiEnabled, s.apiPort, s.apiToken, s.apiLan, s.apiBindAddress, s.apiDiscovery),
});

export function ApiTab() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);

  const [portInput, setPortInput] = useState(String(appSettings.apiPort ?? 8765));
  // Follow a port set elsewhere (the API), so the field shows what is stored.
  useEffect(() => setPortInput(String(appSettings.apiPort ?? 8765)), [appSettings.apiPort]);
  const [status, setStatus] = useState<string | null>(null);
  // The last bind outcome, persisted rather than reported once and forgotten
  // (0.11.0). A port already in use used to leave this toggle reading "on" with
  // no server behind it and nothing anywhere that said so.
  const [bind, setBind] = useState<ApiBindState | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);

  // A browser tab or a remote can't read the bind (window-only), so it reads the
  // same facts from the remote status; a remote is on the API's own address anyway.
  const inBrowser = isLocalBrowser() || isRemoteShell();
  const refreshBind = () =>
    inBrowser
      ? api.remoteStatus()
          .then((r) => setBind({ ok: r.bound, port: r.port, address: r.address, error: r.bindError, at: 0 }))
          .catch(() => {})
      : api.apiBindState().then(setBind).catch(reportError("Couldn't check the API"));
  useEffect(() => { void refreshBind(); }, []);

  // The address it is *actually* bound to, not the one it used to always be.
  // Falling back to loopback matches what an un-bound server would be if it
  // came up, and never overstates reach.
  const baseUrl = (isRemoteShell() && currentSession()?.baseUrl) || `http://${bind?.address || "127.0.0.1"}:${appSettings.apiPort ?? 8765}`;
  const parsedPort = wholeNumber(portInput) ?? NaN;
  const portInvalid = !Number.isFinite(parsedPort) || parsedPort < 1 || parsedPort > 65535;

  async function apply(next: ApiChange) {
    setBusy(true);
    setStatus(null);
    try {
      setStatus((await applyApi(next)).apiEnabled ? "Running." : "Stopped.");
    } catch (e) {
      setStatus(errorText(e));
    } finally {
      await refreshBind();
      setBusy(false);
    }
  }

  function commitPort() {
    const p = wholeNumber(portInput) ?? NaN;
    if (!Number.isFinite(p) || p < 1 || p > 65535) {
      setPortInput(String(appSettings.apiPort ?? 8765));
      return;
    }
    if (p !== appSettings.apiPort) apply({ apiPort: p });
  }

  async function copyToken() {
    if (!appSettings.apiToken) return;
    try {
      await navigator.clipboard.writeText(appSettings.apiToken);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      // A copy that silently failed leaves the old clipboard to be pasted.
      reportError("Couldn't copy to the clipboard")(e);
    }
  }

  const url = `${baseUrl}/api/chats/CHAT_ID/messages`, token = appSettings.apiToken || "YOUR_TOKEN";
  // Windows' own terminal is PowerShell: there `curl` is another command and a line isn't carried on with a backslash.
  const example = /Windows/.test(navigator.userAgent)
    ? `Invoke-RestMethod -Method Post "${url}" \`\n  -Headers @{ Authorization = "Bearer ${token}" } \`\n  -ContentType "application/json" \`\n  -Body '{"text":"Hello"}'`
    : `curl -N -X POST ${url} \\\n  -H "Authorization: Bearer ${token}" \\\n  -H "Content-Type: application/json" \\\n  -d '{"text":"Hello"}'`;

  return (
    <div className="flex flex-col gap-6">
      <section data-search="http|rest|server|enable|local http api|enable api server">
        <h3 className="mb-1 text-sm font-medium">API for scripts and other apps</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Everything the app does, over HTTP. Only your computer can use it unless remote access is on.</p>
        {/* Rebinding is window-only (it could cut off the tab asking), as on Phone & remote. */}
        {inBrowser && (
          <p className="mb-3 text-xs text-[var(--color-text-muted)]">Change this on the computer itself.</p>
        )}
        <div
          onClick={() => !busy && !inBrowser && apply({ apiEnabled: !appSettings.apiEnabled })}
          className="flex cursor-pointer items-center justify-between rounded border border-[var(--color-border)] px-3 py-2.5 hover:border-[var(--color-accent)]"
        >
          <span className="text-sm">Turn on the API</span>
          <Toggle checked={appSettings.apiEnabled} onChange={(v) => { if (!inBrowser) void apply({ apiEnabled: v }); }} label="Turn on the API" />
        </div>
        {status && (
          <div className="mt-2 flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            {busy && <Loader2 size={12} className="animate-spin" />}
            {status}
          </div>
        )}
        {/* The bind outcome as it stands, including from a previous launch —
            "enabled" and "actually listening" are different facts and only one
            of them used to be visible. */}
        {appSettings.apiEnabled && bind && !bind.ok && (
          <div className="mt-2 flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
            <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
            <span>
              The API is on but couldn't start on {bind.address}:{bind.port}
              {bind.error ? <>: <span className="font-mono">{bind.error}</span></> : "."}
            </span>
          </div>
        )}
        {appSettings.apiEnabled && bind?.ok && (
          <p className="mt-2 text-xs text-[var(--color-text-muted)]">Listening on <span className="font-mono">{bind.address}:{bind.port}</span>.</p>
        )}
      </section>

      <section data-search="address|browser|pair|serve the app to browsers">
        <h3 className="mb-1 text-sm font-medium">Network access</h3>
        <p className="mb-2 text-xs text-[var(--color-text-muted)]">Open MultiZone in a browser on another machine and pair it like a phone.</p>
        {/* Read per request by the server, so no restart: just the setting. */}
        <ToggleRow
          label="Open MultiZone in other devices' browsers"
          description={
            appSettings.apiLan
              ? <>Browsers can open <span className="font-mono">{baseUrl}</span>. Each one still has to be paired before it sees anything.</>
              : "Takes effect while remote access is on (Settings → Phone & remote)."
          }
          checked={appSettings.apiServeUi}
          onChange={(v) => { if (!inBrowser) void setAppSettings({ apiServeUi: v }); }}
        />
      </section>

      <section>
        <h3 className="mb-1 text-sm font-medium">Port</h3>
        <p className="mb-2 text-xs text-[var(--color-text-muted)]">Base URL: <span className="font-mono">{baseUrl}</span></p>
        <input
          aria-label="Port"
          value={portInput}
          readOnly={inBrowser}
          onChange={(e) => setPortInput(e.target.value)}
          onBlur={commitPort}
          onKeyDown={(e) => { if (e.key === "Enter") commitPort(); }}
          inputMode="numeric"
          className={`w-40 rounded border bg-[var(--color-panel)] px-2.5 py-1.5 text-sm outline-none ${
            portInvalid ? "border-[var(--color-danger)]" : "border-[var(--color-border)] focus:border-[var(--color-accent)]"
          }`}
          placeholder="8765"
        />
        {portInvalid && (
          <p className="mt-1 text-2xs text-[var(--color-danger-ink)]">Enter a port between 1 and 65535.</p>
        )}
      </section>

      <section data-search="bearer|api key|bearer token|regenerate">
        <h3 className="mb-1 text-sm font-medium">Access token</h3>
        <p className="mb-2 text-xs text-[var(--color-text-muted)]">
          Send as <span className="font-mono">Authorization: Bearer &lt;token&gt;</span>. Keep it secret.
        </p>
        <div className="flex items-center gap-2">
          <input
            readOnly
            aria-label="Access token"
            value={appSettings.apiToken || "No token yet"}
            className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1.5 font-mono text-xs outline-none"
          />
          <button
            onClick={copyToken}
            disabled={!appSettings.apiToken}
            className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
          >
            {copied ? <Check size={12} /> : <Copy size={12} />} {copied ? "Copied" : "Copy"}
          </button>
          <button
            onClick={() => void apply({ apiToken: "" })}
            disabled={busy || inBrowser}
            className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
          >
            <RefreshCw size={12} className={busy ? "animate-spin" : ""} /> Make a new one
          </button>
        </div>
      </section>

      <section>
        <h3 className="mb-2 text-sm font-medium">Example</h3>
        <pre className="overflow-x-auto narrow:whitespace-pre-wrap narrow:[overflow-wrap:anywhere] rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 font-mono text-2xs leading-relaxed text-[var(--color-text-muted)]">
{/* A line's last letters keep its backslash company, so a wrapped one is never left alone. Selected, the text is as it was. */}
{example.split(/(.{4} [\\`](?=\n))/).map((part, i) => (i % 2 ? <span key={i} className="whitespace-nowrap">{part}</span> : part))}
        </pre>
        <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
          Append <span className="font-mono">?wait=true</span> to wait for the whole answer as JSON instead of a stream.
        </p>
      </section>
    </div>
  );
}

// ─── Phone & remote ───────────────────────────────────────────────────────────

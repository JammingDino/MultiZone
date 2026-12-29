/**
 * Settings → API → Remote access (0.17.0).
 *
 * Three sections, in the order somebody actually does them: put the app on the
 * network, pair a device, then manage the devices that are paired.
 *
 * The tone of this panel is the point. A LAN bind is a genuinely different
 * security posture from a socket only this machine can open, so the switch says
 * so in words rather than implying it with an icon — and the address it is
 * bound to is always on screen, because "which network am I on" is the question
 * the honest version of this feature has to keep answering.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import {
  AlertTriangle,
  Check,
  Copy,
  Loader2,
  Radio,
  RefreshCw,
  Smartphone,
  Trash2,
  X,
} from "lucide-react";
import * as api from "@/lib/tauri";
import { browserRemoteOrigin, currentSession, disconnect, isLocalBrowser, isRemote, signOutThisBrowser } from "@/lib/remote/transport";
import { useApp } from "@/store/app";
import type { ApiChange } from "@/lib/applyApi";
import { Toggle, ToggleRow } from "@/components/common/Toggle";
import type { PairedDevice, PairingView, RemoteStatus } from "@/lib/types";
import { ErrorNote } from "@/components/common/ErrorNote";
import { reportError } from "@/lib/reportError";
import { HelpLink } from "@/components/common/HelpModal";

/** How the applying half of the API tab hands control down. */
export interface RemoteAccessProps {
  /** Restart the server with these settings merged in. Owned by the API tab,
   *  because the LAN bind and the port are the same restart. */
  apply: (next: ApiChange) => Promise<void>;
  busy: boolean;
}

/**
 * The way back to the list of computers (0.17.5).
 *
 * Pairing was a one-way door: the connection screen was what a phone showed
 * *until* it had a computer, and once it had one there was no route back to it
 * short of clearing the app's data. That is fine right up until the laptop you
 * paired with is not the one you want, or the address it is saved under has
 * changed — and then the app has no answer at all.
 *
 * It lives here, at the top of the panel named after the thing it undoes, and
 * it is careful to say that switching keeps the pairing: "disconnect" reads
 * like a revocation, and this is nothing of the sort. Revoking is the button
 * further down the same screen, which is the one that needs the confirmation.
 */
function ThisConnection() {
  const session = currentSession();
  if (!session) return null;
  return (
    <section className="mb-5 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3">
      <h3 className="mb-1 text-sm font-medium">This connection</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Paired with <span className="font-mono">{session.baseUrl}</span> as{" "}
        <span className="text-[var(--color-text)]">{session.deviceName}</span>.
      </p>
      {/* A browser's page came from this one computer: there is no other to switch to, only pairing all over again. */}
      {!browserRemoteOrigin() ? (
        <>
          <button
            onClick={() => disconnect()}
            className="mz-tap rounded border border-[var(--color-border)] px-3 py-1.5 text-xs"
          >
            Switch computer
          </button>
          <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">This device stays paired.</p>
        </>
      ) : (
        <>
          <button
            onClick={() => signOutThisBrowser().catch(reportError("Couldn't sign out"))}
            className="mz-tap rounded border border-[var(--color-border)] px-3 py-1.5 text-xs"
          >
            Sign out
          </button>
          <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
            Signs this browser out; it must pair again.
          </p>
        </>
      )}
    </section>
  );
}

export function RemoteAccess({ apply, busy }: RemoteAccessProps) {
  const appSettings = useApp((s) => s.appSettings);
  // Everything that rebinds the socket is refused from a remote, on purpose —
  // `apply_api_settings` "rebinds the server the request arrived on", and
  // `generate_api_token` will not mint a credential over a channel that already
  // has one. Both are right. What was wrong was letting a phone tap the switch
  // and then explaining, in a red box quoting a command name, why it could not.
  // The reads and the device management stay live: revoking a lost phone from
  // another phone is exactly the case per-device tokens exist for.
  const readOnly = isRemote();
  const [status, setStatus] = useState<RemoteStatus | null>(null);
  const [devices, setDevices] = useState<PairedDevice[]>([]);
  const [pairing, setPairing] = useState<PairingView | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [s, d, p] = await Promise.all([
        api.remoteStatus(),
        api.listPairedDevices(),
        api.pairingStatus(),
      ]);
      setStatus(s);
      setDevices(d);
      setPairing(p);
    } catch (e: any) {
      setError(e?.message || String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // A device pairing is the one event this panel cannot poll its way to
  // gracefully: the user is looking at a code, and the moment it is used is the
  // moment the dialog should stop showing it.
  useEffect(() => {
    const uns = [
      api.onDevicesChanged(() => void refresh()),
      // A phone asking for a code is the moment this panel goes from "waiting"
      // to showing six digits, and it originates on the other device — so it
      // arrives as an event rather than as something to poll for.
      api.onPairingRequested(() => void refresh()),
      // A code put up by an agent or a script: this screen is the only place it is shown.
      api.onAppDataChanged(({ path }) => {
        if (path.startsWith("/api/pairing")) void refresh();
      }),
    ];
    return () => {
      for (const un of uns) void un.then((f) => f());
    };
  }, [refresh]);

  const lanOn = appSettings.apiLan;
  const canGoLan = status?.lanAvailable ?? false;
  const at = status?.bound ? status.interfaces.find((i) => i.address === status.address && !i.loopback) : undefined;
  const overTailscale = (i: { name: string }) => i.name.startsWith("Tailscale"); // named by remote/discovery.rs

  return (
    <>
      {readOnly && !isLocalBrowser() && <ThisConnection />}
      <section data-search="drive|another device|machine|announce on the network|lan|reachable on this network|this machine|announcing as">
        <h3 className="mb-1 text-sm font-medium">Remote access</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Use this app from another device. Everything still runs here.</p>

        <ToggleRow
          label="Let other devices connect"
          description={
            !canGoLan
              ? "No network address right now, so nothing can reach it."
              : readOnly
                ? "Change this on the computer itself."
                : "Devices on your network can then ask to pair with your computer."
          }
          checked={lanOn}
          onChange={(v) => {
            if (readOnly || (!canGoLan && v)) return;
            setError(null);
            void apply({ apiLan: v }).then(refresh);
          }}
        />

        {/* Said plainly rather than implied. Someone switching this on has
            changed who can knock on the door, and that deserves a sentence. */}
        {lanOn && (
          <div className="mt-2 flex items-start gap-2 rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 px-2.5 py-2 text-xs">
            <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-accent)]" />
            <span>
              Other devices can reach MultiZone. Anything that can reach{" "}
              <span className="font-mono">{status?.baseUrl ?? "your computer"}</span> and is
              paired can read your chats and run your tools. Pair only devices you own, and
              sign out ones you no longer carry.
              {at?.private && !overTailscale(at) && " What they send over your network is not encrypted; over Tailscale HTTPS, below, it is."}
            </span>
          </div>
        )}

        {lanOn && at && !at.private && (
          <div role="alert" className="mt-2 flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
            <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
            <span>
              <span className="font-mono">{at.address}</span> can be reached from the internet, by anyone, and nothing sent to it
              is encrypted. Choose another network or turn this off; Tailscale HTTPS, below, is the safe way from outside.
            </span>
          </div>
        )}

        {lanOn && status && !status.bound && (
          <div className="mt-2 flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
            <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
            <span>
              Switched on, but not listening
              {status.bindError ? (
                <>
                  : <span className="font-mono">{status.bindError}</span>
                </>
              ) : (
                "."
              )}
            </span>
          </div>
        )}

        {lanOn && !readOnly && status && status.interfaces.length > 1 && (
          <div className="mt-3">
            <label className="mb-1 block text-xs text-[var(--color-text-muted)]">
              Which network
            </label>
            <select
              disabled={readOnly}
              value={appSettings.apiBindAddress || ""}
              onChange={(e) => {
                setError(null);
                void apply({ apiBindAddress: e.target.value }).then(refresh);
              }}
              className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2.5 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]"
            >
              <option value="">Pick automatically</option>
              {status.interfaces
                .filter((i) => !i.loopback)
                .map((i) => (
                  <option key={i.address} value={i.address}>
                    {i.name} — {i.address}
                    {i.private ? "" : " (public — reachable from the internet)"}
                  </option>
                ))}
            </select>
            {!appSettings.apiBindAddress && at && overTailscale(at) && status.interfaces.some((i) => i.private && !i.loopback && !overTailscale(i) && !i.address.startsWith("169.254.")) && (
              <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
                Automatic is using Tailscale, so a device without Tailscale can't connect. For one, pick your home network here; devices
                paired over Tailscale then have to pair again.
              </p>
            )}
          </div>
        )}

        {lanOn && (
          <div className="mt-3">
            <ToggleRow
              label="Show your computer to nearby devices"
              description={readOnly ? "Change this on the computer itself." : "They find it without typing its address."}
              checked={appSettings.apiDiscovery}
              onChange={(v) => {
                if (readOnly) return;
                setError(null);
                void apply({ apiDiscovery: v }).then(refresh);
              }}
            />
            {appSettings.apiDiscovery && status?.discoveryError && (
              <p className="mt-1 text-2xs text-[var(--color-text-muted)]">
                Not showing nearby ({status.discoveryError}). Devices can still connect using the
                address below — some networks block this.
              </p>
            )}
            {appSettings.apiDiscovery && status?.discovering && (
              <p className="mt-1 flex items-center gap-1.5 text-2xs text-[var(--color-text-muted)]">
                <Radio size={11} className="text-[var(--color-accent)]" /> Showing as{" "}
                <span className="font-mono">_multizone._tcp</span>
              </p>
            )}
          </div>
        )}

        {status?.baseUrl && status.bound && (
          <p className="mt-3 text-xs text-[var(--color-text-muted)]">
            Reachable at <span className="font-mono">{status.baseUrl}</span>
          </p>
        )}
      </section>

      <TailnetWeb status={status} readOnly={readOnly} apply={apply} onChanged={refresh} />

      {error && (
        <div className="flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
          <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
          <ErrorNote error={error} className="min-w-0" />
        </div>
      )}

      <PairingSection
        pairing={pairing}
        canPair={Boolean(status?.bound && (status?.lan || status?.tailnetUrl))}
        busy={busy}
        onChanged={refresh}
        onError={setError}
      />

      <DeviceList devices={devices} onChanged={refresh} onError={setError} />
    </>
  );
}

// ─── The web app over Tailscale ──────────────────────────────────────────────

/**
 * Web app phase 1 (docs/designs/web-app.md): `tailscale serve` gives the API a
 * real https `…ts.net` address on the user's tailnet, never the internet. Also
 * PATCH /api/settings/app_settings {apiTailnetHttps}; GET /api/remote says
 * where (tailnetUrl) or why not (tailnetError).
 */
function TailnetWeb({
  status,
  readOnly,
  apply,
  onChanged,
}: {
  status: RemoteStatus | null;
  readOnly: boolean;
  apply: RemoteAccessProps["apply"];
  onChanged: () => Promise<void>;
}) {
  const on = useApp((s) => s.appSettings.apiTailnetHttps);
  const apiEnabled = useApp((s) => s.appSettings.apiEnabled);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [busy, setBusy] = useState(false);
  const url = on ? status?.tailnetUrl : null;
  const why = on ? status?.tailnetError : null;

  /** Tailscale is asked once each time this is switched on, so trying again is off and on. */
  async function toggle(v: boolean, again = false) {
    if (readOnly || busy) return;
    setBusy(true);
    try {
      if (again) await setAppSettings({ apiTailnetHttps: false });
      await setAppSettings({ apiTailnetHttps: v });
      // It serves the API, so it switches the API on, as remote access does.
      if (v && !apiEnabled) await apply({ apiEnabled: true });
    } finally {
      await onChanged();
      setBusy(false);
    }
  }

  return (
    <section data-search="microphone|copy buttons|install as an app|https">
      <h3 className="mb-1 text-sm font-medium">
        Web app over Tailscale <HelpLink topic="web-app" openHelp={(t) => useApp.getState().openHelp(t)} />
      </h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Open MultiZone on any Tailscale device at a secure https address (microphone and install work).
      </p>
      <ToggleRow
        label="Tailscale HTTPS"
        description={
          readOnly
            ? "Change this on the computer itself."
            : "Only your Tailscale devices can reach it, never the public internet. Each browser must pair; unused for 30 days, it signs out."
        }
        checked={on}
        onChange={(v) => void toggle(v)}
      />
      {busy && (
        <p className="mt-2 flex items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
          <Loader2 size={12} className="animate-spin" /> Asking Tailscale…
        </p>
      )}
      {!busy && url && (
        <div className="mt-2 text-xs text-[var(--color-text-muted)]">
          <p className="mb-1">Open on a Tailscale device, then pair below:</p>
          <CopyableAddress value={url} />
        </div>
      )}
      {!busy && why && (
        <div className="mt-2 flex items-start gap-2 rounded border border-[var(--color-danger)]/50 bg-[var(--color-danger)]/5 px-2.5 py-2 text-xs">
          <AlertTriangle size={13} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
          <ErrorNote error={why} className="min-w-0 flex-1" />
          {!readOnly && (
            <button
              onClick={() => void toggle(true, true)}
              className="flex shrink-0 items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)]"
            >
              <RefreshCw size={12} /> Try again
            </button>
          )}
        </div>
      )}
    </section>
  );
}

// ─── Pairing ─────────────────────────────────────────────────────────────────

/**
 * The code, its QR, and who has tried.
 *
 * The countdown is not decoration. A code that has quietly expired while the
 * user walks to the phone is the most likely way this fails, and a number
 * ticking down is the difference between "try again" and "this is broken".
 */
function PairingSection({
  pairing,
  canPair,
  busy,
  onChanged,
  onError,
}: {
  pairing: PairingView | null;
  canPair: boolean;
  busy: boolean;
  onChanged: () => Promise<void>;
  onError: (e: string | null) => void;
}) {
  const offer = pairing?.offer ?? null;
  const [remaining, setRemaining] = useState(0);

  useEffect(() => {
    if (!offer) return;
    const tick = () => setRemaining(Math.max(0, Math.round((offer.expiresAt - Date.now()) / 1000)));
    tick();
    let ticks = 0;
    const id = setInterval(() => {
      tick();
      ticks += 1;
      // The desktop is the authority on whether the window is still open, so
      // when the countdown reaches zero the panel asks rather than assuming.
      if (offer.expiresAt - Date.now() <= 0) {
        void onChanged();
        return;
      }
      // While armed, re-read every couple of seconds as a backstop. The event
      // above is what normally brings the code in; this is what covers an event
      // that was missed, and it only runs during the minutes somebody is stood
      // here waiting.
      if (!offer.code && ticks % 2 === 0) void onChanged();
    }, 1000);
    return () => clearInterval(id);
  }, [offer, onChanged]);

  async function arm() {
    onError(null);
    try {
      await api.armPairing();
      await onChanged();
    } catch (e: any) {
      onError(e?.message || String(e));
    }
  }

  async function showCode() {
    onError(null);
    try {
      await api.openPairing();
      await onChanged();
    } catch (e: any) {
      onError(e?.message || String(e));
    }
  }

  async function close() {
    try {
      await api.closePairing();
      await onChanged();
    } catch (e: any) {
      onError(e?.message || String(e));
    }
  }

  return (
    <section data-search="one-time code|phone">
      <h3 className="mb-1 text-sm font-medium">Pair a device</h3>
      <p className="mb-3 last:mb-0 text-xs text-[var(--color-text-muted)]">{canPair ? "Tap below, then pick your computer on the device." : "Turn on remote access first."}</p>

      {canPair && !offer && (
        <button
          onClick={arm}
          disabled={busy}
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-2 text-sm hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
        >
          <Smartphone size={14} /> Pair a device
        </button>
      )}

      {/* Armed: nothing to show yet, and saying so beats showing a placeholder
          six digits somebody might try to type. */}
      {canPair && offer && !offer.code && (
        <div className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 p-4">
          <div className="flex items-center gap-2 text-sm">
            <Loader2 size={15} className="animate-spin text-[var(--color-accent)]" />
            Waiting for a device…
          </div>
          <p className="mt-2 text-xs text-[var(--color-text-muted)]">
            On your phone, choose your computer. A code appears here.
            {remaining > 0 && (
              <> Waiting for another {Math.floor(remaining / 60)}:{String(remaining % 60).padStart(2, "0")}.</>
            )}
          </p>
          <div className="mt-3 flex flex-wrap gap-2">
            <button
              onClick={close}
              className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)]"
            >
              <X size={12} /> Stop waiting
            </button>
            {/* The escape hatch for a device that cannot ask — a browser
                somebody is driving by hand, or an older build. */}
            <button
              onClick={showCode}
              className="rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"
            >
              Show a code now instead
            </button>
          </div>
          {pairing?.link && <div className="mt-4"><PairingQr link={pairing.link} /></div>}
        </div>
      )}

      {canPair && offer?.code && (
        <div className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/5 p-4">
          {/* Who is asking, when anyone is. The whole reason the phone requests
              rather than the desktop volunteering: an anonymous code is a
              decision made with no information. */}
          {offer.requester && (
            <div className="mb-3 text-sm">
              <span className="font-medium">{offer.requester.name}</span>
              <span className="text-[var(--color-text-muted)]">
                {" "}
                at {offer.requester.address} wants to connect
              </span>
            </div>
          )}
          <div className="flex flex-wrap items-start gap-5">
            <div>
              <div className="font-mono text-3xl tracking-[0.4em] text-[var(--color-accent)]">
                {offer.code}
              </div>
              <div className="mt-2 text-xs text-[var(--color-text-muted)]">
                {remaining > 0 ? (
                  <>
                    Expires in {Math.floor(remaining / 60)}:
                    {String(remaining % 60).padStart(2, "0")} · {offer.attemptsRemaining} attempt
                    {offer.attemptsRemaining === 1 ? "" : "s"} left
                  </>
                ) : (
                  <>Expired — start again.</>
                )}
              </div>
              <div className="mt-3 flex gap-2">
                <button
                  onClick={arm}
                  className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)]"
                >
                  <RefreshCw size={12} /> Start again
                </button>
                <button
                  onClick={close}
                  className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)]"
                >
                  <X size={12} /> Done
                </button>
              </div>
            </div>
            {pairing?.link && <PairingQr link={pairing.link} />}
          </div>
        </div>
      )}

      {pairing && pairing.attempts.length > 0 && (
        <div className="mt-3">
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Recent attempts</div>
          <div className="flex flex-col gap-1">
            {pairing.attempts.slice(0, 5).map((a) => (
              <div
                key={a.id}
                className="flex items-baseline justify-between gap-3 text-2xs text-[var(--color-text-muted)]"
              >
                <span className="truncate">
                  <span className="font-mono">{a.address}</span>
                  {a.deviceName ? ` · ${a.deviceName}` : ""}
                  {a.ok ? " · paired" : a.reason ? ` · ${a.reason}` : " · refused"}
                </span>
                <span className="shrink-0">{new Date(a.createdAt).toLocaleTimeString()}</span>
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}

/**
 * The pairing link as a QR.
 *
 * Rendered to a canvas rather than shelling out to an image service, for the
 * reason the whole product exists: a pairing code is a credential and does not
 * leave this machine.
 */
function PairingQr({ link }: { link: string }) {
  const ref = useRef<HTMLCanvasElement | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    // Loaded here, not at startup: only pairing draws a code.
    import("qrcode")
      .then((QRCode) => QRCode.toCanvas(canvas, link, { width: 148, margin: 1 }))
      .catch(() => setFailed(true));
  }, [link]);

  if (failed) return null;
  return (
    <div className="flex flex-col items-center gap-1">
      <canvas ref={ref} className="rounded bg-white p-1" />
      <span className="text-2xs text-[var(--color-text-muted)]">Scan to pair</span>
    </div>
  );
}

// ─── The registry ────────────────────────────────────────────────────────────

function DeviceList({
  devices,
  onChanged,
  onError,
}: {
  devices: PairedDevice[];
  onChanged: () => Promise<void>;
  onError: (e: string | null) => void;
}) {
  const [pendingId, setPendingId] = useState<string | null>(null);

  const [ask, setAsk] = useState<{ id: string; name: string; revoked: boolean } | null>(null);
  async function act(id: string, fn: () => Promise<unknown>) {
    setPendingId(id);
    onError(null);
    try {
      await fn();
      await onChanged();
    } catch (e: any) {
      onError(e?.message || String(e));
    } finally {
      setPendingId(null);
    }
  }

  return (
    <section data-search="revoke">
      {ask && (
        <ConfirmDelete
          name={ask.name}
          action={ask.revoked ? "Remove" : "Sign out"}
          detail={ask.revoked ? "It is already signed out; this takes it off the list." : "It is signed out at once and has to be paired again to come back."}
          onConfirm={() => {
            const a = ask;
            setAsk(null);
            void act(a.id, () => (a.revoked ? api.forgetPairedDevice(a.id) : api.revokePairedDevice(a.id)));
          }}
          onCancel={() => setAsk(null)}
        />
      )}
      <h3 className="mb-1 text-sm font-medium">Paired devices</h3>
      <p className="mb-3 last:mb-0 text-xs text-[var(--color-text-muted)]">{devices.length ? "Signing one out leaves the others alone." : "No devices paired yet."}</p>

      {devices.length > 0 && (
        <div className="flex flex-col gap-1.5">
          {devices.map((d) => {
            const revoked = d.revokedAt !== null;
            return (
              <div
                key={d.id}
                className={`flex items-center justify-between gap-3 rounded border border-[var(--color-border)] px-3 py-2 ${
                  revoked ? "opacity-55" : ""
                }`}
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 text-sm">
                    <Smartphone size={13} className="shrink-0 text-[var(--color-text-muted)]" />
                    <span className="truncate">{d.name}</span>
                    {revoked && (
                      <span className="shrink-0 rounded bg-[var(--color-border)] px-1.5 py-0.5 text-2xs">
                        signed out
                      </span>
                    )}
                  </div>
                  <div className="mt-0.5 text-2xs text-[var(--color-text-muted)]">
                    {d.platform}
                    {d.lastSeenAt
                      ? ` · last seen ${new Date(d.lastSeenAt).toLocaleString()}`
                      : " · never used"}
                    {d.lastSeenIp ? ` · ${d.lastSeenIp}` : ""}
                  </div>
                </div>
                <button
                  onClick={() => setAsk({ id: d.id, name: d.name, revoked })}
                  disabled={pendingId === d.id}
                  className="flex shrink-0 items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50"
                >
                  {pendingId === d.id ? <Loader2 size={12} className="animate-spin" /> : <Trash2 size={12} />}
                  {revoked ? "Remove" : "Sign out"}
                </button>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}

/** The address a device should be given, with a copy button. Exported because
 *  the API tab shows it next to the loopback example rather than duplicating
 *  the formatting. */
export function CopyableAddress({ value }: { value: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(value);
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        } catch (e) {
          // A copy that silently failed leaves the old clipboard to be pasted.
          reportError("Couldn't copy to the clipboard")(e);
        }
      }}
      className="flex items-center gap-1.5 font-mono text-xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"
    >
      {value} {copied ? <Check size={11} /> : <Copy size={11} />}
    </button>
  );
}

/** Re-exported so the API tab keeps one import for this whole area. */
export { Toggle };

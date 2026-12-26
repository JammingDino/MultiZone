import { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { AlertTriangle, CheckCircle2, Download, Loader2, Sparkles } from "lucide-react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { Markdown } from "@/components/Renderers/Markdown";
import { installsOnRestart, useUpdater } from "@/lib/useUpdater";
import { useApp } from "@/store/app";
import { PRIMARY_ACTION } from "@/lib/chrome";

/**
 * Version the user pressed "Skip this version" on. Machine-local UI state — it
 * says nothing about the install and shouldn't travel in a settings export —
 * so it lives in localStorage next to the sidebar's open state rather than in
 * the persisted app settings.
 */
const SKIPPED_KEY = "mz.updateSkippedVersion";

function readSkipped(): string | null {
  try {
    return localStorage.getItem(SKIPPED_KEY);
  } catch {
    return null;
  }
}

function writeSkipped(version: string) {
  try {
    localStorage.setItem(SKIPPED_KEY, version);
  } catch {
    /* private mode / storage disabled — the prompt just returns next launch */
  }
}

/**
 * Launch-time update prompt.
 *
 * The check runs once, shortly after the window settles — unless Settings → Data
 * has switched it off, which is the only way to stop the app making a network
 * request nobody asked for. It stays silent
 * unless it finds something: a machine that is offline, or behind a proxy that
 * blocks GitHub, gets no dialog and no error — the user never asked for one
 * (see `useUpdater`'s `silent` flag). When an update *is* found, this is the
 * one interruption the app makes, so it carries the release notes rather than a
 * bare version number, and offers a way to say "not this one" that sticks.
 *
 * Settings → Data keeps its own control for checking on demand, and shows a
 * download started here.
 */
export function UpdatePrompt() {
  const u = useUpdater();
  const [currentVersion, setCurrentVersion] = useState("");
  const [dismissed, setDismissed] = useState(false);
  const checked = useRef(false);
  // Wait for the stored settings before deciding: they load asynchronously, and
  // reading the default too early would make an install that opted out check
  // anyway on every launch — which is the exact thing the setting exists to stop.
  const settingsLoaded = useApp((s) => s.appSettingsLoaded);
  const checkOnLaunch = useApp((s) => s.appSettings.updateCheckOnLaunch);

  useEffect(() => {
    if (!settingsLoaded || checked.current) return;
    checked.current = true;
    getVersion().then(setCurrentVersion).catch(() => setCurrentVersion(""));
    if (!checkOnLaunch) return;
    // Let the first frames land before reaching for the network: the boot
    // splash is still covering the window at mount, and an update found half a
    // second earlier changes nothing for anybody.
    const t = window.setTimeout(() => void u.checkForUpdate(true), 2500);
    return () => window.clearTimeout(t);
    // Runs once, when settings are known — this is the launch check, not a
    // subscription. Toggling the setting later takes effect at the next launch.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settingsLoaded]);

  // Nothing found, or the user has already waved this exact version away.
  const offered = u.version;
  if (dismissed) return null;
  if (u.stage === "idle" || u.stage === "checking" || u.stage === "none") return null;
  if (u.stage === "available" && offered && readSkipped() === offered) return null;
  // A failure here was never asked for, so it is not worth a modal. The only
  // errors that reach this point are ones from a download the user did start.
  if (u.stage === "error" && !u.error) return null;

  const downloading = u.stage === "downloading";
  // Pulling the modal out from under a running download would leave the install
  // finishing with nothing on screen to say so.
  const close = downloading ? () => {} : () => setDismissed(true);

  return (
    <Modal
      onClose={close}
      size="dialog"
      className="w-[35rem]"
      header={
        <>
          <Sparkles size={16} className="shrink-0 text-[var(--color-accent)]" />
          <ModalTitle>
            {u.stage === "ready" ? (installsOnRestart() ? "Update ready" : "Update installed") : u.stage === "error" ? "Update problem" : "Update available"}
          </ModalTitle>
        </>
      }
    >
      <div className="flex min-h-0 flex-col gap-4 overflow-y-auto px-5 py-4">
        {(() => {
          const t = u.stage === "ready"
            ? { icon: <CheckCircle2 size={20} />, tile: "bg-emerald-500/15 text-emerald-500", head: `MultiZone ${u.version} is ${installsOnRestart() ? "ready to install" : "installed"}`, sub: "Restart to finish. Words in a chat's box or in a file are kept." }
            : u.stage === "error"
              ? { icon: <AlertTriangle size={20} />, tile: "bg-amber-500/15 text-amber-500", head: "The update didn't finish", sub: null }
              : { icon: <Download size={20} />, tile: "bg-[var(--color-accent)]/15 text-[var(--color-accent)]", head: downloading ? `Downloading MultiZone ${u.version}` : `MultiZone ${u.version} is available`, sub: currentVersion ? `You have ${currentVersion}` : null };
          return (
            <>
              <div className="flex items-center gap-3">
                <span className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${t.tile}`}>{t.icon}</span>
                <div className="min-w-0">
                  <div className="text-[0.9375rem] font-semibold leading-snug">{t.head}</div>
                  {t.sub && <div className="mt-0.5 text-[0.8125rem] leading-snug text-[var(--color-text-muted)]">{t.sub}</div>}
                </div>
              </div>
              {u.stage === "ready" && (
                <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-3 text-[0.8125rem] leading-relaxed">
                  <div className="font-medium">Finish these first: a restart loses them</div>
                  <ul className="mt-1 list-disc pl-4 text-[var(--color-text-muted)] marker:text-[var(--color-border-strong)]">
                    <li>A message you are editing, or words in a locked chat</li>
                    <li>Files attached to an unsent message</li>
                    <li>A board's recording that isn't saved yet</li>
                    <li>Turns still running: they stop</li>
                  </ul>
                </div>
              )}
              {u.error && (
                <div className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3.5 py-3 text-[0.8125rem] leading-relaxed">{u.error}</div>
              )}
            </>
          );
        })()}

        {u.notes && u.stage !== "error" && (
          <div className="min-h-0 max-h-[46vh] overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-3">
            <div className="mb-2 text-2xs font-semibold text-[var(--color-text-muted)]">
              What's new
            </div>
            <Markdown source={u.notes} fontSize="0.8125rem" plainTables />
          </div>
        )}

        {downloading && (
          <div className="rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-3 text-[0.8125rem] text-[var(--color-text-muted)]">
            <div className="flex items-center justify-between gap-3">
              <span className="flex items-center gap-2 font-medium"><Loader2 size={16} className="animate-spin text-[var(--color-accent)]" />Downloading{u.progress == null && "…"}</span>
              {u.progress != null && <span className="text-xl font-semibold leading-none tabular-nums text-[var(--color-text)]">{u.progress}%</span>}
            </div>
            <div
              role="progressbar"
              aria-label={`Downloading ${u.version}`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={u.progress ?? undefined}
              className="mt-3 h-2.5 w-full overflow-hidden rounded-full bg-[var(--color-border)]"
            >
              {u.progress != null ? (
                <div
                  className="h-full rounded-full bg-[var(--color-accent)] transition-[width] duration-200"
                  style={{ width: `${u.progress}%` }}
                />
              ) : (
                // No content-length from the server — there is no percentage to
                // show, so the bar says "moving" rather than inventing one.
                <div className="mz-indeterminate h-full w-1/3 rounded-full bg-[var(--color-accent)]" />
              )}
            </div>
          </div>
        )}
      </div>

      <div className="flex shrink-0 items-center justify-end gap-2 border-t narrow:flex-col-reverse narrow:items-stretch border-[var(--color-border)] px-5 py-3">
        {u.stage === "available" && (
          <>
            <button
              onClick={() => {
                if (offered) writeSkipped(offered);
                setDismissed(true);
              }}
              className="rounded-lg px-3 py-1.5 text-[0.78125rem] coarse:min-h-11 text-[var(--color-text-muted)] transition hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            >
              Skip this version
            </button>
            <button
              autoFocus // it opens by itself: a key pressed just then must not skip the version
              onClick={() => setDismissed(true)}
              className="rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-[0.78125rem] coarse:min-h-11 font-medium transition hover:bg-[var(--color-panel-hover)]"
            >
              Later
            </button>
            <button
              onClick={() => void u.downloadAndInstall()}
              className={`flex items-center gap-1.5 rounded-lg px-3.5 py-1.5 text-[0.78125rem] coarse:min-h-11 font-semibold ${PRIMARY_ACTION}`}
            >
              <Download size={14} /> Download &amp; install
            </button>
          </>
        )}

        {downloading && (
          <span className="text-[0.78125rem] text-[var(--color-text-muted)] narrow:text-center">
            You choose when to restart.
          </span>
        )}

        {u.stage === "ready" && (
          <>
            <button
              onClick={() => setDismissed(true)}
              className="rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-[0.78125rem] coarse:min-h-11 font-medium transition hover:bg-[var(--color-panel-hover)]"
            >
              Restart later
            </button>
            <button
              onClick={() => void u.restart()}
              className={`rounded-lg px-3.5 py-1.5 text-[0.78125rem] coarse:min-h-11 font-semibold ${PRIMARY_ACTION}`}
            >
              Restart now
            </button>
          </>
        )}

        {u.stage === "error" && (
          <button
            onClick={() => setDismissed(true)}
            className="rounded-lg border border-[var(--color-border)] px-3 py-1.5 text-[0.78125rem] coarse:min-h-11 font-medium transition hover:bg-[var(--color-panel-hover)]"
          >
            Close
          </button>
        )}
      </div>
    </Modal>
  );
}

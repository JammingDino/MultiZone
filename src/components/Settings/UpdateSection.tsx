import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { Download, RefreshCw, CheckCircle2, AlertTriangle } from "lucide-react";
import { installsOnRestart, useInstall, useUpdater } from "@/lib/useUpdater";
import { Markdown } from "@/components/Renderers/Markdown";
import { ToggleRow } from "@/components/common/Toggle";
import { useApp } from "@/store/app";
import { WhatsNewDialog } from "@/components/WhatsNew";
import { hasReleaseNotes } from "@/lib/whatsNewNotes";

/**
 * Update control for Settings → Data.
 *
 * Checks once on mount (silently — see `useUpdater`), so opening the section is
 * enough to learn an update exists without pressing anything — unless automatic
 * checks are off, in which case opening a settings panel is not consent to make
 * a network request either, and only the button does.
 */
export function UpdateSection() {
  const here = useUpdater(), install = useInstall();
  const u = { ...here, ...install }; // a download goes on while Settings is closed, or was started where the update was announced
  const [currentVersion, setCurrentVersion] = useState("");
  const [notesOpen, setNotesOpen] = useState(false);
  const whatsNew = useApp((s) => s.appSettings.whatsNew);
  const settingsLoaded = useApp((s) => s.appSettingsLoaded);
  const checkOnLaunch = useApp((s) => s.appSettings.updateCheckOnLaunch);
  const setAppSettings = useApp((s) => s.setAppSettings);

  useEffect(() => {
    if (!settingsLoaded) return;
    if (checkOnLaunch) void u.checkForUpdate(true);
    // Read from the running binary rather than package.json, so a dev build and
    // a shipped one can't disagree about what is installed.
    getVersion().then(setCurrentVersion).catch(() => setCurrentVersion(""));
    // Runs once settings are known: a re-check on every render would hammer GitHub.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settingsLoaded]);

  const busy = u.stage === "checking" || u.stage === "downloading";

  return (
    <section>
      <h3 className="mb-3 text-sm font-medium">
        Updates
        {currentVersion && (
          <span className="ml-2 text-xs font-normal text-[var(--color-text-muted)]">
            {currentVersion}
          </span>
        )}
      </h3>

      <div className="flex flex-col gap-3 rounded border border-[var(--color-border)] px-3 py-3">
        {u.stage === "available" && (
          <div className="flex items-start gap-2 text-xs">
            <Download size={14} className="mt-0.5 shrink-0 text-[var(--color-accent)]" />
            <div className="min-w-0">
              <div className="font-medium text-[var(--color-text)]">
                Version {u.version} is available
              </div>
              {/* Release bodies are written in Markdown on GitHub, so they are
                  rendered as Markdown here — headings and lists, not a wall of
                  literal `##` and `-`. */}
              {u.notes && (
                <div className="mt-1.5 max-h-40 overflow-auto rounded border border-[var(--color-border)] px-2.5 py-2">
                  <Markdown source={u.notes} fontSize="0.75rem" plainTables />
                </div>
              )}
            </div>
          </div>
        )}

        {u.stage === "downloading" && (
          <div className="text-xs text-[var(--color-text-muted)]">
            Downloading {u.version}
            {u.progress != null ? ` — ${u.progress}%` : "…"}
            {u.progress != null && (
              <div className="mt-1.5 h-1 w-full overflow-hidden rounded bg-[var(--color-border)]">
                <div
                  className="h-full bg-[var(--color-accent)] transition-[width] duration-200"
                  style={{ width: `${u.progress}%` }}
                />
              </div>
            )}
          </div>
        )}

        {u.stage === "ready" && (
          <div className="flex items-start gap-2 text-xs">
            <CheckCircle2 size={14} className="mt-0.5 shrink-0 text-emerald-500" />
            <span className="text-[var(--color-text)]">
              Version {u.version} is {installsOnRestart() ? "ready to install" : "installed"}. Restart to finish. Words in a chat&rsquo;s box or in a file are kept. A message you are editing, words in a locked chat, files attached to an unsent message and a board&rsquo;s recording that isn&rsquo;t saved yet are not, and answers still being written stop.
              {u.error && <span className="block text-amber-500">Couldn't restart: {u.error}</span>}
            </span>
          </div>
        )}

        {u.stage === "none" && (
          <div className="text-xs text-[var(--color-text-muted)]">
            You are on the latest version.
          </div>
        )}

        {u.stage === "error" && (
          <div className="flex items-start gap-2 text-xs">
            <AlertTriangle size={14} className="mt-0.5 shrink-0 text-amber-500" />
            <span className="text-[var(--color-text-muted)]">
              {u.version ? <>Couldn't install version {u.version}: {u.error}</> : <>Couldn't check for updates: {u.error}</>}
            </span>
          </div>
        )}

        <div className="flex items-center gap-2">
          {u.stage === "ready" ? (
            <button
              onClick={() => void u.restart()}
              className="rounded border border-[var(--color-accent)] px-3 py-1 text-xs font-medium text-[var(--color-accent)] transition-colors hover:bg-[var(--color-accent)]/10"
            >
              Restart now
            </button>
          ) : u.stage === "available" ? (
            <button
              onClick={() => void u.downloadAndInstall()}
              disabled={busy}
              className="rounded border border-[var(--color-accent)] px-3 py-1 text-xs font-medium text-[var(--color-accent)] transition-colors hover:bg-[var(--color-accent)]/10 disabled:opacity-50"
            >
              Download &amp; install
            </button>
          ) : null}

          <button
            onClick={() => void u.checkForUpdate(false)}
            disabled={busy || u.stage === "ready"}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-1 text-xs transition-colors hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
          >
            <RefreshCw size={12} className={u.stage === "checking" ? "animate-spin" : ""} />
            {u.stage === "checking" ? "Checking…" : "Check for updates"}
          </button>
        </div>

        <ToggleRow
          label="Check for updates on start"
          description="Checks GitHub shortly after launch. Sends nothing about you."
          checked={checkOnLaunch}
          onChange={(updateCheckOnLaunch) => void setAppSettings({ updateCheckOnLaunch })}
        />
        <ToggleRow
          label="Show what's new"
          description="Shows the release notes after an update."
          checked={whatsNew}
          onChange={(v) => void setAppSettings({ whatsNew: v })}
        />
        {currentVersion && hasReleaseNotes(currentVersion) && (
          <button onClick={() => setNotesOpen(true)} className="self-start text-xs text-[var(--color-accent)] hover:underline">
            What's new in {currentVersion}
          </button>
        )}
        {notesOpen && <WhatsNewDialog version={currentVersion} onClose={() => setNotesOpen(false)} />}
      </div>
    </section>
  );
}

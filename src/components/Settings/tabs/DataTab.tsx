import { useEffect, useState } from "react";
import { onComputer } from "@/lib/remote/transport";
import { X, Trash2, Database, AlertTriangle, Loader2, Folder, FolderOpen, FileUp, FileDown } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { UpdateSection } from "@/components/Settings/UpdateSection";
import { GraphicsSection } from "@/components/Settings/GraphicsSection";
import { SpeedSection } from "@/components/Settings/SpeedSection";
import { ToggleRow } from "@/components/common/Toggle";
import { More } from "@/components/common/ClampText";
import { PrivacyStatementLink } from "@/components/common/PrivacyStatement";
import { saveTextFile } from "@/lib/saveFile";
import { DEFAULT_EXPORT_SELECTION, type ExportSelection, buildSettingsBundle, bundleCounts, describeCounts, serializeSettingsBundle } from "@/lib/settingsBundle";
import { ImportChatsSection } from "../ImportChatsSection";
import { PacksSection } from "../PacksSection";
import { pickBundleFile } from "@/lib/importSettings";
import type { CheckpointUsage, DbStats, LifetimeUsage, OldResults, Provider } from "@/lib/types";
import { formatBytes, formatCount, formatTokens } from "@/lib/format";
import { errorText } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { dayKey } from "@/lib/usagePace";
import { oneAtATime } from "@/lib/oneAtATime";
import { CheckLine, NumberField, PickList } from "../controls";
import { IS_MAC } from "@/lib/shortcuts";
import { IDLE_CHOICES, idleMinutes, useChatLocks } from "@/lib/chatLock";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { isRemote } from "@/lib/remote/transport";

export function DataTab() {
  const [stats, setStats] = useState<DbStats | null>(null);
  const [loadingStats, setLoadingStats] = useState(false);
  const [tokens, setTokens] = useState<LifetimeUsage | null>(null);
  const [resetStage, setResetStage] = useState<"idle" | "confirm" | "resetting">("idle");

  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const refreshChats = useApp((s) => s.refreshChats);
  const setActiveChat = useApp((s) => s.setActiveChat);
  const closeSettings = useApp((s) => s.closeSettings);
  const setSettingsTab = useApp((s) => s.setSettingsTab);

  const mirrorOn = appSettings.markdownMirrorEnabled;
  const mirrorDir = appSettings.markdownMirrorDir?.trim() ?? "";
  const [mirrorBusy, setMirrorBusy] = useState(false);
  const [mirrorMsg, setMirrorMsg] = useState<string | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  // After the mirror moves: the old folder and how many of the app's copies it still holds.
  const [oldMirror, setOldMirror] = useState<{ dir: string; count: number } | null>(null);
  const [importMsg, setImportMsg] = useState<string | null>(null);
  const [vacuumBusy, setVacuumBusy] = useState(false);
  const [vacuumMsg, setVacuumMsg] = useState<string | null>(null);

  useEffect(() => {
    setLoadingStats(true);
    api.getDbStats().then(setStats).catch(reportError("Couldn't check the space used")).finally(() => setLoadingStats(false));
    api.lifetimeTokenUsage().then(setTokens).catch(reportError("Couldn't read token usage"));
  }, []);

  /** Run a full re-mirror, surfacing a short status line. */
  async function runFullMirror() {
    setMirrorBusy(true);
    setMirrorMsg(null);
    try {
      const n = await api.mirrorAllChats();
      setMirrorMsg(`Wrote ${n} chat${n === 1 ? "" : "s"}.`);
    } catch (e) {
      console.error(e);
      setMirrorMsg(`Couldn't write the files. ${errorText(e)}`);
    } finally {
      setMirrorBusy(false);
    }
  }

  async function toggleMirror(on: boolean) {
    await setAppSettings({ markdownMirrorEnabled: on });
    if (on && mirrorDir) await runFullMirror();
  }

  /** Point the mirror somewhere else (or nowhere), then offer to clear the old folder. */
  async function moveMirror(next: string) {
    const previous = mirrorDir;
    await setAppSettings({ markdownMirrorDir: next });
    if (next && mirrorOn) await runFullMirror();
    if (!previous || previous === next) return;
    const count = await api.oldMirrorCopies(previous).catch(() => 0);
    setOldMirror(count > 0 ? { dir: previous, count } : null);
  }

  async function pickMirrorDir() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected !== "string") return;
    await moveMirror(selected);
  }

  async function importMarkdown() {
    const selected = await open({
      multiple: false,
      filters: [{ name: "Markdown", extensions: ["md", "markdown"] }],
    });
    if (typeof selected !== "string") return;
    setImportBusy(true);
    setImportMsg(null);
    setMirrorMsg(null); // they share a line
    try {
      const chat = await api.importChatFromMarkdown(selected);
      await refreshChats();
      setImportMsg(`Imported “${chat.title}”.`);
      await setActiveChat(chat.id);
      closeSettings();
    } catch (e) {
      console.error(e);
      setImportMsg(`Import failed. ${errorText(e)}`);
    } finally {
      setImportBusy(false);
    }
  }

  async function compactDb() {
    setVacuumBusy(true);
    setVacuumMsg(null);
    try {
      const r = await api.vacuumDatabase();
      const freed = r.bytesBefore - r.bytesAfter;
      setVacuumMsg(
        `${formatBytes(r.bytesBefore)} → ${formatBytes(r.bytesAfter)}` +
          (freed > 0 ? `, ${formatBytes(freed)} freed.` : ". Nothing to free."),
      );
    } catch (e) {
      setVacuumMsg(`Not compacted. ${errorText(e)}`);
    } finally {
      setVacuumBusy(false);
    }
  }

  async function doReset() {
    setResetStage("resetting");
    try {
      await api.resetDatabase();
    } catch (e) {
      reportError("Couldn't delete everything")(e);
      setResetStage("idle");
    }
  }

  return (
    <div className="flex flex-col gap-6">
      {/* Privacy first, because this tab is where someone comes to find out
          what the app is holding, and the two disclosures below are the ones a
          settings panel is otherwise free to leave unsaid. */}
      <section data-search="telemetry|analytics|cloud sync|keychain|encrypted|plain text">
        <h3 className="mb-3 text-sm font-medium">Privacy</h3>
        <div className="flex flex-col gap-2.5 rounded border border-[var(--color-border)] px-3 py-3 text-xs text-[var(--color-text-muted)]">
          <div>
            <p>No account, telemetry or cloud sync.</p>
            <More className="mt-0.5">Apart from the update check, data leaves when you message a cloud model, search the web or connect a service; the privacy statement lists every case.</More>
          </div>
          <div>
            <p><span className="text-[var(--color-text)]">Provider API keys are stored in plain text</span>, readable by anyone who can open your user folder.</p>
            <More className="mt-0.5">They are in the database below, not encrypted and not in your system's keychain.</More>
          </div>
          <PrivacyStatementLink className="self-start" />
        </div>
      </section>

      <ChatLocksSection />

      <UpdateSection />

      <SpeedSection />

      <GraphicsSection />

      {/* Stats */}
      <section data-search="vacuum|sqlite|compact">
        <h3 className="mb-3 text-sm font-medium">Database</h3>
        {loadingStats ? (
          <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
            <Loader2 size={13} className="animate-spin" /> Loading…
          </div>
        ) : stats ? (
          <div className="grid grid-cols-3 gap-2">
            {([
              ["Chats", stats.chats],
              ["Messages", stats.messages],
              ["Zones", stats.zones],
              ["Projects", stats.projects],
              ["Tags", stats.tags],
            ] as const).map(([label, count]) => (
              <div key={label} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-center">
                <div className="text-2xl font-semibold tabular-nums text-[var(--color-text)]">{count}</div>
                <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{label}</div>
              </div>
            ))}
          </div>
        ) : null}
        <p className="mt-3 text-xs text-[var(--color-text-muted)]">
          Gives deleted chats' space back to the disk. Runs only while no chat is working.
        </p>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button
            data-vacuum
            onClick={compactDb}
            disabled={vacuumBusy}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {vacuumBusy ? <Loader2 size={13} className="animate-spin" /> : <Database size={13} />}
            Compact the database
          </button>
          {vacuumMsg && <span data-vacuum-msg className="text-xs text-[var(--color-text-muted)]">{vacuumMsg}</span>}
        </div>
      </section>

      {/* Lifetime token spend (0.9.14). The chat header's meter answers "what is
          this conversation carrying"; this answers "what has all of it cost",
          which is what the provider's bill is actually a total of. */}
      {tokens && tokens.spent.requests > 0 && (
        <section data-search="input served from cache">
          <div className="mb-3 flex items-baseline justify-between">
            <h3 className="text-sm font-medium">Token usage, all time</h3>
            <button onClick={() => setSettingsTab("usage")} className="text-xs text-[var(--color-accent)] hover:underline">
              See usage
            </button>
          </div>
          <div className="grid grid-cols-3 gap-2">
            {([
              ["Input", formatTokens(tokens.spent.inputTokens)],
              ["Output", formatTokens(tokens.spent.outputTokens)],
              ["Total", formatTokens(tokens.spent.totalTokens)],
            ] as const).map(([label, value]) => (
              <div key={label} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-center">
                <div className="text-2xl font-semibold tabular-nums text-[var(--color-text)]">{value}</div>
                <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{label}</div>
              </div>
            ))}
          </div>
          <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-[var(--color-text-muted)]">
            <span>
              {formatCount(tokens.spent.requests)} request{tokens.spent.requests === 1 ? "" : "s"}
            </span>
            <span>
              across {formatCount(tokens.chats)} chat{tokens.chats === 1 ? "" : "s"}
              {tokens.deletedChats > 0 && ", including deleted chats"}
            </span>
            {tokens.spent.cachedInputTokens > 0 && (
              // Cached input bills at a fraction of the rate, so the raw total
              // overstates the cost — often by most of it on agentic turns.
              <span>{formatTokens(tokens.spent.cachedInputTokens)} of input already known to the provider (cached)</span>
            )}
            <span title="Counted since 0.23.2">
              {tokens.cacheWriteTokens === null ? "—" : formatTokens(tokens.cacheWriteTokens)} written to cache
            </span>
          </div>
        </section>
      )}

      {/* Markdown two-way sync (0.7.2) */}
      <section data-search="plaintext markdown storage|store chats as markdown|mirror|mirroring|output folder|choose an output folder|stop mirroring|mirror all chats now">
        <h3 className="mb-1 text-sm font-medium">Chats as files</h3>
        <p className="text-xs text-[var(--color-text-muted)]">Every chat as an editable <span className="font-mono">.md</span> file.</p>
        <More className="mb-3 mt-1">Change the title or a message there while MultiZone is open and the chat follows. Any other change is kept beside the file as "your edit".</More>

        <ToggleRow
          label="Keep each chat as a Markdown file"
          description={mirrorDir ? "Files are written again as each chat changes." : "Choose a folder below to start."}
          checked={mirrorOn}
          onChange={toggleMirror}
        />

        <div className="mt-2 flex items-center gap-2">
          {onComputer() && (
<button
            onClick={pickMirrorDir}
            className="flex shrink-0 items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          >
            <FolderOpen size={13} /> Choose folder…
          </button>
)}
          {mirrorDir ? (
            <div className="flex min-w-0 flex-1 items-center gap-1.5 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5">
              <Folder size={12} className="shrink-0 text-[var(--color-text-muted)]" />
              <span className="truncate font-mono text-xs" title={mirrorDir}>{mirrorDir}</span>
              <button
                type="button" aria-label="Stop writing to this folder" title="Stop writing to this folder"
                onClick={() => void moveMirror("")}
                className="ml-auto shrink-0 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              >
                <X size={12} />
              </button>
            </div>
          ) : (
            <span className="text-xs text-[var(--color-text-muted)]">No folder chosen</span>
          )}
        </div>

        {oldMirror && (
          <div data-old-mirror className="mt-2 flex flex-wrap items-center gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-2 text-xs">
            <span className="min-w-0 flex-1">
              The old folder <span className="font-mono" title={oldMirror.dir}>{oldMirror.dir}</span> still has{" "}
              {oldMirror.count} file{oldMirror.count === 1 ? "" : "s"} MultiZone wrote there. Delete them? Your own files
              there stay.
            </span>
            <button
              onClick={() =>
                api
                  .deleteOldMirrorCopies(oldMirror.dir)
                  .then((n) => { setMirrorMsg(`Deleted ${n} file${n === 1 ? "" : "s"} from the old folder.`); setOldMirror(null); })
                  .catch(reportError("Couldn't delete the old copies"))
              }
              className="rounded border border-[var(--color-danger)]/50 px-2 py-1 text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)]/10"
            >
              Delete them
            </button>
            <button onClick={() => setOldMirror(null)} className="rounded px-2 py-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
              Keep
            </button>
          </div>
        )}

        <div className="mt-3 flex flex-wrap items-center gap-2">
          <button
            onClick={runFullMirror}
            disabled={!mirrorOn || !mirrorDir || mirrorBusy}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
            title={!mirrorDir ? "Choose a folder first." : "Writes every chat to the folder again."}
          >
            {mirrorBusy ? <Loader2 size={13} className="animate-spin" /> : <FileDown size={13} />}
            Write all chats now
          </button>
          {onComputer() && (
<button
            onClick={importMarkdown}
            disabled={importBusy}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {importBusy ? <Loader2 size={13} className="animate-spin" /> : <FileUp size={13} />}
            Import from markdown…
          </button>
)}
          {(mirrorMsg || importMsg) && (
            <span className="text-xs text-[var(--color-text-muted)]">{mirrorMsg ?? importMsg}</span>
          )}
        </div>
      </section>

      <CheckpointStorageSection />
      {onComputer() && <OldResultsSection />}

      <SettingsTransferSection />
      <PacksSection />
      <ImportChatsSection />

      {/* Reset */}
      <section data-search="attached files|exit">
        <h3 className="mb-1 text-sm font-medium">Reset</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Deletes your chats, settings and attached files. The app exits and starts fresh. Some things stay on this computer.</p>

        {resetStage === "idle" && (
          <button
            onClick={() => setResetStage("confirm")}
            className="flex items-center gap-1.5 rounded border border-[var(--color-danger)] px-2.5 py-1 coarse:min-h-11 text-xs text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)] hover:text-white"
          >
            <Trash2 size={13} />
            Reset to fresh install…
          </button>
        )}

        {resetStage === "confirm" && (
          <div className="rounded border border-[var(--color-danger)] bg-[var(--color-danger)]/5 p-4">
            <div className="mb-3 flex items-start gap-2 text-sm">
              <AlertTriangle size={16} className="mt-0.5 shrink-0 text-[var(--color-danger-ink)]" />
              <div>
                <div className="font-medium text-[var(--color-danger-ink)]">This cannot be undone.</div>
                <div className="mt-0.5 text-[var(--color-text-muted)]">
                  Permanently deletes all chats, boards, zones, projects, tags, memory, settings, providers and their keys, attached files and saved command results, then exits.
                </div>
                <div className="mt-1 text-[var(--color-text-muted)]">
                  These stay: meeting recordings, copies of files made before the agent changed them, the agent browser's cookies and history, downloaded dictation and OCR models, your zone library, unsent drafts and how the app looks, logs, files you exported{IS_MAC && ", and sign-ins and saved secrets in Keychain Access"}.
                </div>
              </div>
            </div>
            <div className="flex gap-2">
              <button
                onClick={() => setResetStage("idle")}
                className="rounded border border-[var(--color-border)] px-3 py-1.5 text-sm hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
              >
                Cancel
              </button>
              <button
                onClick={doReset}
                className="rounded bg-[var(--color-danger)] px-3 py-1.5 text-sm text-white hover:opacity-90"
              >
                Yes, delete and exit
              </button>
            </div>
          </div>
        )}

        {resetStage === "resetting" && (
          <div className="flex items-center gap-2 text-sm text-[var(--color-text-muted)]">
            <Loader2 size={14} className="animate-spin" /> Deleting… the app will exit shortly.
          </div>
        )}
      </section>
    </div>
  );
}

// ─── Checkpoint storage ───────────────────────────────────────────────────────

/**
 * Retention for the checkpoint store (0.10.0).
 *
 * This is the one part of the app that grows without anybody asking it to:
 * every turn that writes a file adds the prior contents of those files, and
 * until now nothing ever took anything away. The ceiling is a size rather than
 * a count of turns because size is the resource the user actually cares about —
 * one turn that rewrote a 20 MB export costs more disk than two hundred that
 * touched a config file.
 *
 * Both limits also apply automatically (at startup, and after any turn that
 * changed files); the button is here because someone who has just lowered the
 * ceiling wants the number to move now.
 */
function CheckpointStorageSection() {
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);

  const [usage, setUsage] = useState<CheckpointUsage | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const refresh = () => api.checkpointUsage().then(setUsage).catch(reportError("Couldn't read checkpoint usage"));
  useEffect(() => { void refresh(); }, []);

  async function runPrune() {
    setBusy(true);
    setMsg(null);
    try {
      const out = await api.pruneCheckpoints();
      setMsg(
        out.removedCheckpoints > 0
          ? `Deleted ${out.removedCheckpoints} checkpoint${out.removedCheckpoints === 1 ? "" : "s"}, freeing ${formatBytes(out.freedBytes)}.`
          : "Nothing to clean up. It is within its limits.",
      );
      await refresh();
    } catch (e) {
      console.error(e);
      setMsg(`Couldn't clean up. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section data-search="file checkpoints|turns kept|limits|apply limits now">
      <h3 className="mb-1 text-sm font-medium">Saved copies of files</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">How files were before each answer changed them, so you can put them back.</p>

      {usage && (
        <div className="mb-3 grid grid-cols-3 gap-2">
          {([
            ["Answers covered", formatCount(usage.checkpoints)],
            ["Files", formatCount(usage.files)],
            ["On disk", formatBytes(usage.bytes)],
          ] as const).map(([label, value]) => (
            <div key={label} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-center">
              <div className="text-2xl font-semibold tabular-nums text-[var(--color-text)]">{value}</div>
              <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{label}</div>
            </div>
          ))}
        </div>
      )}

      <div className="flex flex-wrap items-start gap-6">
        <label className="flex flex-col gap-1">
          <span className="text-xs text-[var(--color-text-muted)]">Size limit (MB, 0 = none)</span>
          <NumberField
            value={appSettings.checkpointMaxMb}
            min={0}
            max={100_000}
            onCommit={(v) => setAppSettings({ checkpointMaxMb: v })}
          />
        </label>
        <label className="flex flex-col gap-1">
          <span className="text-xs text-[var(--color-text-muted)]">Keep for (days, 0 = forever)</span>
          <NumberField
            value={appSettings.checkpointRetentionDays}
            min={0}
            max={3650}
            onCommit={(v) => setAppSettings({ checkpointRetentionDays: v })}
          />
        </label>
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={runPrune}
          disabled={busy}
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          {busy ? <Loader2 size={13} className="animate-spin" /> : <Trash2 size={13} />}
          Clean up now
        </button>
        {msg && <span className="text-xs text-[var(--color-text-muted)]">{msg}</span>}
      </div>
    </section>
  );
}

/** Counted when asked, deleted only on the second button: what a chat still points to stays. */
function OldResultsSection() {
  const [found, setFound] = useState<OldResults | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [one] = useState(oneAtATime);
  const named = (n: number) => `${formatCount(n)} old result${n === 1 ? "" : "s"}`;
  const stay = (n: number) => (n > 0 ? ` ${formatCount(n)} more stay${n === 1 ? "s" : ""}: a chat uses ${n === 1 ? "it" : "them"}, or a locked chat might.` : "");

  const count = () => one(async () => {
    setBusy(true);
    setMsg(null);
    try {
      const old = await api.countOldResults();
      setFound(old.files > 0 ? old : null);
      if (old.files === 0) setMsg(`Nothing to delete.${stay(old.kept)}`);
    } catch (e) {
      setMsg(`Couldn't count them. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  });

  const remove = (old: OldResults) => one(async () => {
    setBusy(true);
    try {
      const gone = await api.deleteOldResults(old.files);
      setMsg(gone === old.files ? `Deleted ${named(gone)}, freeing ${formatBytes(old.bytes)}.` : `Deleted ${gone} of ${named(old.files)}. The others could not be deleted.`);
    } catch (e) {
      setMsg(`Couldn't delete them. ${errorText(e)}`);
    } finally {
      setFound(null);
      setBusy(false);
    }
  });

  return (
    <section data-search="long command results|temporary folder|clean up|disk space">
      <h3 className="mb-1 text-sm font-medium">Old command results</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Older versions left long command results in this computer's temporary folder. New ones are kept with their chat.</p>
      {found ? (
        <div data-old-results className="flex flex-wrap items-center gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-2 text-xs">
          <span className="min-w-0 flex-1 basis-60">Delete {named(found.files)} ({formatBytes(found.bytes)})?{stay(found.kept)}</span>
          <div className="flex gap-2">
            <button
              onClick={() => void remove(found)}
              disabled={busy}
              className="rounded border border-[var(--color-danger)]/50 px-2 py-1 coarse:min-h-10.5 text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)]/10 disabled:opacity-50"
            >
              Delete
            </button>
            <button onClick={() => setFound(null)} disabled={busy} className="rounded px-2 py-1 coarse:min-h-10.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
              Keep
            </button>
          </div>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={() => void count()}
            disabled={busy}
            className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {busy ? <Loader2 size={13} className="animate-spin" /> : <Trash2 size={13} />}
            Count them…
          </button>
        </div>
      )}
      <p role="status" className="mt-2 text-xs text-[var(--color-text-muted)] empty:hidden">{msg}</p>
    </section>
  );
}

// ─── Settings transfer (export / import) ──────────────────────────────────────

/**
 * Move a whole MultiZone setup between installs (0.9.9): providers (with keys,
 * optionally), zones, skills, MCP servers, preferences and theme, as one JSON
 * file. Chats stay out of it — the markdown mirror above is the tool for those.
 *
 * Import is two-step on purpose: the file is parsed and its contents summarised
 * before anything is written, so "this overwrites my providers" is visible while
 * it's still cancellable.
 */
function SettingsTransferSection() {
  const providers = useApp((s) => s.providers);
  const zones = useApp((s) => s.zones);
  const skills = useApp((s) => s.skills);
  const mcpServers = useApp((s) => s.mcpServers);
  const [globalMemories, setGlobalMemories] = useState<number | null>(null);
  const stageImport = useApp((s) => s.stageImport);

  const [sel, setSel] = useState<ExportSelection>(DEFAULT_EXPORT_SELECTION);
  const [customising, setCustomising] = useState(false);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  useEffect(() => { if (customising) api.countMemories("global").then(setGlobalMemories, reportError("Couldn't count the memories")); }, [customising]);

  /** `null` = every row of this kind; an array = exactly those ids. */
  const chosen = (ids: string[] | null, all: { id: string }[]) =>
    ids === null ? all.map((r) => r.id) : ids;

  function toggleRow(key: "providerIds" | "zoneIds" | "skillIds" | "mcpServerIds", all: { id: string }[], id: string) {
    setSel((s) => {
      const current = new Set(chosen(s[key], all));
      if (current.has(id)) current.delete(id); else current.add(id);
      // Collapse back to `null` when everything is selected, so a later-added
      // row is still included in what the user asked for ("all of them").
      return { ...s, [key]: current.size === all.length ? null : [...current] };
    });
  }

  function setAll(key: "providerIds" | "zoneIds" | "skillIds" | "mcpServerIds", all: { id: string }[], on: boolean) {
    setSel((s) => ({ ...s, [key]: on ? null : [] }));
    void all;
  }

  async function doExport() {
    setBusy(true);
    setMsg(null);
    try {
      const bundle = await buildSettingsBundle(sel);
      const stamp = dayKey(Date.now());
      const saved = await saveTextFile(
        `multizone-settings-${stamp}.json`,
        serializeSettingsBundle(bundle),
        [{ name: "MultiZone settings", extensions: ["json"] }],
      );
      if (saved) setMsg(`Exported ${describeCounts(bundleCounts(bundle))}.`);
    } catch (e) {
      reportError("Couldn't export your settings")(e);
    } finally {
      setBusy(false);
    }
  }

  async function pickImport() {
    setBusy(true);
    setMsg(null);
    try {
      const picked = await pickBundleFile();
      if (picked) stageImport(picked);
    } catch (e) {
      console.error(e);
      setMsg(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  // Warn before writing a file whose zones point at providers left out of it —
  // they'd land provider-less on the other side.
  const exportedProviderIds = new Set(chosen(sel.providerIds, providers));
  const orphanZones = (sel.zoneIds === null ? zones : zones.filter((z) => sel.zoneIds!.includes(z.id)))
    .filter((z) => z.providerId && !exportedProviderIds.has(z.providerId));

  const nothingSelected =
    chosen(sel.providerIds, providers).length === 0 &&
    chosen(sel.zoneIds, zones).length === 0 &&
    chosen(sel.skillIds, skills).length === 0 &&
    chosen(sel.mcpServerIds, mcpServers).length === 0 &&
    !sel.preferences && !sel.theme && !sel.memories;

  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Settings backup & transfer</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Providers, zones, skills, MCP servers, memories and preferences in one file. No chats.</p>

      <ToggleRow
        label="Include keys and tokens"
        description={
          sel.includeSecrets
            ? "The file holds your keys and MCP tokens in plain text. Keep it safe."
            : "Provider keys and MCP values are left out. A MultiZone older than 0.23.8 that opens this file can write “[removed]” over a key it already has, so update that one first."
        }
        checked={sel.includeSecrets}
        onChange={(v) => setSel((s) => ({ ...s, includeSecrets: v }))}
      />

      <button
        onClick={() => setCustomising((v) => !v)}
        className="mt-3 flex items-center gap-1 text-xs text-[var(--color-accent)] hover:underline"
      >
        <Disclosure open={customising} />
        Choose what to include
      </button>

      {customising && (
        <div className="mt-2 flex flex-col gap-3 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3">
          <div className="flex flex-col gap-1.5">
            <CheckLine
              label="Preferences"
              hint="send key, tool approval, layout and voice (not API or window settings)"
              checked={sel.preferences}
              onChange={(v) => setSel((s) => ({ ...s, preferences: v }))}
            />
            <CheckLine
              label="Appearance"
              hint="theme, colours, fonts"
              checked={sel.theme}
              onChange={(v) => setSel((s) => ({ ...s, theme: v }))}
            />
            <CheckLine
              label={globalMemories === null ? "Global memories" : `Global memories (${globalMemories})`}
              hint="what the model has remembered about you"
              checked={sel.memories}
              onChange={(v) => setSel((s) => ({ ...s, memories: v }))}
            />
          </div>

          <PickList
            title="Providers" rows={providers} selected={sel.providerIds}
            onToggle={(id) => toggleRow("providerIds", providers, id)}
            onAll={(on) => setAll("providerIds", providers, on)}
          />
          <PickList
            title="Zones" rows={zones} selected={sel.zoneIds}
            onToggle={(id) => toggleRow("zoneIds", zones, id)}
            onAll={(on) => setAll("zoneIds", zones, on)}
          />
          <PickList
            title="Skills" rows={skills} selected={sel.skillIds}
            onToggle={(id) => toggleRow("skillIds", skills, id)}
            onAll={(on) => setAll("skillIds", skills, on)}
          />
          <PickList
            title="MCP servers" rows={mcpServers} selected={sel.mcpServerIds}
            onToggle={(id) => toggleRow("mcpServerIds", mcpServers, id)}
            onAll={(on) => setAll("mcpServerIds", mcpServers, on)}
          />
        </div>
      )}

      {orphanZones.length > 0 && (
        <div className="mt-2 flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2 text-xs">
          <AlertTriangle size={13} className="mt-px shrink-0 text-amber-500" />
          <span>
            {orphanZones.length} selected zone{orphanZones.length === 1 ? "" : "s"} use a provider
            you haven't included ({orphanZones.slice(0, 3).map((z) => z.name).join(", ")}
            {orphanZones.length > 3 ? "…" : ""}). They import without a provider unless the other install has a matching one.
          </span>
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={doExport}
          disabled={busy || nothingSelected}
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          {busy ? <Loader2 size={13} className="animate-spin" /> : <FileDown size={13} />}
          Export settings…
        </button>
        {onComputer() && (
<button
          onClick={pickImport}
          disabled={busy}
          className="flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50"
        >
          {busy ? <Loader2 size={13} className="animate-spin" /> : <FileUp size={13} />}
          Import settings…
        </button>
)}
        {msg && <span className="text-xs text-[var(--color-text-muted)]">{msg}</span>}
      </div>
    </section>
  );
}

/**
 * The app password for locked chats (0.20). Set, changed and removed here and
 * only here — never over the API, so no agent can set one. Rust refuses a
 * removal while chats still use it, since they would then have no password.
 */
function ChatLocksSection() {
  const appPasswordSet = useChatLocks((s) => s.appPasswordSet);
  const idle = useApp((s) => idleMinutes(s.appSettings.chatLockIdleMinutes));
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [confirm, setConfirm] = useState("");
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const field = "w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]";

  async function save(remove: boolean) {
    setNote(null);
    try {
      await api.setAppLockPassword(appPasswordSet ? current : null, remove ? null : next);
      useChatLocks.setState({ appPasswordSet: !remove });
      setNote({ ok: true, text: remove ? "App password removed." : appPasswordSet ? "App password changed." : "App password set." });
      setCurrent(""); setNext(""); setConfirm("");
    } catch (e) {
      setNote({ ok: false, text: errorText(e) });
    }
  }

  const [one] = useState(oneAtATime); // a second press asked for the password the first one had just set
  const canSave = next.length > 0 && next === confirm && (!appPasswordSet || current.length > 0);
  return (
    <section data-search="password|encrypted|idle|tray">
      <h3 className="mb-1 text-sm font-medium">Chat locks</h3>
      <p className="text-xs text-[var(--color-text-muted)]">
        Lock a chat from its menu. A forgotten password loses the chat.
      </p>
      <More className="mb-3 mt-1">The app password opens every chat locked since you set it, even one with its own password. A locked chat is encrypted on disk. Agents can lock a chat, never unlock one or set a password.</More>
      <label className="mb-3 flex items-center justify-between gap-3 text-sm">
        <span>
          Lock again after
          <span className="mt-0.5 block text-2xs text-[var(--color-text-muted)]">
            Counted while nobody types or clicks on that screen, or the window is in the tray.
          </span>
        </span>
        <select
          value={idle}
          onChange={(e) => void setAppSettings({ chatLockIdleMinutes: Number(e.target.value) })}
          aria-label="Lock again after"
          className="shrink-0 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
        >
          {IDLE_CHOICES.includes(idle as (typeof IDLE_CHOICES)[number]) ? null : <option value={idle}>{idle} minutes</option>}
          {IDLE_CHOICES.map((m) => (
            <option key={m} value={m}>{m === 0 ? "Never" : `${m} minutes`}</option>
          ))}
        </select>
      </label>
      {isRemote() ? (
        // set_app_lock_password is window-only: say so here, not after the user has typed one.
        <p className="text-xs text-[var(--color-text-muted)]">
          {appPasswordSet ? "An app password is set. Change it" : "No app password yet. Set one"} in the app window on your computer, never over the network.
        </p>
      ) : (
      <div className="flex max-w-sm flex-col gap-2">
        {appPasswordSet && (
          <input type="password" value={current} onChange={(e) => setCurrent(e.target.value)} placeholder="Current app password" aria-label="Current app password" className={field} />
        )}
        <input type="password" value={next} onChange={(e) => setNext(e.target.value)} placeholder={appPasswordSet ? "New app password" : "App password"} aria-label="New app password" className={field} />
        <input type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)} placeholder="Type it again" aria-label="Confirm app password" className={field} />
        {confirm !== "" && next !== confirm && <div role="status" className="text-xs text-[var(--color-danger-ink)]">Passwords don't match.</div>}
        <div className="flex gap-2">
          <button disabled={!canSave} onClick={() => one(() => save(false))} className={`rounded px-3 py-1 text-xs ${PRIMARY_ACTION}`}>
            {appPasswordSet ? "Change app password" : "Set app password"}
          </button>
          {appPasswordSet && (
            <button disabled={!current} onClick={() => one(() => save(true))} className="rounded border border-[var(--color-border)] px-3 py-1 text-xs hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50">
              Remove
            </button>
          )}
        </div>
        {note && <div className={`text-xs ${note.ok ? "text-[var(--color-text-muted)]" : "text-[var(--color-danger-ink)]"}`}>{note.text}</div>}
      </div>
      )}
    </section>
  );
}

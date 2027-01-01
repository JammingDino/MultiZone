import { useEffect, useState } from "react";
import { isolated, titled } from "@/lib/scripts";
import { filesAndFolders, under } from "@/lib/filesAndFolders";
import { KeptScope, useKept } from "@/lib/kept";
import { changedTurns } from "@/lib/changedTurns";
import {
  FilePlus2,
  FilePen,
  FileX2,
  Undo2,
  TriangleAlert,
  Loader2,
  ExternalLink,
} from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import type { ChangedFile, Checkpoint, CheckpointFile, FileDiff, RestoreReport, TurnChangeSet } from "@/lib/types";
import { useApp } from "@/store/app";
import { openPath, turnChangeDiff } from "@/lib/tauri";
import { DiffView } from "@/components/common/DiffView";
import { CHROME_QUIET } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { phoneStandalone } from "@/lib/remote/phone";
import { reportError } from "@/lib/reportError";

/**
 * What a turn did to the filesystem, and the way back (0.10.1).
 *
 * Rendered under any turn that changed files. The approval prompt asks before a
 * change and can only ever be answered on what the model said it would do; this
 * is the same decision offered after the fact, on what it actually did.
 *
 * A path changed since the assistant wrote it (by the user, or by a command) is marked, and
 * reverting it is refused until they say so explicitly — an undo that silently
 * discards the user's own work would be worse than no undo at all.
 *
 * Since 0.22.1 the list is the turn's diff (`turn_changes.rs`): files a command
 * created count too, not only the file tools' writes. It is a collapsed
 * dropdown; with `changedFilesShow: "tool"` a change credited to a tool call is
 * listed under that tool instead (`ToolChangedFiles`), and this keeps the rest.
 */

const CHANGE_ICON = {
  created: FilePlus2,
  changed: FilePen,
  deleted: FileX2,
} as const;

const CHANGE_LABEL = {
  created: "created",
  changed: "edited",
  deleted: "deleted",
} as const;

/** Everything after the last separator — the part the user recognises. */
function basename(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** What an undo left as it was, and why. The files it put back say so on their own rows. */
function notUndone(report: RestoreReport): string | null {
  const left = report.files.filter((f) => !["restored", "deleted", "unchanged"].includes(f.outcome));
  return left.map((f) => `${basename(f.path)}: ${f.detail ?? f.outcome}`).join("\n") || null;
}

/** A row: the diff's view of a file, with the checkpoint's when it has one. */
interface Row {
  file: ChangedFile;
  checkpoint?: CheckpointFile;
}

const key = (path: string) => path.replace(/\\/g, "/").toLowerCase();

function counts(files: ChangedFile[]) {
  const added = files.reduce((n, f) => n + (f.added ?? 0), 0);
  const removed = files.reduce((n, f) => n + (f.removed ?? 0), 0);
  return { added, removed, any: files.some((f) => f.added !== undefined) };
}

function plural(rows: Row[]) {
  return `${filesAndFolders(rows.map((r) => r.file))} changed`;
}

/** An answer carried on after Stop or a close was written in more than one turn, and each has its own changes to undo: a card each, in order. */
export function TurnChanges({ chatId, messageIds }: { chatId: string; messageIds: string[] }) {
  const checkpoints = useApp((s) => s.checkpointsByChat[chatId]);
  const changeSets = useApp((s) => s.turnChangesByChat[chatId]);
  return changedTurns(messageIds, checkpoints, changeSets).map((t) => (
    <KeptScope key={t.turnId} id={t.turnId}>
      <TurnCard chatId={chatId} checkpoint={t.checkpoint} changeSet={t.changeSet} />
    </KeptScope>
  ));
}

function TurnCard({ chatId, checkpoint, changeSet }: { chatId: string; checkpoint?: Checkpoint; changeSet?: TurnChangeSet }) {
  const underTools = useApp((s) => s.appSettings.changedFilesShow === "tool");
  const revert = useApp((s) => s.revertCheckpoint);

  const [open, setOpen] = useKept("changes", false);
  const [busy, setBusy] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  // Paths the user has been told diverged and has chosen to overwrite anyway.
  const [forced, setForced] = useState<Set<string>>(new Set());

  // The diff is the list; a checkpointed path the diff didn't see (outside the
  // chat's folders) is still listed, because it can still be reverted.
  const byKey = new Map((checkpoint?.files ?? []).map((f) => [key(f.path), f]));
  const rows: Row[] = (changeSet?.files ?? []).map((file) => {
    const cp = byKey.get(key(file.path));
    byKey.delete(key(file.path));
    return { file, checkpoint: cp };
  });
  // A folder made on the way to a listed file is named as the file is: from the working folder.
  const listed = changeSet?.files.find((f) => f.displayPath && f.path.endsWith(`/${f.displayPath}`));
  const root = listed ? listed.path.slice(0, -listed.displayPath.length) : "";
  for (const cp of byKey.values()) {
    rows.push({ file: { path: cp.path, displayPath: under(root, cp.displayPath), change: cp.change }, checkpoint: cp });
  }
  const shown = underTools ? rows.filter((r) => !r.file.toolCallId) : rows;

  if (rows.length === 0) return null;
  if (shown.length === 0 && !checkpoint) return null;

  async function run(label: string, paths?: string[], force?: boolean) {
    if (!checkpoint) return;
    setBusy(label);
    setResult(null);
    try {
      const report = await revert(chatId, checkpoint.id, paths, force);
      setResult(notUndone(report));
      // "Undo anyway…" is on the file's own row, so a file that was left opens the list.
      if (!paths && report.files.some((f) => f.outcome === "conflict")) setOpen(true);
      // A path that came back as a conflict is re-offered with the warning; one
      // that succeeded should not stay armed for a forced retry.
      setForced(new Set());
    } catch (e) {
      setResult(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  const diverged = (checkpoint?.files ?? []).filter((f) => f.diverged);
  const restorable = (checkpoint?.files ?? []).filter((f) => !f.unstorable);
  // A folder that was left, as something else is in it, doesn't keep an undone answer from saying so.
  const files = restorable.filter((f) => !f.displayPath.endsWith("/"));
  const allUndone = restorable.length > 0 && (files.length ? files : restorable).every((f) => f.undone);
  const total = counts(shown.map((r) => r.file));

  return (
    <div
      className="mt-2 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] text-xs"
      data-testid="turn-changes"
    >
      <div className="@container flex flex-wrap items-center gap-x-2 px-3 py-1.5">
        <button
          onClick={() => setOpen((v) => !v)}
          disabled={shown.length === 0}
          aria-expanded={open}
          className="flex min-w-0 items-center gap-1.5 text-left coarse:min-h-11 text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:hover:text-[var(--color-text-muted)]"
        >
          {shown.length > 0 && <Disclosure open={open} size={12} />}
          <span>
            {shown.length > 0 ? plural(shown) : `${plural(rows)}, shown under their tools`}
            {changeSet?.truncated ? " (and more; big folder, partly checked)" : ""}
          </span>
          {total.any && (
            <span className="whitespace-nowrap tabular-nums">
              <span className="text-emerald-500">+{total.added}</span>{" "}
              <span className="text-red-500">−{total.removed}</span>
            </span>
          )}
        </button>
        {allUndone ? <span className="ml-auto px-1.5 py-0.5 text-[var(--color-text-muted)]">Undone</span> : checkpoint && (
          <button
            onClick={() => run("all", undefined, diverged.length === 0 ? undefined : false)}
            disabled={busy !== null || restorable.length === 0}
            className={`ml-auto flex shrink-0 items-center gap-1 whitespace-nowrap rounded px-1.5 py-0.5 ${CHROME_QUIET} disabled:opacity-50`}
            title="Put back every file this answer changed"
          >
            {busy === "all" ? <Loader2 size={12} className="animate-spin" /> : <Undo2 size={12} />}
            <span>Undo<span className="@max-[22rem]:hidden"> these changes</span></span>
          </button>
        )}
      </div>

      {open && shown.length > 0 && (
        <ul className="divide-y divide-[var(--color-border)] border-t border-[var(--color-border)]">
          {shown.map((row) => (
            <FileRow
              key={row.file.path}
              chatId={chatId}
              turnId={row.checkpoint?.undone ? undefined : changeSet?.turnId /* undone: no changes left to show */}
              row={row}
              busy={busy}
              forced={forced.has(row.file.path)}
              onArm={() => setForced((s) => new Set(s).add(row.file.path))}
              onRevert={(force) => run(row.checkpoint!.path, [row.checkpoint!.path], force)}
            />
          ))}
        </ul>
      )}

      {result && (
        <div role="status" className="whitespace-pre-wrap border-t border-[var(--color-border)] px-3 py-1.5 text-[var(--color-text-muted)]">
          {result}
        </div>
      )}
    </div>
  );
}

/**
 * The files a tool call changed, inside that tool's card — the "under the tool"
 * appearance (`changedFilesShow: "tool"`). Nothing in the default appearance.
 */
export function ToolChangedFiles({ chatId, toolCallId }: { chatId: string; toolCallId: string }) {
  const found = useApp((s) =>
    s.appSettings.changedFilesShow === "tool" ? findByCall(s.turnChangesByChat[chatId], toolCallId) : null,
  );
  if (!found) return null;
  return (
    <ul
      className="divide-y divide-[var(--color-border)] border-t border-[var(--color-border)] text-xs"
      data-testid="tool-changed-files"
    >
      {found.files.map((file) => (
        <FileRow key={file.path} chatId={chatId} turnId={found.turnId} row={{ file }} busy={null} />
      ))}
    </ul>
  );
}

/** How many files a tool call changed, for its card's header. */
export function useToolChangeCount(chatId: string, toolCallId: string): number {
  return useApp((s) =>
    s.appSettings.changedFilesShow === "tool"
      ? (findByCall(s.turnChangesByChat[chatId], toolCallId)?.files.length ?? 0)
      : 0,
  );
}

// Memoised per store snapshot, so a selector returns the same object until the
// list is re-read — a fresh one each call would re-render every tool card.
const byCallCache = new WeakMap<TurnChangeSet[], Map<string, { turnId: string; files: ChangedFile[] }>>();

function findByCall(sets: TurnChangeSet[] | undefined, toolCallId: string) {
  if (!sets) return null;
  let index = byCallCache.get(sets);
  if (!index) {
    index = new Map();
    for (const set of sets) {
      for (const file of set.files) {
        if (!file.toolCallId) continue;
        const entry = index.get(file.toolCallId) ?? { turnId: set.turnId, files: [] };
        entry.files.push(file);
        index.set(file.toolCallId, entry);
      }
    }
    byCallCache.set(sets, index);
  }
  return index.get(toolCallId) ?? null;
}

function FileRow({
  chatId,
  turnId,
  row,
  busy,
  forced = false,
  onArm,
  onRevert,
}: {
  chatId: string;
  turnId?: string;
  row: Row;
  busy: string | null;
  forced?: boolean;
  onArm?: () => void;
  onRevert?: (force: boolean) => void;
}) {
  const { file, checkpoint } = row;
  const Icon = CHANGE_ICON[file.change];
  const [diff, setDiff] = useState<FileDiff | null>(null);
  const [showDiff, setShowDiff] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);
  const [why, setWhy] = useState(false); // a finger has no hover: a press shows the reason

  // Read at each opening, and again when the file's row changes: a diff kept from before showed the file as it was then.
  useEffect(() => {
    if (!showDiff || !turnId) return;
    let stale = false;
    turnChangeDiff(chatId, turnId, file.path).then(
      (d) => { if (!stale) { setDiff(d); setDiffError(null); } },
      (e) => { if (!stale) { setDiff(null); setDiffError(errorText(e)); } },
    );
    return () => { stale = true; };
  }, [showDiff, chatId, turnId, file.path, file.change, file.added, file.removed, checkpoint?.diverged]);

  return (
    <li className="@container">
      <div className="flex items-center gap-2 px-3 py-1.5">
        <Icon size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <button
          onClick={() => setShowDiff((v) => !v)}
          disabled={!turnId}
          aria-expanded={turnId ? showDiff : undefined}
          className="group flex min-w-0 items-center gap-2 text-left coarse:min-h-11"
          title={turnId ? `${file.path} : show what changed` : file.path}
        >
          {turnId && <Disclosure open={showDiff} size={12} className="-mr-1 text-[var(--color-text-muted)]" />}
          <span className="truncate font-mono group-hover:underline group-disabled:no-underline @max-[26rem]:hidden">{titled(isolated(file.displayPath || basename(file.path), true))}</span>
          <span className="hidden truncate font-mono @max-[26rem]:inline">{titled(isolated(basename(file.path), true))}</span>
          {/* The counts and the icon say it too: on a phone the name needs the room. */}
          <span className={`shrink-0 text-[var(--color-text-muted)] ${file.added !== undefined ? "narrow:sr-only @max-[26rem]:sr-only" : ""}`}>{CHANGE_LABEL[file.change]}</span>
          {file.added !== undefined && (
            <span className="shrink-0 tabular-nums">
              <span className="text-emerald-500">+{file.added}</span>{" "}
              <span className="text-red-500">−{file.removed ?? 0}</span>
            </span>
          )}
        </button>

        {checkpoint?.diverged && (
          <span
            className="flex shrink-0 items-center gap-1 text-amber-500"
            title={checkpoint.leftUnknown
              ? "The answer was cut off before MultiZone noted how it left this file. If you changed it since, undoing would lose that change."
              : "Changed since the assistant wrote it, by you or by a command it ran. Undoing would lose that change."}
          >
            <TriangleAlert size={12} />
            <span className="narrow:sr-only @max-[26rem]:sr-only">{checkpoint.leftUnknown ? "may have changed since" : "changed since"}</span>
          </span>
        )}

        <div className="ml-auto flex shrink-0 items-center gap-1">
          {file.change !== "deleted" && !phoneStandalone() && (
            <button
              onClick={() => openPath(file.path).catch(reportError("Couldn't open it"))}
              className={`rounded p-0.5 ${CHROME_QUIET}`}
              title="Open the file"
              aria-label={`Open ${basename(file.path)}`}
            >
              <ExternalLink size={12} />
            </button>
          )}
          {checkpoint && onRevert && onArm && (
            checkpoint.unstorable ? (
              <button type="button" onClick={() => setWhy((v) => !v)} aria-expanded={why} title={checkpoint.unstorable}
                className="rounded px-1.5 py-0.5 text-[var(--color-text-muted)] underline decoration-dotted underline-offset-2 hover:text-[var(--color-text)] coarse:min-h-11">
                can't be undone
              </button>
            ) : checkpoint.undone ? (
              <span className="px-1.5 py-0.5 text-[var(--color-text-muted)]">Undone</span>
            ) : checkpoint.diverged && !forced ? (
              <button
                onClick={onArm}
                className="rounded border border-transparent px-1.5 py-0.5 coarse:min-h-11 text-amber-500 transition hover:border-amber-500"
              >
                Undo anyway…
              </button>
            ) : (
              <button
                // The second press of a double click on "Undo anyway…" lands here, unread.
                onClick={(e) => (!forced || e.detail < 2) && onRevert(forced)}
                disabled={busy !== null}
                className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET} disabled:opacity-50`}
              >
                {busy === checkpoint.path ? (
                  <Loader2 size={12} className="animate-spin" />
                ) : (
                  <Undo2 size={12} />
                )}
                {forced ? "Yes, undo" : "Undo"}
              </button>
            )
          )}
        </div>
      </div>
      {why && checkpoint?.unstorable && <p className="px-3 pb-2 text-[var(--color-text-muted)]">{checkpoint.unstorable}</p>}
      {showDiff && turnId && (
        <div className="px-3 pb-2">
          {diff ? (
            // The file was edited after this turn: the diff runs to how it is now, so its counts can differ from the row's.
            <DiffView diff={diff} asRow label={checkpoint?.diverged ? "showing the file as it is now, with later changes" : undefined} />
          ) : diffError ? (
            <p className="text-[var(--color-danger-ink)]">{diffError}</p>
          ) : (
            <Loader2 size={12} className="animate-spin text-[var(--color-text-muted)]" />
          )}
        </div>
      )}
    </li>
  );
}

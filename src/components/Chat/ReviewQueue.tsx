import { useCallback, useEffect, useState } from "react";
import { ClipboardCheck, Check, X, Loader2, TriangleAlert } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import type { ApplyOutcome, StagedEdit } from "@/lib/types";
import { DiffView } from "@/components/common/DiffView";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { usePoll } from "@/lib/usePoll";
import { reportError } from "@/lib/reportError";

/**
 * The review queue (0.10.2).
 *
 * With review mode on, a zone's file writes stage instead of landing, and this
 * is where the user reads the batch and decides. Nothing here is a preference
 * the app records and ignores: applying writes the file (checkpointed, so it is
 * still revertible), discarding throws the proposal away, and unticking hunks
 * applies only what was ticked.
 *
 * Renders nothing when the queue is empty, which is every chat in the default
 * configuration — the panel exists only when there is something to review.
 */
/** The chat's staged edits, kept current: the queue's own state, and what decides whether it gets a section. */
export function useStagedEdits(chatId: string) {
  const [edits, setEdits] = useState<StagedEdit[]>([]);
  const refresh = useCallback(async () => {
    try {
      const edits = await api.listStagedEdits(chatId);
      setEdits(edits);
      window.dispatchEvent(new CustomEvent("mz-staged", { detail: { chat: chatId, edits } })); // its card on a board says the same (chatCards.ts)
    } catch (e) {
      reportError("Couldn't load the held edits")(e);
    }
  }, [chatId]);

  useEffect(() => {
    void refresh();
  }, [chatId, refresh]);

  // A staged edit arrives mid-turn, so the queue has to notice without the user
  // navigating away and back. Polling rather than a new event: the queue is off
  // for most people, the cost is one indexed query, and it also catches an edit
  // staged by a background sub-agent in another chat of the same session.
  // Only while some turn is running — nothing stages an edit between turns, nor
  // with the queue off — with one last read when the last one ends.
  const anyLive = useApp((s) => Object.keys(s.streamingByChat).length > 0);
  const queueOn = useApp((s) => s.appSettings.reviewQueue);
  useEffect(() => {
    if (!anyLive) void refresh();
  }, [refresh, anyLive]);
  usePoll(refresh, 2000, anyLive && queueOn);
  return { edits, refresh };
}

/** Review is a section of its own only when it needs a review (edits are staged)
 *  or expects one (the review queue is on, so the next write will be). */
export function useReviewSection(chatId: string) {
  const { edits } = useStagedEdits(chatId);
  const expects = useApp((s) => s.appSettings.reviewQueue);
  return { waiting: edits.length, shown: edits.length > 0 || expects };
}

export function ReviewQueue({ chatId, embedded, empty }: { chatId: string; embedded?: boolean; empty?: React.ReactNode }) {
  const { edits, refresh } = useStagedEdits(chatId);
  const [busy, setBusy] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  /** Per-edit hunk selection; absent means "all of it". */
  const [selection, setSelection] = useState<Record<string, Set<number>>>({});

  useEffect(() => {
    setNote(null);
    setSelection({});
  }, [chatId]);

  if (edits.length === 0) return <>{empty ?? null}</>;

  function summarise(outcomes: ApplyOutcome[]): string {
    const counts = new Map<string, number>();
    for (const o of outcomes) counts.set(o.outcome, (counts.get(o.outcome) ?? 0) + 1);
    return [...counts].map(([outcome, n]) => `${n} ${outcome}`).join(", ");
  }

  async function applyOne(edit: StagedEdit, force: boolean) {
    setBusy(edit.id);
    setNote(null);
    try {
      const chosen = selection[edit.id];
      const hunks =
        chosen && chosen.size < edit.diff.hunks.length
          ? [...chosen].sort((a, b) => a - b)
          : undefined;
      const outcome = await api.applyStagedEdit(edit.id, hunks, force);
      setNote(
        // Settled from another window or the phone first: nothing to say, the refresh drops it.
        !outcome
          ? null
          : outcome.outcome === "applied"
          ? `Applied ${outcome.displayPath}.`
          : `${outcome.displayPath}: ${outcome.detail ?? outcome.outcome}`,
      );
      await refresh();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  async function discardOne(edit: StagedEdit) {
    setBusy(edit.id);
    setNote(null);
    try {
      await api.discardStagedEdit(edit.id);
      await refresh();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  async function applyAll() {
    setBusy("__all__");
    setNote(null);
    try {
      setNote(summarise(await api.applyAllStagedEdits(chatId)));
      await refresh();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  async function discardAll() {
    setBusy("__all__");
    setNote(null);
    try {
      await api.discardAllStagedEdits(chatId);
      await refresh();
    } catch (e) {
      setNote(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  function toggleHunk(editId: string, hunkCount: number, index: number) {
    setSelection((s) => {
      const current = s[editId] ?? new Set(Array.from({ length: hunkCount }, (_, i) => i));
      const next = new Set(current);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return { ...s, [editId]: next };
    });
  }

  const diverged = edits.filter((e) => e.diverged).length;

  return (
    <div className={embedded ? "" : "border-t border-[var(--color-border)] bg-[var(--color-bg)] px-4 py-3"}>
      <div className={embedded ? "flex flex-col gap-2" : "mx-auto flex max-w-3xl flex-col gap-2"}>
        <div className="flex flex-wrap items-center gap-2">
          <ClipboardCheck size={14} className="shrink-0 text-[var(--color-accent)]" />
          <span className="whitespace-nowrap text-sm font-medium">
            {edits.length} change{edits.length === 1 ? "" : "s"} waiting for review
          </span>
          {diverged > 0 && (
            <span className="flex items-center gap-1 text-2xs text-amber-500">
              <TriangleAlert size={12} />
              {diverged} changed since the edit was made
            </span>
          )}
          <div className="ml-auto flex gap-1.5 whitespace-nowrap">
            <button
              onClick={applyAll}
              disabled={busy !== null}
              className={`flex items-center gap-1 rounded px-2.5 py-1 text-xs coarse:min-h-11 coarse:px-3.5 ${PRIMARY_ACTION}`}
            >
              {busy === "__all__" ? <Loader2 size={12} className="animate-spin" /> : <Check size={12} />}
              Apply all
            </button>
            <button
              onClick={discardAll}
              disabled={busy !== null}
              className="rounded border border-[var(--color-border)] px-2.5 py-1 text-xs coarse:min-h-11 coarse:px-3.5 hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50"
            >
              Discard all
            </button>
          </div>
        </div>

        <div className="flex max-h-[46vh] flex-col gap-2 overflow-y-auto">
          {edits.map((edit) => {
            const chosen = selection[edit.id];
            const many = edit.diff.hunks.length > 1;
            return (
              <div key={edit.id}>
                <DiffView
                  diff={edit.diff}
                  selected={
                    many
                      ? chosen ?? new Set(edit.diff.hunks.map((h) => h.index))
                      : undefined
                  }
                  onToggleHunk={
                    many ? (i) => toggleHunk(edit.id, edit.diff.hunks.length, i) : undefined
                  }
                  maxHeight="max-h-[15rem]"
                />
                <div className="mt-1 flex items-center gap-2 text-2xs">
                  {edit.diverged && (
                    <span className="flex items-center gap-1 text-amber-500">
                      <TriangleAlert size={12} />
                      the file has changed since this edit was made
                    </span>
                  )}
                  <div className="ml-auto flex gap-1.5">
                    <button
                      onClick={() => applyOne(edit, edit.diverged)}
                      disabled={busy !== null || chosen?.size === 0}
                      title={chosen?.size === 0 ? "Pick at least one change to apply, or discard it" : undefined}
                      className={`flex items-center gap-1 rounded border px-2 py-0.5 coarse:min-h-11 coarse:px-3.5 disabled:opacity-50 ${
                        edit.diverged
                          ? "border-amber-500/50 text-amber-500"
                          : "border-[var(--color-border)] hover:border-[var(--color-accent)]"
                      }`}
                    >
                      {busy === edit.id ? (
                        <Loader2 size={11} className="animate-spin" />
                      ) : (
                        <Check size={11} />
                      )}
                      {edit.diverged ? "Apply anyway" : "Apply"}
                    </button>
                    <button
                      onClick={() => discardOne(edit)}
                      disabled={busy !== null}
                      className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-0.5 coarse:min-h-11 coarse:px-3.5 hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50"
                    >
                      <X size={11} />
                      Discard
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>

        {note && <p className="text-2xs text-[var(--color-text-muted)]">{note}</p>}
      </div>
    </div>
  );
}

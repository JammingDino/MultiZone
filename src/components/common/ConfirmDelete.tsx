import { useCallback, useState, type ReactNode } from "react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import type { Chat, Project } from "@/lib/types";

import { isolated } from "@/lib/scripts";
/**
 * "Delete “Name”?" before a delete that can't be undone (sweep 15): a zone,
 * provider, skill, device or schedule went in one click. The same dialog as a
 * project's, so every delete asks the same way. API deletes don't ask.
 */
export function ConfirmDelete({
  name,
  detail,
  action = "Delete",
  button = action,
  onConfirm,
  onCancel,
}: {
  name: string;
  detail?: string;
  /** The verb, when it isn't a delete: "Revoke". */
  action?: string;
  /** The button's word, when the title's verb reads badly on it. */
  button?: string;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <Modal onClose={onCancel} header={<ModalTitle>{action} “{isolated(name)}”?</ModalTitle>} size="dialog" className="w-[23.75rem]">
      <div className="p-4">
        <p className="mb-4 text-xs text-[var(--color-text-muted)]">{detail ?? "This can't be undone."}</p>
        <div className="flex justify-end gap-2">
          <button
            onClick={onCancel}
            autoFocus
            className="rounded px-3 py-1.5 text-xs coarse:min-h-11 coarse:px-4 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--color-accent)] text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
          >
            {action === "Cancel" ? "Keep going" : "Cancel"}
          </button>
          <button
            onClick={onConfirm}
            className="rounded border border-[var(--color-danger)]/50 px-3 py-1.5 text-xs coarse:min-h-11 coarse:px-4 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--color-accent)] text-[var(--color-danger-ink)] transition hover:bg-[var(--color-danger)]/10"
          >
            {button}
          </button>
        </div>
      </div>
    </Modal>
  );
}

export function DeleteProjectDialog({
  project,
  chats,
  onKeepChats,
  onDeleteChats,
  onCancel,
}: {
  project: Project;
  /** Every chat; the dialog picks the project's. */
  chats: Chat[];
  onKeepChats: () => void;
  onDeleteChats: () => void;
  onCancel: () => void;
}) {
  const all = chats.filter((c) => c.projectId === project.id);
  // Counted as the project's page counts them; agents' chats left without their lead still count as chats to lose.
  const chatCount = all.filter((c) => !c.initiatedByZoneId).length || all.length;
  const chatLabel = `${chatCount} chat${chatCount === 1 ? "" : "s"}`;
  const them = chatCount === 1 ? "it" : "them";
  return (
    // The shared dialog (0.21), for Escape, focus kept inside it and given back.
    <Modal onClose={onCancel} header={<ModalTitle>Delete “{isolated(project.name)}”?</ModalTitle>} size="dialog" className="w-[23.75rem]">
      <div className="p-4">
        <p className="mb-4 text-xs text-[var(--color-text-muted)]">
          {chatCount === 0
            ? "This project has no chats."
            : `This project has ${chatLabel}. Choose what to do with ${them}.`}
          {" Its instructions, sources and settings go; the files in its folder, its boards, goals and automations stay."}
          {" Its memories stay in Settings → Memory, but no chat uses them until you move them there."}
          {` Any study sets in it are deleted ${chatCount > 0 ? "either way" : "with it"}: their cards, notes and your answers.`}
        </p>
        <div className="flex flex-col gap-2">
          {chatCount > 0 && (
            <button
              onClick={onKeepChats}
              className="flex flex-col items-start rounded border border-[var(--color-border)] px-3 py-2 text-left transition hover:border-[var(--color-accent)]"
            >
              <span className="text-sm">Keep {chatLabel}</span>
              <span className="text-xs text-[var(--color-text-muted)]">{project.archivedAt ? `Keep ${them} archived, outside any project` : `Move ${them} to Chats, outside any project`}</span>
            </button>
          )}
          <button
            onClick={onDeleteChats}
            className="flex flex-col items-start rounded border border-[var(--color-danger)]/50 px-3 py-2 text-left text-[var(--color-danger-ink)] transition hover:bg-[var(--color-danger)]/10"
          >
            <span className="text-sm">
              {chatCount > 0 ? `Delete project and ${chatLabel}` : "Delete project"}
            </span>
            {chatCount > 0 && (
              <span className="text-xs opacity-80">Removes the chats and their messages{all.length > chatCount && ", and their agents' chats"}</span>
            )}
          </button>
        </div>
        <div className="mt-3 flex justify-end">
          <button
            onClick={onCancel}
            // With nothing to keep, the first control is Delete: not where Enter should land.
            autoFocus={chatCount === 0}
            className="rounded px-3 py-1.5 text-xs coarse:min-h-11 coarse:px-4 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--color-accent)] text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
          >
            Cancel
          </button>
        </div>
      </div>
    </Modal>
  );
}

/** What deleting a zone does to what used it. */
export const ZONE_GOES = "Chats that used it stay, on no zone. Scheduled runs go on with the default zone, and automations that use it need another. This can't be undone.";

type Ask = { name: string; detail?: string; action?: string; button?: string };

/**
 * `confirm()` in the page instead of the browser's: `await ask({name})` is true
 * once the user confirms. Render `dialog` anywhere in the component.
 */
export function useConfirmDelete(): [(a: Ask) => Promise<boolean>, ReactNode] {
  const [req, setReq] = useState<(Ask & { resolve: (ok: boolean) => void }) | null>(null);
  const ask = useCallback((a: Ask) => new Promise<boolean>((resolve) => setReq({ ...a, resolve })), []);
  const done = (ok: boolean) => { setReq(null); req?.resolve(ok); };
  const dialog = req && <ConfirmDelete name={req.name} detail={req.detail} action={req.action} button={req.button} onConfirm={() => done(true)} onCancel={() => done(false)} />;
  return [ask, dialog];
}

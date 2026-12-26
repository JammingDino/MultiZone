/**
 * Editing a message, in the composer you already know (0.11.3).
 *
 * Clicking Edit used to drop you into a bare `<textarea>` with two buttons under
 * it — a control that appears nowhere else in the app, and which quietly took
 * three things away at the moment you were most likely to want them:
 *
 * - **The attachments vanished.** They were still carried through the resend, as
 *   hidden parts, but nothing on screen said so; a turn with a PDF attached
 *   looked, while being edited, exactly like a turn without one. And there was
 *   no way to remove one, which is half of why anyone edits a question with a
 *   file in it.
 * - **Nothing suggested you could attach more.** You could not, in fact.
 * - **No microphone.** Dictation is a first-class way to put text into this app
 *   everywhere except the one place where you are correcting text — which is
 *   where speaking a replacement sentence is most useful.
 *
 * So the editor is the composer: same rounded shell, same paperclip, same mic,
 * same chips above it, with Save and Cancel where Send would be. Nothing here is
 * a new interaction to learn.
 */

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, Paperclip, X } from "lucide-react";
import { useApp } from "@/store/app";
import type { PendingAttachment } from "@/lib/attachFiles";
import {
  AttachError,
  AttachmentRow,
  useAttachments,
} from "@/components/Chat/Attachments";
import { useDictation, MicButton, DictationMeter } from "@/components/Chat/useDictation";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { reportError } from "@/lib/reportError";
import { giveToBox, holdDraft, keepDraft } from "@/lib/drafts";
import { keepable } from "@/lib/chatLock";
import { dropStaged, edits, pastedPictures } from "@/lib/stagedFiles";
import { backToComposer, focusBack, sendsMessage } from "@/lib/keyboard";

export function EditComposer({
  box,
  initialText,
  initialAttachments,
  onCancel,
  onSave,
  saveLabel = "Save",
  saveTitle,
  align = "start",
}: {
  /** Names this edit, so it is still there when its turn is drawn again. */
  box: string;
  initialText: string;
  /** Present only where attachments make sense — a user turn. Omitted for an
   *  assistant answer, which has none and cannot be given any. */
  initialAttachments?: PendingAttachment[];
  onCancel: () => void;
  /** `attachments` is the full final set: what survived, plus what was added. */
  onSave: (text: string, attachments: PendingAttachment[]) => Promise<void> | void;
  saveLabel?: string;
  saveTitle?: string;
  /** Which edge the chips and hint line hang off — user turns sit right. */
  align?: "start" | "end";
}) {
  const [restored] = useState(() => edits.has(box));
  const [draft, setDraft] = useState(() => edits.get(box) ?? initialText);
  useEffect(() => { edits.set(box, draft); }, [box, draft]);
  const forget = () => dropStaged((b) => b === box);
  const cancel = () => { forget(); onCancel(); };
  const [saving, setSaving] = useState(false);
  const taRef = useRef<HTMLTextAreaElement>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const sendKey = useApp((s) => s.appSettings.sendKey);
  const attachable = initialAttachments !== undefined;

  const tray = useAttachments({ box });
  const dictation = useDictation({ taRef, setText: setDraft });

  // Seed the tray with what the message already carries, once. Everything after
  // that is the user's editing — including removals, which is why this can't
  // just re-sync from the prop.
  const seeded = useRef(false);
  useEffect(() => {
    if (seeded.current || restored) return;
    seeded.current = true;
    tray.setPending(initialAttachments ?? []);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Grow with the content, like the composer at the bottom of the chat.
  useLayoutEffect(() => {
    const el = taRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [draft]);

  // Start with the caret at the end of the existing text rather than at its
  // start — you are almost always continuing or amending, not prefixing.
  useEffect(() => {
    const el = taRef.current;
    if (!el || restored) return; // back in view, not asked for
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);

  // Closing takes the box, and the focus in it, away. Cancelled: back to this turn's Edit button. Saved: to the composer.
  const saved = useRef(false);
  const typed = useRef(draft);
  typed.current = draft;
  useEffect(() => {
    const turn = taRef.current?.closest("[data-msg]")?.getAttribute("data-msg");
    return () => {
      // Its message was replaced or taken out on another screen, and this box with it: the words are not lost with them.
      const [, of, id] = box.split(":"), { messagesByChat, chats } = useApp.getState(), words = typed.current.trim();
      if (!saved.current && words && words !== initialText.trim() && messagesByChat[of] && !messagesByChat[of].some((m) => m.id === id)) {
        forget();
        giveToBox(of, words, keepable(chats, of) ? keepDraft : holdDraft);
        reportError("The message you were editing was changed somewhere else")("Your words are in the message box.");
      }
      if (turn && !saved.current) focusBack(`[data-msg="${turn}"] [aria-label="Edit"]`);
      const chat = useApp.getState().activeChatId;
      if (chat) backToComposer(chat);
    };
  }, []);

  async function commit() {
    if (saving) return;
    const next = draft.trim();
    if ((!next && tray.pending.length === 0) || tray.reading) return;
    setSaving(true);
    saved.current = true;
    try {
      await onSave(next, tray.pending);
      forget();
    } catch (e) {
      reportError("Couldn't save the edit")(e);
      setSaving(false);
      saved.current = false;
    }
  }

  function onPaste(e: React.ClipboardEvent<HTMLTextAreaElement>) {
    const pictures = attachable ? pastedPictures(e.clipboardData) : [];
    if (pictures.length === 0) return;
    e.preventDefault();
    void tray.addFiles(pictures);
  }

  const edge = align === "end" ? "items-end" : "items-start";

  return (
    <div className={`flex w-full flex-col ${edge} gap-1`}>
      <div className="w-full">
        {attachable && (
          <>
            <AttachError tray={tray} />
            <AttachmentRow tray={tray} align={align} />
          </>
        )}
        <DictationMeter dictation={dictation} />
        {/* Wraps in a narrow bubble, so the text keeps 12rem and the buttons drop below. */}
        <div className="flex flex-wrap items-end gap-2 rounded-lg border border-[var(--color-accent)] bg-[var(--color-panel)] px-3 py-2">
          {attachable && (
            <>
              <button
                onClick={() => fileRef.current?.click()}
                className={`rounded p-1.5 ${CHROME_QUIET}`}
                title="Attach file"
              >
                <Paperclip size={16} />
              </button>
              <input
                ref={fileRef}
                type="file"
                multiple
                className="hidden"
                onChange={(e) => {
                  tray.addFiles(e.target.files);
                  e.target.value = "";
                }}
              />
            </>
          )}
          <MicButton dictation={dictation} />
          <textarea
            ref={taRef}
            aria-label="Edit message"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onPaste={onPaste}
            onKeyDown={(e) => {
              // Ctrl/Cmd+Enter always saves. Plain Enter does too when that is
              // the user's send key, so editing commits the way sending does.
              if ((e.key === "Enter" && (e.ctrlKey || e.metaKey)) || sendsMessage(e, sendKey)) {
                e.preventDefault();
                commit();
              } else if (e.key === "Escape") {
                e.stopPropagation();
                cancel();
              }
            }}
            rows={1}
            className="max-h-60 min-h-[1.5rem] min-w-[12rem] flex-1 resize-none overflow-y-auto bg-transparent px-1 py-1 text-sm outline-none"
          />
          <button
            onClick={cancel}
            title="Cancel (Esc)"
            className={`ml-auto rounded p-1.5 ${CHROME_QUIET}`}
          >
            <X size={16} />
          </button>
          <button
            onClick={commit}
            disabled={saving || tray.reading || (draft.trim() === "" && tray.pending.length === 0)}
            title={tray.reading ? "Reading the file…" : saveTitle ?? saveLabel}
            className={`ml-auto flex items-center gap-1.5 rounded px-2.5 py-1.5 text-xs ${PRIMARY_ACTION}`}
          >
            <Check size={14} />
            {saveLabel}
          </button>
        </div>
      </div>
      <span className="text-2xs text-[var(--color-text-muted)] coarse:hidden">
        {sendKey === "ctrl_enter" ? "Ctrl+Enter" : "Enter"} to save · Esc to cancel
      </span>
    </div>
  );
}

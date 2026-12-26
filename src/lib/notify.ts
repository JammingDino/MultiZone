import {
  isPermissionGranted,
  removeActive,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import type { ContentPart, Message, StreamEvent } from "@/lib/types";
import { budgetLine } from "./researchLine.ts";

import { cut } from "./scripts.ts";
/**
 * Telling the user a run has stopped and is waiting for them (0.14.3).
 *
 * Two kinds of moment, each with its own setting: the run needs an answer (a
 * tool approval, an `ask_user`), or the run has ended (0.18.1). With the window
 * closed to the tray, an ended run is as blocked on the user as an approval is
 * — nothing more happens until they read it and reply.
 */

/** Notifications for something already on screen are noise, not information. */
async function windowIsFocused(): Promise<boolean> {
  // A phone has no window focus to ask: the app is either on screen or it is not.
  // A phone's own runs are announced by its backend (`phone_notify.rs`), which
  // keeps working when the paused page cannot.
  // (Imported here, not at the top: this file is also loaded by plain-node tests.)
  const { isPhoneApp, phoneStandalone } = await import("./remote/phone");
  if (isPhoneApp()) return phoneStandalone() || !document.hidden;
  try {
    return await getCurrentWindow().isFocused();
  } catch {
    // Not in a Tauri window (the browser harness): treat the page's own focus
    // as the answer rather than notifying into the void.
    return typeof document !== "undefined" ? document.hasFocus() : true;
  }
}

/**
 * Permission is asked for once, lazily — at the first moment we actually have
 * something to say. Asking on launch trains people to deny it before they know
 * what it is for.
 */
let granted: boolean | null = null;
async function ensurePermission(): Promise<boolean> {
  if (granted !== null) return granted;
  try {
    // In a browser (openIn "browser", a remote) the plugin asks the page's own
    // Notification API, except that "not asked yet" goes to the shell, which a
    // browser refuses: that read as blocked, so the browser never asked and no
    // notice ever came. Not granted yet is the cue to ask.
    granted = (await isPermissionGranted().catch(() => false)) || (await requestPermission()) === "granted";
  } catch {
    granted = false;
  }
  return granted;
}

/**
 * Flash the taskbar and, if the window is in the background, post an OS
 * notification.
 *
 * The taskbar flash is the one that always fires: it is quiet, it needs no
 * permission, and on Windows it is what a person actually notices. The
 * notification is the louder half and is reserved for a window that is not
 * being looked at.
 */
export async function notifyWaiting(title: string, body: string, flash = true, chatId?: string): Promise<void> {
  if (await windowIsFocused()) return;

  if (flash) {
    try {
      await getCurrentWindow().requestUserAttention(UserAttentionType.Informational);
    } catch { /* not in a Tauri window */ }
  }

  if (!(await ensurePermission())) return;
  try {
    const { isLocalBrowser, browserRemoteOrigin } = await import("./remote/transport");
    if (isLocalBrowser() || browserRemoteOrigin()) {
      const note = new Notification(title, body ? { body } : {});
      if (chatId) note.onclick = () => { window.focus(); note.close(); tapped?.(chatNoteId(chatId)); };
      return;
    }
    // Windows: a toast grouped by chat, so opening the chat can remove it (the plugin can't).
    if (chatId && onWindows() && (await invoke("toast_show", { chatId, title, body: body || null }).then(() => true, () => false))) return;
    // The id is per chat, so opening the chat can take its notices away again.
    sendNotification({ title, ...(body ? { body } : {}), ...(chatId ? { id: chatNoteId(chatId) } : {}) });
  } catch { /* a failed notification must never break the turn */ }
}

/** What a tap on a browser's notice does, given the notice's id. The app sets it: this file knows no store. */
let tapped: ((note: number) => void) | null = null;
export const onNoticeTap = (open: (note: number) => void) => { tapped = open; };

/**
 * The system id every notice of one chat carries (FNV-1a, 31 bits). The phone's
 * backend (`phone_notify.rs::chat_note_id`) computes the same number.
 */
export function chatNoteId(chatId: string): number {
  let h = 0x811c9dc5;
  for (const b of new TextEncoder().encode(chatId)) h = Math.imul(h ^ b, 0x01000193) >>> 0;
  return h & 0x7fffffff;
}

const onWindows = () => typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);

/**
 * Take a chat's notices out of the shade. Android removes them, and Windows
 * removes the chat's toast group (`win_toast.rs`). macOS toasts go by themselves
 * or when clicked, so there this quietly does nothing.
 */
export async function clearChatNotices(chatId: string): Promise<void> {
  if (onWindows()) await invoke("toast_clear", { chatId }).catch(() => {});
  try {
    await removeActive([{ id: chatNoteId(chatId) }]);
  } catch { /* desktop plugin: not supported */ }
}

/**
 * Post one now, focused or not — the Settings button that answers "will I
 * actually see these?". False when the system has notifications blocked.
 * Permission is asked afresh: it may have been allowed since it was cached.
 */
export async function sendTestNotification(): Promise<boolean> {
  granted = null;
  if (!(await ensurePermission())) return false;
  try {
    sendNotification({ title: "MultiZone", body: "Notifications are on." });
    return true;
  } catch {
    return false;
  }
}

/**
 * Clear the taskbar highlight once the thing that raised it has an answer, so a
 * window flashing amber always means something is still waiting.
 */
export async function clearAttention(): Promise<void> {
  try {
    await getCurrentWindow().requestUserAttention(null);
  } catch { /* not in a Tauri window */ }
}

/** Why the current turn of each chat is ending, learned from the events before
 *  its `done`. `null` means the turn already said what it was waiting for. */
const endings = new Map<string, { title: string; body: string } | null>();

/**
 * What to say when a turn ends, or null when this event is not the end of one
 * (or its end was already announced). Fed every primary event of a chat in
 * order; `messages` is the chat as the store holds it, answer included.
 */
export function finishedNotice(
  chatId: string,
  event: StreamEvent,
  messages: Message[],
): { title: string; body: string } | null {
  switch (event.type) {
    case "user_message_saved":
    case "cancelled":
      endings.delete(chatId);
      return null;
    case "tool_call_result":
      // A question or a plan ends the turn to wait on the user; the waiting
      // notice covers it, so the `done` after it stays quiet.
      if ((event.name === "ask_user" && event.result.includes("waiting_for_user")) || event.name === "exit_plan_mode") endings.set(chatId, null);
      return null;
    case "runaway":
      endings.set(chatId, { title: "Stopped", body: event.label });
      return null;
    case "research":
      // A research run's answer is announced as that (0.23.x), with its question.
      // One that answered early (`stuck`) says so in the card's words: the answer is fine.
      if (event.run.status === "done")
        endings.set(chatId, {
          title: "Research finished",
          body: event.run.stopReason === "stuck" ? `${event.run.question} · ${budgetLine(event.run)}` : event.run.question,
        });
      return null;
    case "spend_limit":
      endings.set(chatId, { title: "Token limit reached", body: `${event.spent.toLocaleString()} of ${event.cap.toLocaleString()} tokens` });
      return null;
    case "error":
      endings.set(chatId, null);
      return { title: "Couldn't finish the answer", body: cut(event.message, 160) };
    case "done": {
      const known = endings.get(chatId);
      endings.delete(chatId);
      if (known === null) return null;
      return known ?? { title: "Finished", body: lastAnswerLine(messages) };
    }
    default:
      return null;
  }
}

const competeSeen = new Map<string, string>();

/**
 * A compete run's two endings that reach the user: candidates ranked and waiting
 * for a pick (needs you), and a run that failed (finished). The run is announced
 * on every change, so each status is said once.
 */
export function competeNotice(run: { id: string; status: string; task: string }): { kind: "waiting" | "finished"; title: string; body: string } | null {
  if (competeSeen.get(run.id) === run.status) return null;
  competeSeen.set(run.id, run.status);
  if (run.status === "ranked") return { kind: "waiting", title: "Compete: pick a winner", body: cut(run.task, 120) };
  if (run.status === "failed") return { kind: "finished", title: "Compete failed", body: cut(run.task, 120) };
  return null;
}

/** The first line of the chat's latest answer, stripped of Markdown marks. */
export function lastAnswerLine(messages: Message[]): string {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.role !== "assistant" || m.zoneId) continue;
    let parts: ContentPart[] = [];
    try { parts = JSON.parse(m.content); } catch { /* not parts */ }
    const text = parts.map((p) => (p.type === "text" ? p.text : "")).join("\n");
    const line = text.split("\n").map((l) => l.replace(/[#>*_`|-]+/g, " ").trim()).find(Boolean);
    if (line) return line.length > 140 ? `${cut(line, 139)}…` : line;
  }
  return "The answer is ready.";
}

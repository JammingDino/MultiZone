/**
 * Which card a stopped chat shows, and which button is right. One problem, one card.
 * Every button here keeps finished steps: Retry and Resume are the same call, named by what is already there.
 */
import type { InterruptedRun, Message } from "./types.ts";
import { textOf } from "./grouping.ts";
import { parseJson } from "./stepSummary.ts";

interface Problem { message: string; at: number; zoneId?: string; kind?: string; fromLog?: boolean }

/** What the agent saved for the last question, in this lane (the chat's own when none). */
function said(messages: Message[], lane?: string): Message[] {
  const from = messages.map((m) => m.role).lastIndexOf("user");
  return messages.slice(from + 1).filter((m) => !m.consultId && (m.zoneId ?? undefined) === lane);
}

/** Something of the answer is there to go on from, so the button says Resume. */
export const keptSteps = (messages: Message[], lane?: string) => said(messages, lane).length > 0;

/** Stop ended a command while it ran: its result holds what it had printed (`shell.rs`, `put_output`). */
export function stoppedCommand(messages: Message[]): boolean {
  const own = said(messages);
  return own.slice(own.map((m) => m.role).lastIndexOf("assistant") + 1).some((m) => {
    try {
      const r = JSON.parse(textOf(m));
      return r.error_kind === "stopped" && "stdout" in r;
    } catch {
      return false;
    }
  });
}

/** What the "this run stopped" card says under its title, and its button. */
export function goOnWords(reason: InterruptedRun["reason"], kept: boolean, command = false): { text: string; button: string } {
  if (reason === "gave_up") return { text: "", button: "Try again" }; // the card says what the app said then
  if (!kept) return { text: "Nothing had been answered yet. Try again asks it again.", button: "Try again" };
  return reason === "stopped"
    ? { text: `Continue picks up from above${command ? ", including a stopped command's output" : ""}.`, button: "Continue" }
    : { text: "Every step that finished is above. Resume carries on from the last one.", button: "Resume" };
}

/**
 * The host can't resume a refused request (not an outage) once a part of the answer was saved without a tool call:
 * it counts as answered, so a button would only take the card away.
 */
export function cannotResume(messages: Message[]): boolean {
  const last = said(messages).at(-1);
  return last?.role === "assistant" && (!last.toolCalls || last.toolCalls === "[]");
}

/** The answers Stop cut short, by id: from the chat's event log, the last thing the agent saved for the question it was answering. One carried on with Continue isn't cut short. */
export function stoppedAnswers(messages: Message[], events: { kind: string; zoneId: string | null; createdAt: number; detail?: string | null }[]): Set<string> {
  const out = new Set<string>();
  for (const e of events) {
    if (e.kind !== "cancelled") continue;
    // The messages' times run ahead of the log's where a device with a wrong clock wrote one: then Stop says where it stands.
    const said = parseJson(e.detail ?? null);
    const at: number = said?.afterMessageAt ?? said?.at ?? e.createdAt; // `at`: as 0.23.18 wrote it
    let carriedOn = false;
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i]!;
      // Each zone's answer beside the chat's own is stopped by its own line.
      if (m.consultId || (m.role !== "user" && (m.zoneId ?? null) !== (e.zoneId ?? null))) continue;
      if (m.createdAt > at) { carriedOn = m.role === "assistant" || (carriedOn && m.role !== "user"); continue; }
      if (m.role === "user") break; // stopped before anything was said: nothing to mark
      if (m.role === "assistant") { if (!carriedOn) out.add(m.id); break; }
    }
  }
  return out;
}

/** A failure card from before the answer was stopped (a Stop, or a "Stopped: " notice) is old news: without it. */
export function withoutStale<E extends Problem>(errors: E[], stopped: InterruptedRun | null | undefined, note: { at: number } | null | undefined): E[] {
  const at = Math.max(stopped?.reason === "stopped" ? stopped.at : 0, note?.at ?? 0);
  return errors.filter((e) => !!e.zoneId || !!e.kind || e.at >= at);
}

export function turnCards<E extends Problem>(errors: E[], interrupted: InterruptedRun | undefined, limited: boolean) {
  const own = (e: Problem) => !e.zoneId && !e.kind;
  const outage = interrupted?.reason === "outage";
  // A wait for the usage limit has its own card, which is this problem's.
  // So has one that was given up: the provider's last error would read as something to wait out.
  const shown: (E | Problem)[] = limited || interrupted?.reason === "gave_up" ? errors.filter((e) => !own(e)) : [...errors];
  // After a reload, or on another device, only the stored outage is left: the same card.
  if (outage && !limited && !errors.some(own)) shown.unshift({ message: interrupted!.error ?? "", at: interrupted!.at });
  return {
    errors: shown,
    /** Stopped by the user or by MultiZone closing: no error to show, so the amber card. */
    paused: !!interrupted && !outage && !limited,
    /** The server says the chat's own run can go on, whatever the error suggests doing first. */
    outage,
  };
}

/** What a screen reader is told when an answer ends: how it ended, not only that it did. */
export function turnEnd(chat: string, errors: Problem[], interrupted: InterruptedRun | undefined, headline: (message: string) => string): string {
  if (interrupted?.reason === "gave_up") return `Stopped waiting for the usage limit in ${chat}`;
  const failed = errors.filter((e) => !e.kind).at(-1)?.message ?? (interrupted?.reason === "outage" ? interrupted.error ?? "" : undefined);
  if (failed !== undefined) return `No full answer in ${chat}: ${headline(failed)}`;
  return interrupted ? `Stopped in ${chat}` : `Reply finished in ${chat}`;
}

/** A notice with Undo, as it is read out: many notices end their own sentence. */
export const undoSaid = (context: string) => `${context.replace(/\.$/, "")}. Undo: F6, then Enter.`;

/** What the app's one live line says next. What it said a moment ago would be written over before it is read out, so it
 * stays in front; the same words on their own again are marked so that they are read again. */
export function heard(before: string, line: string, recent: boolean): string {
  if (recent && before) return `${before.replace(/[.\s]+$/, "")}. ${line}`;
  return before === line ? `${line}\u00a0` : line;
}

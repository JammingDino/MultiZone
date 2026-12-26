/** What automations want told: the runs that wait for you, and each automation whose newest run failed. Pure (scripts/run-news.test.mjs). */
import { friendlyError, providerSaid } from "./errors.ts";
import type { TriggerRun } from "@/lib/types";

export interface RunNews { runId: string; triggerId: string; name: string; at: number; chatId: string | null; what: "waiting" | "failed"; text: string }

/** The chat one waiting step belongs to: the step before it, whose answer is what you are asked about. */
export const waitingChat = (r: TriggerRun, step: number): string | null => r.steps[step - 1]?.chatId ?? r.chatId;

/** The chat a run went on in after this one: its next step's, or the one it was tried again in. Null when it ended here. */
export function wentOnIn(runs: TriggerRun[], chatId: string): string | null {
  for (const r of runs) {
    const at = r.steps.findIndex((s) => s.chatId === chatId);
    if (at < 0 && r.chatId !== chatId) continue;
    return r.steps.slice(at + 1).find((s) => s.chatId)?.chatId ?? null;
  }
  return null;
}

/** `runs` newest first. A failure stops being news once the automation has run again. */
export function runNews(runs: TriggerRun[]): RunNews[] {
  const seen = new Set<string>();
  const news: RunNews[] = [];
  for (const r of runs) {
    const newest = !seen.has(r.triggerId);
    if (r.status !== "skipped") seen.add(r.triggerId);
    const base = { runId: r.id, triggerId: r.triggerId, name: r.triggerName || "An automation", at: r.firedAt };
    if (r.status === "waiting") {
      const w = r.waiting?.[0];
      const line = w?.message.split("\n").map((l) => l.trim()).find(Boolean);
      news.push({ ...base, chatId: w ? waitingChat(r, w.step) : r.chatId, what: "waiting", text: r.locked ? "Waiting for you in its locked chat" : w?.cutOff ? "Cut off when MultiZone closed" : line ? `Asks: ${line}` : "Waiting for you" });
    } else if (r.status === "failed" && newest) {
      const chat = r.steps.map((s) => s.chatId).filter(Boolean).pop() ?? r.chatId;
      const raw = r.error ?? "", said = providerSaid(raw);
      const why = friendlyError(raw, said ? { headline: `“${said}”`, hint: "", action: null } : undefined).headline;
      // Some errors say "Failed …" themselves: once is enough.
      news.push({ ...base, chatId: chat, what: "failed", text: r.locked ? "Failed in its locked chat" : /^failed\b/i.test(why) ? why : `Failed: ${why}` });
    }
  }
  return news;
}

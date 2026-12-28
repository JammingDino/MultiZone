/** The rows of Settings, Automations: their groups, their order and their words. Pure (scripts/automation-rows.test.mjs). */
import type { ScheduledRun, Trigger, TriggerInput } from "./types.ts";

export const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/** A goal's check-ins and the Monday summary (goal_week.rs): their clock can be set, what they do is the goals' own. */
export const byGoals = (t: Pick<Trigger, "id" | "goalId">) => !!t.goalId || t.id === "goals-weekly";

/** A clock's "HH:MM" as this computer writes times. */
export function atTime(hhmm: string | null | undefined): string {
  const [h, m] = (hhmm ?? "").split(":").map(Number);
  return Number.isInteger(h) && Number.isInteger(m) ? new Date(2000, 0, 1, h, m).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" }) : (hhmm ?? "");
}

/** Said after a clock's time where that isn't the time here: a schedule goes by the computer's, and this may be a phone abroad. */
export function whoseTime(t: Pick<Trigger, "kind" | "config" | "nextRunAt">): string {
  const { repeat, timeOfDay } = t.config, next = t.nextRunAt;
  if (t.kind !== "schedule" || (repeat !== "daily" && repeat !== "weekly") || !next) return "";
  const [h, m] = String(timeOfDay).split(":").map(Number);
  return new Date(next).setHours(h!, m!, 0, 0) === next ? "" : " (your computer's time)"; // setHours, as a time the clocks skip that day is an hour later here too
}

/** A time as people say it: "today 21:00", else its day and date. */
export function when(ms: number | null | undefined, now = Date.now()): string {
  if (!ms) return "—";
  const day = (t: number) => new Date(t).setHours(0, 0, 0, 0), off = Math.round((day(ms) - day(now)) / 86_400_000);
  if (Math.abs(off) < 2) return `${["yesterday", "today", "tomorrow"][off + 1]} ${new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
  const year = new Date(ms).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  return new Date(ms).toLocaleString(undefined, { weekday: "short", month: "short", day: "numeric", year, hour: "2-digit", minute: "2-digit" });
}

const every = (min: number) => (min === 1 ? "Every minute" : min === 60 ? "Every hour" : min % 60 ? `Every ${min} min` : `Every ${min / 60} hours`);

/** What sets it off, in a few words. */
export function describe(t: Pick<Trigger, "kind" | "config" | "enabled" | "lastFiredAt" | "nextRunAt">): string {
  const c = t.config;
  switch (t.kind) {
    case "folder": {
      const events: string[] = c.events ?? [];
      const files = (c.globs ?? []).filter((g: string) => g !== "*").join(" or ") || "file";
      return `A ${events.length > 1 ? "new or changed" : events[0] === "changed" ? "changed" : "new"} ${files} in ${String(c.path ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "a folder"}`;
    }
    case "webhook": return c.public ? "When its public link is called" : "When its address is called";
    case "schedule": {
      const days: number[] = [...(c.weekdays ?? [])].sort();
      return c.repeat === "once" ? (!t.enabled && c.runAt > (t.lastFiredAt ?? 0) ? `Once, ${when(c.runAt)}` : "Once")
        : c.repeat === "interval" ? every(c.intervalMinutes)
        : c.repeat === "weekly" ? `${days.join() === "1,2,3,4,5" ? "Weekdays" : days.map((d) => DAYS[d]).join(", ")} at ${atTime(c.timeOfDay)}${whoseTime(t)}` : `Every day at ${atTime(c.timeOfDay)}${whoseTime(t)}`;
    }
    case "imap": return `Mail to ${c.username || "an address"} in ${c.folder || "INBOX"}${c.from ? `, from “${c.from}”` : ""}${c.subject ? `, subject “${c.subject}”` : ""}`;
    case "gmail": return `Gmail matching “${c.query || "anything"}”`;
    case "github": return `GitHub ${c.repo || ""}: ${({ issue: "a new issue", pr: "a new pull request", label: `label “${c.label}” added`, comment: `a comment mentioning “${c.word}”` } as Record<string, string>)[c.event] ?? c.event}`;
    case "calendar": return c.icsUrl ? `${c.minutesBefore} min before each event in a calendar link` : c.mode === "new" ? "A calendar event is added" : `${c.minutesBefore} min before an event`;
  }
}

/**
 * The list's groups; empty ones are left out. By the clock the soonest comes first and those switched off last. `was`: the
 * ids as they are shown now, which keep their places, so a switch or a run never moves a row away under the pointer.
 */
export function groupRows(list: Trigger[], was: string[] = []): [string, Trigger[]][] {
  const place = (t: Trigger) => { const i = was.indexOf(t.id); return i < 0 ? was.length : i; };
  const soon = (t: Trigger) => (t.enabled ? t.nextRunAt ?? Number.MAX_VALUE : Infinity);
  const clock = (a: Trigger, b: Trigger) => place(a) - place(b) || (soon(a) === soon(b) ? 0 : soon(a) - soon(b));
  const groups: [string, Trigger[]][] = [
    ["At a set time", list.filter((t) => t.kind === "schedule" && !byGoals(t)).sort(clock)],
    ["When something happens", list.filter((t) => t.kind !== "schedule").sort((a, b) => place(a) - place(b))],
    ["Made by goals", list.filter(byGoals).sort(clock)],
  ];
  return groups.filter(([, l]) => l.length);
}

/** A schedule says how it last went only among `/api/schedules`: an automation's own error is a source that can't be read. */
export function withLast(list: Trigger[], runs: Pick<ScheduledRun, "id" | "lastRunAt" | "lastError">[]): Trigger[] {
  const by = new Map(runs.map((r) => [r.id, r]));
  return list.map((t) => { const r = by.get(t.id); return r ? { ...t, lastFiredAt: r.lastRunAt ?? t.lastFiredAt, lastError: r.lastError } : t; });
}

/** An automation as the form holds it. Its chats are always said: left out, the app keeps the ones it has. */
export const asInput = (t: Trigger): TriggerInput => ({ id: t.id, updatedAt: t.updatedAt, name: t.name, kind: t.kind, zoneId: t.zoneId, projectId: t.projectId, prompt: t.prompt, config: t.config, steps: t.steps, runName: t.runName, enabled: t.enabled, maxPerHour: t.maxPerHour, retries: t.retries, backoffSeconds: t.backoffSeconds, dailyCapUsd: t.dailyCapUsd, carryOn: t.carryOn, catchUp: t.catchUp, chatId: t.chatId ?? "", watchChatId: t.watchChatId ?? "" });

/** An hour from now, to the minute: where a one-time run starts from. */
export const inAnHour = (now = Date.now()) => Math.ceil((now + 3_600_000) / 60_000) * 60_000;

/** A one-time run that is off and whose time has gone: it can't be switched on as it is, it needs another time. */
export const needsNewTime = (t: Pick<Trigger, "kind" | "config" | "enabled">, now = Date.now()) =>
  t.kind === "schedule" && !t.enabled && t.config.repeat === "once" && !(t.config.runAt > now);

/** The most runs an hour until the form says otherwise: a clock may tick every minute. */
export const newMaxPerHour = (kind: string) => (kind === "schedule" ? 60 : 20);

/** What the form still needs before it can be saved: what `check_config` and `upsert` (triggers/mod.rs) turn down. */
export const formNeeds = (d: Pick<TriggerInput, "id" | "kind" | "config" | "prompt" | "steps" | "password">): string | null => {
  const c = d.config, empty = (k: string) => !String(c[k] ?? "").trim();
  if (d.kind === "schedule" && c.repeat === "weekly" && !c.weekdays?.length) return "Pick at least one day.";
  if (d.kind === "folder" && empty("path")) return "Say which folder to watch.";
  if (d.kind === "imap" && empty("host")) return "Fill in the mail server.";
  if (d.kind === "imap" && empty("username")) return "Fill in the email address.";
  if (d.kind === "github" && empty("repo")) return "Fill in the repository.";
  if (d.kind === "github" && c.event === "label" && empty("label")) return "Fill in the label.";
  if (d.kind === "github" && c.event === "comment" && empty("word")) return "Fill in the word to look for.";
  if ((d.kind === "imap" || d.kind === "github") && !d.id && !d.password) return d.kind === "imap" ? "Fill in the app password." : "Fill in the token.";
  return !d.prompt.trim() && !d.steps?.length ? "Say what it should do." : null;
};

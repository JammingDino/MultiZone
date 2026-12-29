/** Whether its runs can go into a chat you have: not for one started from outside (`from_outside` in triggers/mod.rs). */
export const mayJoinChat = (kind: string): boolean => kind === "schedule" || kind === "folder";

/** Picking another source in the automation form: the name, zone and steps stay; the prompt stays too unless it is still the old source's untouched example. */
export function switchSource<T extends { name: string; prompt: string; zoneId?: string | null }>(draft: T, fresh: T, oldExample: string): T {
  const d = draft as any, kept: any = {};
  for (const k of ["projectId", "retries", "backoffSeconds", "dailyCapUsd", "watchChatId", ...(mayJoinChat((fresh as any).kind) ? ["chatId"] : [])]) if (k in d) kept[k] = d[k];
  return { ...fresh, ...kept, name: draft.name, zoneId: draft.zoneId ?? fresh.zoneId, prompt: draft.prompt === oldExample || !draft.prompt.trim() ? fresh.prompt : draft.prompt, steps: (draft as any).steps ?? (fresh as any).steps, enabled: (draft as any).enabled, maxPerHour: (draft as any).maxPerHour, carryOn: (draft as any).carryOn, catchUp: (draft as any).catchUp };
}

/** What a new automation catches up on until the form says otherwise (as `new_catch_up` in triggers/mod.rs). */
export const newCatchUp = (kind: string): number => (["folder", "imap", "gmail", "github"].includes(kind) ? 5 : 0);

/** What a deleted automation saved as a new one no longer has. */
export const newAlso = (kind: string): string | undefined => (kind === "webhook" ? "It gets a new web address." : kind === "imap" || kind === "github" ? `Type the ${kind === "imap" ? "app password" : "token"} again.` : undefined);

/** What an automation can do about the things that happen while MultiZone is closed: a switch for the sources that can look back, else how it is. */
export function whileClosed(kind: string, config: Record<string, any>): { catchUp: string } | { note: string } {
  const look = (what: string, off = "they are not run for.") => ({ catchUp: `When MultiZone starts again, run for ${what}. The newest come first; the rest are listed in the run history, not run. Off: ${off}` });
  const recent = "only the usual next check, which finds just the recent ones.";
  switch (kind) {
    case "folder": return look("files that landed or changed meanwhile, once they have stopped changing");
    case "imap": case "gmail": return look("mail that arrived meanwhile", recent);
    case "github": return look("what turned up on GitHub meanwhile", recent);
    case "calendar": return config.mode === "new" ? look("events that were added meanwhile", recent) : { note: "Events that started while MultiZone was closed are passed over." };
    case "schedule": return { note: "A time that passes while MultiZone is closed still runs, once, when it starts again, however many were missed." };
    default: return { note: "Calls made while MultiZone is closed are lost: whoever sends them gets no answer and has to try again." };
  }
}

// Plan review wording and comparisons shared by the strip above the composer,
// the Plan panel and the transcript card (4 Dec evening review, BU).

import { rebase } from "./rebase.ts";

/** A plan's steps opened on `was` and held as `mine`, when `now` is what is stored: what was changed here stays, and the
 *  rest is as stored. A save is the whole list, so a step changed on another screen would go back to what it was. */
export function mergeSteps<S extends { id: string }>(was: S[], mine: S[], now: S[]): S[] {
  const [w, m, n] = [was, mine, now].map((l) => new Map(l.map((s) => [s.id, s])));
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const stays = (id: string) => !w.has(id) || (m.has(id) && (n.has(id) || !same(m.get(id), w.get(id))));
  const moved = !same(was.filter((s) => m.has(s.id)).map((s) => s.id), mine.filter((s) => w.has(s.id)).map((s) => s.id));
  const [lead, other] = moved ? [mine, now] : [now, mine];
  const ids = lead.map((s) => s.id).filter(stays);
  // A step only the other list has goes after the nearest one before it there that stays.
  other.forEach((s, i) => {
    if (stays(s.id) && !ids.includes(s.id)) ids.splice(ids.indexOf(other.slice(0, i).reverse().find((p) => ids.includes(p.id))?.id ?? "") + 1, 0, s.id);
  });
  return ids.map((id) => {
    const [a, b, c] = [w.get(id), m.get(id), n.get(id)];
    return a && b && c ? rebase(a, b, c) : (b ?? c)!;
  });
}

/** The one approve label (BU 2): the strip and the panel used to say three
 *  different things for the same action. */
export function approveLabel(edited: boolean): string {
  return edited ? "Approve my version" : "Approve";
}

interface StepLike {
  id: string;
  step: string;
  intent?: string | null;
  detail?: string | null;
  acceptance?: string | null;
  files?: string[];
}
interface PlanLike {
  id: string;
  chatId: string;
  parentPlanId: string | null;
  status: string;
  createdAt: number;
}

/** What the plan before can have been for this one to revise it: waiting
 *  (then replaced, or turned down with a reply) or approved. Not discarded. */
const IN_CHAIN = ["superseded", "rejected", "approved", "executing", "paused", "stopped", "done"];

/** The version a waiting plan revises: the chat's plan filed just before it
 *  (BU 3), if it was waiting or approved. A discarded plan ends the chain, so
 *  the next plan is a fresh start with no marks, and nothing before the
 *  discard counts either. A plan still being drafted was never shown. */
export function previousVersion<P extends PlanLike>(tree: P[] | undefined, plan: P): P | null {
  const before = (tree ?? [])
    .filter((p) => p.chatId === plan.chatId && !p.parentPlanId && p.id !== plan.id && p.createdAt < plan.createdAt && p.status !== "drafting")
    .sort((a, b) => b.createdAt - a.createdAt)[0];
  return before && IN_CHAIN.includes(before.status) ? before : null;
}

const norm = (t: string) => t.trim().toLowerCase().replace(/\s+/g, " ");
const body = (s: StepLike) =>
  JSON.stringify([norm(s.intent ?? ""), norm(s.detail ?? ""), norm(s.acceptance ?? ""), [...(s.files ?? [])].sort()]);

/** What a revision changed (BU 3): each new or changed step's mark by id, and
 *  the titles of the steps it dropped. A step is matched by its title; one
 *  reworded in place counts as changed. Null when nothing matches, since then
 *  it is a different plan rather than a revision. */
export function stepChanges(
  prev: StepLike[],
  next: StepLike[],
): { marks: Record<string, "new" | "changed">; removed: string[] } | null {
  const used = new Set<number>();
  const byTitle = next.map((s) => {
    const j = prev.findIndex((p, k) => !used.has(k) && norm(p.step) === norm(s.step));
    if (j >= 0) used.add(j);
    return j;
  });
  if (!byTitle.some((j) => j >= 0)) return null;
  const marks: Record<string, "new" | "changed"> = {};
  next.forEach((s, i) => {
    const j = byTitle[i];
    if (j >= 0) {
      if (body(prev[j]) !== body(s)) marks[s.id] = "changed";
    } else marks[s.id] = "new";
  });
  return { marks, removed: prev.filter((_, k) => !used.has(k)).map((p) => p.step) };
}

/** The plan's state in words, from its row (or, before the row has loaded,
 *  from the filed result). `live` is a plan still waiting or running. */
export function planCardStatus(status: string | undefined, done: number, total: number, skipped = 0): { label: string; live: boolean } {
  const left = skipped ? `, ${skipped} skipped` : "";
  switch (status) {
    case "draft":
    case "waiting_for_user":
      return { label: "Waiting for you", live: true };
    case "drafting":
      return { label: "Drafting", live: true };
    case "approved":
    case "executing":
      return { label: `Running ${done}/${total}${left}`, live: true };
    case "paused": // the turn ended by itself: the user never pressed Stop
      return { label: `Paused at ${done}/${total}${left}`, live: false };
    case "stopped":
      return { label: `Stopped at ${done}/${total}${left}`, live: false };
    case "done":
      return { label: `Finished${left}`, live: false };
    case "superseded":
      return { label: "Replaced", live: false };
    case "discarded":
      return { label: "Discarded", live: false };
    case "rejected":
      return { label: "Declined", live: false };
    default:
      return { label: "Proposed", live: false };
  }
}

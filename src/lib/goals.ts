/** Goals (docs/GOALS.md), code or general: the shapes `GET /api/goals/:id` returns, and the review page's grouping. */

export type GoalStatus = "planning" | "running" | "paused" | "done" | "capped" | "cancelled";

export type GoalItem = {
  id: string; goalId: string; position: number; title: string; detail: string | null;
  status: "pending" | "working" | "merged" | "done" | "failed" | "skipped";
  branch: string | null; workDir: string | null; chatId: string | null; attempts: number; note: string | null;
  createdAt: number; updatedAt: number; finishedAt: number | null;
  /** This item's own model; null uses the worker zone's. */
  model: string | null;
  /** What its worker has cost so far (USD). */
  spentUsd?: number;
};

export type GoalCard = {
  id: string; goalId: string; itemId: string | null; kind: "item" | "question" | "checkin" | "note";
  title: string; body: string; question: string | null; rating: number | null; ticked: boolean; comment: string | null;
  answeredAt: number | null; fedBackAt: number | null; createdAt: number;
};

export type Goal = {
  id: string; title: string; description: string; folder: string; baseBranch: string; goalBranch: string;
  leadZoneId: string | null; workerZoneId: string | null; workerModel: string | null; leadChatId: string | null;
  testCommand: string | null; capUsd: number | null; deadlineAt: number | null; checkinMinutes: number;
  scheduleId: string | null; maxWorkers: number; sandboxed: boolean; status: GoalStatus; note: string | null;
  lastCheckinAt: number | null; createdAt: number; updatedAt: number; spentUsd: number;
  /** `code` (a git folder) or `general` (research, writing, planning: results on `boardId`). */
  kind: GoalKind; finishLine: string | null; boardId: string | null; finishChecks: number;
};

/** What a folder-copy goal's workers changed in the copy, against the folder as it was copied. */
export type GoalChanges = { folder: string; files: string[]; added: number; removed: number; patch: string };

export type GoalKind = "code" | "general";

export type GoalSummary = Goal & { itemsTotal: number; itemsMerged: number; openCards: number };
export type GoalDetail = Goal & { folderCopy?: boolean; tokens: number; items: GoalItem[]; cards: GoalCard[]; leadSpentUsd?: number };

export type GoalInput = {
  description: string; folder: string; title?: string; baseBranch?: string; leadZoneId?: string; workerZoneId?: string;
  workerModel?: string; testCommand?: string; capUsd?: number; deadlineAt?: number; checkinMinutes?: number;
  maxWorkers?: number; sandboxed?: boolean; kind?: GoalKind; finishLine?: string;
};

/** Cards in day groups, newest day first, each labelled Today, Yesterday or the date. */
export function cardsByDay(cards: GoalCard[], now = Date.now()): { label: string; cards: GoalCard[] }[] {
  const day = (t: number) => new Date(t).toDateString();
  const today = day(now);
  const yesterday = day(now - 86_400_000);
  const groups: { label: string; cards: GoalCard[] }[] = [];
  for (const c of [...cards].sort((a, b) => b.createdAt - a.createdAt)) {
    const d = day(c.createdAt);
    const label = d === today ? "Today" : d === yesterday ? "Yesterday" : new Date(c.createdAt).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
    const last = groups[groups.length - 1];
    if (last?.label === label) last.cards.push(c);
    else groups.push({ label, cards: [c] });
  }
  return groups;
}

/** Whether a card still wants the user: a finished item or a question nobody has answered. */
export const cardOpen = (c: GoalCard) => c.answeredAt == null && (c.kind === "item" || c.kind === "question");

export const STATUS_LABEL: Record<GoalStatus, string> = {
  planning: "Planning", running: "Running", paused: "Paused", done: "Done", capped: "Stopped at the cap", cancelled: "Cancelled",
};

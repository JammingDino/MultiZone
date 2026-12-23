// The New goal form as typed, outside the page: a tab is drawn only while it shows, so its own state went with every
// look at a chat. The home box's "More" carries what it holds over here.
import { create } from "zustand";
import type { GoalKind, GoalTemplate } from "@/lib/goals";

export const NEW_GOAL = {
  kind: "code" as GoalKind, description: "", finishLine: "", folder: "", copyFolder: "", testCommand: "", cap: "10",
  checkin: 60, leadZone: "", workerZone: "", workers: 1, projectId: null as string | null,
  template: null as GoalTemplate | null, blanks: {} as Record<string, string>,
  first: false, // asked for by name ("New goal"): the form is shown above the list, ready to type in
};

export const useGoalDraft = create(() => NEW_GOAL);

/** The home box's goal, taken to the full form. */
export const draftGoal = (g: { text: string; folder: string; check: string; cap: string; projectId: string | null }) =>
  useGoalDraft.setState({ ...NEW_GOAL, kind: g.folder ? "code" : "general", description: g.text, folder: g.folder, testCommand: g.check, cap: g.cap, projectId: g.projectId });

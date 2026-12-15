import { useApp } from "@/store/app";
import { GOALS_TAB, goalTab, openTab } from "@/lib/tabLayout";

/** Open the goals list (with the new-goal form), or one goal, in the focused pane. */
export const openGoals = (id?: string) => useApp.getState().updateTabLayout((l) => openTab(l, id ? goalTab(id) : GOALS_TAB));

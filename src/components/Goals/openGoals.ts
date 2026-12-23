import { useApp } from "@/store/app";
import { useGoalDraft } from "./goalDraft";
import { phoneNow } from "@/lib/mobileLayout";
import { GOALS_TAB, goalTab, openTab } from "@/lib/tabLayout";

/** Open the goals list (with the new-goal form; `form`: the form first), or one goal, in the focused pane. A phone's chat list goes: it hides itself
 *  only for a tab that wasn't in front, and Goals may be. */
export const openGoals = (id?: string, form = false) => {
  useGoalDraft.setState({ first: form });
  const s = useApp.getState();
  if (phoneNow()) s.setSidebarOpen(false);
  s.updateTabLayout((l) => openTab(l, id ? goalTab(id) : GOALS_TAB));
};

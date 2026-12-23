import { useApp } from "@/store/app";
import { phoneNow } from "@/lib/mobileLayout";
import { GOALS_TAB, goalTab, openTab } from "@/lib/tabLayout";

/** Open the goals list (with the new-goal form), or one goal, in the focused pane. A phone's chat list goes: it hides itself
 *  only for a tab that wasn't in front, and Goals may be. */
export const openGoals = (id?: string) => {
  const s = useApp.getState();
  if (phoneNow()) s.setSidebarOpen(false);
  s.updateTabLayout((l) => openTab(l, id ? goalTab(id) : GOALS_TAB));
};

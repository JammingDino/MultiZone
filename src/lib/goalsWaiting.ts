// The goals with something for the user to answer or look over, read once for the window and again when a goal changes.
import { useEffect } from "react";
import { create } from "zustand";
import { whenSeen } from "@/lib/appActivity";
import * as api from "@/lib/tauri";
import { goalTab } from "@/lib/tabLayout";
import { useApp } from "@/store/app";

/** By goal: its lead chat, the row that stands for it in the sidebar. */
const useWaiting = create<{ leads: (string | null)[] }>(() => ({ leads: [] }));
let started = false;
let due: ReturnType<typeof setTimeout> | undefined;
const load = () => {
  clearTimeout(due); // a goal at work says each of its steps: they are read as one
  due = setTimeout(() => void api.listGoals().then((all) => {
    // Goal tabs not opened yet take their name from here (a locked one's is "Locked goal").
    useApp.setState((s) => {
      const next = all.filter((g) => s.studyTabTitles[goalTab(g.id)] !== g.title);
      return next.length ? { studyTabTitles: { ...s.studyTabTitles, ...Object.fromEntries(next.map((g) => [goalTab(g.id), g.title])) } } : s;
    });
    const leads = all.filter((g) => g.openCards > 0).map((g) => g.leadChatId), was = useWaiting.getState().leads;
    if (leads.join() !== was.join() || leads.length !== was.length) useWaiting.setState({ leads });
  }, () => {}), 200);
};

/** The lead chats of the goals that wait for the user, one for each goal. */
export function useGoalsWaiting() {
  useEffect(() => {
    if (started) return;
    started = true;
    load();
    void api.onGoalsChanged(whenSeen(load));
  }, []);
  return useWaiting((s) => s.leads);
}

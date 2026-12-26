// The automations' latest runs, read once for the whole window and again when one changes: the home list, the sidebar,
// a project's page and a run's own chat all say from here what failed and what waits for you.
import { useEffect, useMemo } from "react";
import { create } from "zustand";
import { whenSeen } from "@/lib/appActivity";
import * as api from "@/lib/tauri";
import { runNews } from "@/lib/runNews";
import { readList } from "@/store/app";
import type { TriggerRun } from "@/lib/types";

const useRuns = create<{ runs: TriggerRun[] }>(() => ({ runs: [] }));
let started = false;
let due: ReturnType<typeof setTimeout> | undefined;
const load = () => {
  // A run says each of its steps: they are read as one.
  clearTimeout(due);
  due = setTimeout(() => {
    // The waiting ones apart, or a busy automation would push an old question off the end of the list.
    void readList("runs", () => Promise.all([api.listTriggerRuns({ status: "waiting", all: true }), api.listTriggerRuns({ limit: 60 })])
      .then(([waiting, latest]) => useRuns.setState({ runs: [...waiting, ...latest.filter((r) => r.status !== "waiting")].sort((a, b) => b.firedAt - a.firedAt) })));
  }, 200);
};

/** Read again: after a gap in the events, or a first read that failed. */
export const rereadAutomationRuns = () => { if (started) load(); };

export function useAutomationRuns() {
  useEffect(() => {
    if (started) return;
    started = true;
    load();
    void api.onTriggersChanged(whenSeen(load));
  }, []);
  const runs = useRuns((s) => s.runs);
  return { runs, news: useMemo(() => runNews(runs), [runs]) };
}

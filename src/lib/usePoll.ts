import { useEffect, useRef } from "react";
import { appActivity, onAppActivity } from "@/lib/appActivity";

/**
 * Re-read something every `ms` while `on`: for what no event tells us about. Nobody can see a hidden window, so it stops
 * there, and reads once when the window comes back. The first read is the caller's.
 */
export function usePoll(read: () => unknown, ms: number, on = true) {
  const latest = useRef(read);
  latest.current = read;
  useEffect(() => {
    if (!on) return;
    let timer: number | undefined;
    const set = (hidden: boolean) => {
      if (hidden === (timer === undefined)) return;
      if (hidden) { window.clearInterval(timer); timer = undefined; }
      else timer = window.setInterval(() => void latest.current(), ms);
    };
    set(appActivity().hidden);
    const off = onAppActivity((a) => {
      const back = !a.hidden && timer === undefined;
      set(a.hidden);
      if (back) void latest.current();
    });
    return () => { off(); window.clearInterval(timer); };
  }, [ms, on]);
}

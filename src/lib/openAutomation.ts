import { create } from "zustand";
import { useApp } from "@/store/app";

/** The automation Settings → Automations is to show, until its list has. */
export const useWantedAutomation = create<{ id: string | null }>(() => ({ id: null }));

/** Settings → Automations, at this one. */
export function openAutomation(id: string) {
  useWantedAutomation.setState({ id });
  const s = useApp.getState();
  s.setSettingsTab("automations");
  s.openSettings();
}

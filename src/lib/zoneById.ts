import { useApp } from "@/store/app";
import { phoneStandalone } from "./remote/phone";
import type { Zone } from "./types";

/** A zone by id, one that belongs to a single chat included (a model asked side by side). For naming who answered;
 *  a list to pick from is `s.zones`, the user's own. */
export const zoneById = (s: { zones: Zone[]; chatOnlyZones: Zone[] }, id: string | null | undefined): Zone | undefined =>
  id ? s.zones.find((z) => z.id === id) ?? s.chatOnlyZones.find((z) => z.id === id) : undefined;

/** Whose answer it was can't be looked up any more. False while the zones are still on their way. */
export const zoneGone = (s: { zones: Zone[]; chatOnlyZones: Zone[] }, id: string | null | undefined): boolean =>
  !!id && s.zones.length > 0 && !zoneById(s, id);

/** What such an answer is headed. A phone working on its own has its chats from the computer, but not the zones; a
 *  computer has a phone's chats without its zones, and can't tell one of those from a deleted one. */
export const goneZoneName = () => (phoneStandalone() ? "A zone on your computer" : "A zone not on this computer");

/** The lookup for a component that names several. */
export function useZoneById() {
  const zones = useApp((s) => s.zones), chatOnlyZones = useApp((s) => s.chatOnlyZones);
  return (id: string | null | undefined) => zoneById({ zones, chatOnlyZones }, id);
}

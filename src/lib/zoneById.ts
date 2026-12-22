import { useApp } from "@/store/app";
import type { Zone } from "./types";

/** A zone by id, one that belongs to a single chat included (a model asked side by side). For naming who answered;
 *  a list to pick from is `s.zones`, the user's own. */
export const zoneById = (s: { zones: Zone[]; chatOnlyZones: Zone[] }, id: string | null | undefined): Zone | undefined =>
  id ? s.zones.find((z) => z.id === id) ?? s.chatOnlyZones.find((z) => z.id === id) : undefined;

/** The lookup for a component that names several. */
export function useZoneById() {
  const zones = useApp((s) => s.zones), chatOnlyZones = useApp((s) => s.chatOnlyZones);
  return (id: string | null | undefined) => zoneById({ zones, chatOnlyZones }, id);
}

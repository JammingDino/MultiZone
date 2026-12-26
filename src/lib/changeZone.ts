import * as api from "@/lib/tauri";
import { isStale } from "@/lib/boardLive";
import type { Zone } from "@/lib/types";

/**
 * Saves only `change` to a zone, for a write that isn't the editor's. A zone is saved whole, so one changed elsewhere since
 * this page read it (another window, a phone, an agent) is read again and `change` made to that.
 */
export async function changeZone(zone: Zone, change: (now: Zone) => Partial<Zone>): Promise<void> {
  for (let now = zone, tries = 1; ; tries++) {
    try {
      await api.upsertZone({ ...now, ...change(now) }, now.updatedAt);
      return;
    } catch (e) {
      const fresh = isStale(e) && tries < 5 ? (await api.listZones(true)).find((z) => z.id === zone.id) : undefined;
      if (!fresh) throw e;
      now = fresh;
    }
  }
}

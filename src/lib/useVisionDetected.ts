import { useEffect, useState } from "react";
import { getSetting } from "./tauri";
import type { VisionDetected } from "./vision";

/** The `vision_detected` map, read when the composer mounts (every chat open). */
export function useVisionDetected(): VisionDetected {
  const [map, setMap] = useState<VisionDetected>({});
  useEffect(() => {
    let live = true;
    getSetting("vision_detected").then((raw) => { if (live && raw) try { setMap(JSON.parse(raw)); } catch { /* keep the name heuristic */ } }).catch(() => {});
    return () => { live = false; };
  }, []);
  return map;
}

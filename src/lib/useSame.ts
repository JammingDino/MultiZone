import { useCallback, useRef, useState } from "react";

/** `useState` for what is set again and again to what it already is (at every press of a pen or finger): React can still draw the whole
 * component once more for that, which on a board fell in the first frame of a line or a pinch. */
export function useSame<T>(start: T): [T, (to: T) => void] {
  const [now, set] = useState(start), last = useRef(start);
  return [now, useCallback((to: T) => { if (!Object.is(to, last.current)) set((last.current = to)); }, [])];
}

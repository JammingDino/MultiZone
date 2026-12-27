/**
 * Call `tell(true)` once the connection has been gone long enough to stop
 * saying an answer is being written, and `tell(false)` when it is back. A drop
 * the first retries mend says nothing, so nothing flickers. "connecting" (Try
 * again) is not back: only "live" is.
 */
export function watchAway(
  follow: (fn: (s: "connecting" | "live" | "offline") => void) => () => void,
  tell: (away: boolean) => void,
  ms = 5000,
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let away = false;
  const stop = follow((s) => {
    if (s === "offline") timer ??= setTimeout(() => { away = true; tell(true); }, ms);
    else if (s === "live") {
      clearTimeout(timer);
      timer = undefined;
      if (away) { away = false; tell(false); }
    }
  });
  return () => { clearTimeout(timer); stop(); };
}

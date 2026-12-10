import { useApp } from "@/store/app";

/**
 * Tells the Android shell how many chats are working (`window.MzKeepAlive`, KeepAliveService.kt), so it can hold a
 * foreground service and a wake lock while a run is on and the screen is off, and release them at the end. A heartbeat
 * while n > 0 extends the service's own safety timeout. Absent outside the Android app, where this does nothing.
 * The notification's Stop button calls `window.__mzStopAll`.
 */
type Bridge = { set(n: number): void };
const bridge = (): Bridge | undefined => (window as unknown as { MzKeepAlive?: Bridge }).MzKeepAlive;

export function startKeepAlive(): () => void {
  if (!bridge()) return () => {};
  const count = () => {
    const s = useApp.getState();
    return Object.keys(s.streamingByChat).length + Object.values(s.perspectiveStreamsByChat).reduce((a, m) => a + Object.keys(m).length, 0);
  };
  let last = -1;
  const push = (force = false) => {
    const n = count();
    if (n === last && !force) return;
    last = n;
    try { bridge()?.set(n); } catch { /* the shell went away */ }
  };
  (window as unknown as { __mzStopAll?: () => void }).__mzStopAll = () => {
    for (const id of Object.keys(useApp.getState().streamingByChat)) void useApp.getState().stopChat(id);
  };
  const unsub = useApp.subscribe(() => push());
  const beat = setInterval(() => { if (last > 0) push(true); }, 60_000);
  push();
  return () => { unsub(); clearInterval(beat); };
}

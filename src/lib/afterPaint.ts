/**
 * Once the frame being made now is on screen. For what a click does not have to wait for: a chat switch shows the chat
 * first and re-reads it after. A window that draws nothing (minimised) gets there by the clock, so nothing hangs on it.
 */
export function afterPaint(run: () => void): () => void {
  if (typeof requestAnimationFrame === "undefined") { run(); return () => {}; }
  const stop = () => { cancelAnimationFrame(frame); clearTimeout(soon); clearTimeout(late); };
  const go = () => { stop(); run(); };
  let soon: ReturnType<typeof setTimeout> | undefined;
  const late = setTimeout(go, 250);
  const frame = requestAnimationFrame(() => { soon = setTimeout(go); });
  return stop;
}

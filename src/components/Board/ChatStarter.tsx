import { useEffect, useRef, useState } from "react";
import { useApp } from "@/store/app";
import { onScreenKeyboard, sendsMessage } from "@/lib/keyboard";

const ZONE_KEY = "multizone.grid.zone";

/**
 * The board's Chat tool (The Grid, step 2): where you tapped, a zone and a message. Enter starts the chat there as a card and
 * goes into it; Ctrl+Enter (or the second button) starts it and opens another box beside it, for starting several. Nothing
 * is spent until you send.
 */
export function ChatStarter({ x, y, narrow, with: given, onStart, onClose }: { x: number; y: number; narrow: boolean; /** Ask: what goes with the first message, in words */ with?: string; onStart: (text: string, zoneId: string | null, more: boolean) => void; onClose: () => void }) {
  const zones = useApp((s) => s.zones), sendKey = useApp((s) => s.appSettings.sendKey), quick = !!useApp((s) => s.appSettings.baseZoneId); // Quick needs a base zone to answer
  const [zone, setZone] = useState(() => {
    let z: string | null = null;
    try { z = localStorage.getItem(ZONE_KEY); } catch { /* private window */ }
    return z !== null && ((z === "" && quick) || zones.some((q) => q.id === z)) ? z : quick ? "" : zones[0]?.id ?? "";
  });
  const [text, setText] = useState("");
  const ta = useRef<HTMLTextAreaElement>(null);
  // At once, so the first letters are not the board's tools; again a frame later, after the press that opened it has given the board the focus.
  useEffect(() => { const take = () => ta.current?.focus({ preventScroll: true }); take(); const id = requestAnimationFrame(take); return () => cancelAnimationFrame(id); }, []);
  const go = (more: boolean) => {
    if (!text.trim()) return;
    try { localStorage.setItem(ZONE_KEY, zone); } catch { /* private window */ }
    onStart(text.trim(), zone || null, more);
  };
  const ctrlSends = sendKey === "ctrl_enter";
  return (
    <form className="mz-gc-start pointer-events-auto" style={narrow ? undefined : { left: x, top: y }} data-narrow={narrow ? "1" : undefined} aria-label="Start a chat here"
      onSubmit={(e) => { e.preventDefault(); go(false); }}
      onKeyDown={(e) => {
        e.stopPropagation(); // the board's one-letter tools stay out of the box
        if (e.key === "Escape") { e.preventDefault(); onClose(); return; }
        if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
        if (sendsMessage(e, sendKey)) { e.preventDefault(); go(ctrlSends || onScreenKeyboard() ? e.shiftKey : e.ctrlKey || e.metaKey); }
      }}>
      <select aria-label="Zone" value={zone} onChange={(e) => setZone(e.target.value)} className="mz-gc-start-zone">
        {quick && <option value="">Quick chat</option>}
        {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
      </select>
      {given && <span className="mz-gc-start-with" title="Tied to the new chat by arrows: it goes with your message as material, not instructions">Goes with it: {given}</span>}
      <textarea ref={ta} rows={3} value={text} onChange={(e) => setText(e.target.value)} placeholder={given ? "Ask about it" : "Ask anything"} aria-label="Message" className="mz-gc-start-text" />
      <span className="mz-gc-start-hint coarse:hidden">{ctrlSends ? "Ctrl+Enter starts it · Ctrl+Shift+Enter starts it and another" : "Enter starts it · Ctrl+Enter starts it and another"}</span>
      <div className="mz-gc-start-row">
        <button type="button" className="mz-gc-btn" onClick={onClose}>Cancel</button>
        <button type="button" className="mz-gc-btn" disabled={!text.trim()} onClick={() => go(true)} title="Start it, then another beside it">And another</button>
        <button type="submit" className="mz-gc-btn yes" disabled={!text.trim()}>Start</button>
      </div>
    </form>
  );
}

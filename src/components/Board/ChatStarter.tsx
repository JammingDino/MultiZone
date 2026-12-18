import { useState } from "react";
import { useApp } from "@/store/app";

const ZONE_KEY = "multizone.grid.zone";

/**
 * The board's Chat tool (The Grid, step 2): where you tapped, a zone and a message. Enter starts the chat there as a card and
 * goes into it; Ctrl+Enter (or the second button) starts it and opens another box beside it, for starting several. Nothing
 * is spent until you send.
 */
export function ChatStarter({ x, y, narrow, onStart, onClose }: { x: number; y: number; narrow: boolean; onStart: (text: string, zoneId: string | null, more: boolean) => void; onClose: () => void }) {
  const zones = useApp((s) => s.zones), sendKey = useApp((s) => s.appSettings.sendKey);
  const [zone, setZone] = useState(() => { try { const z = localStorage.getItem(ZONE_KEY) ?? ""; return z === "" || zones.some((q) => q.id === z) ? z : ""; } catch { return ""; } });
  const [text, setText] = useState("");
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
        const mod = e.ctrlKey || e.metaKey;
        if (ctrlSends ? mod : !e.shiftKey) { e.preventDefault(); go(ctrlSends ? e.shiftKey : mod); }
      }}>
      <select aria-label="Zone" value={zone} onChange={(e) => setZone(e.target.value)} className="mz-gc-start-zone">
        <option value="">Quick chat</option>
        {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
      </select>
      <textarea autoFocus rows={3} value={text} onChange={(e) => setText(e.target.value)} placeholder="Ask anything" aria-label="Message" className="mz-gc-start-text" />
      <div className="mz-gc-start-row">
        <span className="mz-gc-start-hint">{ctrlSends ? "Ctrl+Enter starts it · Ctrl+Shift+Enter, another" : "Enter starts it · Ctrl+Enter, another"}</span>
        <button type="button" className="mz-gc-btn" onClick={onClose}>Cancel</button>
        <button type="button" className="mz-gc-btn" disabled={!text.trim()} onClick={() => go(true)} title="Start it, then another beside it">And another</button>
        <button type="submit" className="mz-gc-btn yes" disabled={!text.trim()}>Start</button>
      </div>
    </form>
  );
}

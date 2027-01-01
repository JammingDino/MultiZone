import { useEffect, useState } from "react";
import { Disclosure } from "@/components/common/Disclosure";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import type { ZoneSnapshot } from "@/lib/types";
import { DiffView } from "@/components/common/DiffView";
import { reportError } from "@/lib/reportError";
import { zoneById } from "@/lib/zoneById";
import { parseTools } from "@/lib/zoneTools";

const FIELD_LABELS: Record<string, string> = {
  systemPrompt: "Prompt", toolsEnabled: "Tools", toolConfig: "Tool settings", approvals: "Approvals",
  temperature: "Temperature", maxTokens: "Max tokens", topP: "Top P", thinkingEnabled: "Thinking",
  thinkingEffort: "Thinking effort", includeThinkingInContext: "Thinking in context", isLeader: "Leader",
  fallbackZoneId: "Fallback zone",
};

/**
 * "Zone edited since this chat started" (0.23.3): with zoneSnapshots "keep",
 * the chat runs on its zone as it was; this says the zone has moved on, what
 * changed, and offers the new setup.
 */
export function ZoneSnapshotNotice({ chatId, zoneId }: { chatId: string; zoneId: string | null | undefined }) {
  const keep = useApp((s) => s.appSettings.zoneSnapshots === "keep");
  const zoneUpdated = useApp((s) => zoneById(s, zoneId)?.updatedAt);
  const [snap, setSnap] = useState<ZoneSnapshot | null>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!keep || !zoneId) return setSnap(null);
    let live = true;
    api.getZoneSnapshot(chatId).then((s) => live && setSnap(s)).catch(() => {});
    return () => { live = false; };
  }, [chatId, zoneId, keep, zoneUpdated]);

  if (!snap?.stale) return null;
  const tools = (s: string) => new Set(parseTools(s)); // a list that can't be read is empty, not a crash
  const update = () => {
    setBusy(true);
    api.refreshZoneSnapshot(chatId).then(setSnap).catch(reportError("Couldn't update the chat's zone")).finally(() => setBusy(false));
  };

  return (
    <div data-zone-snapshot-notice className="mx-auto mt-2 flex w-fit max-w-[calc(100%-2rem)] shrink-0 flex-col rounded-2xl border border-[var(--color-border)] bg-[var(--color-panel)] text-xs text-[var(--color-text-muted)] shadow-sm">
      <div className="flex items-center gap-2 py-1 pl-3 pr-1">
        <button onClick={() => setOpen(!open)} className="flex items-center gap-1 hover:text-[var(--color-text)]" aria-expanded={open}>
          <Disclosure open={open} size={12} />
          Zone edited since this chat started
        </button>
        <button onClick={update} disabled={busy} className="rounded-full px-2 py-0.5 text-[var(--color-accent)] hover:bg-[var(--color-hover)] disabled:opacity-50">
          Use the zone's current setup
        </button>
      </div>
      {open && (
        <div className="flex max-w-2xl flex-col gap-2 border-t border-[var(--color-border)] p-3">
          <div>Changed: {snap.changed.map((f) => FIELD_LABELS[f] ?? f).join(", ")}</div>
          {snap.changed.includes("toolsEnabled") && <ToolChanges was={tools(snap.snapshot.toolsEnabled)} now={tools(snap.current?.toolsEnabled ?? "[]")} />}
          {snap.promptDiff && <DiffView diff={snap.promptDiff} maxHeight="max-h-[15rem]" />}
        </div>
      )}
    </div>
  );
}

function ToolChanges({ was, now }: { was: Set<string>; now: Set<string> }) {
  const added = [...now].filter((t) => !was.has(t));
  const removed = [...was].filter((t) => !now.has(t));
  return (
    <div className="flex flex-col gap-0.5">
      {added.length > 0 && <div>Tools added: {added.join(", ")}</div>}
      {removed.length > 0 && <div>Tools removed: {removed.join(", ")}</div>}
    </div>
  );
}

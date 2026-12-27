import { useRef, useState } from "react";
import { ChevronDown, Check, Plus, X, Layers, Zap, Brain, Loader2, Crown } from "lucide-react";
import { useApp } from "@/store/app";
import { getZoneIcon } from "@/lib/zoneIcons";
import { CHROME_ACTIVE, CHROME_QUIET, HEADER_CHEVRON, HEADER_ICON } from "@/lib/chrome";
import { Popover } from "@/components/common/Popover";
import { useZoneModel } from "@/lib/useZoneModel";
import { agentsChipLabel, zoneAgentsMode } from "@/lib/agentsMode";
import { useZoneById } from "@/lib/zoneById";
import { reportError } from "@/lib/reportError";
import type { ChatZone } from "@/lib/types";

type RoutingState =
  | { status: "routing" }
  | { status: "done"; zoneId: string; zoneName: string }
  | null;

const NONE: ChatZone[] = [];

interface Props {
  chatId: string;
  currentZoneId: string | null;
  smartRouting: boolean;
  routingState?: RoutingState;
}

export function ZonePicker({ chatId, currentZoneId, smartRouting, routingState }: Props) {
  const zoneModel = useZoneModel();
  const zones = useApp((s) => s.zones), zoneOf = useZoneById();
  const setChatZone = useApp((s) => s.setChatZone);
  const setChatSmart = useApp((s) => s.setChatSmart);
  const openZoneEditor = useApp((s) => s.openZoneEditor);
  const [open, setOpen] = useState(false);
  const buttonRef = useRef<HTMLButtonElement>(null);

  // Side by side: the others that answer every message here too.
  const others = useApp((s) => s.chatZonesByChat[chatId]) ?? NONE;
  const removePerspectiveZone = useApp((s) => s.removePerspectiveZone);
  const alsoNames = others.map((o) => zoneOf(o.zoneId)?.name).filter(Boolean).join(", ");

  const current = zoneOf(currentZoneId) ?? null;
  const CurrentIcon = getZoneIcon(current?.icon);
  const currentColor = current?.accentColor ?? null;

  // The zone the router picked last turn (null while idle or routing).
  const routedZone =
    smartRouting && routingState?.status === "done"
      ? (zoneOf(routingState.zoneId) ?? null)
      : null;
  const RoutedIcon = getZoneIcon(routedZone?.icon);

  // Sub-agents only when asked (0.24): say so, and whether the latest message asked.
  const agentsDefault = useApp((s) => s.appSettings.agentsDefault);
  const asked = useApp((s) => {
    const msgs = s.messagesByChat[chatId] ?? [];
    for (let i = msgs.length - 1; i >= 0; i--) {
      if (msgs[i].role === "user" && !msgs[i].zoneId) return Boolean(msgs[i].agentsAsked);
    }
    return false;
  });
  const answering = routedZone ?? (smartRouting ? null : current);
  const agentsNote =
    answering && !answering.isLeader ? agentsChipLabel(zoneAgentsMode(answering.toolConfig, agentsDefault), asked) : null;

  const label =
    smartRouting && routingState?.status === "routing"
      ? "Routing…"
      : routedZone
        ? `Smart → ${routedZone.name}`
        : smartRouting
          ? "Smart chat"
          : current
            ? current.name
            : "Quick chat";

  async function pick(zoneId: string | null) {
    setOpen(false);
    if (zoneId !== currentZoneId || smartRouting) {
      await setChatZone(chatId, zoneId);
    }
  }

  async function pickSmart() {
    setOpen(false);
    if (!smartRouting) {
      await setChatSmart(chatId, true);
    }
  }

  return (
    <>
      <button
        ref={buttonRef}
        onClick={() => setOpen((v) => !v)}
        // A menu button: Enter and Space as any button, and the arrows too.
        onKeyDown={(e) => { if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !open) { e.preventDefault(); setOpen(true); } }}
        aria-haspopup="menu"
        aria-expanded={open}
        className={`flex min-w-0 max-w-full items-center gap-1.5 rounded px-1.5 py-0.5 text-xs ${open ? CHROME_ACTIVE : CHROME_QUIET}`}
        // Names the zone: a narrow pane shows its icon alone.
        title={`Zone: ${label}${alsoNames ? `, side by side with ${alsoNames}` : ""} — click to change`}
      >
        {smartRouting && routingState?.status === "routing" ? (
          <Loader2 size={HEADER_ICON} className="animate-spin text-[var(--color-accent)]" />
        ) : routedZone ? (
          // Show the routed zone's own icon + color so it's visually distinct
          <span
            className="flex h-[1.125rem] w-[1.125rem] items-center justify-center rounded"
            style={{ background: routedZone.accentColor ?? "var(--color-accent)" }}
          >
            <RoutedIcon size={11} color="white" />
          </span>
        ) : smartRouting ? (
          <Brain size={HEADER_ICON} className="text-[var(--color-accent)]" />
        ) : current ? (
          <span
            className="flex h-[1.125rem] w-[1.125rem] items-center justify-center rounded"
            style={{ background: currentColor ?? "var(--color-accent)" }}
          >
            <CurrentIcon size={11} color="white" />
          </span>
        ) : (
          <Zap size={HEADER_ICON} className="text-[var(--color-accent)]" />
        )}
        {/* The zone's name, and only its name. The model id used to be appended,
            which made the widest control in the header the one carrying the least
            actionable text — a 30-character id you cannot do anything about from
            here. It is still on the name's tooltip, on every row of the menu
            below, and in the zone editor. */}
        <span
          className="mz-zone-label max-w-[10rem] truncate"
          title={current && !smartRouting ? `${current.name} · ${current.model}` : label}
        >
          {label}
        </span>
        {others.length > 0 && <span className="shrink-0 text-[var(--color-text-muted)]">+{others.length}</span>}
        {agentsNote && (
          <span
            className={`mz-zone-note min-w-0 truncate text-2xs ${asked ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}
            title={asked ? "Your last message asked for sub-agents, so this answer may start them" : "This zone starts sub-agents only when a message asks (/agents)"}
          >
            {agentsNote}
          </span>
        )}
        <ChevronDown size={HEADER_CHEVRON} className="mz-zone-chev shrink-0" />
      </button>

      <Popover
        open={open}
        onClose={() => setOpen(false)}
        anchorRef={buttonRef}
        align="end"
        className="min-w-[16.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg"
      >
        <div role="menu" aria-label="Zone">
          <button
            onClick={() => pick(null)}
            role="menuitemradio"
            aria-checked={!smartRouting && currentZoneId === null}
            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
          >
            <div className="flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--color-panel-hover)]">
              <Zap size={11} className="text-[var(--color-accent)]" />
            </div>
            <div className="flex-1">
              <div>Quick chat</div>
              <div className="text-xs text-[var(--color-text-muted)]">No zone · default model</div>
            </div>
            {!smartRouting && currentZoneId === null && <Check size={12} className="text-[var(--color-accent)]" />}
          </button>
          <button
            onClick={pickSmart}
            role="menuitemradio"
            aria-checked={smartRouting}
            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
          >
            <div className="flex h-5 w-5 shrink-0 items-center justify-center rounded bg-[var(--color-panel-hover)]">
              <Brain size={11} className="text-[var(--color-accent)]" />
            </div>
            <div className="flex-1">
              <div>Smart chat</div>
              <div className="text-xs text-[var(--color-text-muted)]">Router picks the best zone per message</div>
            </div>
            {smartRouting && <Check size={12} className="text-[var(--color-accent)]" />}
          </button>
          <div className="my-1 border-t border-[var(--color-border)]" />
          {zones.map((z) => {
            const active = z.id === currentZoneId;
            const ZoneIcon = getZoneIcon(z.icon);
            const color = z.accentColor ?? "var(--color-accent)";
            return (
              <button
                key={z.id}
                onClick={() => pick(z.id)}
                role="menuitemradio"
                aria-checked={!smartRouting && active}
                className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]"
              >
                <div
                  className="flex h-5 w-5 shrink-0 items-center justify-center rounded"
                  style={{ background: color }}
                >
                  <ZoneIcon size={11} color="white" />
                </div>
                <div className="flex-1">
                  <div className="flex items-center gap-1">
                    {z.name}
                    {z.isLeader && <Crown size={11} className="text-amber-500" />}
                  </div>
                  <div className="text-xs text-[var(--color-text-muted)]">{zoneModel(z)}</div>
                </div>
                {active && (
                  <Check size={12} className="text-[var(--color-accent)]" />
                )}
              </button>
            );
          })}
          <div className="my-1 border-t border-[var(--color-border)]" />
          {others.map((o) => (
            <button
              key={o.zoneId}
              onClick={() => { setOpen(false); void removePerspectiveZone(chatId, o.zoneId).catch(reportError("Couldn't take that zone out")); }}
              role="menuitem"
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            >
              <X size={12} />
              Stop asking {zoneOf(o.zoneId)?.name ?? "the other zone"} too
            </button>
          ))}
          <button
            onClick={() => {
              setOpen(false);
              openZoneEditor(null);
            }}
            role="menuitem"
            className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
          >
            <Plus size={12} />
            New zone…
          </button>
          {current && (
            <button
              onClick={() => {
                setOpen(false);
                openZoneEditor(current.id);
              }}
              role="menuitem"
              className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
            >
              <Layers size={12} />
              Edit "{current.name}"
            </button>
          )}
        </div>
      </Popover>
    </>
  );
}

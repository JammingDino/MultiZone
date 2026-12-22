import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, Loader2, X } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { CHROME_ACTIVE, CHROME_OUTLINED } from "@/lib/chrome";
import { resolveBaseProvider, resolveBaseModel } from "@/lib/baseZone";
import { openConnections } from "@/lib/connections";
import { setUi, usePersistentValue } from "@/lib/uiState";
import { chats, pickSeveral, type ModelRef } from "@/components/Onboarding/pick";
import { Popover } from "@/components/common/Popover";

/** Side by side, wherever it is opened from: a new chat with its models in the box. */
export function startSideBySide() {
  const s = useApp.getState();
  s.setResearchArmed(false);
  setUi("home.start", "side");
  s.triggerNewChat(null);
  void s.setActiveChat(null);
  s.focusComposer();
}

/** Each provider's models as last listed, so coming back to the screen doesn't wait for them again. */
const listed = new Map<string, string[]>();

/**
 * The models a side-by-side chat asks: two picked for you from what is connected, and your own choice
 * remembered (the `ui` row's `home.models`). The lists come in as each provider answers; `looking` until all have.
 */
export function useSideModels(on: boolean) {
  const providers = useApp((s) => s.providers);
  const zones = useApp((s) => s.zones);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const [kept, setKept] = usePersistentValue("home.models");
  const [, came] = useState(0);
  const [looking, setLooking] = useState(true);
  useEffect(() => {
    if (!on) return;
    let live = true;
    setLooking(true);
    void Promise.all(providers.map((p) => api.fetchModels(p.id).then((l) => { listed.set(p.id, l); if (live) came((n) => n + 1); }, () => {}))).then(() => live && setLooking(false));
    return () => { live = false; };
  }, [on, providers]);

  const withModels = providers.map((p) => ({ ...p, models: listed.get(p.id) }));
  const usualProvider = resolveBaseProvider(providers, zones, baseZoneId);
  const usualModel = resolveBaseModel(providers, zones, baseZoneId);
  const mine = (Array.isArray(kept) ? kept : []).filter((m): m is ModelRef => typeof m?.providerId === "string" && typeof m?.model === "string");
  const models = pickSeveral(mine, usualProvider && usualModel ? { providerId: usualProvider.id, model: usualModel } : null, withModels);
  return { models, set: setKept as (m: ModelRef[]) => void, providers: withModels, looking };
}
export type SideModels = ReturnType<typeof useSideModels>;

const CHIP = "flex min-w-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-xs coarse:py-2";
const shortName = (m: string) => m.split("/").pop() || m;

/** The models that will answer, as chips in the box: press one to change it, add as many as you like. */
export function SideFields({ side }: { side: SideModels }) {
  const { models, set } = side;
  if (models.length === 0) return null;
  return (
    <div data-side-models="" className="flex min-w-0 flex-wrap items-center gap-1.5">
      {models.map((m, i) => (
        <ModelChip key={`${m.providerId} ${m.model}`} side={side} value={m} label={shortName(m.model)}
          onPick={(n) => set(models.map((x, j) => (j === i ? n : x)))}
          onRemove={models.length > 2 ? () => set(models.filter((_, j) => j !== i)) : undefined} />
      ))}
      {models.length > 1 && <ModelChip side={side} label={models.length === 2 ? "Add a third" : "Add another"} onPick={(n) => set([...models, n])} />}
    </div>
  );
}

/** Under the box when there is nothing to compare yet. */
export function OnlyOneModel({ side }: { side: SideModels }) {
  const { models, looking, providers } = side;
  if (models.length !== 1 || !providers.length) return null;
  return (
    <div role="status" className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-2 px-1 text-xs text-[var(--color-text-muted)]">
      {looking ? (
        <span className="flex items-center gap-1.5"><Loader2 size={12} className="animate-spin" /> Looking for a second model…</span>
      ) : (
        <>
          <span>You have one model, {shortName(models[0].model)}. Add another and both answer side by side.</span>
          <button type="button" onClick={() => openConnections("models")} className={`${CHIP} shrink-0 ${CHROME_OUTLINED}`}>Connect a model</button>
        </>
      )}
    </div>
  );
}

function ModelChip({ side, value, label, onPick, onRemove }: {
  side: SideModels; value?: ModelRef; label: string; onPick: (m: ModelRef) => void; onRemove?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const btn = useRef<HTMLButtonElement>(null), search = useRef<HTMLInputElement>(null);
  const close = useCallback(() => { setOpen(false); setQuery(""); }, []);
  const provider = side.providers.find((p) => p.id === value?.providerId);
  const groups = useMemo(() => {
    const q = query.trim().toLowerCase();
    return side.providers.map((p) => {
      const names = [...new Set([...(p.defaultModel ? [p.defaultModel] : []), ...(p.models ?? []).filter(chats)])];
      return { id: p.id, name: p.name, models: names.filter((m) => !q || `${m} ${p.name}`.toLowerCase().includes(q)) };
    }).filter((g) => g.models.length);
  }, [side.providers, query]);
  const total = side.providers.reduce((n, p) => n + (p.models?.length ?? 1), 0);
  const taken = (id: string, m: string) => side.models.some((x) => x.providerId === id && x.model === m);
  // Long lists are drawn up to here; typing narrows them.
  let room = 80;
  return (
    <span className="flex min-w-0 max-w-full items-center">
      <button ref={btn} type="button" aria-haspopup="dialog" aria-expanded={open} onClick={() => (open ? close() : setOpen(true))}
        title={value ? `${value.model}${provider ? ` on ${provider.name}` : ""}: press to change` : "One more model to answer beside these"}
        className={`${CHIP} ${open ? CHROME_ACTIVE : CHROME_OUTLINED}`}>
        <span className={`min-w-0 truncate ${value ? "font-medium text-[var(--color-text)]" : ""}`}>{label}</span>
        {value && <ChevronDown size={12} className="shrink-0" />}
      </button>
      {onRemove && (
        <button type="button" onClick={onRemove} aria-label={`Leave out ${label}`} title={`Leave out ${label}`}
          className="flex shrink-0 items-center justify-center rounded-full p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-10 coarse:min-w-10">
          <X size={12} />
        </button>
      )}
      <Popover open={open} onClose={close} anchorRef={btn} side="top" align="start" zIndex={30}
        className="flex max-h-80 w-72 max-w-[calc(100vw-1rem)] flex-col rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg">
        <div role="dialog" aria-label={value ? "Change this model" : "Add a model"}>
          {total > 8 && (
            <div className="sticky top-0 z-10 bg-[var(--color-panel)] px-2 pb-1 pt-1">
              <input ref={search} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Find a model" aria-label="Find a model"
                onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); const hit = groups.flatMap((g) => g.models.map((model) => ({ providerId: g.id, model }))).find((m) => !taken(m.providerId, m.model)); if (hit) { onPick(hit); close(); } } }}
                className="w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-sm outline-none focus:border-[var(--color-accent)] coarse:min-h-10" />
            </div>
          )}
          {groups.map((g) => {
            const shown = g.models.slice(0, Math.max(0, room));
            room -= shown.length;
            return shown.length > 0 && (
              <div key={g.id} role="group" aria-label={g.name}>
                <div className="px-3 pb-0.5 pt-1.5 text-2xs font-medium text-[var(--color-text-muted)]">{g.name}</div>
                {shown.map((m) => {
                  const me = value?.providerId === g.id && value.model === m;
                  return (
                    <button key={m} type="button" disabled={!me && taken(g.id, m)} aria-pressed={me} onClick={() => { onPick({ providerId: g.id, model: m }); close(); }}
                      className="flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm hover:bg-[var(--color-panel-hover)] disabled:cursor-default disabled:opacity-45 coarse:min-h-10">
                      <span className="min-w-0 flex-1 truncate">{m}</span>
                      {(me || taken(g.id, m)) && <Check size={12} className="shrink-0 text-[var(--color-accent)]" />}
                    </button>
                  );
                })}
              </div>
            );
          })}
          {groups.length === 0 && <div className="px-3 py-2 text-xs text-[var(--color-text-muted)]">{side.looking ? "Looking at your models…" : "No model by that name."}</div>}
          {groups.length > 0 && room <= 0 && <div className="px-3 py-1.5 text-2xs text-[var(--color-text-muted)]">Type to find the rest.</div>}
          <div className="my-1 border-t border-[var(--color-border)]" />
          <button type="button" onClick={() => { close(); openConnections("models"); }}
            className="flex w-full items-center px-3 py-1.5 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:min-h-10">
            Connect another model…
          </button>
        </div>
      </Popover>
    </span>
  );
}

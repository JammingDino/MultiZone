import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowRight, Loader2, Monitor, RefreshCw } from "lucide-react";
import * as api from "@/lib/tauri";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { OptionCards } from "@/components/Settings/controls";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { pickModel, sortFound, type Found } from "./pick";

const plural = (n: number) => `${n} ${n === 1 ? "model" : "models"}`;
const listed = (names: string[]) => new Intl.ListFormat("en", { type: "conjunction" }).format(names);
const usable = (found: Found[] | null) => sortFound(found ?? []).ready.length > 0;

/**
 * Model servers running on this computer, looked for once the first screen is up, and again whenever the window
 * comes back to the front until one can be used. `found` is null while the first look is out.
 */
export function useOnThisComputer(on: boolean) {
  const [found, setFound] = useState<Found[] | null>(on ? null : []);
  const [looking, setLooking] = useState(on);
  const out = useRef(false);
  const look = useCallback(async (asked: boolean) => {
    if (out.current) return;
    out.current = true;
    if (asked) setLooking(true);
    const [now] = await Promise.all([
      api.findLocalServices().catch(() => [] as Found[]),
      // A press on Look again has to show that it did something; the answer takes a millisecond.
      new Promise((r) => setTimeout(r, asked ? 400 : 0)),
    ]);
    out.current = false;
    setFound(now);
    setLooking(false);
  }, []);
  useEffect(() => { if (on) void look(false); }, [on, look]);
  const done = usable(found);
  useEffect(() => {
    if (!on || done) return;
    const back = () => { if (document.visibilityState === "visible") void look(false); };
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => { window.removeEventListener("focus", back); document.removeEventListener("visibilitychange", back); };
  }, [on, done, look]);
  return { found, looking, look: () => void look(true) };
}

export function OnThisComputer({ here, busy, onStart, onKey }: {
  here: ReturnType<typeof useOnThisComputer>;
  busy: boolean;
  /** Connect these servers, the first of them as the default, on this model. */
  onStart: (servers: Found[], model: string) => void;
  onKey: (name: string, url: string) => void;
}) {
  const { found, looking, look } = here;
  const { ready, stuck } = sortFound(found ?? []);
  const [picked, setPicked] = useState("");
  const [typed, setTyped] = useState<Record<string, string>>({});
  const server = ready.find((f) => f.url === picked) ?? ready[0];
  const model = server ? typed[server.url] ?? pickModel(server.models) ?? "" : "";

  const again = (
    <button type="button" onClick={look} disabled={looking || busy}
      className="flex shrink-0 items-center gap-1.5 rounded px-1.5 py-1 text-xs text-[var(--color-accent)] hover:underline disabled:opacity-60 disabled:hover:no-underline coarse:min-h-10">
      <RefreshCw size={12} className={looking ? "animate-spin motion-reduce:animate-none" : ""} /> {looking ? "Looking…" : "Look again"}
    </button>
  );

  return (
    <section aria-label="On this computer" data-found={found ? ready.length : "looking"} className="flex flex-col gap-3">
      {server ? (
        <>
          <div className="flex items-center justify-between gap-2">
            <h2 className="min-w-0 text-sm font-medium" role="status">
              {ready.length === 1 ? `${server.name} found, ${plural(server.models.length)}` : `${listed(ready.map((f) => f.name))} found`}
            </h2>
            {again}
          </div>
          {ready.length > 1 && (
            <div>
              <OptionCards value={server.url} onChange={setPicked} options={ready.map((f) => [f.url, f.name, plural(f.models.length)] as const)} />
              <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">{ready.length === 2 ? "Both are" : "All are"} connected. You start with the one you pick.</p>
            </div>
          )}
          <label className="block">
            <div className="mb-1 text-xs text-[var(--color-text-muted)]">Model to start with</div>
            <ModelCombobox key={server.url} value={model} onChange={(m) => setTyped({ ...typed, [server.url]: m })} options={server.models} className="ob-input" />
          </label>
          <button type="button" disabled={busy || !model.trim()} onClick={() => onStart([server, ...ready.filter((f) => f !== server)], model.trim())}
            className={`flex min-h-10 items-center justify-center gap-1.5 rounded px-4 py-2 text-sm ${PRIMARY_ACTION}`}>
            {busy ? <Loader2 size={14} className="animate-spin" /> : <ArrowRight size={14} />}
            Start chatting
          </button>
        </>
      ) : (
        <div className="flex items-start justify-between gap-3">
          <p role="status" className="flex min-w-0 items-start gap-2 py-1 text-xs leading-relaxed text-[var(--color-text-muted)]">
            <Monitor size={14} className="mt-0.5 shrink-0" />
            <span>
              {!found ? "Looking for models on this computer…"
                : stuck.length ? "A model server is running here, but it needs one more thing."
                : "No model server is running on this computer. Start Ollama or LM Studio and it shows up here, or use one of these."}
            </span>
          </p>
          {found && again}
        </div>
      )}
      {stuck.map((f) => (
        <div key={f.url} className="flex items-center justify-between gap-3 rounded-md border border-[var(--color-border)] px-3 py-2 text-xs leading-relaxed">
          <p className="min-w-0">
            {f.why === "key" ? <><b className="font-medium">{f.name}</b> wants a key. Look for it in that program's settings.</>
              : <><b className="font-medium">{f.name}</b> {f.why === "empty" ? "is running, with no models yet." : "only has models for search, not for chat."} <GetOne name={f.name} /></>}
          </p>
          {f.why === "key" && (
            <button type="button" onClick={() => onKey(f.name, f.url)} disabled={busy}
              className="shrink-0 rounded border border-[var(--color-border)] px-2.5 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-10">
              Add its key
            </button>
          )}
        </div>
      ))}
    </section>
  );
}

/** How to get a first model, for the servers most people run. */
function GetOne({ name }: { name: string }) {
  if (name === "Ollama") return <>In a terminal, run <code className="select-all rounded bg-[var(--color-panel-hover)] px-1 py-0.5 font-mono">ollama pull llama3.2</code> (a 2 GB download), then look again.</>;
  if (name === "LM Studio") return <>Download a chat model in LM Studio, then look again.</>;
  return <>Add a chat model in that program, then look again.</>;
}

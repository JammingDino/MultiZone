import { HelpLink } from "@/components/common/HelpModal";
import { useEffect, useRef, useState } from "react";
import { ConfirmDelete } from "@/components/common/ConfirmDelete";
import { EmptyState } from "@/components/common/EmptyState";
import { Plug, Plus, Trash2, RefreshCw, ChevronRight, Search } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import { useShallow } from "zustand/react/shallow";
import * as api from "@/lib/tauri";
import { changeZone } from "@/lib/changeZone";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { MediaInputs } from "@/components/common/VisionOverrideSelect";
import { resolveBaseProvider } from "@/lib/baseZone";
import { PROVIDER_PRESETS, presetForBaseUrl, type ProviderPreset } from "@/lib/providerPresets";
import type { Provider } from "@/lib/types";
import { errorText, rawError } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { useNewDraft } from "@/lib/kept";
import { goneIsDone } from "@/lib/goneIsDone";
import { wholeNumber } from "@/lib/wholeNumber";
import { keepInStep, keepKeys } from "@/lib/rebase";
import { keyOf } from "@/lib/boardLive";
import { ProblemNote } from "../ProblemNote";
import { withScheme } from "@/lib/connect";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { ErrorNote } from "@/components/common/ErrorNote";
import { Field } from "../controls";

export function ProvidersTab() {
  const { providers, refreshProviders } = useApp(
    useShallow((s) => ({ providers: s.providers, refreshProviders: s.refreshProviders })),
  );
  const zones = useApp((s) => s.zones);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const [openId, setOpenId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [filter, setFilter] = useState("");

  // There is no separate "default provider" setting (0.9.9) — the base zone in
  // Settings → Chat names one, and that is the provider everything falls back
  // to. Shown here so the Providers list still says which one that is.
  const baseProvider = resolveBaseProvider(providers, zones, baseZoneId);

  // Zones made before 0.20 pin the provider they were installed on. Moving
  // them to "follow the chat" is the one-step version of re-pointing each by
  // hand when a provider is added. The base zone keeps its pin: it is what the
  // rest follow.
  const refreshZones = useApp((s) => s.refreshZones);
  const pinned = zones.filter((z) => z.providerId && z.id !== baseZoneId);
  const [confirmFollow, setConfirmFollow] = useState(false);
  const [following, setFollowing] = useState(false);
  async function followTheChat() {
    setFollowing(true);
    try {
      for (const z of pinned) await changeZone(z, () => ({ providerId: null, model: "" }));
    } catch (e) {
      reportError("Couldn't unpin every zone")(e);
    } finally {
      await refreshZones().catch(() => {});
      setFollowing(false);
      setConfirmFollow(false);
    }
  }

  // A list of a dozen endpoints is a list you scroll rather than read, and the
  // editor used to open above it — so clicking the ninth provider scrolled the
  // one you wanted off the top. Rows are one line each and open in place, and a
  // filter appears once there are enough of them to be worth filtering.
  const q = filter.trim().toLowerCase();
  const shown = q
    ? providers.filter(
        (p) =>
          p.id === openId || // or renaming one closed its form under the words
          p.name.toLowerCase().includes(q) ||
          p.baseUrl.toLowerCase().includes(q) ||
          (p.defaultModel ?? "").toLowerCase().includes(q),
      )
    : providers;

  return (
    <>
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-[14rem] flex-1">
        <h3 className="text-sm font-medium">Providers <HelpLink topic="local-models" openHelp={(t) => useApp.getState().openHelp(t)} /></h3>
      <p className="mt-0.5 text-2xs text-[var(--color-text-muted)]">The services and programs your models come from. Open one to change its key or model.</p>
        </div>
        <button
          onClick={() => { setOpenId(null); setAdding(true); }}
          className="flex shrink-0 items-center gap-1 whitespace-nowrap rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Plus size={12} /> Add provider
        </button>
      </div>

      {providers.length > 1 && pinned.length > 0 && (
        <div className="mb-3 flex flex-wrap items-center gap-2 rounded border border-[var(--color-border)] px-3 py-2 text-xs">
          <span className="text-[var(--color-text-muted)]">
            {pinned.length} zone{pinned.length === 1 ? " pins" : "s pin"} a provider, so {pinned.length === 1 ? "it ignores" : "they ignore"} the model a chat picks.
          </span>
          <button
            onClick={() => (confirmFollow ? void followTheChat() : setConfirmFollow(true))}
            disabled={following}
            title="Zones then use the base zone's model unless a chat picks another."
            className="ml-auto rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
          >
            {confirmFollow ? `Unpin ${pinned.length} — sure?` : "Make them follow the chat"}
          </button>
        </div>
      )}

      {providers.length > 5 && (
        <div className="relative mb-2">
          <Search
            size={12}
            className="pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 text-[var(--color-text-muted)]"
          />
          <input
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Filter providers"
            className="input !pl-7 text-xs"
          />
        </div>
      )}

      {adding && (
        <ProviderForm
          value={{ name: "", baseUrl: "", apiKey: "" }}
          onClose={() => setAdding(false)}
          onDeleted={async () => { await refreshProviders(); setAdding(false); }}
        />
      )}

      <div className="flex flex-col gap-1">
        {shown.map((p) => {
          const open = openId === p.id;
          return (
            <div
              key={p.id}
              className={`rounded border bg-[var(--color-bg)] ${
                open ? "border-[var(--color-accent)]" : "border-[var(--color-border)]"
              }`}
            >
              <button
                aria-expanded={open} onClick={() => setOpenId(open ? null : p.id)}
                className="flex w-full items-center gap-2 px-3 py-2 coarse:min-h-10 text-left text-sm hover:text-[var(--color-accent)]"
              >
                <ChevronRight
                  size={12}
                  className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "rotate-90" : ""}`}
                />
                <span className="min-w-0 truncate font-medium">{p.name}</span>
                <span className="truncate text-xs text-[var(--color-text-muted)]">{p.baseUrl}</span>
                <span className="ml-auto min-w-0 max-w-[40%] shrink-0 truncate font-mono text-2xs text-[var(--color-text-muted)]">
                  {p.defaultModel || ""}
                </span>
              </button>
              {open && (
                <div className="border-t border-[var(--color-border)] p-3">
                  <ProviderForm
                    value={p}
                    onClose={() => setOpenId(null)}
                    onDeleted={async () => { await refreshProviders(); setOpenId(null); }}
                  />
                </div>
              )}
            </div>
          );
        })}
        {providers.length === 0 && !adding && (
          <EmptyState icon={<Plug size={16} />} title="No providers yet" className="rounded-lg border border-dashed border-[var(--color-border)]">
            Add one to get started.
          </EmptyState>
        )}
        {providers.length > 0 && shown.length === 0 && (
          <div className="p-4 text-center text-xs text-[var(--color-text-muted)]">
            Nothing matches “{filter}”.
          </div>
        )}
      </div>

      {baseProvider && (
        <p className="mt-4 text-xs text-[var(--color-text-muted)]">
          Everything falls back to <span className="font-medium text-[var(--color-text)]">{baseProvider.name}</span>,
          the provider behind your base zone (Settings → Chat).
        </p>
      )}
    </>
  );
}

// ─── Appearance ───────────────────────────────────────────────────────────────

/** A provider as the form would send it unedited, or a space at an end counts as typed. */
const asSent = (p: Partial<Provider>) => ({
  name: (p.name ?? "").trim(),
  baseUrl: withScheme(p.baseUrl ?? ""),
  apiKey: p.apiKey?.trim() || null,
  defaultModel: p.defaultModel?.trim() || null,
  maxParallel: p.maxParallel ?? null,
});
const stored = (p: Provider) => ({ ...asSent(p), id: p.id, updatedAt: p.updatedAt });

/**
 * The provider editor, which saves itself.
 *
 * It used to autosave only once a provider existed, and existing meant having
 * pressed "Add provider" — so a new provider could not be tested until it had
 * been saved, and the one thing you want to do with an endpoint and a key you
 * just typed is find out whether they work. A name and a base URL is enough to
 * be a provider, so as soon as both are filled the row is written and the form
 * carries on editing it. There is no save button in either direction.
 */
export function ProviderForm({ value, onClose, onDeleted, onConnected }: {
  value: Partial<Provider>;
  onClose: () => void;
  onDeleted: () => void;
  /** Settings → Connections adds one this way: nothing is saved or sent until Connect, which tests it. */
  onConnected?: (id: string, models: string[]) => void;
}) {
  const refreshProviders = useApp((s) => s.refreshProviders);
  const [id, setId] = useState<string | null>(value.id ?? null);
  const providers = useApp((s) => s.providers);
  const [words, keepNew] = useNewDraft<Partial<Provider> & { makes?: string }>("provider", value);
  // Its last press did add it, though no answer came: with nothing typed since, the form starts afresh.
  const [start] = useState(() => (providers.some((p) => p.id === words.makes && keyOf(asSent(p)) === keyOf(asSent({ ...p, ...words }))) ? value : words));
  const newId = useRef((start as typeof words).makes ?? crypto.randomUUID());
  const [name, setName] = useState(start.name ?? "");
  const [baseUrl, setBaseUrl] = useState(start.baseUrl ?? "");
  const [apiKey, setApiKey] = useState(start.apiKey ?? "");
  useEffect(() => { if (onConnected) keepNew(id ? null : { name, baseUrl, apiKey, makes: newId.current }); }, [id, name, baseUrl, apiKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const [defaultModel, setDefaultModel] = useState(value.defaultModel ?? "");
  const [maxParallel, setMaxParallel] = useState(value.maxParallel == null ? "" : String(value.maxParallel));
  const [models, setModels] = useState<string[]>([]);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<string | null>(null);
  // Why the last autosave failed — a duplicate name, say — until one succeeds.
  const [saveError, setSaveError] = useState<unknown>(null);
  const [presetId, setPresetId] = useState<string | null>(null);

  // Auto-load the model list when editing an existing provider.
  useEffect(() => {
    if (!value.id) return;
    let cancelled = false;
    setTesting(true);
    setTestResult(null);
    api.fetchModels(value.id)
      .then((list) => {
        if (cancelled) return;
        setModels(list);
        setTestResult(`Found ${list.length} model${list.length === 1 ? "" : "s"}.`);
      })
      .catch((e: any) => { if (!cancelled) setTestResult(errorText(e)); })
      .finally(() => { if (!cancelled) setTesting(false); });
    return () => { cancelled = true; };
  }, [value.id]);

  // Blank is automatic. What can't be read leaves the stored number as it is: the box says so.
  const badParallel = !!maxParallel.trim() && wholeNumber(maxParallel) === null;
  const form = () => asSent({ name, baseUrl, apiKey, defaultModel, maxParallel: maxParallel.trim() ? wholeNumber(maxParallel) ?? useApp.getState().providers.find((p) => p.id === id)?.maxParallel ?? null : null });
  // A change made elsewhere comes into the form, under what is typed and not saved yet (the next save would undo it).
  const [kept, setKept] = useState(false);
  const [step] = useState(() => keepInStep<ReturnType<typeof asSent>>(keepKeys(["apiKey"], ["baseUrl"], () => setKept(true))));
  const saved = useApp((s) => s.providers.find((p) => p.id === id));
  useEffect(() => {
    const mine = form(), now = step.arrived(saved ? stored(saved) : null, form);
    if (!now) return;
    // Only what is new: the rest may be half typed.
    if (now.name !== mine.name) setName(now.name);
    if (now.baseUrl !== mine.baseUrl) setBaseUrl(now.baseUrl);
    if (now.apiKey !== mine.apiKey) setApiKey(now.apiKey ?? "");
    if (now.defaultModel !== mine.defaultModel) setDefaultModel(now.defaultModel ?? "");
    if (now.maxParallel !== mine.maxParallel) setMaxParallel(now.maxParallel == null ? "" : String(now.maxParallel));
  }, [saved?.id, saved?.updatedAt]); // eslint-disable-line react-hooks/exhaustive-deps

  // Autosave, debounced past a burst of typing. Saves run one after another, each
  // starting from the id the last one came back with, so the first write creates
  // the provider and a Test pressed mid-debounce can't create a second one.
  const saves = useRef<Promise<string | null>>(Promise.resolve(value.id ?? null));
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const latest = useRef(form);
  latest.current = form;
  const closed = useRef(false);
  const failed = useRef(saveError);
  failed.current = saveError;
  function save(): Promise<string | null> {
    saves.current = saves.current.then(async (known) => {
      // The form as it is now: while this waited, the save before it may have brought a change from elsewhere into it.
      const f = latest.current();
      if (!f.name || !f.baseUrl) return known;
      try {
        let id = known;
        if (!id) {
          const made = await api.upsertProvider({ ...f, id: newId.current }); // the same when tried again: the first may have been made, and only its answer lost
          id = made.id;
          step.arrived({ ...f, id, updatedAt: made.updatedAt }, form);
          setId(id);
        } else if (!(await step.save(id, f, (p, at) => api.upsertProvider({ id: known!, ...p }, at), async () => (await api.listProviders()).filter((p) => p.id === known).map(stored)[0]))) {
          setSaveError(null);
          return id;
        }
        await refreshProviders();
        setSaveError(null);
        return id;
      } catch (e) {
        console.error("provider autosave failed", e);
        setSaveError(e);
        if (closed.current) reportError("Your last change wasn't saved")(e);
        return known;
      }
    });
    return saves.current;
  }
  useEffect(() => {
    if (onConnected || !name.trim() || !baseUrl.trim()) return;
    timer.current = setTimeout(() => { timer.current = undefined; void save(); }, 500);
    return () => clearTimeout(timer.current);
  }, [name, baseUrl, apiKey, defaultModel, maxParallel, saveError && saved?.updatedAt]); // a failed save goes again once the stored one is heard of
  // Done within the debounce, or after a failed save, would otherwise drop the last edit.
  useEffect(() => {
    closed.current = false;
    return () => { closed.current = true; if (!onConnected && (timer.current || failed.current)) void save(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const [askDelete, setAskDelete] = useState(false);
  async function onDelete() {
    clearTimeout(timer.current);
    timer.current = undefined;
    const id = await saves.current;
    try {
      if (id) await goneIsDone(api.deleteProvider(id));
      keepNew(null);
      onDeleted();
    } catch (e) {
      reportError("Couldn't delete the provider")(e);
    }
  }

  async function onTest() {
    if (!name.trim() || !baseUrl.trim()) { setTestResult("Fill in a name and an address first."); return; }
    // Test what is in the form now, not what the last autosave wrote.
    clearTimeout(timer.current);
    timer.current = undefined;
    setTesting(true);
    setTestResult(null);
    try {
      const id = await save();
      if (!id) return;
      const list = await api.fetchModels(id);
      setModels(list);
      setTestResult(`Found ${list.length} model${list.length === 1 ? "" : "s"}.`);
    } catch (e: any) {
      setTestResult(errorText(e));
    } finally { setTesting(false); }
  }

  /** Connect: save it, ask it for its models, and hand over once it answers. One that doesn't is not kept, whichever way this is left. */
  async function onConnect() {
    setTesting(true);
    setTestResult(null);
    const id = await save();
    if (!id) return setTesting(false);
    try {
      onConnected!(id, await api.fetchModels(id));
    } catch (e) {
      setTestResult(rawError(e));
      // What was typed stays in the form; the next Connect makes it anew.
      const gone = await goneIsDone(api.deleteProvider(id)).then(() => true, () => false);
      if (gone) {
        saves.current = Promise.resolve(null);
        newId.current = crypto.randomUUID();
        setId(null);
        await refreshProviders().catch(() => {});
      }
      setTesting(false);
    }
  }

  /** Fill the form from a known service, leaving anything the user typed. */
  function applyPreset(p: ProviderPreset) {
    setPresetId(p.id);
    setName(p.name);
    setBaseUrl(p.baseUrl);
    // Another service's suggestion is no choice of the user's. Connections picks once it has the list (`pickModel`).
    const typed = defaultModel.trim();
    if (!onConnected && (!typed || typed === preset?.suggestedModel)) setDefaultModel(p.suggestedModel ?? "");
  }

  const canConnect = !testing && !!name.trim() && !!baseUrl.trim();
  const preset = PROVIDER_PRESETS.find((p) => p.id === presetId) ?? presetForBaseUrl(baseUrl);

  return (
    <div
      onKeyDown={(e) => {
        if (onConnected && e.key === "Enter" && e.target instanceof HTMLInputElement && canConnect) void onConnect();
      }}
      className={value.id || onConnected ? "" : "mb-4 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3"}
    >
      {!value.id && !(onConnected && value.baseUrl) && (
        <div className="mb-3">
          <div className="mb-1.5 text-xs text-[var(--color-text-muted)]">
            Start from a known service or fill in the fields.{" "}
            <span className="text-[var(--color-accent)]">Free</span> marks the ones you can
            use free, with no card.
          </div>
          <div className="flex flex-wrap gap-1.5">
            {PROVIDER_PRESETS.map((p) => (
              <button
                key={p.id}
                type="button"
                title={`${p.blurb} — ${p.baseUrl}`}
                onClick={() => applyPreset(p)}
                className={`rounded-full border px-2.5 py-1 coarse:min-h-10 text-xs ${
                  preset?.id === p.id
                    ? "border-[var(--color-accent)] bg-[var(--color-panel-hover)]"
                    : "border-[var(--color-border)] hover:border-[var(--color-accent)]"
                }`}
              >
                {p.name}
                {p.freeTier && (
                  <span className="ml-1 text-2xs text-[var(--color-accent)]">free</span>
                )}
              </button>
            ))}
          </div>
        </div>
      )}
      <Field label="Name">
        <input value={name} onChange={(e) => setName(e.target.value)} className="input" placeholder="Ollama local" />
      </Field>
      <Field label="Address">
        <input
          value={baseUrl}
          onChange={(e) => { setPresetId(null); setBaseUrl(e.target.value); }}
          onBlur={() => setBaseUrl(withScheme(baseUrl))}
          className="input"
          placeholder="http://127.0.0.1:11434/v1"
        />
      </Field>
      <Field label={preset && !preset.needsKey ? (preset.baseUrl.startsWith("cli://") ? "API key (not needed: the program signs in itself)" : "API key (not needed for a local server)") : "API key (optional)"}>
        <input value={apiKey} onChange={(e) => setApiKey(e.target.value)} type="password" className="input" placeholder="sk-..." />
      </Field>
      {/* Said where the key is typed rather than only in the privacy statement,
          because this is the moment someone decides whether to paste one. */}
      {apiKey.trim() !== "" && (
        <p className="-mt-1 mb-2 text-2xs text-[var(--color-text-muted)]">Stored on your computer, not encrypted.</p>
      )}
      {preset?.keyUrl && (
        <p className="-mt-1 mb-2 text-2xs text-[var(--color-text-muted)]">
          Get a key at{" "}
          <a
            href={preset.keyUrl}
            target="_blank"
            rel="noreferrer"
            className="text-[var(--color-accent)] underline underline-offset-2"
          >
            {preset.keyUrl.replace(/^https:\/\//, "")}
          </a>
          {preset.freeTier && ` — ${preset.freeTier}.`}
        </p>
      )}
      {!onConnected && <>
      <Field label="Default model">
        <ModelCombobox
          value={defaultModel}
          onChange={setDefaultModel}
          options={models}
          className="input"
          placeholder={testing ? "Loading models…" : value.id ? "Pick or type a model" : "Add provider first, or type a model name"}
        />
      </Field>
      <Field label="Requests at once">
        <input value={maxParallel} onChange={(e) => setMaxParallel(e.target.value)} inputMode="numeric" aria-invalid={badParallel} className="input" placeholder="Automatic" />
        {badParallel && <p role="alert" className="mt-1 text-2xs text-[var(--color-danger-ink)]">Not saved. Write a whole number.</p>}
      </Field>
      <p className="-mt-1 mb-2 text-2xs text-[var(--color-text-muted)]">
        How many automations, schedules and goals may send together; the rest wait. Blank: 1 for a local model, else no limit. Your chats never wait.
      </p>
      {defaultModel.trim() && (
        <div className="mb-2">
          <MediaInputs model={defaultModel} />
        </div>
      )}
      </>}
      {kept && <p className="my-2 text-2xs text-[var(--color-text-muted)]">Its address was also changed somewhere else. The one here was kept, as the key you typed is for it.</p>}
      {testResult && onConnected && <ProblemNote raw={testResult} />}
      {testResult && !onConnected && (
        <div className="my-2 rounded bg-[var(--color-panel)] p-2 text-xs text-[var(--color-text-muted)]">{testResult}</div>
      )}
      <ErrorNote error={saveError} context="Not saved" className="my-2 rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />
      {onConnected && (
        <div className="mt-3 flex justify-end gap-2">
          <button onClick={() => void onDelete()} className="rounded px-3 py-1.5 coarse:min-h-10 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
          <button onClick={() => void onConnect()} disabled={!canConnect} className={`flex items-center gap-1.5 rounded px-3 py-1.5 coarse:min-h-10 text-xs ${PRIMARY_ACTION}`}>
            {testing && <RefreshCw size={12} className="animate-spin" />} {testing ? "Connecting…" : "Connect"}
          </button>
        </div>
      )}
      {!onConnected && <div className="mt-3 flex justify-end gap-2">
        {askDelete && (
          <ConfirmDelete name={name.trim() || "this provider"} detail="Zones that use it can't answer until you pick another provider for them." onConfirm={() => { setAskDelete(false); void onDelete(); }} onCancel={() => setAskDelete(false)} />
        )}
        {/* Discarding a form that never became a provider has nothing to ask about. */}
        <button onClick={() => (id ? setAskDelete(true) : void onDelete())} className="flex items-center gap-1 rounded border border-[var(--color-danger)] px-2 py-1 coarse:min-h-10 text-xs text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)] hover:text-white">
          <Trash2 size={12} /> {id ? "Delete" : "Discard"}
        </button>
        <button onClick={onTest} disabled={testing} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50">
          <RefreshCw size={12} className={testing ? "animate-spin" : ""} /> Test
        </button>
        <button onClick={onClose} className="rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
          Done
        </button>
      </div>}
    </div>
  );
}

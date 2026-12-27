import { useEffect, useRef, useState } from "react";
import { Layers, Loader2, Server, Sparkles, ArrowRight, Check, ChevronDown, FileUp, Upload, ExternalLink, Gift } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { openPath } from "@/lib/tauri";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { PrivacyStatementModal } from "@/components/common/PrivacyStatement";
import { seedDefaultZones } from "@/lib/defaultZones";
import { claimSettingsDrop, pickBundleFile } from "@/lib/importSettings";
import {
  FREE_TIER_CAVEAT,
  FREE_TIER_PRESETS,
  PROVIDER_PRESETS,
  presetForBaseUrl,
  type ProviderPreset,
} from "@/lib/providerPresets";
import { chats, pickModel, type Found } from "./pick";
import { OnThisComputer, useOnThisComputer } from "./OnThisComputer";
import { samePlace, withScheme } from "@/lib/connect";
import { ProblemNote } from "@/components/Settings/ProblemNote";
import { isPhoneApp, phoneStandalone } from "@/lib/remote/phone";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText, rawError } from "@/lib/errors";
import { useDialogFocus } from "@/lib/useDialogFocus";
import { setupWrite, type ProviderForm } from "@/lib/rebase";
import { isPlanProvider, type AgentsMode } from "@/lib/agentsMode";

/**
 * First-run setup: connect a provider and pick a default model, the minimum
 * needed to start a Quick chat. Power-user features (zones, tools, projects)
 * come later.
 *
 * It is deliberately *not* a gate (1.0). Two ways past it besides filling the
 * form in: import a settings export — someone moving from another install
 * already has all of this and shouldn't retype it — or skip, and get a standing
 * banner instead of a locked screen. The old behaviour made connecting to an
 * OpenAI-compatible endpoint the only way to see the app at all, which is a
 * poor first impression for anyone still deciding.
 */
/** A phone on its own has no folders, no local models and no files to import
 *  from (docs/PHONE_STANDALONE.md), so setup leaves those out. */
const ALONE = phoneStandalone();

export function Onboarding() {
  const refreshProviders = useApp((s) => s.refreshProviders);
  const existingZones = useApp((s) => s.zones);
  const refreshZones = useApp((s) => s.refreshZones);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const stageImport = useApp((s) => s.stageImport);

  // A reload after Connect reopens setup on the provider Connect saved, so a
  // second Connect updates it instead of adding a copy.
  const [saved] = useState(() => useApp.getState().providers.find((p) => !p.defaultModel));
  const [step, setStep] = useState<"provider" | "model">("provider");
  // With nothing running here, the free service with the largest allowance is the one suggested.
  const [name, setName] = useState(saved?.name ?? FREE_TIER_PRESETS[0].name);
  const [baseUrl, setBaseUrl] = useState(saved?.baseUrl ?? FREE_TIER_PRESETS[0].baseUrl);
  const [apiKey, setApiKey] = useState(saved?.apiKey ?? "");
  const [providerId, setProviderId] = useState<string | null>(saved?.id ?? null);
  // What the form and the app last agreed on: a change made elsewhere since is not undone.
  const agreed = useRef<ProviderForm | null>(saved ?? null);

  const [models, setModels] = useState<string[]>([]);
  const [model, setModel] = useState(saved ? "" : FREE_TIER_PRESETS[0].suggestedModel ?? "");
  // How zones use sub-agents (0.24). On a Claude Code or Codex plan the
  // suggestion is Only when I ask, shown chosen here; nothing is saved until Start.
  // Risky actions (4 Dec): a new install asks by default. Existing installs never
  // see this screen, so their autoApproveLevel stays as it was.
  const baseUrlRef = useRef<HTMLInputElement>(null);
  const keyRef = useRef<HTMLInputElement>(null);
  const connectRef = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  // Models already running here come first (T172); the form is folded away while there is something to start on,
  // and stays open once touched, so a server found late never takes a half-typed key away.
  const here = useOnThisComputer(!isPhoneApp());
  const [opened, setOpened] = useState(!!saved);
  const formOpen = opened || !!here.found && !here.found.some((f) => f.kind === "models" && f.models.some(chats));
  // One service at a time, the rest behind one button: eight free ones, eleven others and three fields at once was too much.
  const [more, setMore] = useState(false);
  // An address of one's own, typed: its fields stay, whatever preset it comes to match.
  const [own, setOwn] = useState(!!saved && !presetForBaseUrl(saved.baseUrl));
  const [error, setError] = useState<string | null>(null);
  /** Why the last Connect didn't work, as the server or the network said it. */
  const [problem, setProblem] = useState<{ raw: string; noKey: boolean } | null>(null);
  const [isDragOver, setIsDragOver] = useState(false);
  const dragDepth = useRef(0);

  const selectedPreset = own ? null : presetForBaseUrl(baseUrl);
  const needsKey = !!selectedPreset?.needsKey;

  const address = withScheme(baseUrl);
  const ready = !!address && (!needsKey || !!apiKey.trim());

  /** Fill the form from a preset, including the model hint for the next step. */
  function applyPreset(p: ProviderPreset) {
    if (p.baseUrl !== baseUrl) setApiKey(""); // a key typed for one company never goes to another
    setProblem(null);
    setOwn(false);
    setName(p.name);
    setBaseUrl(p.baseUrl);
    setModel(p.suggestedModel ?? "");
    setMore(false);
    setTimeout(() => (p.needsKey ? keyRef : connectRef).current?.focus(), 0);
  }

  /** An address nobody listed. */
  function ownAddress(called = "", url = "") {
    if (url !== baseUrl) setApiKey("");
    setProblem(null);
    setOwn(true);
    setName(called);
    setBaseUrl(url);
    setModel("");
    setMore(false);
    setTimeout(() => (url ? keyRef : baseUrlRef).current?.focus(), 0);
  }

  /** What to call a provider nobody named: its preset, else its host. */
  function nameFor() {
    if (name.trim()) return name.trim();
    if (selectedPreset) return selectedPreset.name;
    try { return new URL(address).hostname; } catch { return "My model server"; }
  }

  /** Save the form, and show what was stored: it can hold a change made elsewhere. */
  async function store(id: string | null, defaultModel: string | null) {
    const p = await setupWrite({ list: api.listProviders, write: api.upsertProvider }, id, agreed.current, { name: nameFor(), baseUrl: address, apiKey: apiKey.trim() || null, defaultModel });
    agreed.current = p;
    setName(p.name);
    setBaseUrl(p.baseUrl);
    setApiKey(p.apiKey ?? "");
    return p;
  }

  async function onConnect() {
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    setProblem(null);
    try {
      // Save the provider first so we can query its model list.
      const saved = await store(providerId, agreed.current?.defaultModel ?? null);
      setProviderId(saved.id);
      void setAppSettings({ onboardingStarted: true });
      // A wrong key or address is put right where it was typed; a server that
      // doesn't list its models can still be used by typing a model's name.
      try {
        const list = await api.fetchModels(saved.id);
        setModels(list);
        // A list with a usable model is the whole setup: no second screen, no
        // questions. Everything else it asked is in Settings, with the same defaults.
        // One it has already stays, if this address offers it.
        const pick = [saved.defaultModel, model].find((m) => m && list.includes(m)) ?? pickModel(list, selectedPreset?.suggestedModel);
        if (pick) {
          setModel(pick);
          await finish(saved.id, pick, isPlanProvider(saved.baseUrl) ? "on_request" : "auto");
          return;
        }
      } catch (e: any) {
        setProblem({ raw: rawError(e), noKey: !apiKey.trim() });
        return;
      }
      setStep("model");
    } catch (e: any) {
      setError(`Couldn't save the provider. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  /** Everything found here, connected in one press: the first server is the one a new chat uses. */
  async function onStartHere(servers: Found[], chosen: string) {
    setBusy(true);
    setError(null);
    try {
      const had = await api.listProviders(); // as stored now: a key changed elsewhere stays
      for (const f of servers) {
        const old = had.find((p) => samePlace(p.baseUrl, f.url));
        await api.upsertProvider({ id: old?.id, name: old?.name ?? f.name, baseUrl: f.url, apiKey: old?.apiKey ?? null, defaultModel: f === servers[0] ? chosen : old?.defaultModel || pickModel(f.models) }, old?.updatedAt);
      }
      await settle("auto");
    } catch (e: any) {
      setError(`Couldn't finish setup. ${errorText(e)}`);
      setBusy(false);
    }
  }

  async function onFinish() {
    if (!providerId || !model.trim()) return;
    setBusy(true);
    setError(null);
    await finish(providerId, model.trim(), isPlanProvider(baseUrl) ? "on_request" : "auto");
  }

  async function finish(id: string, chosen: string, agentsMode: AgentsMode) {
    try {
      // What was last stored, not the fields: from Connect they are a render old.
      agreed.current = await setupWrite({ list: api.listProviders, write: api.upsertProvider }, id, agreed.current, { ...agreed.current!, defaultModel: chosen });
      // Curated zones are no longer auto-created; they're seeded into the Zone
      // Library (by the app-level one-time seeder) for the user to install. The
      // home screen starts on Quick chat, so the user is productive immediately.

      await settle(agentsMode);
      // The gate condition (provider with default model) is now satisfied, so
      // this overlay unmounts on the next render.
    } catch (e: any) {
      setError(`Couldn't finish setup. ${errorText(e)}`);
      setBusy(false);
    }
  }

  async function settle(agentsMode: AgentsMode) {
    await setAppSettings({ agentsDefault: agentsMode, autoApproveLevel: "safe_moderate", onboardingStarted: false });
    await refreshProviders();
    // Ready to type, on a screen with a keyboard of its own; a phone's would pop up unasked.
    if (!isPhoneApp()) useApp.getState().focusComposer();
  }

  /**
   * Bring a whole setup over from another install instead of rebuilding it. The
   * shared confirmation dialog takes it from here; once it writes a provider the
   * gate clears on its own, so there's nothing to do afterwards.
   */
  async function onImport() {
    setBusy(true);
    setError(null);
    try {
      const picked = await pickBundleFile();
      if (picked) stageImport(picked);
    } catch (e: any) {
      setError(`Couldn't read that file. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  /**
   * Same import, by drop. This overlay covers the whole content area, so the
   * drop targets underneath it (home screen, composer) never see the event —
   * without these handlers dropping a bundle on first run does nothing, which
   * is exactly when someone migrating an install is most likely to try it.
   */
  function hasFiles(e: React.DragEvent) {
    return Array.from(e.dataTransfer?.types ?? []).includes("Files");
  }
  function onDragEnter(e: React.DragEvent) {
    if (busy || !hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current += 1;
    setIsDragOver(true);
  }
  function onDragOver(e: React.DragEvent) {
    if (busy || !hasFiles(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  }
  function onDragLeave(e: React.DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = Math.max(0, dragDepth.current - 1);
    if (dragDepth.current === 0) setIsDragOver(false);
  }
  function onDrop(e: React.DragEvent) {
    if (busy || !hasFiles(e)) return;
    e.preventDefault();
    dragDepth.current = 0;
    setIsDragOver(false);
    // Copied out before awaiting — `dataTransfer` is cleared on return.
    const files = Array.from(e.dataTransfer.files);
    if (files.length === 0) return;
    setError(null);
    void claimSettingsDrop(files, stageImport).then((claimed) => {
      // Nothing else on this screen can use a dropped file, so unlike the chat
      // drop targets an unclaimed drop is a dead end — say so.
      if (!claimed) setError("That file isn't a MultiZone settings export.");
    });
  }

  const [showPrivacy, setShowPrivacy] = useState(false);

  // The message box behind this had the focus: what you typed went under the card. The card takes it, with no ring on any button.
  const card = useRef<HTMLDivElement>(null);
  useEffect(() => card.current?.focus({ preventScroll: true }), []);
  useDialogFocus(card);

  /** Dismiss setup without a provider. The banner in App.tsx takes over. */
  async function onSkip() {
    await setAppSettings({ onboardingSkipped: true });
  }

  return (
    <div
      className="absolute inset-0 z-[100] bg-[var(--color-bg)]/95 backdrop-blur-sm"
      onDragEnter={onDragEnter}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      {isDragOver && (
        <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center bg-[var(--color-bg)]/80 backdrop-blur-sm">
          <div className="flex flex-col items-center gap-3 rounded-xl border-2 border-dashed border-[var(--color-accent)] bg-[var(--color-panel)]/80 px-10 py-8 text-sm text-[var(--color-text)]">
            <Upload size={28} className="text-[var(--color-accent)]" />
            <div>Drop a settings export to import it</div>
          </div>
        </div>
      )}
      {/* Centred by auto margins in a scroller, not by flex centring: a card
          taller than the window then starts at the top instead of overflowing
          above it, where its header could not be scrolled back into view. */}
      <div className="absolute inset-0 flex overflow-y-auto p-4">
      <div ref={card} tabIndex={-1} role="dialog" aria-label="Welcome to MultiZone" className="m-auto w-[28.75rem] max-w-full rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-6 shadow-2xl outline-none">
        <div className="mb-5 flex items-center gap-2.5">
          <span className="flex h-9 w-9 items-center justify-center rounded-lg bg-[var(--color-accent)]">
            <Layers size={18} color="white" />
          </span>
          <div>
            <div className="text-base font-semibold">Welcome to MultiZone</div>
            <div className="text-xs text-[var(--color-text-muted)]">Let's connect a model so you can start chatting.</div>
          </div>
        </div>

        {step === "provider" && !isPhoneApp() && (
          <div className="mb-5 flex flex-col gap-3">
            <OnThisComputer here={here} busy={busy} onStart={(f, m) => void onStartHere(f, m)}
              onKey={(n, url) => { setOpened(true); ownAddress(n, url); }} />
            {!formOpen && (
              <button type="button" onClick={() => { setOpened(true); setMore(true); }} aria-expanded={false}
                className="flex min-h-9 items-center justify-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-2 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-10">
                Use a key, or a Claude or Codex plan <ChevronDown size={12} />
              </button>
            )}
            {!formOpen && error && <div className="rounded bg-[var(--color-danger)]/10 p-2 text-xs text-[var(--color-danger-ink)]">{error}</div>}
          </div>
        )}

        {(formOpen || isPhoneApp() || step === "model") && <>
        {/* Step indicator: a computer rarely sees the second step, so there it shows only once it is reached. */}
        {(isPhoneApp() || step === "model") && <div className="mb-5 flex items-center gap-2 text-xs">
          <StepDot active={step === "provider"} done={step === "model"} icon={<Server size={12} />} label="Provider" />
          <div className="h-px flex-1 bg-[var(--color-border)]" />
          <StepDot active={step === "model"} done={false} icon={<Sparkles size={12} />} label="Model" />
        </div>}

        {step === "provider" ? (
          <div className="flex flex-col gap-3" onChange={() => setOpened(true)} onClick={() => setOpened(true)}
            onKeyDown={(e) => { if (e.key === "Enter" && e.target instanceof HTMLInputElement) void onConnect(); }}>
            {/* The free tiers come first because "install a local model" is not a real answer for most
                people: it wants a capable machine and a download in gigabytes. */}
            {/* A phone's usual model is one on the user's own network (oMLX, Ollama, LM Studio on a computer at home), so that comes before any service. */}
            {ALONE && !own && (
              <button
                type="button"
                onClick={() => ownAddress("My model server")}
                className="flex min-h-10 items-center justify-center gap-1.5 rounded border border-[var(--color-accent)] px-3 py-2 text-sm text-[var(--color-accent)]"
              >
                <Server size={14} />
                I run a model on my own network
              </button>
            )}
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <h2 className="text-sm font-medium">{own ? "Your own address" : selectedPreset?.name ?? name}</h2>
                <p className="mt-0.5 text-xs leading-relaxed text-[var(--color-text-muted)]">
                  {selectedPreset ? (selectedPreset.freeTier ? `Free to start: ${selectedPreset.freeTier}` : selectedPreset.blurb) : "Anything that speaks the OpenAI format."}
                </p>
              </div>
              {selectedPreset?.keyUrl && (
                <button
                  type="button"
                  title={`Open ${selectedPreset.keyUrl}`}
                  onClick={() => void openPath(selectedPreset.keyUrl!)}
                  className="flex min-h-8 shrink-0 items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-10"
                >
                  Get a key <ExternalLink size={12} />
                </button>
              )}
            </div>
            {/* A hosted service's address is known; a server of one's own can be anywhere. */}
            {!needsKey && !baseUrl.startsWith("cli://") && (
              <>
                {own && <FieldRow label="Name">
                  <input value={name} onChange={(e) => setName(e.target.value)} className="ob-input" placeholder="My model server" />
                </FieldRow>}
                <FieldRow label="Address">
                  <input ref={baseUrlRef} value={baseUrl} onChange={(e) => { setOwn(true); setBaseUrl(e.target.value); }} className="ob-input" inputMode="url" autoCapitalize="none" autoCorrect="off" spellCheck={false} placeholder={ALONE ? "http://192.168.1.3:8000/v1" : "http://127.0.0.1:11434/v1"} />
                </FieldRow>
              </>
            )}
            {!baseUrl.startsWith("cli://") && <FieldRow label={needsKey ? "API key" : "API key (if it wants one)"}>
              <input ref={keyRef} value={apiKey} onChange={(e) => setApiKey(e.target.value)} type="password" className="ob-input" placeholder={needsKey ? "Paste it here" : ""} />
            </FieldRow>}
            {problem && (
              <div>
                <ProblemNote {...problem} />
                <button type="button" onClick={() => { setProblem(null); setStep("model"); }} className="text-xs text-[var(--color-accent)] hover:underline coarse:min-h-10">
                  Go on anyway and type a model's name
                </button>
              </div>
            )}
            {error && <div className="rounded bg-[var(--color-danger)]/10 p-2 text-xs text-[var(--color-danger-ink)]">{error}</div>}
            <button
              ref={connectRef}
              onClick={onConnect}
              disabled={busy || !ready}
              className={`flex min-h-10 items-center justify-center gap-1.5 rounded px-4 py-2 text-sm ${PRIMARY_ACTION}`}
            >
              {busy ? <Loader2 size={14} className="animate-spin" /> : <ArrowRight size={14} />}
              Connect
            </button>
            {selectedPreset?.freeTier && <p className="text-2xs leading-relaxed text-[var(--color-text-muted)]">{FREE_TIER_CAVEAT}</p>}
            <button type="button" onClick={() => setMore(!more)} aria-expanded={more}
              className="flex min-h-9 items-center justify-center gap-1.5 rounded border border-[var(--color-border)] px-3 py-2 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-10">
              Another service, a Claude or Codex plan, or your own server <ChevronDown size={12} className={`shrink-0 transition-transform ${more ? "rotate-180" : ""}`} />
            </button>
            {more && (
              <>
                <div>
                  <h3 className="mb-1.5 flex items-center gap-1.5 text-2xs font-medium">
                    <Gift size={12} className="text-[var(--color-accent)]" />
                    Free to start
                  </h3>
                  <div className="grid grid-cols-2 gap-1.5 narrow:grid-cols-1">
                    {FREE_TIER_PRESETS.map((p) => (
                      <button key={p.id} type="button" aria-pressed={selectedPreset?.id === p.id} title={p.blurb} onClick={() => applyPreset(p)}
                        className={`flex flex-col rounded-md border px-2.5 py-2 text-left ${selectedPreset?.id === p.id ? "border-[var(--color-accent)] bg-[var(--color-panel-hover)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)]"}`}>
                        <span className="block text-xs font-medium">{p.name}</span>
                        <span className="block text-2xs text-[var(--color-text-muted)]">{p.freeTier}</span>
                      </button>
                    ))}
                  </div>
                </div>
                <div>
                  <h3 className="mb-1.5 text-2xs font-medium">{ALONE ? "Other services" : "Other services, your plans and local servers"}</h3>
                  <div className="flex flex-wrap gap-1.5">
                    {OTHER_PRESETS.map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        aria-pressed={selectedPreset?.id === p.id}
                        title={p.blurb}
                        onClick={() => applyPreset(p)}
                        className={PILL + (selectedPreset?.id === p.id ? "border-[var(--color-accent)] bg-[var(--color-panel-hover)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)]")}
                      >
                        {p.name}
                      </button>
                    ))}
                    <button type="button" aria-pressed={own} onClick={() => ownAddress()}
                      className={PILL + (own ? "border-[var(--color-accent)] bg-[var(--color-panel-hover)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)]")}>
                      Another address
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
        ) : (
          <div className="flex flex-col gap-3">
            <FieldRow label="Default model">
              <ModelCombobox
                value={model}
                onChange={setModel}
                options={models}
                className="ob-input"
                placeholder="e.g. llama3.1 or gpt-4o-mini"
              />
            </FieldRow>
            <p className="text-2xs text-[var(--color-text-muted)]">
              {models.length > 0
                ? `Found ${models.length} model${models.length === 1 ? "" : "s"}. Pick the one Quick chats should use — you can change it later in Settings.`
                : "Type the model name your provider exposes. You can change it later in Settings."}
            </p>
            {error && <div className="rounded bg-[var(--color-danger)]/10 p-2 text-xs text-[var(--color-danger-ink)]">{error}</div>}
            <div className="mt-1 flex gap-2">
              <button
                onClick={() => { setStep("provider"); setError(null); }}
                disabled={busy}
                className="rounded border border-[var(--color-border)] px-3 py-2 text-sm hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
              >
                Back
              </button>
              <button
                onClick={onFinish}
                disabled={busy || !model.trim()}
                className={`flex flex-1 items-center justify-center gap-1.5 rounded px-4 py-2 text-sm ${PRIMARY_ACTION}`}
              >
                {busy ? <Loader2 size={14} className="animate-spin" /> : <Check size={14} />}
                Start chatting
              </button>
            </div>
          </div>
        )}
        </>}

        {/* Neither route needs the form above, so they sit outside the steps. */}
        <div className="mt-5 flex items-center justify-between border-t border-[var(--color-border)] pt-3">
          {!ALONE ? <button
            onClick={onImport}
            disabled={busy}
            className="flex items-center gap-1.5 text-xs text-[var(--color-accent)] hover:underline disabled:opacity-50"
          >
            <FileUp size={13} />
            Import settings from another install
          </button> : <span />}
          <button
            onClick={onSkip}
            disabled={busy}
            className="coarse:min-h-10 coarse:px-2 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] disabled:opacity-50"
          >
            Skip for now
          </button>
        </div>

        {/* First run is where someone decides whether to trust this with a key,
            so the answer to "what does it do with my data" belongs here rather
            than only in a settings tab they may never open. */}
        <div className="mt-3 flex items-center justify-between gap-3 text-2xs text-[var(--color-text-muted)]">
          <span>{ALONE ? "Chats stay on this phone. No account or telemetry; messages go only to the model you connect." : "Chats are kept on this computer. No account, and nothing is reported back."}</span>
          <button
            onClick={() => setShowPrivacy(true)}
            className="shrink-0 coarse:min-h-10 coarse:px-2 text-[var(--color-accent)] hover:underline"
          >
            Privacy
          </button>
        </div>
        {showPrivacy && <PrivacyStatementModal onClose={() => setShowPrivacy(false)} />}
      </div>
      </div>
      <style>{`.ob-input { width: 100%; border: 1px solid var(--color-border); border-radius: 0.375rem; padding: 0.4375rem 0.625rem; background: var(--color-bg); font-size: 0.8125rem; } @media (pointer: coarse) { .ob-input { min-height: 2.5rem; } } .ob-input:focus { border-color: var(--color-accent); outline: none; }`}</style>
    </div>
  );
}

function StepDot({ active, done, icon, label }: { active: boolean; done: boolean; icon: React.ReactNode; label: string }) {
  return (
    <div className={`flex items-center gap-1.5 ${active || done ? "text-[var(--color-text)]" : "text-[var(--color-text-muted)]"}`}>
      <span
        className={`flex h-5 w-5 items-center justify-center rounded-full ${
          active ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : done ? "bg-[var(--color-accent-fill)]/30" : "bg-[var(--color-panel-hover)]"
        }`}
      >
        {done ? <Check size={12} /> : icon}
      </span>
      {label}
    </div>
  );
}

function FieldRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <label className="block">
      <div className="mb-1 text-xs text-[var(--color-text-muted)]">{label}</div>
      {children}
    </label>
  );
}

/** Everything that is not a standing free tier: the pills under the free ones. */
const OTHER_PRESETS = PROVIDER_PRESETS.filter(
  (p) => p.freeTier === undefined && !(ALONE && p.baseUrl.includes("127.0.0.1")),
);

const PILL = "rounded-full border px-2.5 py-1 text-xs coarse:min-h-10 ";

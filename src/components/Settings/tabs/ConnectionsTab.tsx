import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Boxes, Check, ClipboardPaste, Github, Loader2, Mail, Mic, Monitor, PenLine, RefreshCw, Search, Server, Smartphone, Volume2, Wrench } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { rawError } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { problemOf, recognise, samePlace, type McpDraft, type Pasted } from "@/lib/connect";
import type { ConnectTarget } from "@/lib/connections";
import { PROVIDER_PRESETS, presetForBaseUrl } from "@/lib/providerPresets";
import { phoneStandalone } from "@/lib/remote/phone";
import { mcpToolEnableId, type GoogleStatus, type McpServerView, type PairedDevice, type Provider, type Trigger } from "@/lib/types";
import { usePoll } from "@/lib/usePoll";
import { parseTools, serverPrefix } from "@/lib/zoneTools";
import { JOIN } from "@/components/Chat/ShareChat";
import { pickModel } from "@/components/Onboarding/pick";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { LOCAL_STT_PROVIDER } from "../LocalDictation";
import { ZonePick } from "../connections/ZonePick";
import { ProblemNote } from "../ProblemNote";
import { KeychainNote } from "../KeychainNote";
import { Field } from "../controls";
import { GoogleSection } from "../connections/GoogleSection";
import { newAutomation } from "./AutomationsTab";
import { ApproveAllWaiting, ApproveCommand, ConnectorCatalogPanel, McpServerEditor } from "./McpTab";
import { ProviderForm } from "./ProvidersTab";

/** A phone on its own: nothing runs beside it, and automations are the computer's. */
const ALONE = phoneStandalone();
const BTN = "flex items-center justify-center gap-1.5 rounded-md border border-[var(--color-border)] px-3 py-1.5 coarse:min-h-10 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";
const PRIMARY = `flex items-center justify-center gap-1.5 rounded-md px-3 py-1.5 coarse:min-h-10 text-xs ${PRIMARY_ACTION}`;
const MUTED = "text-[var(--color-text-muted)]";

type Found = Awaited<ReturnType<typeof api.findLocalServices>>[number];

/** One connection being set up or looked at. The list is `null`. */
type Step =
  | { k: "model"; value: Partial<Provider>; said?: string }
  | { k: "provider"; id: string }
  | { k: "whose"; apiKey: string; hint: string }
  | { k: "link"; url: string }
  | { k: "tools"; start?: { entry: string; values: Record<string, string> } }
  | { k: "server"; draft?: McpDraft; rest: McpDraft[]; of: number }
  | { k: "serverDone"; id: string; rest: McpDraft[]; of: number }
  | { k: "serverEdit"; id: string }
  | { k: "google"; pasted?: string }
  | { k: "search"; url: string };

const TITLES: Record<Step["k"], string> = {
  model: "Connect a model service", provider: "Model service", whose: "Whose key is this?", link: "What is at this address?",
  tools: "Connect a tool", server: "Connect a tool", serverDone: "MCP server", serverEdit: "MCP server", google: "Gmail & Calendar", search: "Web search",
};

type State = "ok" | "bad" | "wait" | "busy" | "off";

// What the last look said, kept between openings so the page doesn't ask every service again each time.
const FRESH_MS = 5 * 60_000;
const checks = new Map<string, { at: number; n?: number; error?: string }>();

/** Providers and the SearXNG, asked once when the page opens and again after a change. */
function useChecks(providers: Provider[], searxng: string) {
  const [, bump] = useState(0);
  const look = useCallback((key: string, ask: () => Promise<number | undefined>) => {
    const had = checks.get(key);
    if (had?.n !== undefined && Date.now() - had.at < FRESH_MS) return;
    checks.set(key, { at: Date.now() });
    ask().then((n) => checks.set(key, { at: Date.now(), n: n ?? 0 }), (e) => checks.set(key, { at: Date.now(), error: rawError(e) || "failed" })).then(() => bump((v) => v + 1));
  }, []);
  useEffect(() => {
    for (const p of providers) look(providerKey(p), () => api.fetchModels(p.id).then((m) => m.length));
    if (searxng) look(`search:${searxng}`, () => api.checkConnection({ kind: "search", url: searxng }).then(() => 1));
  }, [providers, searxng, look]);
}
/** A new key or address is a new question. The key itself stays out of the map. */
const providerKey = (p: Provider) => `${p.id}:${p.baseUrl}:${p.apiKey?.length ?? 0}:${p.apiKey?.slice(-4) ?? ""}`;

/**
 * Settings → Connections: everything MultiZone is hooked up to, whether it
 * works, and one button each. The forms are the ones in Providers, MCP and
 * Automations; what is new here is the one way in and the ending, where a
 * connection is tested and given to zones.
 */
export function ConnectionsTab() {
  const target = useApp((s) => s.connectTarget) as ConnectTarget | null;
  const [step, setStep] = useState<Step | null>(null);

  useEffect(() => {
    if (!target) return;
    useApp.setState({ connectTarget: null });
    setStep(
      target === "google" ? { k: "google" }
      : target === "search" ? { k: "search", url: useApp.getState().appSettings.searxngUrl ?? "" }
      : target === "models" ? { k: "model", value: {} }
      : target === "tools" ? { k: "tools" }
      : { k: "serverDone", id: target.slice("server:".length), rest: [], of: 1 },
    );
  }, [target]);

  // Each step starts at its top, not where the list was scrolled to.
  useEffect(() => { document.querySelector('[data-settings-content="connections"]')?.scrollTo(0, 0); }, [step?.k]);

  const box = useRef<HTMLDivElement>(null);
  // The button that led here is gone, so focus follows to the step, where a screen reader picks it up.
  useEffect(() => { if (step && !box.current?.contains(document.activeElement)) box.current?.focus({ preventScroll: true }); }, [step?.k]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!step) return <List go={setStep} />;
  return (
    <div ref={box} tabIndex={-1} className="outline-none" data-search="-" data-connect-step={step.k}>
      <div className="mb-4 flex items-center gap-2">
        <button type="button" onClick={() => setStep(null)} aria-label="Back to Connections" className={`-ml-1.5 flex size-8 items-center justify-center rounded-md coarse:size-11 ${MUTED} hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}>
          <ArrowLeft size={16} />
        </button>
        <h3 className="text-base font-medium">{TITLES[step.k]}</h3>
      </div>
      <StepView step={step} go={setStep} />
    </div>
  );
}

function StepView({ step, go }: { step: Step; go: (s: Step | null) => void }) {
  const refreshProviders = useApp((s) => s.refreshProviders);
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const server = useApp((s) => ("id" in step ? s.mcpServers.find((m) => m.id === step.id) : undefined));
  const toServer = async (id: string | undefined, rest: McpDraft[] = [], of = 1) => {
    await refreshMcpServers().catch(() => {});
    go(id ? { k: "serverDone", id, rest, of } : null);
  };

  switch (step.k) {
    case "model":
      return (
        <>
          {step.said && <Said>{step.said}</Said>}
          <ProviderForm
            value={{ name: "", baseUrl: "", apiKey: "", ...step.value }}
            onClose={() => go(null)}
            onDeleted={() => { void refreshProviders(); go(null); }}
            onConnected={(id, models) => {
              const p = useApp.getState().providers.find((x) => x.id === id);
              if (p) checks.set(providerKey(p), { at: Date.now(), n: models.length });
              go({ k: "provider", id });
            }}
          />
        </>
      );
    case "provider":
      return <ProviderStep id={step.id} done={() => go(null)} />;
    case "whose":
      return (
        <>
          <p className={`mb-3 text-sm ${MUTED}`}>Several services use keys like this one. It is only sent to the one you pick.</p>
          <div className="flex flex-wrap gap-2">
            {PROVIDER_PRESETS.filter((p) => p.needsKey).map((p) => (
              <button key={p.id} type="button" className={BTN} onClick={() => go({ k: "model", value: { name: p.name, baseUrl: p.baseUrl, apiKey: step.apiKey } })}>{p.name}</button>
            ))}
            <button type="button" className={BTN} onClick={() => go({ k: "model", value: { apiKey: step.apiKey } })}>Another service</button>
          </div>
        </>
      );
    case "link":
      return (
        <>
          <p className="mb-3 break-all font-mono text-xs">{step.url}</p>
          <div className="grid gap-2 sm:grid-cols-3">
            <Tile icon={<Boxes size={17} />} name="Models" hint="It answers chats" onClick={() => go({ k: "model", value: { name: hostOf(step.url), baseUrl: step.url } })} />
            <Tile icon={<Wrench size={17} />} name="Tools" hint="It gives zones tools" onClick={() => go({ k: "server", draft: { name: hostOf(step.url), transport: "sse", url: step.url, command: "", env: "", headers: "" }, rest: [], of: 1 })} />
            <Tile icon={<Search size={17} />} name="Web search" hint="A SearXNG" onClick={() => go({ k: "search", url: step.url })} />
          </div>
        </>
      );
    case "tools":
      return (
        <>
          {step.start && Object.keys(step.start.values).length > 0 && <Said>That key is for this tool. Check it, then install.</Said>}
          {!step.start && (
            <div className="mb-4 flex flex-wrap gap-2">
              <button type="button" className={BTN} onClick={() => go({ k: "server", rest: [], of: 1 })}>Add one by hand</button>
            </div>
          )}
          <ConnectorCatalogPanel embedded start={step.start} onDone={(id) => void toServer(id)} onCancel={() => go(null)} />
        </>
      );
    case "server":
      return (
        <>
          {step.draft && (
            <Said>
              {step.of > 1 ? `${step.of - step.rest.length} of ${step.of}. ` : ""}
              {step.draft.transport === "stdio" ? "This starts a program on your computer. Check it, then add it; it runs only once you approve." : "This is an MCP server: it gives zones tools. Check it, then add it."}
            </Said>
          )}
          <McpServerEditor embedded key={step.rest.length} server={null} initial={step.draft} onDone={(id) => void toServer(id, step.rest, step.of)} onCancel={() => go(null)} />
        </>
      );
    case "serverDone":
      return server
        ? <ServerStep key={server.id} server={server} next={step.rest[0]?.name} edit={() => go({ k: "serverEdit", id: server.id })}
            done={() => go(step.rest.length ? { k: "server", draft: step.rest[0], rest: step.rest.slice(1), of: step.of } : null)} />
        : <p className={`text-sm ${MUTED}`}>That MCP server is gone.</p>;
    case "serverEdit":
      return server ? <McpServerEditor embedded server={server} onDone={() => void toServer(server.id)} onCancel={() => void toServer(server.id)} /> : null;
    case "google":
      return <GoogleStep pasted={step.pasted} done={() => go(null)} />;
    case "search":
      return <SearchStep start={step.url} done={() => go(null)} />;
  }
}

const hostOf = (url: string) => { try { return new URL(url).hostname; } catch { return ""; } };

/** What a paste was taken for, above the form it filled. */
function Said({ children }: { children: React.ReactNode }) {
  return <p className="mb-3 rounded-lg bg-[var(--color-accent)]/10 px-3 py-2 text-[0.8125rem]" data-said>{children}</p>;
}

/** The moment it works: said plainly, before the zones. */
function Works({ children }: { children: React.ReactNode }) {
  return (
    <p role="status" data-works className="flex items-center gap-2.5 rounded-lg border border-green-600/40 bg-green-600/10 px-3 py-2.5 text-sm">
      <Check size={16} className="shrink-0 text-green-500" /> <span className="min-w-0 break-words">{children}</span>
    </p>
  );
}

function Done({ onClick, label = "Done", quiet, children }: { onClick: () => void; label?: string; /** Something above should be pressed first. */ quiet?: boolean; children?: React.ReactNode }) {
  return (
    <div className="mt-5 flex flex-wrap items-center gap-2 border-t border-[var(--color-border)] pt-4">
      {children}
      <button type="button" onClick={onClick} className={`${quiet ? BTN : PRIMARY} ml-auto`}>{label}</button>
    </div>
  );
}

// ─── The steps that finish a connection ───────────────────────────────────────

function ProviderStep({ id, done }: { id: string; done: () => void }) {
  const p = useApp((s) => s.providers.find((x) => x.id === id));
  const refreshProviders = useApp((s) => s.refreshProviders);
  const [models, setModels] = useState<string[] | null>(null);
  const [error, setError] = useState("");
  const [editing, setEditing] = useState(false);
  const key = p && providerKey(p);

  const asked = useRef(0);
  const test = useCallback(async () => {
    const turn = ++asked.current;
    setError("");
    setModels(null);
    try {
      const list = await api.fetchModels(id);
      if (turn !== asked.current) return;
      setModels(list);
      // A service with no model chosen can't answer, so it starts on one that chats.
      const now = useApp.getState().providers.find((x) => x.id === id);
      const first = pickModel(list, presetForBaseUrl(now?.baseUrl)?.suggestedModel);
      if (now && !now.defaultModel && first) await choose(now, first);
      if (now) checks.set(providerKey(now), { at: Date.now(), n: list.length });
    } catch (e) {
      if (turn === asked.current) setError(rawError(e));
    }
  }, [id]); // eslint-disable-line react-hooks/exhaustive-deps
  // Asked again when its form closes, and when the form's last words are saved, which is a moment after that.
  useEffect(() => { if (key && !editing) void test(); }, [test, key, editing]);

  // Every letter typed is a save: one at a time, and only the newest, or they turned each other down.
  const wanted = useRef(""), saving = useRef<Promise<void>>(Promise.resolve());
  function choose(now: Provider, model: string) {
    wanted.current = model;
    saving.current = saving.current.then(async () => {
      if (wanted.current !== model) return;
      // Read again: what this page last heard of may be older than what is stored, and all of it is saved.
      await api.listProviders()
        .then((all) => { const p = all.find((x) => x.id === now.id); return p && api.upsertProvider({ ...p, defaultModel: model || null }, p.updatedAt); })
        .catch(reportError("Couldn't save the model"));
      await refreshProviders().catch(() => {});
    });
    return saving.current;
  }

  if (!p) return <p className={`text-sm ${MUTED}`}>That service is gone.</p>;
  if (editing) return <ProviderForm value={p} onClose={() => setEditing(false)} onDeleted={() => { void refreshProviders(); done(); }} />;
  return (
    <>
      {error ? <ProblemNote raw={error} /> : models
        ? <Works>{p.name} is connected, with {models.length} {models.length === 1 ? "model" : "models"}.</Works>
        : <Busy>Asking {p.name} for its models…</Busy>}
      {models && (
        <div className="mt-4">
          <Field label="Model to start with">
            <ModelCombobox value={p.defaultModel ?? ""} onChange={(m) => void choose(p, m)} options={models} className="input" placeholder="Pick a model" />
          </Field>
          <ZonePick provider={{ id, model: p.defaultModel ?? "" }} />
        </div>
      )}
      <Done onClick={done}>
        <button type="button" className={BTN} onClick={() => setEditing(true)}>{error ? "Fix details" : "Details"}</button>
        {error && <button type="button" className={BTN} onClick={() => void test()}>Try again</button>}
      </Done>
    </>
  );
}

/** A tool server from "waiting for your yes" to "these zones have it". Also where its row's button leads. */
function ServerStep({ server: s, next, edit, done }: { server: McpServerView; next?: string; edit: () => void; done: () => void }) {
  const refresh = useApp((st) => st.refreshMcpServers);
  const [error, setError] = useState("");
  const ids = useMemo(() => s.tools.map((t) => mcpToolEnableId(s.id, t.name)), [s.id, s.tools]);
  const asking = s.trust.state === "pending";
  // Saved connected in the background: this looks until it settles, for a browser that hears no events too.
  const settling = !asking && s.status.state === "connecting";
  usePoll(() => void refresh().catch(() => {}), 700, settling);

  const run = async (what: () => Promise<unknown>) => {
    setError("");
    await what().catch((e) => setError(rawError(e)));
    await refresh().catch(() => {});
  };
  const bad = error || (s.status.state === "error" ? s.status.error || "failed" : "");
  return (
    <>
      <div className="mb-3">
        <div className="text-sm font-medium">{s.name}</div>
        <div className={`mt-0.5 break-all font-mono text-2xs ${MUTED}`}>{s.transport === "stdio" ? s.command : s.url}</div>
      </div>
      {asking ? <ApproveCommand server={s} onApprove={() => void run(() => api.approveMcpServer(s.id, s.trust.fingerprint))} />
        : s.trust.state === "needsComputer" ? <p className={`text-sm ${MUTED}`}>It starts a program, so it runs only on your computer.</p>
        : settling ? <Busy>Starting {s.name} and asking for its tools…</Busy>
        : bad ? <ProblemNote raw={bad} />
        : s.status.state === "connected" ? (s.tools.length
          ? <Works>{s.name} is connected, with {s.tools.length} {s.tools.length === 1 ? "tool" : "tools"}: {s.tools.slice(0, 4).map((t) => t.name).join(", ")}{s.tools.length > 4 ? "…" : "."}</Works>
          : <ProblemNote raw="It connected, but offers no tools." />)
        : <p className={`text-sm ${MUTED}`}>{s.enabled ? "Not connected right now. It connects when a zone uses it." : "Turned off."}</p>}
      {ids.length > 0 && <ZonePick toolIds={ids} />}
      <Done onClick={done} quiet={asking || !!bad} label={next ? `Next: ${next}` : asking || bad ? "Later" : "Done"}>
        <button type="button" className={bad ? PRIMARY : BTN} onClick={edit}>{bad ? "Fix details" : "Details"}</button>
        {!asking && s.enabled && s.status.state !== "connected" && !settling && <button type="button" className={BTN} onClick={() => void run(() => api.connectMcpServer(s.id))}>{bad ? "Try again" : "Connect"}</button>}
        {s.tools.length > 0 && <button type="button" className={BTN} onClick={() => useApp.getState().setSettingsTab("mcp")}>Tool safety</button>}
      </Done>
    </>
  );
}

function GoogleStep({ pasted, done }: { pasted?: string; done: () => void }) {
  const [on, setOn] = useState(false);
  return (
    <>
      {pasted && <Said>That is your Google client. Press Connect Google to sign in.</Said>}
      <GoogleSection pasted={pasted} onConnected={setOn} />
      {on && <ZonePick toolIds={["google"]} />}
      <Done onClick={done} quiet={!on} label={on ? "Done" : "Later"} />
    </>
  );
}

function SearchStep({ start, done }: { start: string; done: () => void }) {
  const saved = useApp((s) => s.appSettings.searxngUrl ?? "");
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [url, setUrl] = useState(start);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok?: string; bad?: string }>({});
  const works = !!result.ok && saved === url.trim();
  async function connect() {
    const at = url.trim();
    setBusy(true);
    try {
      const ok = await api.checkConnection({ kind: "search", url: at });
      await setAppSettings({ searxngUrl: at });
      checks.set(`search:${at}`, { at: Date.now(), n: 1 });
      setResult({ ok });
    } catch (e) {
      setResult({ bad: rawError(e) });
    }
    setBusy(false);
  }
  return (
    <>
      <p className={`mb-3 text-sm ${MUTED}`}>Zones can already search with the built-in engines. Your own SearXNG is asked first, and refused less.</p>
      <form onSubmit={(e) => { e.preventDefault(); if (url.trim()) void connect(); }}>
        <Field label="SearXNG address">
          <div className="flex gap-2">
            <input className="input min-w-0 flex-1 font-mono" inputMode="url" autoCapitalize="none" spellCheck={false} value={url} onChange={(e) => { setUrl(e.target.value); setResult({}); }} placeholder="http://192.168.1.9:8080" />
            <button type="submit" disabled={busy || !url.trim()} className={`${PRIMARY} shrink-0`}>{busy ? "Testing…" : "Connect"}</button>
          </div>
        </Field>
      </form>
      {result.bad && <ProblemNote raw={result.bad} />}
      {works && <Works>{result.ok}</Works>}
      <ZonePick toolIds={["smart_search"]} />
      <Done onClick={done}>
        {saved && <button type="button" className={BTN} onClick={() => { void setAppSettings({ searxngUrl: "" }); setUrl(""); setResult({}); }}>Stop using it</button>}
      </Done>
    </>
  );
}

function Busy({ children }: { children: React.ReactNode }) {
  return <p role="status" className={`flex items-center gap-2 py-2 text-sm ${MUTED}`}><Loader2 size={14} className="animate-spin" /> {children}</p>;
}

// ─── The list ─────────────────────────────────────────────────────────────────

interface Row {
  id: string;
  icon: React.ReactNode;
  name: string;
  detail: string;
  state: State;
  word: string;
  action: string;
  /** The button stands out: something is left to do. */
  todo?: boolean;
  go: () => void;
}

function List({ go }: { go: (s: Step) => void }) {
  const { providers, zones } = { providers: useApp((s) => s.providers), zones: useApp((s) => s.zones) };
  const servers = useApp((s) => s.mcpServers);
  const settings = useApp((s) => s.appSettings);
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const setTab = useApp((s) => s.setSettingsTab);
  const openShare = useApp((s) => s.openShare);
  const [google, setGoogle] = useState<GoogleStatus | null>(null);
  const [triggers, setTriggers] = useState<Trigger[]>([]);
  const [devices, setDevices] = useState<PairedDevice[]>([]);
  const searxng = (settings.searxngUrl ?? "").trim();
  useChecks(providers, searxng);

  useEffect(() => {
    refreshMcpServers().catch(() => {});
    if (ALONE) return;
    api.googleStatus().then(setGoogle).catch(() => {});
    api.listTriggers().then(setTriggers).catch(() => {});
    api.listPairedDevices().then(setDevices).catch(() => {});
  }, [refreshMcpServers]);
  const connecting = servers.some((s) => s.status.state === "connecting");
  usePoll(() => void refreshMcpServers().catch(() => {}), 1500, connecting);

  const rows: Row[] = [];
  for (const p of providers) {
    const c = checks.get(providerKey(p));
    const state: State = c?.error ? "bad" : c?.n !== undefined ? "ok" : "busy";
    rows.push({
      id: p.id, icon: <Boxes size={17} />, name: p.name, state, word: state === "bad" ? "Not working" : state === "ok" ? "Working" : "Checking",
      detail: c?.error ? problemOf(c.error).text : c?.n !== undefined ? `${c.n} ${c.n === 1 ? "model" : "models"}${p.defaultModel ? ` · starts with ${p.defaultModel}` : ""}` : "Models",
      action: state === "bad" ? "Fix" : "Open", todo: state === "bad", go: () => go({ k: "provider", id: p.id }),
    });
  }
  for (const s of servers) {
    const used = zones.filter((z) => parseTools(z.toolsEnabled).some((t) => t.startsWith(serverPrefix(s.id)))).length;
    const st = s.trust.state === "pending" ? "wait" : !s.enabled || s.trust.state === "needsComputer" ? "off" : s.status.state === "error" ? "bad" : s.status.state === "connecting" ? "busy" : "ok";
    const idle = st === "ok" && s.status.state !== "connected";
    const unused = st === "ok" && s.tools.length > 0 && used === 0;
    rows.push({
      id: s.id, icon: <Wrench size={17} />, name: s.name, state: unused ? "wait" : idle ? "off" : st,
      word: st === "wait" ? "Needs your yes" : st === "bad" ? "Not working" : st === "busy" ? "Connecting" : st === "off" ? (s.enabled ? "Computer only" : "Off") : unused ? "No zone has it" : idle ? "Connects when used" : "Working",
      detail: st === "bad" ? problemOf(s.status.error ?? "").text : st === "wait" ? "Check its command, then approve it" : `${s.tools.length} ${s.tools.length === 1 ? "tool" : "tools"}${used ? ` · ${used} ${used === 1 ? "zone" : "zones"}` : ""}`,
      action: st === "wait" ? "Review" : st === "bad" ? "Fix" : unused ? "Choose zones" : "Open", todo: st === "wait" || st === "bad" || unused,
      go: () => go({ k: "serverDone", id: s.id, rest: [], of: 1 }),
    });
  }
  const gives = (tool: string) => zones.filter((z) => parseTools(z.toolsEnabled).includes(tool)).length;
  if (google?.connected || google?.needsReconnect) {
    const n = gives("google");
    const again = !!google.needsReconnect;
    rows.push({
      id: "google", icon: <Mail size={17} />, name: "Gmail & Calendar", state: again || google.unread ? "bad" : n ? "ok" : "wait", word: again ? "Signed out" : google.unread ? "Not working" : n ? "Working" : "No zone has it",
      detail: again ? "Google ended the sign-in" : google.unread ? problemOf(google.unread).text : [google.email, n ? `${n} ${n === 1 ? "zone" : "zones"}` : ""].filter(Boolean).join(" · "), action: again ? "Reconnect" : google.unread ? "Fix" : n ? "Open" : "Choose zones", todo: again || !!google.unread || !n, go: () => google.unread ? setTab("secrets") : go({ k: "google" }),
    });
  }
  if (searxng) {
    const c = checks.get(`search:${searxng}`);
    rows.push({
      id: "search", icon: <Search size={17} />, name: "SearXNG", state: c?.error ? "bad" : c?.n ? "ok" : "busy", word: c?.error ? "Not working" : c?.n ? "Working" : "Checking",
      detail: c?.error ? `${problemOf(c.error).text}. Built-in engines fill in` : searxng.replace(/^https?:\/\//, ""), action: c?.error ? "Fix" : "Open", todo: !!c?.error, go: () => go({ k: "search", url: searxng }),
    });
  }
  for (const t of triggers.filter((x) => x.kind === "imap" || x.kind === "github")) {
    rows.push({
      id: t.id, icon: t.kind === "imap" ? <Mail size={17} /> : <Github size={17} />, name: t.name, state: t.lastError ? "bad" : t.enabled ? "ok" : "off", word: t.lastError ? "Not working" : t.enabled ? "Working" : "Paused",
      detail: t.lastError ? problemOf(t.lastError).text : t.kind === "imap" ? `Mail · ${t.config.username}` : `GitHub · ${t.config.repo}`, action: t.lastError ? "Fix" : "Open", todo: !!t.lastError, go: () => setTab("automations"),
    });
  }
  const talks = [settings.sttProviderId ? ["voice", "Dictation", settings.sttProviderId] : null, settings.ttsProviderId ? ["speech", "Read aloud", settings.ttsProviderId] : null].filter((x): x is string[] => !!x);
  for (const [tab, name, by] of talks) {
    const via = providers.find((p) => p.id === by);
    rows.push({ id: tab, icon: tab === "voice" ? <Mic size={17} /> : <Volume2 size={17} />, name, state: "ok", word: "Set up", detail: by === LOCAL_STT_PROVIDER ? "On your computer" : via ? `Through ${via.name}` : "On this device", action: "Open", go: () => setTab(tab) });
  }
  const paired = devices.filter((d) => !d.revokedAt);
  if (paired.length) rows.push({ id: "devices", icon: <Smartphone size={17} />, name: "Phone & web", state: "ok", word: "Paired", detail: paired.slice(0, 3).map((d) => d.name).join(", "), action: "Open", go: () => setTab("remote") });
  rows.sort((a, b) => Number(!!b.todo) - Number(!!a.todo));
  const left = rows.filter((r) => r.todo).length;

  return (
    <div className="flex flex-col gap-7">
      <KeychainNote />
      <PasteBox go={go} />
      {!ALONE && <OnThisComputer providers={providers} searxng={searxng} go={go} />}

      {rows.length > 0 && (
        <section data-connected>
          <h3 className="mb-2 text-sm font-medium">Connected</h3>
          {left > 0 && <div className={`-mt-1 mb-2 text-xs ${MUTED}`}>{left} {left === 1 ? "needs" : "need"} you.</div>}
          <ApproveAllWaiting servers={servers} className="mb-2" />
          <ul className="overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]">
            {rows.map((r) => <RowView key={r.id} row={r} />)}
          </ul>
        </section>
      )}

      <section data-search="gmail|calendar|google|oauth|draft|read-only|imap|github|ollama|lm studio|openai|searxng|mcp|microphone|phone|qr|shared board|connector|api key">
        <h3 className="mb-2 text-sm font-medium">Add a connection</h3>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(min(100%,13rem),1fr))] gap-2 narrow:grid-cols-2">
          <Tile icon={<Boxes size={17} />} name="Models" hint="OpenAI, Claude, Ollama…" onClick={() => go({ k: "model", value: {} })} />
          <Tile icon={<Wrench size={17} />} name="Tools" hint="MCP servers, ready or your own" onClick={() => go({ k: "tools" })} />
          {!ALONE && !google?.connected && <Tile icon={<Mail size={17} />} name="Gmail & Calendar" hint="Read mail and events" onClick={() => go({ k: "google" })} />}
          <Tile icon={<Github size={17} />} name="GitHub" hint="Repos, issues, pull requests" onClick={() => go({ k: "tools", start: { entry: "github", values: {} } })} />
          {!ALONE && <Tile icon={<Mail size={17} />} name="Another mailbox" hint="Any mail, by IMAP" onClick={() => newAutomation("imap")} />}
          {!searxng && <Tile icon={<Search size={17} />} name="Web search" hint="Your own SearXNG" onClick={() => go({ k: "search", url: "" })} />}
          {!settings.sttProviderId && <Tile icon={<Mic size={17} />} name="Dictation" hint="Talk instead of typing" onClick={() => setTab("voice")} />}
          {!settings.ttsProviderId && <Tile icon={<Volume2 size={17} />} name="Read aloud" hint="Answers spoken to you" onClick={() => setTab("speech")} />}
          {!paired.length && <Tile icon={<Smartphone size={17} />} name={ALONE ? "My computer" : "Phone & web"} hint={ALONE ? "Use it from this phone" : "This app on other devices"} onClick={() => setTab("remote")} />}
          {!ALONE && <Tile icon={<PenLine size={17} />} name="Shared board" hint="Join a friend's by link" onClick={() => openShare(JOIN)} />}
        </div>
      </section>
    </div>
  );
}

const DOT: Record<State, string> = { ok: "bg-green-500", bad: "bg-red-500", wait: "bg-amber-500", busy: "bg-[var(--color-text-muted)] animate-pulse", off: "bg-[var(--color-border)]" };

function RowView({ row: r }: { row: Row }) {
  return (
    <li className="flex items-center gap-3 border-b border-[var(--color-border)] px-3 py-2.5 last:border-b-0" data-connection={r.name} data-state={r.state}>
      <Glyph>{r.icon}</Glyph>
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-center gap-2.5 narrow:flex-wrap narrow:gap-y-0">
          <span className="min-w-0 truncate text-sm font-medium">{r.name}</span>
          <span className={`flex shrink-0 items-center gap-1.5 text-xs ${MUTED}`}>
            <span aria-hidden className={`size-1.5 rounded-full ${DOT[r.state]}`} /> {r.word}
          </span>
        </div>
        <div className={`truncate text-xs ${MUTED}`}>{r.detail}</div>
      </div>
      <button type="button" onClick={r.go} aria-label={`${r.action}: ${r.name}`} className={`${r.todo ? PRIMARY : BTN} shrink-0`}>{r.action}</button>
    </li>
  );
}

const Glyph = ({ children }: { children: React.ReactNode }) => (
  <span className={`flex size-9 shrink-0 items-center justify-center rounded-lg bg-[var(--color-panel-hover)] ${MUTED}`}>{children}</span>
);

function Tile({ icon, name, hint, onClick }: { icon: React.ReactNode; name: string; hint: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="group flex min-w-0 items-center gap-3 rounded-xl border border-[var(--color-border)] px-3 py-2.5 text-left transition-colors hover:border-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] narrow:flex-col narrow:items-start narrow:gap-2">
      <span className={`shrink-0 ${MUTED} transition-colors group-hover:text-[var(--color-accent)]`}>{icon}</span>
      <span className="min-w-0">
        <span className="block text-[0.8125rem] font-medium">{name}</span>
        <span className={`block text-xs ${MUTED}`}>{hint}</span>
      </span>
    </button>
  );
}

/** One box for a key, a link, a command or a config. What it fills in is the user's to check; nothing is saved or run here. */
function PasteBox({ go }: { go: (s: Step) => void }) {
  const [text, setText] = useState("");
  const [why, setWhy] = useState("");
  const openShare = useApp((s) => s.openShare);

  function take(raw: string) {
    const p = recognise(raw);
    if (!p) return;
    if (p.kind === "unknown") return setWhy(p.why);
    // The box is emptied first: a key goes on only as the form's hidden field.
    setText("");
    setWhy("");
    void route(p);
  }

  async function route(p: Exclude<Pasted, { kind: "unknown" }>) {
    switch (p.kind) {
      case "model": {
        const known = PROVIDER_PRESETS.find((x) => x.id === p.service);
        return go({ k: "model", value: { name: known?.name, baseUrl: known?.baseUrl, apiKey: p.apiKey }, said: p.apiKey ? `That is a key for ${known?.name}. Connect tests it.` : `That is ${known?.name}. Add your key, then connect.` });
      }
      case "modelUrl": return go({ k: "model", value: { name: hostOf(p.url), baseUrl: p.url, apiKey: p.apiKey }, said: "That is a model server. Name it, then connect." });
      case "key": return go({ k: "whose", apiKey: p.apiKey, hint: p.hint });
      case "connector": return go({ k: "tools", start: { entry: p.entry, values: { [p.field]: p.value } } });
      case "mcp": return go({ k: "server", draft: p.servers[0], rest: p.servers.slice(1), of: p.servers.length });
      case "catalog":
        // Only adds entries to the catalog; installing one is still the user's press.
        await api.importConnectors({ json: p.json }).catch(reportError("Couldn't read those servers"));
        return go({ k: "tools" });
      case "google": return ALONE ? setWhy("Google sign-in is set up on your computer.") : go({ k: "google", pasted: p.client });
      case "search": return go({ k: "search", url: p.url });
      case "url": return go({ k: "link", url: p.url });
      case "board": return openShare(`${JOIN}:${p.link}`);
    }
  }

  return (
    <section data-search="paste|api key|config|claude mcp add|npx">
      <h3 className="mb-1 text-sm font-medium">Connect anything</h3>
      <p className={`mb-2 text-xs ${MUTED}`}>Paste a key, a link, a command or a config. You check it before anything happens.</p>
      <form onSubmit={(e) => { e.preventDefault(); take(text); }} className="flex items-start gap-2 rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)] p-1.5 focus-within:border-[var(--color-accent)]">
        <ClipboardPaste size={16} className={`ml-2 mt-2.5 shrink-0 coarse:mt-3 ${MUTED}`} />
        <textarea
          aria-label="Paste a key, link, command or config"
          value={text}
          rows={1}
          spellCheck={false}
          autoCapitalize="none"
          autoCorrect="off"
          onChange={(e) => { setText(e.target.value); setWhy(""); }}
          onPaste={(e) => {
            const clip = e.clipboardData.getData("text");
            // Into an empty box, a paste is the whole answer: no second press.
            if (text.trim() || !clip.trim()) return;
            e.preventDefault();
            setText(clip);
            take(clip);
          }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); take(text); } }}
          placeholder="Paste it here"
          className="min-h-9 min-w-0 flex-1 resize-none bg-transparent px-1 py-2 font-mono text-xs outline-none [field-sizing:content] max-h-40 coarse:min-h-10 coarse:text-base"
        />
        <button type="submit" disabled={!text.trim()} className={`${PRIMARY} min-h-9 shrink-0`}>Continue</button>
      </form>
      {why && <p role="alert" className="mt-2 text-xs text-amber-500">{why}</p>}
    </section>
  );
}

/** Servers already running here, looked for when this page opens. Only 127.0.0.1 is asked, never the network. */
function OnThisComputer({ providers, searxng, go }: { providers: Provider[]; searxng: string; go: (s: Step) => void }) {
  const [found, setFound] = useState<Found[] | null>(null);
  const [busy, setBusy] = useState("");
  const look = useCallback(() => {
    setFound(null);
    api.findLocalServices().then(setFound, () => setFound([]));
  }, []);
  useEffect(look, [look]);
  const fresh = found?.filter((f) => (f.kind === "search" ? !searxng || !samePlace(searxng, f.url) : !providers.some((p) => samePlace(p.baseUrl, f.url)))) ?? [];

  async function connect(f: Found) {
    if (f.kind === "search") return go({ k: "search", url: f.url });
    if (f.needsKey) return go({ k: "model", value: { name: f.name, baseUrl: f.url }, said: "It wants a key. Look in that program's settings." });
    setBusy(f.url);
    try {
      const taken = providers.some((p) => p.name === f.name);
      const p = await api.upsertProvider({ name: taken ? `${f.name} (${new URL(f.url).port})` : f.name, baseUrl: f.url, apiKey: null, defaultModel: pickModel(f.models) });
      await useApp.getState().refreshProviders();
      go({ k: "provider", id: p.id });
    } catch (e) {
      reportError("Couldn't connect it")(e);
      setBusy("");
    }
  }

  return (
    <section data-found>
      <div className="mb-2 flex items-center gap-2">
        <h3 className="text-sm font-medium">On your computer</h3>
        <button type="button" onClick={look} disabled={!found} aria-label="Look again" title="Look again" className={`flex size-7 items-center justify-center rounded-md coarse:size-11 ${MUTED} hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]`}>
          <RefreshCw size={13} className={found ? "" : "animate-spin"} />
        </button>
      </div>
      {fresh.length > 0 ? (
        <ul className="overflow-hidden rounded-xl border border-[var(--color-accent)]/50 bg-[var(--color-accent)]/5">
          {fresh.map((f) => (
            <li key={f.url} className="flex items-center gap-3 border-b border-[var(--color-border)] px-3 py-2.5 last:border-b-0">
              <Glyph>{f.kind === "search" ? <Search size={17} /> : <Server size={17} />}</Glyph>
              <div className="min-w-0 flex-1">
                <div className="truncate text-sm font-medium">{f.name}</div>
                <div className={`truncate text-xs ${MUTED}`}>{f.kind === "search" ? "Running · private web search" : f.needsKey ? "Running · wants a key" : `Running · ${f.models.length} ${f.models.length === 1 ? "model" : "models"}: ${f.models.slice(0, 3).join(", ")}`}</div>
              </div>
              <button type="button" disabled={!!busy} onClick={() => void connect(f)} aria-label={`Connect ${f.name} at ${f.url}`} className={`${PRIMARY} shrink-0`}>{busy === f.url ? <Loader2 size={13} className="animate-spin" /> : "Connect"}</button>
            </li>
          ))}
        </ul>
      ) : (
        <p className={`flex items-center gap-2 text-xs ${MUTED}`}>
          <Monitor size={14} /> {!found ? "Looking for Ollama, LM Studio and others…" : found.length ? "Everything running here is connected." : "Nothing running yet. Start Ollama or LM Studio, then look again."}
        </p>
      )}
    </section>
  );
}

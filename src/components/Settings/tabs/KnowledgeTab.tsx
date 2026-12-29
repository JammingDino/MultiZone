import { useEffect, useRef, useState } from "react";
import { onComputer } from "@/lib/remote/transport";
import { phoneStandalone } from "@/lib/remote/phone";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { ToggleRow } from "@/components/common/Toggle";
import { MiddlePath } from "@/components/common/MiddlePath";
import { RefreshCw, Loader2, Folder, FolderOpen } from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import type { GlobalKbView, IndexSummary, KbDocument } from "@/lib/types";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { ErrorNote } from "@/components/common/ErrorNote";
import { reportError } from "@/lib/reportError";
import { EverythingSettings } from "@/components/Everything/EverythingSettings";

export function KnowledgeTab() {
  const [ask, askDialog] = useConfirmDelete();
  const providers = useApp((s) => s.providers);
  const appSettings = useApp((s) => s.appSettings);
  const setAppSettings = useApp((s) => s.setAppSettings);

  const [kb, setKb] = useState<GlobalKbView | null>(null);
  const [providerId, setProviderId] = useState<string | null>(null);
  const [model, setModel] = useState("");
  const [modelOptions, setModelOptions] = useState<string[]>([]);
  const [docs, setDocs] = useState<KbDocument[]>([]);
  const [showDocs, setShowDocs] = useState(false);
  const [savingCfg, setSavingCfg] = useState(false);
  const [indexing, setIndexing] = useState(false);
  const [summary, setSummary] = useState<IndexSummary | null>(null);
  const [error, setError] = useState<string | null>(null);

  const savedProvider = kb?.providerId ?? null;
  const savedModel = kb?.embeddingModel ?? "";
  const dirty = (providerId ?? null) !== savedProvider || model.trim() !== savedModel;
  const dir = appSettings.defaultDirectory?.trim();

  const last = useRef<GlobalKbView | null>(null);
  async function reload() {
    try {
      const view = await api.getGlobalKb();
      const was = last.current;
      last.current = view;
      setKb(view);
      // News of the index must not undo a model being chosen: only what was left as stored follows.
      setProviderId((p) => (p === (was?.providerId ?? null) ? view.providerId : p));
      setModel((m) => (m === (was?.embeddingModel ?? "") ? view.embeddingModel ?? "" : m));
      setDocs(await api.listGlobalKbDocuments());
      return view.indexing;
    } catch (e) {
      setError(String(e));
    }
  }

  useEffect(() => {
    reload().catch(reportError("Couldn't load the knowledge base"));
    const un = api.onKnowledgeUpdated(() => reload().catch(reportError("Couldn't load the knowledge base")));
    return () => { un.then((f) => f()).catch(() => {}); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    let cancelled = false;
    if (!providerId) { setModelOptions([]); return; }
    api.fetchModels(providerId)
      .then((m) => { if (!cancelled) setModelOptions(m); })
      .catch(() => { if (!cancelled) setModelOptions([]); });
    return () => { cancelled = true; };
  }, [providerId]);

  async function pickDir() {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") setAppSettings({ defaultDirectory: selected });
  }

  // Leaving the tab ends the loop that follows a rebuild.
  const here = useRef(true);
  useEffect(() => { here.current = true; return () => { here.current = false; }; }, []);

  async function saveConfig() {
    setSavingCfg(true);
    setError(null);
    try {
      await api.setGlobalKbConfig(providerId, model.trim() || null);
      await reload();
      setSummary(null);
    } catch (e) {
      setError(String(e));
      return;
    } finally {
      setSavingCfg(false);
    }
    // "Apply & rebuild": the app rebuilds the index in the background; follow it until it is done.
    if (providerId && model.trim() && dir) {
      setIndexing(true);
      try {
        while (here.current && await reload()) await new Promise((r) => setTimeout(r, 700));
      } finally {
        setIndexing(false);
      }
    }
  }

  async function runIndex() {
    setIndexing(true);
    setError(null);
    setSummary(null);
    try {
      setSummary(await api.indexGlobalKnowledge());
      await reload();
    } catch (e) {
      setError(String(e));
    } finally {
      setIndexing(false);
    }
  }

  async function clearAll() {
    if (!(await ask({ name: "What was read from your files", action: "Clear", detail: "Chats can't search your files until you read the folder again. The files themselves stay." }))) return;
    await api.clearGlobalKnowledge();
    await reload();
    setSummary(null);
  }

  return (
    <div className="flex flex-col gap-4">
      {askDialog}
      <section data-search="index|indexing|indexed documents|clear index|rebuild|chunks|index folder|not indexed yet|keep the index up to date|apply & rebuild|embedding provider">
        <h3 className="mb-1 text-sm font-medium">Knowledge</h3>
        <p className="text-xs text-[var(--color-text-muted)]">Let chats search your own files.</p>
      </section>

      {/* Default directory + global index: a phone has no folders */}
      {!phoneStandalone() && (
      <section data-search="index|re-index|chunks|documents" className={CARD}>
        <h4 className="text-sm font-medium">Your files</h4>
        <p className="mb-2.5 text-xs text-[var(--color-text-muted)]">Chats search this folder by words, and by meaning too with the model below.</p>
        <div className="mb-2 flex items-center gap-2">
          {dir ? (
            <div className="flex min-w-0 flex-1 items-center gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-xs">
              <FolderOpen size={13} className="shrink-0 text-[var(--color-text-muted)]" />
              <MiddlePath path={dir} className="flex-1" />
            </div>
          ) : (
            <span className="flex-1 text-xs text-[var(--color-text-muted)]">No folder chosen yet.</span>
          )}
          {onComputer() && (
            <button onClick={pickDir} className="flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
              <Folder size={12} /> {dir ? "Change" : "Choose"}
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={runIndex}
            disabled={indexing || !dir || dirty}
            title={
              !dir ? "Choose a folder first."
                : dirty ? "Apply the model change below first."
                : "Read the folder's files so chats can search them."
            }
            className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
          >
            {indexing ? <Loader2 size={12} className="animate-spin" /> : <RefreshCw size={12} />}
            {indexing ? "Reading…" : (kb && kb.documentCount > 0 ? "Read again" : "Read the folder")}
          </button>
          {kb && kb.documentCount > 0 && (
            <button onClick={() => clearAll().catch(reportError("Couldn't forget the files"))} className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)]">
Forget these files
            </button>
          )}
          {kb && (
            <span className="text-2xs text-[var(--color-text-muted)]">
              {kb.documentCount > 0
                ? <>{kb.documentCount} file{kb.documentCount === 1 ? "" : "s"}, {kb.chunkCount} passage{kb.chunkCount === 1 ? "" : "s"}{kb.indexedAt ? ` · read ${new Date(kb.indexedAt).toLocaleString()}` : ""}</>
                : "Not read yet."}
            </span>
          )}
        </div>

        {summary && (
          <div className="mt-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2 text-2xs text-[var(--color-text-muted)]">
            Read {summary.indexed}, unchanged {summary.unchanged}, removed {summary.removed}, failed {summary.failed}
            {summary.totalChunks ? ` · ${summary.totalChunks} new passage${summary.totalChunks === 1 ? "" : "s"}` : ""}.
            {summary.errors.length > 0 && (
              <ul className="mt-1 list-inside list-disc text-[var(--color-danger-ink)]">
                {summary.errors.slice(0, 8).map((e, i) => <li key={i} className="truncate" title={e}>{e}</li>)}
              </ul>
            )}
          </div>
        )}

        {error && (
          <ErrorNote error={error} className="mt-2 rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />
        )}

        {docs.length > 0 && (
          <div className="mt-2">
            <button onClick={() => setShowDocs((v) => !v)} className="text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">
              {showDocs ? "Hide" : "Show"} the files read ({docs.length})
            </button>
            {showDocs && (
              <div className="mt-1.5 flex max-h-48 flex-col gap-1 overflow-y-auto">
                {docs.map((d) => (
                  <div key={d.id} className="flex items-center justify-between gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-2xs">
                    <MiddlePath path={d.path} className="flex-1" />
                    <span className="shrink-0 text-[var(--color-text-muted)]">{d.chunkCount} chunk{d.chunkCount === 1 ? "" : "s"}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        <div className="mt-2 border-t border-[var(--color-border)] pt-1.5">
          <ToggleRow label="Read files again when they change"  checked={!!appSettings.autoReindex} onChange={() => setAppSettings({ autoReindex: !appSettings.autoReindex })} />
          <ToggleRow label="On in new chats" description="Chats can search these files from the first message. A project can turn it off." checked={!!appSettings.knowledgeDefaultEnabled} onChange={() => setAppSettings({ knowledgeDefaultEnabled: !appSettings.knowledgeDefaultEnabled })} />
        </div>
      </section>
      )}

      {/* Default embedding provider + model */}
      <section className={CARD}>
        <h4 className="text-sm font-medium">Embedding model</h4>
        <p className="mb-2.5 text-xs text-[var(--color-text-muted)]">Turns files into something chats can search. New projects use it too. For a local one, add Ollama and pick <code className="rounded bg-[var(--color-bg)] px-1">nomic-embed-text</code>.</p>
        <div className="grid grid-cols-2 narrow:grid-cols-1 gap-2">
          <label className="block">
            <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Provider</div>
            <select value={providerId ?? ""} onChange={(e) => setProviderId(e.target.value || null)} className="input">
              <option value="">— none —</option>
              {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
            </select>
          </label>
          <label className="block">
            <div className="mb-1 text-2xs text-[var(--color-text-muted)]">Model</div>
            <ModelCombobox
              value={model}
              onChange={setModel}
              options={modelOptions}
              placeholder="e.g. text-embedding-3-small"
              className="input"
              disabled={!providerId}
            />
          </label>
        </div>
        {dirty && (
          <div className="mt-2 flex items-center justify-between gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1.5 text-2xs text-[var(--color-text-muted)]">
            {/* Not a save button: applying this *discards* the existing index,
                because the vectors belong to the old model's space. It stays an
                explicit press for the same reason a delete does. */}
            <span>This reads every file again with the new model.</span>
            <button onClick={saveConfig} disabled={savingCfg} className={`shrink-0 rounded px-2 py-1 ${PRIMARY_ACTION}`}>
              {savingCfg ? "Applying…" : "Apply and read again"}
            </button>
          </div>
        )}
      </section>

      {!phoneStandalone() && <div className={CARD}><EverythingSettings /></div>}
    </div>
  );
}

/** Settings cards: one bordered group per subject, as Phone & remote and Speech use. */
const CARD = "rounded-lg border border-[var(--color-border)] p-3";

// ─── Memory ─────────────────────────────────────────────────────────────────────

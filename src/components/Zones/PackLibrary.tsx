import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Download, Loader2, RefreshCw } from "lucide-react";
import * as api from "@/lib/tauri";
import { errorText } from "@/lib/errors";
import { useApp } from "@/store/app";
import { KIND_LABEL, type LibraryView, type PackPreview, type UpdatePreview, type UpdateResult } from "@/lib/packs";

const button =
  "flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50";
const input = "min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]";

/** The library address (a GitHub repo) as a field: Settings → Data → Packs and the zone library both show it. */
export function LibrarySourceField({ onSaved }: { onSaved?: (url: string) => void }) {
  const [url, setUrl] = useState("");
  const [saved, setSaved] = useState("");
  const [msg, setMsg] = useState<string | null>(null);
  useEffect(() => {
    void api.getLibrarySource().then((u) => { setUrl(u); setSaved(u); }).catch(() => {});
  }, []);
  async function save() {
    try {
      const u = await api.setLibrarySource(url);
      setSaved(u);
      setMsg(u ? "Saved." : "Cleared.");
      onSaved?.(u);
    } catch (e) {
      setMsg(errorText(e));
    }
  }
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <input aria-label="Library address" className={input} placeholder="https://github.com/you/your-library" value={url}
          onChange={(e) => setUrl(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void save(); }} />
        <button onClick={save} disabled={url.trim() === saved} className={button}>Save</button>
      </div>
      {msg && <span className="text-2xs text-[var(--color-text-muted)]">{msg}</span>}
    </div>
  );
}

/**
 * Your own library in the zone library, beside the curated entries: the packs a
 * GitHub repo you control lists, installed with the usual preview, with
 * "Update available" and the changes shown when the repo has a newer version.
 */
export function PackLibrary() {
  const [view, setView] = useState<LibraryView | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [install, setInstall] = useState<{ id: string; name: string; preview: PackPreview } | null>(null);
  const [update, setUpdate] = useState<{ preview: UpdatePreview; theirs: Record<string, boolean> } | null>(null);
  const [done, setDone] = useState<UpdateResult | null>(null);

  const load = useCallback(() => api.libraryPacks().then(setView).catch((e) => setMsg(errorText(e))), []);
  useEffect(() => { void load(); }, [load]);

  const run = async (id: string, f: () => Promise<void>) => {
    setBusy(id);
    setMsg(null);
    try { await f(); } catch (e) { setMsg(errorText(e)); } finally { setBusy(null); }
  };

  const showInstall = (id: string, name: string) => run(id, async () => setInstall({ id, name, preview: await api.libraryPreview(id) }));
  const doInstall = () => install && run(install.id, async () => {
    const r = await api.libraryInstall(install.id, install.preview.hash);
    setInstall(null);
    setMsg(`Installed ${r.installed.length} item${r.installed.length === 1 ? "" : "s"}${r.failures.length ? `; not installed: ${r.failures.join("; ")}` : ""}.`);
    void useApp.getState().refreshZones?.();
    await load();
  });
  const showUpdate = (id: string) => run(id, async () => {
    setDone(null);
    setUpdate({ preview: await api.libraryUpdatePreview(id), theirs: {} });
  });
  const doUpdate = () => update && run(update.preview.packId, async () => {
    const choices = Object.fromEntries(Object.entries(update.theirs).filter(([, v]) => v).map(([k]) => [k, "theirs"]));
    setDone(await api.libraryUpdate(update.preview.packId, choices, update.preview.hash));
    setUpdate(null);
    void useApp.getState().refreshZones?.();
    await load();
  });

  return (
    <section aria-label="Your library" className="mt-6">
      <div className="mb-3 text-2xs font-semibold text-[var(--color-text-muted)]">
        From your library{view?.name ? ` · ${view.name}` : ""}
      </div>
      {!view?.source ? (
        <div className="flex flex-col gap-2 rounded-lg border border-dashed border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-4 text-[0.78125rem] text-[var(--color-text-muted)]">
          Add a GitHub repo of packs to list them here.
          <LibrarySourceField onSaved={() => void load()} />
        </div>
      ) : (
        <div className="flex flex-col gap-2">
          {view.error && <div className="text-xs text-[var(--color-danger-ink)]">{view.error}</div>}
          {view.packs.map((p) => (
            <div key={p.id} className="flex items-start justify-between gap-3 rounded-lg border border-[var(--color-border)] px-3 py-2">
              <div className="min-w-0">
                <div className="text-[0.8125rem] font-medium">{p.name} <span className="text-2xs font-normal text-[var(--color-text-muted)]">{p.version}</span></div>
                {p.description && <div className="text-xs text-[var(--color-text-muted)]">{p.description}</div>}
                {p.installedVersion && !p.updateAvailable && <div className="text-2xs text-[var(--color-text-muted)]">Installed {p.installedVersion}</div>}
              </div>
              {p.updateAvailable ? (
                <button onClick={() => showUpdate(p.id)} disabled={busy === p.id} className={`${button} shrink-0 border-[var(--color-accent)] text-[var(--color-accent)]`}>
                  {busy === p.id ? <Loader2 size={13} className="animate-spin" /> : <RefreshCw size={13} />} Update available
                </button>
              ) : !p.installedVersion ? (
                <button onClick={() => showInstall(p.id, p.name)} disabled={busy === p.id} className={`${button} shrink-0`}>
                  {busy === p.id ? <Loader2 size={13} className="animate-spin" /> : <Download size={13} />} Install
                </button>
              ) : null}
            </div>
          ))}
          {!view.error && view.packs.length === 0 && <div className="text-xs text-[var(--color-text-muted)]">No packs in this library yet.</div>}
          <details className="text-xs text-[var(--color-text-muted)]">
            <summary className="cursor-pointer">Library address</summary>
            <div className="mt-1"><LibrarySourceField onSaved={() => void load()} /></div>
          </details>
        </div>
      )}
      {msg && <div role="status" className="mt-2 text-xs text-[var(--color-text-muted)]">{msg}</div>}

      {install && (
        <div role="region" aria-label="Pack preview" className="mt-3 flex flex-col gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-xs">
          <div className="font-medium">Install “{install.name}”?</div>
          {install.preview.runsCode.length > 0 && <Warn lines={install.preview.runsCode} />}
          <ul className="flex flex-col gap-1">
            {install.preview.items.map((it, i) => (
              <li key={i}><Tag>{KIND_LABEL[it.kind]}</Tag> <span className="font-medium">{it.installAs}</span>
                {it.detail && <div className="truncate text-[var(--color-text-muted)]" title={it.detail}>{it.detail}</div>}
                {!!it.needs?.length && <div className="text-amber-600">Fill in afterwards in Settings → MCP: {it.needs.join(", ")}</div>}</li>
            ))}
          </ul>
          <div className="flex gap-2">
            <button onClick={doInstall} disabled={!!busy} className={button}>Install</button>
            <button onClick={() => setInstall(null)} className={button}>Cancel</button>
          </div>
        </div>
      )}

      {update && (
        <div role="region" aria-label="Update preview" className="mt-3 flex flex-col gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-xs">
          <div className="font-medium">Update “{update.preview.name}” {update.preview.fromVersion} → {update.preview.toVersion}</div>
          {update.preview.runsCode.length > 0 && <Warn lines={update.preview.runsCode} />}
          <ul className="flex flex-col gap-2">
            {update.preview.items.map((it) => {
              const key = `${it.kind}:${it.packId}`;
              return (
                <li key={key}>
                  <Tag>{KIND_LABEL[it.kind]}</Tag> <span className="font-medium">{it.name}</span>{" "}
                  <span className="text-[var(--color-text-muted)]">{it.status === "removed" ? "no longer in the pack (yours stays)" : it.status}</span>
                  {it.lines.map((l) => <div key={l} className="break-words text-[var(--color-text-muted)]">{l}</div>)}
                  {it.deletedHere && <div className="text-[var(--color-text-muted)]">You deleted this one; it stays deleted.</div>}
                  {it.edited && (
                    <div className="mt-1 flex items-center gap-3" role="radiogroup" aria-label={`Which ${it.name} to keep`}>
                      <span className="text-amber-600">You changed this one too.</span>
                      {[false, true].map((theirs) => (
                        <label key={String(theirs)} className="flex items-center gap-1">
                          <input type="radio" name={key} checked={!!update.theirs[key] === theirs}
                            onChange={() => setUpdate({ ...update, theirs: { ...update.theirs, [key]: theirs } })} />
                          {theirs ? "Take the new one" : "Keep mine"}
                        </label>
                      ))}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
          <div className="flex gap-2">
            <button onClick={doUpdate} disabled={!!busy} className={button}>Update</button>
            <button onClick={() => setUpdate(null)} className={button}>Not now</button>
          </div>
        </div>
      )}

      {done && (
        <div role="status" className="mt-3 text-xs">
          Updated to {done.version}.
          {done.updated.length > 0 && <div>Updated: {done.updated.join(", ")}.</div>}
          {done.kept.length > 0 && <div>Kept your version of: {done.kept.join(", ")}.</div>}
          {done.added.length > 0 && <div>Added: {done.added.join(", ")}.</div>}
          {done.removedFromPack.length > 0 && <div>No longer in the pack, left alone: {done.removedFromPack.join(", ")}.</div>}
          {done.failures.length > 0 && <div className="text-[var(--color-danger-ink)]">Not updated: {done.failures.join("; ")}</div>}
        </div>
      )}
    </section>
  );
}

function Tag({ children }: { children: React.ReactNode }) {
  return <span className="mr-1 rounded bg-[var(--color-panel)] px-1.5 py-px text-2xs text-[var(--color-text-muted)]">{children}</span>;
}

export function Warn({ lines }: { lines: string[] }) {
  return (
    <div className="flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2">
      <AlertTriangle size={13} className="mt-px shrink-0 text-amber-500" />
      <ul className="flex flex-col gap-0.5">{lines.map((l) => <li key={l} className="break-words">{l}</li>)}</ul>
    </div>
  );
}

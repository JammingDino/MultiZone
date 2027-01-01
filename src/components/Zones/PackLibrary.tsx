import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, Download, Loader2, RefreshCw } from "lucide-react";
import * as api from "@/lib/tauri";
import { errorText } from "@/lib/errors";
import { useApp } from "@/store/app";
import { isStale } from "@/lib/boardLive";
import { LongText } from "@/components/common/LongText";
import { plainly } from "@/components/Message/visuals/families";
import { choiceHint, KIND_LABEL, type LibraryView, type PackPreview, type UpdateChoice, type UpdatePreview, type UpdateResult } from "@/lib/packs";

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
  const [update, setUpdate] = useState<{ preview: UpdatePreview; choices: Record<string, UpdateChoice> } | null>(null);
  const [done, setDone] = useState<UpdateResult | null>(null);
  const [cut, setCut] = useCuts();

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
    setUpdate({ preview: await api.libraryUpdatePreview(id), choices: {} });
  });
  const doUpdate = () => update && run(update.preview.packId, async () => {
    try {
      setDone(await api.libraryUpdate(update.preview.packId, update.choices, update.preview.seen));
    } catch (e) {
      if (!isStale(e)) throw e;
      setUpdate({ preview: await api.libraryUpdatePreview(update.preview.packId), choices: {} });
      setMsg("Something changed since you looked, so nothing was updated. This is the update as it is now.");
      return;
    }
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
      {install && (
        <div role="region" aria-label="Pack preview" className="mt-3 flex flex-col gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-xs">
          <div className="font-medium">Install “{plainly(install.name)}”?</div>
          <PackItems key={install.preview.hash} preview={install.preview} />
          <div className="flex gap-2">
            <button onClick={doInstall} disabled={!!busy} className={button}>Install</button>
            <button onClick={() => setInstall(null)} className={button}>Cancel</button>
          </div>
        </div>
      )}

      {update && (
        <div key={update.preview.seen} role="region" aria-label="Update preview" className="mt-3 flex flex-col gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-xs">
          <div className="font-medium">Update “{plainly(update.preview.name)}” {update.preview.fromVersion} → {update.preview.toVersion}</div>
          <Warn lines={[...update.preview.runsCode, ...tooLong(update.preview.items.some((it) => cut[`${update.preview.seen} ${it.kind}:${it.packId}`]), "update")]} />
          <ul className="flex flex-col gap-2">
            {update.preview.items.map((it) => {
              const key = `${it.kind}:${it.packId}`;
              const choice = update.choices[key] ?? "mine";
              return (
                <li key={key}>
                  <Tag>{KIND_LABEL[it.kind]}</Tag> <span className="font-medium">{plainly(it.name)}</span>{" "}
                  <span className="text-[var(--color-text-muted)]">{it.status !== "removed" ? it.status : it.deletedHere ? "no longer in the pack" : "no longer in the pack (yours stays)"}</span>
                  {it.lines.length > 0 && <ul className="mt-0.5 flex list-disc flex-col gap-0.5 pl-4 text-[var(--color-text-muted)]">{it.lines.map((l, i) => <li key={i} className="break-words">{plainly(l)}</li>)}</ul>}
                  {!it.deletedHere && <LongText name={it.name} texts={it.texts} shown={it.lines} command={it.kind === "mcpServer"} onCut={(v) => setCut(`${update.preview.seen} ${key}`, v)} />}
                  {it.deletedHere && it.status !== "removed" && <div className="text-[var(--color-text-muted)]">You deleted this one; it stays deleted.</div>}
                  {it.edited && (
                    <div className="mt-1">
                      <div className="text-amber-600">{it.unsure ? "Installed before MultiZone kept track of changes, so it can't tell whether you changed this one." : "You changed this one too."}</div>
                      <div className="flex flex-wrap items-center gap-x-3" role="radiogroup" aria-label={`Which ${it.name} to keep`}>
                        {(["mine", "theirs", "both"] as const).filter((c) => c !== "both" || it.canKeepBoth).map((c) => (
                          <label key={c} className="flex items-center gap-1 coarse:min-h-10.5">
                            <input type="radio" name={key} checked={choice === c}
                              onChange={() => setUpdate({ ...update, choices: { ...update.choices, [key]: c } })} />
                            {{ mine: "Keep mine", theirs: "Take the new one", both: "Keep both" }[c]}
                          </label>
                        ))}
                      </div>
                      <div className="text-[var(--color-text-muted)]">{choiceHint(it.kind, choice)}</div>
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

      {/* Under the previews: that is where the button they pressed is. */}
      {msg && <div role="status" className="mt-2 text-xs text-[var(--color-text-muted)]">{msg}</div>}
      {done && (
        <div role="status" className="mt-3 text-xs">
          Updated to {done.version}.
          {done.updated.length > 0 && <div>Updated: {done.updated.join(", ")}.</div>}
          {done.kept.length > 0 && <div>Kept your version of: {done.kept.join(", ")}.</div>}
          {done.added.length > 0 && <div>Added: {done.added.join(", ")}.</div>}
          {done.removedFromPack.length > 0 && <div>No longer in the pack, left alone: {done.removedFromPack.join(", ")}.</div>}
          {done.failures.length > 0 && <div className="text-[var(--color-danger-ink)]">Not updated: {done.failures.join("; ")}. The pack still says Update available, to try again.</div>}
        </div>
      )}
    </section>
  );
}

function Tag({ children }: { children: React.ReactNode }) {
  return <span className="mr-1 rounded bg-[var(--color-panel)] px-1.5 py-px text-2xs text-[var(--color-text-muted)]">{children}</span>;
}

const tooLong = (cut: boolean, then: "install" | "update"): string[] =>
  cut ? [`Some of its texts are longer than what shows here. Read them all before you ${then}.`] : [];

/** Which items have more to read than what shows. */
function useCuts() {
  const [cut, set] = useState<Record<string, boolean>>({});
  return [cut, (key: string, v: boolean) => set((c) => (!!c[key] === v ? c : { ...c, [key]: v }))] as const;
}

/** What installing a pack brings, wherever the pack comes from: what to know first, then an item a row. */
export function PackItems({ preview }: { preview: PackPreview }) {
  const [cut, setCut] = useCuts();
  return (
    <>
      <Warn lines={[...preview.runsCode, ...tooLong(Object.values(cut).some(Boolean), "install")]} />
      <ul className="flex flex-col gap-1.5">
        {preview.items.map((it, i) => (
          <li key={i} className="min-w-0"><Tag>{KIND_LABEL[it.kind]}</Tag> <span className="font-medium">{plainly(it.installAs)}</span>
            {it.installAs !== it.name.trim() && <span className="text-[var(--color-text-muted)]"> (you already have “{plainly(it.name)}”)</span>}
            <LongText name={it.installAs} texts={it.texts} line={it.detail.replace(/ · $/, "")} command={it.kind === "mcpServer"} onCut={(v) => setCut(String(i), v)} />
            {!!it.needs?.length && <div className="text-amber-600">Fill in afterwards in Settings → MCP: {plainly(it.needs.join(", "))}</div>}</li>
        ))}
      </ul>
    </>
  );
}

export function Warn({ lines }: { lines: string[] }) {
  if (!lines.length) return null;
  return (
    <div className="flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2">
      <AlertTriangle size={13} className="mt-px shrink-0 text-amber-500" />
      <ul className="flex flex-col gap-0.5">{lines.map((l) => <li key={l} className="break-words">{plainly(l)}</li>)}</ul>
    </div>
  );
}

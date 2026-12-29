import { useEffect, useRef, useState } from "react";
import { AlertTriangle, FileDown, FileUp, Loader2, Package } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { saveTextFile } from "@/lib/saveFile";
import { errorText } from "@/lib/errors";
import { reportError } from "@/lib/reportError";
import { PickList } from "./controls";
import { LibrarySourceField } from "../Zones/PackLibrary";
import { KIND_LABEL, packFileName, packFromText, usePackRequest, type Pack, type PackInstallResult, type PackPreview, type PackSelection } from "@/lib/packs";

type Row = { id: string; name: string };
type Lists = { skills: Row[]; folders: Row[]; mcp: Row[]; runs: Row[]; automations: Row[]; boards: Row[] };
type Key = "zoneIds" | "skillIds" | "skillFolders" | "mcpServerIds" | "savedRunIds" | "triggerIds" | "boardIds";

const button =
  "flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2.5 py-1 coarse:min-h-10.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:cursor-not-allowed disabled:opacity-50";

/**
 * Settings → Data → Packs: share zones, skills, MCP servers, saved runs,
 * automations and boards as one file, and install one with a preview of what it brings. The
 * same three routes the API has (`/api/packs/*`); keys never go in.
 */
export function PacksSection() {
  const zones = useApp((s) => s.zones);
  const req = usePackRequest();
  const [lists, setLists] = useState<Lists>({ skills: [], folders: [], mcp: [], runs: [], automations: [], boards: [] });
  const [sel, setSel] = useState<PackSelection>({});
  const [choosing, setChoosing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [pending, setPending] = useState<{ pack: Pack; preview: PackPreview } | null>(null);
  const [result, setResult] = useState<PackInstallResult | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const quiet = <T,>(p: Promise<T[]>) => p.catch(() => [] as T[]);
    void Promise.all([quiet(api.listSkills()), quiet(api.listSkillPacks()), quiet(api.listMcpServers()), quiet(api.listSavedRuns()), quiet(api.listTriggers()), quiet(api.listBoards())]).then(
      ([skills, folders, mcp, runs, automations, boards]) =>
        setLists({
          skills: skills.map((s) => ({ id: s.id, name: s.name })),
          folders: folders.map((p) => ({ id: p.name, name: p.name })),
          mcp: mcp.map((m) => ({ id: m.id, name: m.name })),
          runs: runs.map((r) => ({ id: r.id, name: r.name })),
          automations: automations.map((t) => ({ id: t.id, name: t.name })),
          boards: boards.map((b) => ({ id: b.id, name: b.title })),
        }),
    );
  }, []);

  // An entry point (a zone's menu, a board, a dropped file) asked for something.
  useEffect(() => {
    if (req.share) {
      setSel(req.share);
      setChoosing(true);
    }
    if (req.install) void stage(req.install);
  }, [req.nonce]);

  const picked = (k: Key) => sel[k] ?? [];
  const toggle = (k: Key, id: string) =>
    setSel((s) => ({ ...s, [k]: (s[k] ?? []).includes(id) ? (s[k] ?? []).filter((x) => x !== id) : [...(s[k] ?? []), id] }));
  const setAll = (k: Key, rows: Row[], on: boolean) => setSel((s) => ({ ...s, [k]: on ? rows.map((r) => r.id) : [] }));
  const count = (["zoneIds", "skillIds", "skillFolders", "mcpServerIds", "savedRunIds", "triggerIds", "boardIds"] as Key[]).reduce((n, k) => n + picked(k).length, 0);

  async function share() {
    setBusy(true);
    setMsg(null);
    try {
      const pack = await api.exportPack(sel);
      if (await saveTextFile(packFileName(pack.name), JSON.stringify(pack, null, 2), [{ name: "MultiZone pack", extensions: ["json"] }])) {
        const stayed = (pack.boards ?? []).reduce((n, b) => n + (b.leftOut ?? 0), 0);
        setMsg(`Saved “${pack.name}”. No keys or tokens are in it.${stayed ? ` ${stayed} ${stayed === 1 ? "card" : "cards"} on its boards stayed here: chats, goals, windows and the like are yours alone.` : ""}`);
      }
    } catch (e) {
      reportError("Couldn't save the pack")(e);
    } finally {
      setBusy(false);
    }
  }

  async function stage(pack: Pack) {
    setResult(null);
    setMsg(null);
    setPending(null); // or the pack before stays up to install when this one can't be read
    try {
      setPending({ pack, preview: await api.previewPack(pack) });
    } catch (e) {
      setMsg(errorText(e));
    }
  }

  async function onFile(file: File | undefined) {
    if (!file) return;
    const pack = packFromText(await file.text());
    if (!pack) return setMsg("That file isn't a MultiZone pack.");
    await stage(pack);
  }

  async function install() {
    if (!pending) return;
    setBusy(true);
    try {
      const r = await api.installPack(pending.pack);
      setResult(r);
      setPending(null);
      void useApp.getState().refreshZones?.();
    } catch (e) {
      setMsg(`Not installed. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section id="packs" data-search="friend|install|updates|github">
      <h3 className="mb-1 flex items-center gap-1.5 text-sm font-medium"><Package size={14} /> Packs</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Share zones, skills, MCP servers, saved runs, automations and boards as one file. API keys, tokens, passwords and folder paths are never included.
      </p>

      <div className="mb-3 flex flex-col gap-1">
        <span className="text-xs font-medium">Library</span>
        <span className="text-2xs text-[var(--color-text-muted)]">A GitHub repo of packs. They appear in the zone library.</span>
        <LibrarySourceField />
      </div>

      <button onClick={() => setChoosing((v) => !v)} className="flex items-center gap-1 text-xs text-[var(--color-accent)] hover:underline">
        <Disclosure open={choosing} />
        Choose what to share{count ? ` (${count})` : ""}
      </button>
      {choosing && (
        <div className="mt-2 flex flex-col gap-3 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3">
          <input
            aria-label="Pack name"
            placeholder="Pack name (optional)"
            value={sel.name ?? ""}
            onChange={(e) => setSel((s) => ({ ...s, name: e.target.value }))}
            className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs outline-none focus:border-[var(--color-accent)]"
          />
          <p className="text-2xs text-[var(--color-text-muted)]">A zone brings its MCP servers; a run or automation brings its zones.</p>
          <PickList title="Zones" rows={zones} selected={picked("zoneIds")} onToggle={(id) => toggle("zoneIds", id)} onAll={(on) => setAll("zoneIds", zones, on)} />
          <PickList title="Skills" rows={lists.skills} selected={picked("skillIds")} onToggle={(id) => toggle("skillIds", id)} onAll={(on) => setAll("skillIds", lists.skills, on)} />
          <PickList title="Skill folders" rows={lists.folders} selected={picked("skillFolders")} onToggle={(id) => toggle("skillFolders", id)} onAll={(on) => setAll("skillFolders", lists.folders, on)} />
          <PickList title="MCP servers" rows={lists.mcp} selected={picked("mcpServerIds")} onToggle={(id) => toggle("mcpServerIds", id)} onAll={(on) => setAll("mcpServerIds", lists.mcp, on)} />
          <PickList title="Saved runs" rows={lists.runs} selected={picked("savedRunIds")} onToggle={(id) => toggle("savedRunIds", id)} onAll={(on) => setAll("savedRunIds", lists.runs, on)} />
          <PickList title="Automations" rows={lists.automations} selected={picked("triggerIds")} onToggle={(id) => toggle("triggerIds", id)} onAll={(on) => setAll("triggerIds", lists.automations, on)} />
          <PickList title="Boards" rows={lists.boards} selected={picked("boardIds")} onToggle={(id) => toggle("boardIds", id)} onAll={(on) => setAll("boardIds", lists.boards, on)} />
        </div>
      )}

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button onClick={share} disabled={busy || count === 0} className={button}>
          {busy ? <Loader2 size={13} className="animate-spin" /> : <FileDown size={13} />} Save pack…
        </button>
        <button onClick={() => fileInput.current?.click()} disabled={busy} className={button}>
          <FileUp size={13} /> Install a pack…
        </button>
        <input ref={fileInput} type="file" accept=".json,application/json" className="hidden" aria-label="Pack file"
          onChange={(e) => { void onFile(e.target.files?.[0]); e.target.value = ""; }} />
        {msg && <span className="text-xs text-[var(--color-text-muted)]">{msg}</span>}
      </div>

      {pending && (
        <div role="region" aria-label="Pack preview" className="mt-3 flex flex-col gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 text-xs">
          <div className="font-medium">Install “{pending.preview.name}”?</div>
          {pending.preview.description && <div className="text-[var(--color-text-muted)]">{pending.preview.description}</div>}
          {pending.preview.runsCode.length > 0 && (
            <div className="flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2">
              <AlertTriangle size={13} className="mt-px shrink-0 text-amber-500" />
              <ul className="flex flex-col gap-0.5">{pending.preview.runsCode.map((l) => <li key={l} className="break-words">{l}</li>)}</ul>
            </div>
          )}
          <ul className="flex flex-col gap-1.5">
            {pending.preview.items.map((it, i) => (
              <li key={i} className="min-w-0">
                <span className="mr-1.5 rounded bg-[var(--color-panel)] px-1.5 py-px text-2xs text-[var(--color-text-muted)]">{KIND_LABEL[it.kind]}</span>
                <span className="font-medium">{it.installAs}</span>
                {it.installAs !== it.name.trim() && <span className="text-[var(--color-text-muted)]"> (you already have “{it.name}”)</span>}
                {it.detail && <div className="truncate text-[var(--color-text-muted)]" title={it.detail}>{it.detail}</div>}
                {!!it.needs?.length && <div className="text-amber-600">Fill in afterwards in Settings → MCP: {it.needs.join(", ")}</div>}
              </li>
            ))}
          </ul>
          <div className="text-[var(--color-text-muted)]">Skills arrive on, automations paused.</div>
          <div className="flex gap-2">
            <button onClick={install} disabled={busy} className={button}>
              {busy ? <Loader2 size={13} className="animate-spin" /> : <Package size={13} />} Install
            </button>
            <button onClick={() => setPending(null)} className={button}>Cancel</button>
          </div>
        </div>
      )}

      {result && (
        <div role="status" className="mt-3 text-xs">
          Installed {result.installed.length} item{result.installed.length === 1 ? "" : "s"}
          {result.renamed ? `, ${result.renamed} renamed, as you had one with that name` : ""}: {result.installed.map((i) => i.name).join(", ")}.
          {result.failures.length > 0 && <div className="text-[var(--color-danger-ink)]">Not installed: {result.failures.join("; ")}</div>}
        </div>
      )}
    </section>
  );
}

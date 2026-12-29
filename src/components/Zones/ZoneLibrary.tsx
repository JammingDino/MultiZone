import { parseTools } from "@/lib/zoneTools";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  X, Download, Check, Layers, AlertTriangle, Loader2, Sparkles, Bookmark, Package, ChevronLeft, ChevronRight,
  ChevronDown, Plus, Upload, Settings as SettingsIcon, MessageSquare, Trash2, Star, Crown,
  Users,
} from "lucide-react";
import { useApp } from "@/store/app";
import { useZoneById } from "@/lib/zoneById";
import * as api from "@/lib/tauri";
import type { LibraryEntry, Provider, Zone } from "@/lib/types";
import { ALL_TOOLS } from "@/lib/types";
import { getZoneIcon } from "@/lib/zoneIcons";
import { inkMix } from "@/lib/color";
import { BASE_PALETTE } from "@/lib/themes";
import { phoneNow } from "@/lib/mobileLayout";
import { phoneStandalone, toolOnThisDevice } from "@/lib/remote/phone";
import { CODE_TEAM } from "@/lib/defaultZones";

/** A zone's colour as text on the page, pulled toward the text colour where it would read under 4.5:1 (.mz-zone-ink),
 * measured on the theme's own surface: the panel on a dark theme, the page on a light one (the harder of the two). */
function useNameInk() {
  const theme = useApp((s) => s.theme);
  const dark = { ...BASE_PALETTE.dark, ...theme.colorsDark }, light = { ...BASE_PALETTE.light, ...theme.colorsLight };
  return (accent: string) => ({ "--zone": accent, "--ink-dark": `${inkMix(accent, dark.panel, dark.text, 100)}%`, "--ink-light": `${inkMix(accent, light.bg, light.text, 60)}%` }) as React.CSSProperties;
}
import { resolveBaseProvider } from "@/lib/baseZone";
import { installEntry, installTeam, updateFromLibrary, saveZoneToLibrary, importEntryFromJson } from "@/lib/zoneLibrary";
import { ZoneForm } from "./ZoneForm";
import { openPacks, packFromText } from "@/lib/packs";
import { openConnections } from "@/lib/connections";
import { PackLibrary, Warn } from "./PackLibrary";
import { InstalledZones, useZoneActions } from "./InstalledZones";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { Popover } from "@/components/common/Popover";
import { NavItem } from "@/components/common/NavRail";
import { ClaudeImportPanel } from "@/components/Settings/ClaudeImportPanel";
import { useDismissOnEscape } from "@/lib/useDismissOnEscape";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { reportError } from "@/lib/reportError";

type View = "yours" | "library" | "detail" | "editor" | "claude";

function toolLabel(id: string): string {
  return ALL_TOOLS.find((t) => t.id === id)?.label ?? id;
}
/** An MCP tool is the user's own tick on a zone, not a difference from the library; a zone they saved there may bring some. */
const isMcp = (t: string) => t.startsWith("mcp__");
const ZONE_IS = "A zone is a role for a model: its own instructions and tools.";
const toolList = (json: string) => parseTools(json).filter((t) => !isMcp(t)).join(",");
/**
 * True when an installed zone no longer matches the library preset it came from
 * — which, for a curated entry, usually means the shipped prompt or toolset has
 * moved on since it was installed. Installing writes a copy, so a refreshed
 * preset would otherwise be invisible to everyone who already has the zone.
 *
 * Provider, model and name are deliberately not compared: those are the user's
 * bindings, and an update preserves them.
 */
function driftsFromLibrary(entry: LibraryEntry, zone: Zone): boolean {
  return (
    (zone.systemPrompt ?? "") !== (entry.systemPrompt ?? "") ||
    toolList(zone.toolsEnabled) !== toolList(entry.toolsEnabled) ||
    zone.temperature !== entry.temperature ||
    zone.thinkingEnabled !== entry.thinkingEnabled ||
    (zone.thinkingEffort ?? "medium") !== (entry.thinkingEffort ?? "medium") ||
    zone.isLeader !== entry.isLeader
  );
}

/**
 * Configure Zones / Zone Library. Left rail lists installed (live) zones; the
 * right pane browses the on-disk library — curated presets plus user snapshots
 * — with per-entry detail. Installing creates a live zone; configuring opens
 * the zone editor.
 */
export function ZoneLibrary({ rail }: { rail: (items: React.ReactNode) => React.ReactNode }) {
  const closeSettings = useApp((s) => s.closeSettings);
  const zones = useApp((s) => s.zones), zoneOf = useZoneById();
  const providers = useApp((s) => s.providers);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const pageSize = useApp((s) => s.appSettings.zoneLibraryPageSize) || 6;
  const refreshZones = useApp((s) => s.refreshZones);
  const defaultZoneId = useApp((s) => s.defaultZoneId);
  const setDefaultZone = useApp((s) => s.setDefaultZone);

  // Set when the panel was opened *as* a zone editor rather than as the library
  // — from Settings → Zones, the chat's zone picker, the home screen. Read once
  // for the initial view: the panel unmounts when it closes, so every such open
  // is a fresh mount.
  const initialEdit = useApp((s) => s.zoneLibraryInitialEdit);

  const [entries, setEntries] = useState<LibraryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  // A phone's strip has no room to show the user's own zones as a list, so there they are a page, and the one it opens on.
  const [phone] = useState(phoneNow);
  // Which of the two lists an editor or a detail page goes back to.
  const [list, setList] = useState<"yours" | "library">(phone ? "yours" : "library");
  const [view, setView] = useState<View>(initialEdit ? "editor" : list);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  // Zone being edited in the embedded editor (null = creating a new zone).
  const [editorZoneId, setEditorZoneId] = useState<string | null>(initialEdit?.zoneId ?? null);
  // True while the panel is still doing the one job it was opened for. Saving
  // then leaves the way the old standalone editor did — back to Settings, or to
  // the chat — rather than dropping the user on a library grid they never asked
  // for. Browsing the library clears it: from that point this *is* the library,
  // and finishing an edit belongs back in it.
  const [openedAsEditor, setOpenedAsEditor] = useState(!!initialEdit);
  const [page, setPage] = useState(0);
  const [addOpen, setAddOpen] = useState(false);
  const [urlValue, setUrlValue] = useState("");
  const [dragOver, setDragOver] = useState(false);
  const [savePicker, setSavePicker] = useState(false);
  const [busy, setBusy] = useState(false);
  const [toast, setToast] = useState("");
  const [toastOk, setToastOk] = useState(true);
  const [ask, askDialog] = useConfirmDelete();
  const fileRef = useRef<HTMLInputElement>(null);
  const toastTimer = useRef<number | undefined>(undefined);
  // Opened over the library, so Escape closes the menu first and the library second.
  useDismissOnEscape(addOpen, () => setAddOpen(false));
  useDismissOnEscape(savePicker, () => setSavePicker(false));

  // Installed zones follow the chat's model (0.20.0), so all an install needs
  // is some provider to run on.
  const quickProvider = resolveBaseProvider(providers, zones, baseZoneId);
  const canInstall = !!quickProvider;

  /** `ok` false: a failure, shown with a warning mark rather than the tick. */
  function flash(msg: string, ok = true) {
    setToast(msg);
    setToastOk(ok);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(""), 2400);
  }

  async function load() {
    setLoading(true);
    try {
      const all = await api.listLibraryEntries();
      // A standalone phone can't run file or shell tools, so entries built
      // around them — the Code Team and its members, Code Companion — are
      // dead ends there and stay out of the library. Desktop and a connected
      // phone see everything.
      setEntries(
        phoneStandalone()
          ? all.filter((e) => !parseTools(e.toolsEnabled).includes("shell_exec") && e.team !== CODE_TEAM)
          : all,
      );
    } finally {
      setLoading(false);
    }
  }
  useEffect(() => { load().catch(reportError("Couldn't load the library")); }, []);

  // A zone is linked to its entry by the id stored at install (0.23.2), so a
  // rename on either side keeps the link; zones from before that are marked
  // "by-name" (migration 075) and still match by name. A zone made by hand
  // under an entry's name has no id and is not taken for it.
  const liveZoneFor = (e: LibraryEntry): Zone | undefined =>
    zones.find((z) => z.libraryEntryId === e.id) ??
    zones.find((z) => z.libraryEntryId === "by-name" && z.name.toLowerCase() === e.name.toLowerCase());
  const isInstalled = (e: LibraryEntry) => !!liveZoneFor(e);

  // Teams are shipped sets that only work together — a Response Leader plus the
  // specialists it delegates to. They get their own section and install in one
  // action, and their members are kept out of the flat curated grid below:
  // installing five of eight and then wondering why the leader keeps saying a
  // zone is missing is exactly what that grouping prevents.
  const teams = useMemo(() => {
    const byName = new Map<string, LibraryEntry[]>();
    for (const e of entries) {
      if (!e.team) continue;
      const list = byName.get(e.team) ?? [];
      list.push(e);
      byName.set(e.team, list);
    }
    return [...byName.entries()].map(([name, members]) => ({
      name,
      members: members.sort(
        (a, b) => Number(b.isLeader) - Number(a.isLeader) || a.name.localeCompare(b.name),
      ),
    }));
  }, [entries]);

  // "Curated" = shipped presets, the ones not installed yet first; an installed
  // one stays here with its Installed/Update state (0.23.2: it used to move to
  // "Saved or added by you", which is for the zones you made or imported).
  const available = entries
    .filter((e) => e.curated && !e.team)
    .sort((a, b) => Number(isInstalled(a)) - Number(isInstalled(b)));
  const yours = entries.filter((e) => !e.curated);
  const totalPages = Math.max(1, Math.ceil(available.length / pageSize));
  const pageSafe = Math.min(page, totalPages - 1);
  const start = pageSafe * pageSize;
  const pageAvailable = available.slice(start, start + pageSize);

  const selected = entries.find((e) => e.id === selectedId) ?? null;
  const editorZone = zoneOf(editorZoneId) ?? null;

  function openEditor(zoneId: string | null) {
    setEditorZoneId(zoneId);
    setView("editor");
  }

  /** Deliberate navigation to a list — this stops being an editor. */
  function showList(which = list) {
    setOpenedAsEditor(false);
    setList(which);
    setView(which);
  }

  // Settings as a tab is not left by finishing an edit; it goes back to the library.
  const leavePanel = () => (useApp.getState().settingsOpen ? closeSettings() : setView(list));

  /** Finished with the editor: leave the panel, or fall back into the library. */
  async function afterEditor() {
    await refreshZones();
    if (openedAsEditor) leavePanel();
    else setView(list);
  }

  /** A zone just made stays open, so it's plain where it went; one made on the way to something else goes back there. */
  async function afterCreate(made: Zone) {
    await refreshZones();
    if (openedAsEditor) leavePanel();
    else openEditor(made.id);
  }

  // Rename / export / delete plus the right-click menu offering them, shared
  // with the installed list and hung off the library cards below.
  const zoneActions = useZoneActions({ onEdit: openEditor, onNotify: flash });

  // Deleting the zone whose editor is open leaves the editor pointed at
  // nothing, whichever route the delete came in by — fall back to the library.
  useEffect(() => {
    if (view === "editor" && editorZoneId && !editorZone) {
      setEditorZoneId(null);
      setView(list);
    }
  }, [view, editorZoneId, editorZone, list]);

  function openDetail(e: LibraryEntry) {
    setSelectedId(e.id);
    setView("detail");
  }

  async function onInstall(e: LibraryEntry) {
    if (!quickProvider || busy) return;
    // One from elsewhere with something to say is read on its page first, as a pack's preview is.
    if (e.runsCode?.length && view !== "detail") return openDetail(e);
    setBusy(true);
    try {
      await installEntry(e, zones.map((z) => z.name));
      await refreshZones();
      flash(`Installed “${e.name}”`);
    } catch (err) {
      console.error(err);
      flash(`Couldn't install “${e.name}”: ${(err as Error).message ?? err}`, false);
    } finally {
      setBusy(false);
    }
  }

  async function onInstallTeam(team: { name: string; members: LibraryEntry[] }) {
    if (!quickProvider || busy) return;
    // One from elsewhere with something to say isn't swept in with the team: its page comes first.
    const [missing, unread] = [false, true].map((asks) => team.members.filter((e) => !isInstalled(e) && !!e.runsCode?.length === asks));
    if (missing.length === 0) return unread[0] && openDetail(unread[0]);
    setBusy(true);
    try {
      const res = await installTeam(missing, zones.map((z) => z.name));
      await refreshZones();
      const parts = [`Installed ${res.installed.length} zone${res.installed.length === 1 ? "" : "s"} — “${team.name}”`];
      if (unread.length > 0) parts.push(`read first, then install: ${unread.map((e) => e.name).join(", ")}`);
      if (res.failures.length > 0) {
        parts.push(`${res.failures.length} failed: ${res.failures.map((f) => f.name).join(", ")}`);
        console.error("team install failures", res.failures);
      }
      flash(parts.join(" · "), res.failures.length === 0);
    } catch (err) {
      console.error(err);
      flash(`Couldn't install “${team.name}”: ${(err as Error).message ?? err}`, false);
    } finally {
      setBusy(false);
    }
  }

  function onConfigure(e: LibraryEntry) {
    const z = liveZoneFor(e);
    if (z) openEditor(z.id);
  }

  /** Does this entry have a newer shipped definition than the installed zone? */
  function hasUpdate(e: LibraryEntry): boolean {
    if (!e.curated) return false;
    const z = liveZoneFor(e);
    return !!z && driftsFromLibrary(e, z);
  }

  async function onUpdateFromLibrary(e: LibraryEntry) {
    const z = liveZoneFor(e);
    if (!z || busy) return;
    // The button shows for a zone changed here just as for one the library has moved past.
    if (!(await ask({ name: z.name, action: "Update", detail: "Its instructions, tools, icon and colour become the library's. Changes you made to them are replaced." }))) return;
    setBusy(true);
    try {
      await updateFromLibrary(z, e);
      await refreshZones();
      flash(`Updated “${z.name}” from the library`);
    } catch (err) {
      console.error(err);
      flash(`Couldn't update “${e.name}”: ${(err as Error).message ?? err}`, false);
    } finally {
      setBusy(false);
    }
  }

  async function onUninstall(e: LibraryEntry) {
    const z = liveZoneFor(e);
    if (!z || busy) return;
    if (!(await ask({ name: z.name, action: "Remove", detail: "The library keeps its own copy, without the changes you made. Chats that used the zone stay, on no zone." }))) return;
    setBusy(true);
    try {
      await api.deleteZone(z.id);
      await refreshZones();
      flash(`Removed “${e.name}”`);
    } catch (err) {
      reportError("Couldn't remove the zone")(err);
    } finally {
      setBusy(false);
    }
  }

  async function onDeleteEntry(e: LibraryEntry) {
    if (!(await ask({ name: e.name, detail: "It is deleted from your library. This can't be undone." }))) return;
    setBusy(true);
    try {
      await api.deleteLibraryEntry(e.id);
      await load();
      setView("library");
      flash(`Deleted “${e.name}” from library`);
    } catch (err) {
      reportError("Couldn't delete it from the library")(err);
    } finally {
      setBusy(false);
    }
  }

  async function onSaveZone(zoneId: string) {
    setSavePicker(false);
    const z = zones.find((x) => x.id === zoneId);
    if (!z) return;
    try {
      await saveZoneToLibrary(z);
      await Promise.all([load(), refreshZones()]);
      flash(`Saved “${z.name}” to library`);
    } catch (e) {
      reportError("Couldn't save it to the library")(e);
    }
  }

  async function importFile(file: File) {
    try {
      const text = await file.text();
      // A pack goes to its own preview (Settings → Data → Packs), not into the library.
      const pack = packFromText(text);
      if (pack) return openPacks({ install: pack });
      const name = file.name.replace(/\.json$/i, "").replace(/[-_]/g, " ");
      const e = await importEntryFromJson(text, name);
      await load();
      setAddOpen(false);
      if (e.runsCode?.length) openDetail(e);
      flash(`Added “${e.name}” to library`);
    } catch (err) {
      flash(`Couldn't add it: ${(err as Error).message}`, false);
    }
  }

  async function importUrl() {
    const url = urlValue.trim();
    if (!url || busy) return;
    setBusy(true);
    try {
      const text = await api.fetchZoneLink(url);
      const pack = packFromText(text);
      if (pack) return openPacks({ install: pack });
      const name = url.split("/").pop()?.replace(/\.json.*$/i, "") ?? "Imported zone";
      const e = await importEntryFromJson(text, name);
      await load();
      setAddOpen(false);
      if (e.runsCode?.length) openDetail(e);
      setUrlValue("");
      flash(`Added “${e.name}” to library`);
    } catch (err) {
      flash(`Couldn't add it: ${(err as Error).message}`, false);
    } finally {
      setBusy(false);
    }
  }

  function onDrop(ev: React.DragEvent) {
    ev.preventDefault();
    setDragOver(false);
    const f = ev.dataTransfer?.files?.[0];
    if (f) importFile(f);
  }

  return (
    <>
        {askDialog}
        <div className="mz-rail-host relative flex min-h-0 min-w-0 flex-1 narrow:flex-col">
          {/* The Settings rail itself (0.18.1), with this page's items nested
              one indent under "Zones": the library, a new zone, and every
              installed zone. */}
          {rail(
            <div className="ml-2 flex flex-col gap-0.5 border-l border-[var(--color-border)] pl-1 narrow:ml-0 narrow:flex-row narrow:border-l-0 narrow:pl-0">
              {phone && <NavItem active={view === "yours"} icon={<Layers size={14} />} label="Your zones" onClick={() => showList("yours")} />}
              <NavItem
                active={view === "library" || view === "detail"}
                icon={<Sparkles size={14} />}
                label="Library"
                onClick={() => showList("library")}
              />
              <NavItem
                active={view === "editor" && !editorZoneId}
                icon={<Plus size={14} />}
                label="New zone"
                onClick={() => openEditor(null)}
              />
              {/* A phone on its own has no Claude Code to read. */}
              {!phoneStandalone() && (
                <NavItem
                  active={view === "claude"}
                  icon={<Download size={14} />}
                  label="From Claude Code"
                  onClick={() => setView("claude")}
                />
              )}
              <InstalledZones
                compact
                actions={zoneActions}
                activeZoneId={view === "editor" ? editorZoneId : null}
                onOpen={openEditor}
              />
            </div>,
          )}

          {/* RIGHT PANE */}
          <div className="relative flex min-w-0 flex-1 flex-col">
            {view === "yours" ? (
              <div className="min-h-0 flex-1 overflow-y-auto px-3 py-4">
                <h3 className="px-2 text-sm font-medium">Your zones</h3>
                <p className="px-2 pb-2 text-xs text-[var(--color-text-muted)]">{ZONE_IS} Pick one in a new chat.</p>
                <InstalledZones actions={zoneActions} onOpen={openEditor} />
              </div>
            ) : loading ? (
              <div className="flex flex-1 items-center justify-center text-[var(--color-text-muted)]">
                <Loader2 size={18} className="animate-spin" />
              </div>
            ) : view === "claude" ? (
              <ClaudeImportPanel onDone={() => showList()} onCancel={() => showList()} />
            ) : view === "editor" ? (
              <EditorView
                zone={editorZone}
                providers={providers}
                isDefault={!!editorZone && defaultZoneId === editorZone.id}
                onToggleDefault={() => { if (editorZone) setDefaultZone(defaultZoneId === editorZone.id ? null : editorZone.id); }}
                onBack={() => showList()}
                onSaved={(z) => { void afterCreate(z); flash(`Created “${z.name}”. Pick it with a chat's zone button.`); }}
                onDeleted={afterEditor}
              />
            ) : view === "detail" && selected ? (
              <DetailView
                entry={selected}
                installed={isInstalled(selected)}
                updateAvailable={hasUpdate(selected)}
                canInstall={canInstall}
                busy={busy}
                onBack={() => showList()}
                onInstall={() => onInstall(selected)}
                onConfigure={() => onConfigure(selected)}
                onUninstall={() => onUninstall(selected)}
                onUpdate={() => onUpdateFromLibrary(selected)}
                onDelete={() => onDeleteEntry(selected)}
              />
            ) : (
              <LibraryView
                pageAvailable={pageAvailable}
                yours={yours}
                teams={teams}
                canInstall={canInstall}
                busy={busy}
                isInstalled={isInstalled}
                hasUpdate={hasUpdate}
                onInstallTeam={onInstallTeam}
                onOpen={openDetail}
                onInstall={onInstall}
                onConfigure={onConfigure}
                onCardContextMenu={(e, ev) => {
                  const z = liveZoneFor(e);
                  if (z) zoneActions.openMenu(z, ev);
                }}
                page={pageSafe}
                totalPages={totalPages}
                rangeLabel={`Showing ${available.length === 0 ? 0 : start + 1}–${start + pageAvailable.length} of ${available.length}`}
                onPrev={() => setPage((p) => Math.max(0, p - 1))}
                onNext={() => setPage((p) => Math.min(totalPages - 1, p + 1))}
                onPage={setPage}
                addOpen={addOpen}
                onToggleAdd={() => setAddOpen((v) => !v)}
                onCloseAdd={() => setAddOpen(false)}
                urlValue={urlValue}
                onUrlInput={setUrlValue}
                onAddUrl={importUrl}
                onBrowse={() => fileRef.current?.click()}
                savePicker={savePicker}
                onToggleSave={() => setSavePicker((v) => !v)}
                zones={zones}
                onSaveZone={onSaveZone}
                dragOver={dragOver}
                onDragOver={(e) => { e.preventDefault(); if (!dragOver) setDragOver(true); }}
                onDragLeave={(e) => { e.preventDefault(); setDragOver(false); }}
                onDrop={onDrop}
              />
            )}
          </div>
        </div>

        <input
          ref={fileRef}
          type="file"
          accept=".json,application/json"
          className="hidden"
          onChange={(e) => { const f = e.target.files?.[0]; if (f) importFile(f); e.target.value = ""; }}
        />

        {toast && (
          <div role="status" className="absolute bottom-5 left-1/2 z-[60] flex -translate-x-1/2 items-center gap-2 rounded-lg bg-[var(--color-text)] px-4 py-2 text-[0.78125rem] font-medium text-[var(--color-bg)] shadow-xl">
            {toastOk ? <Check size={14} className="text-green-400" /> : <AlertTriangle size={14} className="text-amber-400" />}
            {toast}
          </div>
        )}

        {zoneActions.menuElement}
    </>
  );
}

// ─── Library (grid) view ────────────────────────────────────────────────────

export interface LibraryTeam {
  name: string;
  members: LibraryEntry[];
}

function LibraryView(props: {
  pageAvailable: LibraryEntry[];
  yours: LibraryEntry[];
  teams: LibraryTeam[];
  canInstall: boolean;
  busy: boolean;
  isInstalled: (e: LibraryEntry) => boolean;
  hasUpdate: (e: LibraryEntry) => boolean;
  onInstallTeam: (t: LibraryTeam) => void;
  onOpen: (e: LibraryEntry) => void;
  onInstall: (e: LibraryEntry) => void;
  onConfigure: (e: LibraryEntry) => void;
  onCardContextMenu: (e: LibraryEntry, ev: React.MouseEvent) => void;
  page: number;
  totalPages: number;
  rangeLabel: string;
  onPrev: () => void;
  onNext: () => void;
  onPage: (n: number) => void;
  addOpen: boolean;
  onToggleAdd: () => void;
  onCloseAdd: () => void;
  urlValue: string;
  onUrlInput: (v: string) => void;
  onAddUrl: () => void;
  onBrowse: () => void;
  savePicker: boolean;
  onToggleSave: () => void;
  zones: Zone[];
  onSaveZone: (id: string) => void;
  dragOver: boolean;
  onDragOver: (e: React.DragEvent) => void;
  onDragLeave: (e: React.DragEvent) => void;
  onDrop: (e: React.DragEvent) => void;
}) {
  const p = props;
  const saveRef = useRef<HTMLButtonElement>(null);
  const addRef = useRef<HTMLButtonElement>(null);
  return (
    <>
      {/* header */}
      <div className="relative z-10 flex flex-shrink-0 flex-wrap items-center justify-between gap-x-4 gap-y-2 px-5 pb-1 pt-4">
        <div>
          <h3 className="text-sm font-medium">Library</h3>
          <p className="text-xs text-[var(--color-text-muted)]">{ZONE_IS} Install one, then pick it in a new chat.</p>
        </div>
        <div className="relative flex min-w-0 flex-wrap items-center gap-2 narrow:gap-1">
          {/* Save a zone */}
          <div className="relative">
            <button
              ref={saveRef}
              onClick={p.onToggleSave}
              disabled={p.zones.length === 0}
              className="flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 text-[0.78125rem] font-medium transition hover:bg-[var(--color-panel-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              <Bookmark size={13} /> Save a zone…
            </button>
            {/* A Popover, not an absolute box: on a phone the box hung off the screen's edge. */}
            <Popover open={p.savePicker} onClose={p.onToggleSave} anchorRef={saveRef} align="end" className="min-w-[13.125rem] rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-xl">
              <div role="menu" aria-label="Save a zone">
                  {p.zones.map((z) => {
                    const Icon = getZoneIcon(z.icon);
                    return (
                      <button key={z.id} role="menuitem" onClick={() => p.onSaveZone(z.id)} className="flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-10 text-left text-sm hover:bg-[var(--color-panel-hover)]">
                        <span className="flex h-4 w-4 items-center justify-center rounded" style={{ background: z.accentColor ?? "var(--color-accent)" }}>
                          <Icon size={10} color="white" />
                        </span>
                        <span className="truncate">{z.name}</span>
                      </button>
                    );
                  })}
              </div>
            </Popover>
          </div>
          {/* Packs: Settings > Data > Packs */}
          <button
            onClick={() => openPacks()}
            title="Share or install packs: zones, skills, servers and boards"
            className="flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 text-[0.78125rem] font-medium transition hover:bg-[var(--color-panel-hover)]"
          >
            <Package size={13} /> Packs
          </button>
          {/* Add zones */}
          <div className="relative">
            <button
              ref={addRef}
              onClick={p.onToggleAdd}
              className={`flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border px-3 text-[0.78125rem] font-semibold transition ${
                p.addOpen ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10 text-[var(--color-accent)]" : "border-[var(--color-border)] hover:border-[var(--color-accent)]"
              }`}
            >
              <Download size={13} /> Add zones <ChevronDown size={12} />
            </button>
            <Popover open={p.addOpen} onClose={p.onCloseAdd} anchorRef={addRef} align="end" className="w-[21.25rem] rounded-xl border border-[var(--color-border)] bg-[var(--color-panel)] p-4 shadow-2xl">
              <>
                <div>
                  <div className="mb-3 flex items-center justify-between">
                    <span className="text-[0.8125rem] font-semibold">Add a zone to your library</span>
                    <button type="button" aria-label="Close" title="Close" onClick={p.onCloseAdd} className={`rounded p-1 ${CHROME_QUIET}`}><X size={13} /></button>
                  </div>
                  <div
                    onDragOver={p.onDragOver}
                    onDragLeave={p.onDragLeave}
                    onDrop={p.onDrop}
                    onClick={p.onBrowse}
                    role="button"
                    tabIndex={0}
                    onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); p.onBrowse(); } }}
                    className={`flex cursor-pointer flex-col items-center gap-2 rounded-lg border border-dashed px-3 py-4 text-center transition ${
                      p.dragOver ? "border-[var(--color-accent)] bg-[var(--color-accent)]/10" : "border-[var(--color-border)] hover:bg-[var(--color-panel-hover)]"
                    }`}
                  >
                    <span className="flex h-9 w-9 items-center justify-center rounded-lg bg-[var(--color-accent)]/15 text-[var(--color-accent)]"><Upload size={17} /></span>
                    <span className="text-[0.78125rem] font-medium">Drop a zone <span className="font-mono text-2xs text-[var(--color-text-muted)]">.json</span> here</span>
                    <span className="text-[0.71875rem] text-[var(--color-text-muted)]">or <span className="font-medium text-[var(--color-accent)]">browse files</span></span>
                  </div>
                  <div className="my-3 flex items-center gap-2.5">
                    <div className="h-px flex-1 bg-[var(--color-border)]" />
                    <span className="text-2xs font-semibold tracking-wider text-[var(--color-text-muted)]">Or paste a link</span>
                    <div className="h-px flex-1 bg-[var(--color-border)]" />
                  </div>
                  <div className="flex gap-2">
                    <input
                      value={p.urlValue}
                      onChange={(e) => p.onUrlInput(e.target.value)}
                      onKeyDown={(e) => { if (e.key === "Enter") p.onAddUrl(); }}
                      placeholder="https://…/zone.json"
                      className="h-9 min-w-0 flex-1 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] px-3 text-[0.78125rem] outline-none focus:border-[var(--color-accent)]"
                    />
                    <button onClick={p.onAddUrl} className={`flex h-9 items-center rounded-lg px-4 text-[0.78125rem] font-semibold ${PRIMARY_ACTION}`}>Add</button>
                  </div>
                </div>
              </>
            </Popover>
          </div>
        </div>
      </div>

      {/* scroll content */}
      <div onDragOver={p.onDragOver} onDragLeave={p.onDragLeave} onDrop={p.onDrop} className="mz-fade-end relative flex-1 overflow-y-auto px-5 pt-3">
        {!p.canInstall && <NeedsModel />}
        {p.teams.length > 0 && (
          <>
            <SectionLabel>Teams</SectionLabel>
            <div className="mb-6 flex flex-col gap-3">
              {p.teams.map((t) => (
                <TeamCard
                  key={t.name}
                  team={t}
                  canInstall={p.canInstall}
                  busy={p.busy}
                  installedCount={t.members.filter(p.isInstalled).length}
                  onInstallTeam={() => p.onInstallTeam(t)}
                  onOpenMember={p.onOpen}
                  isInstalled={p.isInstalled}
                />
              ))}
            </div>
          </>
        )}

        <SectionLabel>Curated</SectionLabel>
        {p.pageAvailable.length === 0 ? (
          <div className="rounded-lg border border-dashed border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-4 text-[0.78125rem] text-[var(--color-text-muted)]">
            No ready-made zones.
          </div>
        ) : (
          <div className="grid grid-cols-3 gap-3.5 narrow:grid-cols-1">
            {p.pageAvailable.map((e) => (
              <ZoneCard key={e.id} entry={e} installed={p.isInstalled(e)} updateAvailable={p.hasUpdate(e)} canInstall={p.canInstall} busy={p.busy}
                onOpen={() => p.onOpen(e)} onInstall={() => p.onInstall(e)} onConfigure={() => p.onConfigure(e)} />
            ))}
          </div>
        )}

        <PackLibrary />

        <div className="mt-6"><SectionLabel>Saved or added by you</SectionLabel></div>
        {p.yours.length === 0 ? (
          <div className="rounded-lg border border-dashed border-[var(--color-border)] bg-[var(--color-bg)]/40 px-4 py-4 text-[0.78125rem] text-[var(--color-text-muted)]">
            Nothing saved yet.
          </div>
        ) : (
          <div className="grid grid-cols-3 gap-3.5 narrow:grid-cols-1">
            {p.yours.map((e) => (
              <ZoneCard key={e.id} entry={e} installed={p.isInstalled(e)} updateAvailable={p.hasUpdate(e)} canInstall={p.canInstall} busy={p.busy} compact
                onOpen={() => p.onOpen(e)} onInstall={() => p.onInstall(e)} onConfigure={() => p.onConfigure(e)}
                onContextMenu={(ev) => p.onCardContextMenu(e, ev)} />
            ))}
          </div>
        )}

        {p.dragOver && (
          <div className="pointer-events-none absolute inset-2.5 z-30 flex flex-col items-center justify-center gap-2.5 rounded-xl border-2 border-dashed border-[var(--color-accent)] bg-[var(--color-accent)]/10 backdrop-blur-[1px]">
            <span className="flex h-12 w-12 items-center justify-center rounded-xl bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]"><Download size={24} /></span>
            <span className="text-sm font-semibold text-[var(--color-accent)]">Drop to add a zone to your library</span>
          </div>
        )}
      </div>

      {/* pagination */}
      <div className="flex h-12 short:h-9 coarse:min-h-12 flex-shrink-0 items-center justify-between gap-2 border-t border-[var(--color-border)] px-6 narrow:px-3">
        <div className="min-w-0 truncate text-[0.71875rem] text-[var(--color-text-muted)]">{p.rangeLabel}</div>
        <div className="flex items-center gap-1.5">
          <PageBtn label="Previous page" disabled={p.page === 0} onClick={p.onPrev}><ChevronLeft size={15} /></PageBtn>
          {Array.from({ length: p.totalPages }, (_, i) => (
            <button
              key={i}
              onClick={() => p.onPage(i)}
              className={`mz-hit flex h-7 min-w-[1.75rem] coarse:h-9 coarse:min-w-10 items-center justify-center rounded-md px-2 text-[0.78125rem] font-semibold transition ${
                i === p.page ? "bg-[var(--color-text)] text-[var(--color-bg)]" : "border border-[var(--color-border)] text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
              }`}
            >
              {i + 1}
            </button>
          ))}
          <PageBtn label="Next page" disabled={p.page >= p.totalPages - 1} onClick={p.onNext}><ChevronRight size={15} /></PageBtn>
        </div>
      </div>
    </>
  );
}

/** Why every Install is greyed out: a zone needs a model to run on. */
function NeedsModel() {
  return (
    <p className="mb-4 text-xs text-[var(--color-text-muted)]">
      To install a zone, first{" "}
      <button type="button" onClick={() => openConnections("models")} className="text-[var(--color-accent)] hover:underline coarse:min-h-10">connect a model service</button>.
    </p>
  );
}

function PageBtn({ disabled, onClick, children, label }: { disabled: boolean; onClick: () => void; children: React.ReactNode; label: string }) {
  return (
    <button
      aria-label={label}
      onClick={onClick}
      disabled={disabled}
      className="mz-hit flex h-7 w-7 coarse:h-9 coarse:w-10 items-center justify-center rounded-md border border-[var(--color-border)] text-[var(--color-text-muted)] transition hover:bg-[var(--color-panel-hover)] disabled:cursor-default disabled:opacity-40"
    >
      {children}
    </button>
  );
}

function SectionLabel({ children }: { children: React.ReactNode }) {
  return <div className="mb-3 text-2xs font-semibold text-[var(--color-text-muted)]">{children}</div>;
}

/**
 * A shipped multi-zone team: the leader's blurb describes the workflow, the
 * chips are its members (leader first), and one button installs whatever is
 * missing. The temperature is on each chip because a team of one model at
 * several temperatures is the whole design of a panel like this — reading
 * 0.1 next to 0.9 is how you see that at a glance.
 */
function TeamCard({
  team, canInstall, busy, installedCount, onInstallTeam, onOpenMember, isInstalled,
}: {
  team: LibraryTeam;
  canInstall: boolean;
  busy: boolean;
  installedCount: number;
  onInstallTeam: () => void;
  onOpenMember: (e: LibraryEntry) => void;
  isInstalled: (e: LibraryEntry) => boolean;
}) {
  const nameInk = useNameInk();
  const leader = team.members.find((m) => m.isLeader) ?? team.members[0];
  const accent = leader?.accentColor ?? "var(--color-accent)";
  const total = team.members.length;
  const complete = installedCount === total;

  return (
    <div className="rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]/40 p-4">
      <div className="flex flex-wrap items-start gap-3">
        <span className="flex h-10 w-10 flex-shrink-0 items-center justify-center rounded-xl shadow-sm" style={{ background: accent }}>
          <Users size={20} color="white" />
        </span>
        <div className="min-w-0 flex-1 basis-48">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span className="mz-zone-ink truncate text-[0.875rem] font-semibold tracking-tight" style={nameInk(accent)}>{team.name}</span>
            <span className="flex-shrink-0 rounded-full border border-[var(--color-border)] px-2 py-0.5 text-2xs text-[var(--color-text-muted)]">
              {total} zones · {installedCount} installed
            </span>
          </div>
          <div className="mt-1 text-[0.75rem] leading-snug text-[var(--color-text-muted)]">
            {leader?.description || "A lead zone and the zones it asks."}
          </div>
        </div>
        {complete ? (
          <span className="flex h-9 flex-shrink-0 items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 text-[0.78125rem] font-semibold text-green-500">
            <Check size={14} /> Team installed
          </span>
        ) : (
          <button
            onClick={onInstallTeam}
            disabled={!canInstall || busy}
            className={`flex h-9 flex-shrink-0 items-center gap-1.5 rounded-lg px-3.5 text-[0.78125rem] font-semibold ${PRIMARY_ACTION}`}
          >
            {busy ? <Loader2 size={14} className="animate-spin" /> : <Download size={14} />}
            Install team ({total - installedCount})
          </button>
        )}
      </div>

      <div className="mt-3 flex flex-wrap gap-1.5">
        {team.members.map((m) => {
          const Icon = getZoneIcon(m.icon);
          const on = isInstalled(m);
          return (
            <button
              key={m.id}
              onClick={() => onOpenMember(m)}
              title={m.description ?? m.name}
              className={`mz-hit flex items-center gap-1.5 rounded-full border px-2 py-1 coarse:min-h-8 text-2xs transition hover:border-[var(--color-accent)] ${
                on ? "border-green-600/40 bg-green-600/5" : "border-[var(--color-border)]"
              }`}
            >
              <span className="flex h-4 w-4 items-center justify-center rounded" style={{ background: m.accentColor ?? "var(--color-accent)" }}>
                <Icon size={10} color="white" />
              </span>
              {m.isLeader && <Crown size={10} className="text-amber-500" />}
              <span className="max-w-[11.875rem] truncate">{m.name}</span>
              {m.temperature !== null && <span className="whitespace-nowrap text-[var(--color-text-muted)]">Temperature {m.temperature.toFixed(1)}</span>}
              {on && <Check size={10} className="text-green-500" />}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function ZoneCard({
  entry, installed, updateAvailable, canInstall, busy, compact, onOpen, onInstall, onConfigure, onContextMenu,
}: {
  entry: LibraryEntry;
  installed: boolean;
  updateAvailable?: boolean;
  canInstall: boolean;
  busy: boolean;
  compact?: boolean;
  onOpen: () => void;
  onInstall: () => void;
  onConfigure: () => void;
  onContextMenu?: (e: React.MouseEvent) => void;
}) {
  const nameInk = useNameInk();
  const Icon = getZoneIcon(entry.icon);
  const accent = entry.accentColor ?? "var(--color-accent)";
  const tools = parseTools(entry.toolsEnabled).filter(toolOnThisDevice);
  const shown = tools.slice(0, 3);
  const stop = (e: React.MouseEvent, fn: () => void) => { e.stopPropagation(); fn(); };

  return (
    <div
      onClick={onOpen}
      onContextMenu={onContextMenu}
      className={`relative flex cursor-pointer flex-col rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]/40 p-4 transition hover:-translate-y-0.5 hover:border-[var(--color-accent)]/50 hover:shadow-lg ${compact ? "min-h-[11.75rem]" : "min-h-[14.375rem]"}`}
    >
      {installed && (
        updateAvailable ? (
          <span
            title="This preset has an update"
            className="absolute right-3 top-3 flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-2xs font-semibold text-amber-500"
          >
            <Download size={11} /> Update
          </span>
        ) : (
          <span className="absolute right-3 top-3 flex items-center gap-1 rounded-full bg-green-500/15 px-2 py-0.5 text-2xs font-semibold text-green-500">
            <Check size={11} /> Installed
          </span>
        )
      )}
      {!installed && !entry.curated && (
        <span className="absolute right-3 top-3 rounded-full bg-[var(--color-accent)]/15 px-2 py-0.5 text-2xs font-semibold text-[var(--color-accent)]">Imported</span>
      )}

      <span className="mb-3 flex h-10 w-10 items-center justify-center rounded-xl shadow-sm" style={{ background: accent }}>
        <Icon size={21} color="white" />
      </span>
      {/* The name is the card's keyboard way in (0.21); the card is a click target only. */}
      <button type="button" onClick={(e) => stop(e, onOpen)} className="mz-zone-ink mb-1 self-start text-left text-[0.875rem] font-semibold tracking-tight" style={nameInk(accent)}>{entry.name}</button>
      <div className="text-[0.75rem] leading-snug text-[var(--color-text-muted)]" style={{ display: "-webkit-box", WebkitLineClamp: compact ? 2 : 3, WebkitBoxOrient: "vertical", overflow: "hidden" }}>
        {entry.description || (entry.systemPrompt ?? "").replace(/\s+/g, " ").trim() || "No description."}
      </div>

      {!compact && shown.length > 0 && (
        <div className="mt-2.5 flex flex-wrap gap-1.5">
          {shown.map((t) => (
            <span key={t} className="whitespace-nowrap rounded-full border border-[var(--color-border)] px-2 py-0.5 text-2xs text-[var(--color-text-muted)]">{toolLabel(t)}</span>
          ))}
          {tools.length > 3 && <span className="rounded-full border border-[var(--color-border)] px-2 py-0.5 text-2xs text-[var(--color-text-muted)]">+{tools.length - 3}</span>}
        </div>
      )}

      <div className="flex-1" />
      {installed ? (
        <button onClick={(e) => stop(e, onConfigure)} className="mt-3 flex h-9 items-center justify-center gap-1.5 rounded-lg border border-[var(--color-border)] text-[0.78125rem] font-semibold transition hover:bg-[var(--color-panel-hover)]">
          <SettingsIcon size={14} /> Configure
        </button>
      ) : (
        <button
          onClick={(e) => stop(e, onInstall)}
          disabled={!canInstall || busy}
          className={`mt-3 flex h-9 items-center justify-center gap-1.5 rounded-lg text-[0.78125rem] font-semibold border border-[var(--color-border)] transition hover:bg-[var(--color-panel-hover)] coarse:min-h-10 disabled:cursor-not-allowed disabled:opacity-50`}
        >
          <Download size={14} /> Install
        </button>
      )}
    </div>
  );
}

// ─── Editor view (embedded zone form) ───────────────────────────────────────

function EditorView({
  zone, providers, isDefault, onToggleDefault, onBack, onSaved, onDeleted,
}: {
  zone: Zone | null;
  providers: Provider[];
  isDefault: boolean;
  onToggleDefault: () => void;
  onBack: () => void;
  onSaved: (z: Zone) => void;
  onDeleted: () => void;
}) {
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <ZoneForm
        zone={zone}
        providers={providers}
        onSaved={onSaved}
        onDeleted={onDeleted}
        back={
          <button onClick={onBack} aria-label="Back" title="Back" className="-ml-2 -mr-2 flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)] coarse:h-11 coarse:w-11">
            <ChevronLeft size={18} />
          </button>
        }
        action={zone && (
          <button
            onClick={onToggleDefault}
            title={isDefault ? "This is the default zone for new chats" : "Make this the default zone for new chats"}
            className={`flex h-8 shrink-0 items-center gap-1.5 rounded-lg border px-3 text-[0.75rem] font-medium transition coarse:min-h-10 ${
              isDefault ? "border-[var(--color-accent)] text-[var(--color-accent)]" : "border-[var(--color-border)] text-[var(--color-text-muted)] hover:border-[var(--color-accent)]"
            }`}
          >
            <Star size={13} className={isDefault ? "fill-current" : ""} /> {isDefault ? "Default" : "Make default"}
          </button>
        )}
      />
    </div>
  );
}

// ─── Detail view ────────────────────────────────────────────────────────────

function DetailView({
  entry, installed, updateAvailable, canInstall, busy,
  onBack, onInstall, onConfigure, onUninstall, onUpdate, onDelete,
}: {
  entry: LibraryEntry;
  installed: boolean;
  updateAvailable: boolean;
  canInstall: boolean;
  busy: boolean;
  onBack: () => void;
  onInstall: () => void;
  onConfigure: () => void;
  onUninstall: () => void;
  onUpdate: () => void;
  onDelete: () => void;
}) {
  const Icon = getZoneIcon(entry.icon);
  const accent = entry.accentColor ?? "var(--color-accent)";
  const tools = parseTools(entry.toolsEnabled).filter(toolOnThisDevice);
  const meta = [entry.author, entry.version, entry.source].filter(Boolean).join("   ·   ");
  // The instructions show their first lines; `cut` when there are more than fit.
  const [all, setAll] = useState(false);
  const [cut, setCut] = useState(false);
  const words = useRef<HTMLPreElement>(null);
  useLayoutEffect(() => {
    const pre = words.current, box = pre?.parentElement;
    if (!pre || !box) return;
    const look = () => setCut(box.scrollHeight > box.clientHeight + 1);
    look();
    const seen = new ResizeObserver(look);
    seen.observe(pre);
    return () => seen.disconnect();
  }, [all, entry.systemPrompt]);
  const warnings = [...(entry.runsCode ?? []), ...(cut && !installed && !entry.curated && !entry.savedHere ? ["Its instructions are longer than what shows here. Read them all before you install."] : [])];

  return (
    <>
      <div className="flex flex-shrink-0 items-center justify-between border-b border-[var(--color-border)] px-6 py-3">
        <button onClick={onBack} className="flex items-center gap-1.5 rounded-md px-2 py-1 text-[0.78125rem] font-semibold text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]">
          <ChevronLeft size={15} /> Library
        </button>
        <div className="flex items-center gap-2">
          {!entry.curated && (
            <button onClick={onDelete} disabled={busy} className="flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3 text-[0.78125rem] font-medium text-[var(--color-text-muted)] transition hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50">
              <Trash2 size={13} /> Remove
            </button>
          )}
          {installed && updateAvailable && (
            <button
              onClick={onUpdate}
              disabled={busy}
              title="Bring in the newest version (keeps its name, provider and model)"
              className="flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border border-amber-500/50 px-3 text-[0.78125rem] font-semibold text-amber-500 transition hover:bg-amber-500/10 disabled:opacity-50"
            >
              {busy ? <Loader2 size={14} className="animate-spin" /> : <Download size={14} />} Update from library
            </button>
          )}
          {installed ? (
            <button onClick={onUninstall} disabled={busy} className="group flex h-8 coarse:h-11 items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3.5 text-[0.78125rem] font-semibold text-green-500 transition hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] disabled:opacity-50">
              <Check size={14} /> <span className="group-hover:hidden">Installed</span><span className="hidden group-hover:inline">Uninstall</span>
            </button>
          ) : (
            <button onClick={onInstall} disabled={!canInstall || busy} className={`flex h-8 items-center gap-1.5 rounded-lg px-4 text-[0.78125rem] font-semibold ${PRIMARY_ACTION}`}>
              {busy ? <Loader2 size={14} className="animate-spin" /> : <Download size={14} />} Install zone
            </button>
          )}
        </div>
      </div>

      <div className="flex-1 overflow-y-auto px-7 py-6">
        {!installed && !canInstall && <NeedsModel />}
        <div className="mb-4 flex items-start gap-4">
          <span className="flex h-14 w-14 flex-shrink-0 items-center justify-center rounded-2xl shadow-md" style={{ background: accent }}>
            <Icon size={28} color="white" />
          </span>
          <div className="min-w-0 pt-0.5">
            <div className="text-[1.3125rem] font-bold tracking-tight">{entry.name}</div>
            {meta && <div className="mt-1 text-[0.78125rem] text-[var(--color-text-muted)]">{meta}</div>}
          </div>
        </div>

        {!!warnings.length && <div className="mb-4 max-w-[40rem] text-xs"><Warn lines={warnings} /></div>}
        <div className="max-w-[40rem] text-[0.875rem] leading-relaxed text-[var(--color-text)]">{entry.description || "—"}</div>

        {tools.length > 0 && (
          <>
            <DetailLabel>Tools</DetailLabel>
            <div className="flex flex-wrap gap-2">
              {tools.map((t) => (
                <span key={t} className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/50 px-2.5 py-1 text-[0.75rem]">
                  <span className="h-1.5 w-1.5 rounded-full" style={{ background: accent }} />
                  {toolLabel(t)}
                </span>
              ))}
            </div>
          </>
        )}

        {entry.systemPrompt && (
          <>
            <DetailLabel>Instructions</DetailLabel>
            <div className={`relative overflow-hidden rounded-xl border border-[var(--color-border)] bg-[var(--color-bg)]/50 p-4 ${all ? "" : "max-h-40"}`}>
              <pre ref={words} className="whitespace-pre-wrap font-mono text-[0.75rem] leading-relaxed text-[var(--color-text-muted)]">{entry.systemPrompt}</pre>
              {cut && <div className="pointer-events-none absolute inset-x-0 bottom-0 h-12 bg-gradient-to-b from-transparent to-[var(--color-panel)]" />}
            </div>
            {(cut || all) && (
              <button type="button" aria-expanded={all} onClick={() => setAll((v) => !v)} className="mx-auto mt-2 block text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11 coarse:px-4">
                {all ? "Show less" : "Show all"}
              </button>
            )}
          </>
        )}

        {entry.examples.length > 0 && (
          <>
            <DetailLabel>Example prompts</DetailLabel>
            <div className="flex max-w-[40rem] flex-col gap-2">
              {entry.examples.map((ex, i) => (
                <div key={i} className="flex items-start gap-2.5 rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)]/40 px-3 py-2.5">
                  <MessageSquare size={15} className="mt-0.5 flex-shrink-0 text-[var(--color-text-muted)]" />
                  <span className="text-[0.8125rem] leading-snug">{ex}</span>
                </div>
              ))}
            </div>
          </>
        )}

        <div className="mt-6 flex flex-wrap gap-x-8 gap-y-4 border-t border-[var(--color-border)] pt-4">
          <MetaCell label="Model" value={entry.model || "Default model"} mono />
          <MetaCell label="Temperature" value={entry.temperature === null ? "Provider default" : entry.temperature.toFixed(2)} mono />
          <MetaCell label="Source" value={entry.source || "—"} />
          <MetaCell label="Author" value={entry.author || "—"} />
          <MetaCell label="Version" value={entry.version || "—"} />
          {entry.team && <MetaCell label="Team" value={entry.team} />}
        </div>
      </div>
    </>
  );
}

function DetailLabel({ children }: { children: React.ReactNode }) {
  return <div className="mb-2.5 mt-6 text-2xs font-semibold text-[var(--color-text-muted)]">{children}</div>;
}

function MetaCell({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div>
      <div className="text-2xs font-semibold text-[var(--color-text-muted)]">{label}</div>
      <div className={`mt-1 text-[0.78125rem] ${mono ? "font-mono" : ""}`}>{value}</div>
    </div>
  );
}

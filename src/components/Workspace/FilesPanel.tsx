import { liveChats } from "@/lib/archive";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import { isolated, titled } from "@/lib/scripts";
import { createContext, useCallback, useContext, useEffect, useRef, useState } from "react";
import {
  ChevronRight,
  ExternalLink,
  FileCode2,
  FileImage,
  FileJson2,
  FileText,
  File as FileIcon,
  Folder,
  FolderOpen,
  Globe,
  RefreshCw,
  Table2,
} from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { byId } from "@/lib/byId";
import { formatBytes } from "@/lib/format";
import type { DirEntry } from "@/lib/types";
import { MiddlePath } from "@/components/common/MiddlePath";
import { ErrorNote } from "@/components/common/ErrorNote";
import { appActivity, onAppActivity } from "@/lib/appActivity";
import { isShowing } from "@/lib/tabLayout";
import { phoneStandalone } from "@/lib/remote/phone";
import { grantAll, pickFolders, useChatPaths } from "@/components/Chat/GrantChip";
import { isLocalBrowser, isRemote } from "@/lib/remote/transport";
import { reportError } from "@/lib/reportError";
import { rovingKeyDown } from "@/lib/keyboard";
import { Copy, Lock, MessageSquareShare, X } from "lucide-react";
import { Disclosure } from "@/components/common/Disclosure";
import { EmptyState } from "@/components/common/EmptyState";
import { Popover, pointRect } from "@/components/common/Popover";
import { IS_MAC } from "@/lib/shortcuts";

/**
 * The chat's working directory as a tree (0.17.9, reworked 0.18).
 *
 * The directory the file tools are scoped to — the project's, or the app's
 * default — has been a path in a settings field and a scope error when a
 * model got it wrong. This is a look at it: folders open on demand, so a
 * `node_modules` is never read until asked.
 *
 * The viewer used to sit above the tree in this same section, which left the
 * tree a quarter of a 360px column the moment a file was open. A file is now
 * a document tab in the main column (`openWorkspaceFile`), and this is a
 * navigator: the whole tab, all tree.
 */
/**
 * Folders to re-read, by normalised path, or every one in the tree. A module
 * bus rather than a remount, so a refresh keeps which folders are open.
 */
type Refresh = Set<string> | "all";
const refreshBus = new EventTarget();
const refresh = (dirs: Refresh) => refreshBus.dispatchEvent(new CustomEvent("refresh", { detail: dirs }));
// Separators and case vary between the root as stored and what the watcher
// reports; a loose match only costs an extra listing.
const norm = (p: string) => p.replace(/[\\/]+/g, "\\").replace(/\\$/, "").toLowerCase();

export function FilesPanel({ chatId }: { chatId: string }) {
  const [root, setRoot] = useState<string | null | undefined>(undefined);
  // The directory follows the chat's project, so moving the chat to another
  // project re-resolves it, as does changing the default directory.
  const projectId = useApp((s) => byId(s.chats, chatId)?.projectId ?? null);
  const defaultDir = useApp((s) => s.appSettings.defaultDirectory);
  // Paths handed to the chat (0.19.3). A chat with no project works in its
  // first granted folder, so a grant can move the root too.
  const { paths: granted } = useChatPaths(chatId);
  const grantKey = granted.map((g) => g.path).join("|");
  // A granted folder clicked below re-roots the tree on it, until the chat
  // changes or the grant goes.
  const [viewing, setViewing] = useState<string | null>(null);
  useEffect(() => { setViewing(null); }, [chatId]);
  useEffect(() => {
    if (viewing && !granted.some((g) => g.path === viewing)) setViewing(null);
  }, [grantKey]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    let live = true;
    api.chatWorkingDir(chatId)
      .then((d) => { if (live) setRoot(d); })
      .catch(() => { if (live) setRoot(null); });
    return () => { live = false; };
  }, [chatId, projectId, defaultDir, grantKey]);

  const treeRoot = viewing ?? root;

  // The tree follows the disk: the watcher names the folders that changed, and
  // coming back to the window re-reads every open one, for the drives (network
  // shares, some WSL mounts) where the watcher hears nothing.
  useEffect(() => {
    if (!treeRoot) return;
    // This panel's own watch, asked again while it is open so a closed tab's runs out.
    // (Not randomUUID: a phone on plain http has none.) The focus re-read covers a refusal.
    const id = Math.random().toString(36).slice(2);
    // Nobody reads the tree of a hidden window: its watch runs out, and coming back asks again and re-reads.
    const watch = () => { if (!appActivity().hidden) void api.watchDir(id, treeRoot).catch(() => {}); };
    watch();
    const beat = window.setInterval(watch, 30_000);
    const off = api.onFilesChanged((dirs) => refresh(new Set(dirs.map(norm))));
    const onFocus = () => refresh("all");
    window.addEventListener("focus", onFocus);
    let hidden = appActivity().hidden;
    const offSeen = onAppActivity((a) => {
      if (hidden && !a.hidden) { watch(); refresh("all"); }
      hidden = a.hidden;
    });
    return () => {
      window.clearInterval(beat);
      offSeen();
      api.watchDir(id, null).catch(() => {});
      off.then((f) => f());
      window.removeEventListener("focus", onFocus);
    };
  }, [treeRoot]);

  if (root === undefined) return null;

  return (
    <div className="flex min-h-0 flex-1 flex-col text-xs">
      {granted.length > 0 && (
        <div className="shrink-0 border-b border-[var(--color-border)] py-1">
          <div className="px-2.5 pb-0.5 text-2xs font-medium text-[var(--color-text-muted)]">
            Granted
          </div>
          <ul>
            {granted.map((g) => (
              <li key={g.path} className="flex h-[1.375rem] coarse:h-11 items-center gap-1 px-2.5 hover:bg-[var(--color-panel-hover)]">
                <button
                  className={`flex min-w-0 flex-1 items-center gap-1 text-left ${g.exists ? "" : "opacity-50"}`}
                  title={`${g.path}${g.inherited ? "\nGranted on the chat this one belongs to" : ""}`}
                  disabled={!g.isDir || !g.exists}
                  onClick={() => setViewing((v) => (v === g.path ? null : g.path))}
                >
                  {g.isDir ? (
                    <Folder size={12} className={`shrink-0 ${viewing === g.path ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`} />
                  ) : (
                    <FileIcon size={12} className="shrink-0 text-[var(--color-text-muted)]" />
                  )}
                  <span className="min-w-0 flex-1 truncate font-mono text-2xs text-[var(--color-text-muted)]">
                    <RootLabel path={g.path} />
                  </span>
                  {!g.exists && <span className="shrink-0 text-2xs text-[var(--color-danger-ink)]">stale</span>}
                </button>
                {g.exists && !api.filesElsewhere() && (
                  <IconButton title="Show in the file manager" onClick={() => api.revealPath(g.path).catch(reportError("Couldn't show it"))}>
                    <ExternalLink size={11} />
                  </IconButton>
                )}
                {g.inherited ? (
                  <span className="shrink-0 p-0.5 text-[var(--color-text-muted)]" title="Granted on the chat this one belongs to. Take it back there">
                    <Lock size={10} />
                  </span>
                ) : (
                  <IconButton title="Take access back" onClick={() => api.revokeChatPath(chatId, g.path).catch(reportError("Couldn't take the access back"))}>
                    <X size={11} />
                  </IconButton>
                )}
              </li>
            ))}
          </ul>
        </div>
      )}
      {treeRoot ? (
        <>
          <div className="flex shrink-0 items-center gap-1 border-b border-[var(--color-border)] px-2.5 py-1.5">
            <Folder size={12} className="shrink-0 text-[var(--color-text-muted)]" />
            <MiddlePath path={treeRoot} className="flex-1 text-2xs text-[var(--color-text-muted)]" />
            <IconButton title="Look for changes" onClick={() => refresh("all")}>
              <RefreshCw size={11} />
            </IconButton>
            {!api.filesElsewhere() && <IconButton title="Open in the file manager" onClick={() => api.openPath(treeRoot).catch(reportError("Couldn't open the folder"))}>
              <ExternalLink size={11} />
            </IconButton>}
          </div>
          <div data-files-tree className="min-h-0 flex-1 overflow-auto overscroll-contain py-1">
            {/* Keyed by chat and root too: a `Dir` reads its folder once, so without
                a remount switching chats kept showing the last chat's tree. */}
            <PanelChat.Provider value={chatId}>
              <Dir key={`${chatId}:${treeRoot}`} path={treeRoot} depth={0} open />
            </PanelChat.Provider>
          </div>
        </>
      ) : (
        <p className="px-2.5 py-2.5 text-2xs leading-relaxed text-[var(--color-text-muted)]">
          {root === ""
            ? "The copy of the project this chat worked in has been cleared away."
            : "This chat has no folder. Give it a project folder, or set a default folder in Settings → Chat."}
        </p>
      )}
    </div>
  );
}

/**
 * The chat's folder was moved or deleted (a finished bench run, a compete copy).
 * Said plainly, with the way to another folder this chat already has: a project
 * chat changes its project's folder (when that is the one gone), any other gets a folder of its own.
 */
function FolderGone({ path }: { path: string }) {
  const chatId = useContext(PanelChat);
  const projectId = useApp((s) => byId(s.chats, chatId)?.projectId ?? null);
  const own = useApp((s) => !!byId(s.chats, chatId)?.parentChatId);
  // A goal's chat works in a copy of its project's folder: the project's own is fine.
  const copy = useApp((s) => { const dir = byId(s.projects, projectId)?.directory; return !!dir && norm(dir) !== norm(path); });
  return (
    <div className="px-2.5 py-1.5 text-2xs leading-relaxed text-[var(--color-text-muted)]">
      <p>This chat's folder no longer exists.</p>
      {copy ? <p>It was a copy made for this chat, not its project's folder.</p> : projectId ? (
        <button onClick={() => useApp.getState().openProjectsPanel(projectId)} className="mt-1 underline hover:text-[var(--color-text)]">
          Choose another folder for its project
        </button>
      ) : !own && chatId && !phoneStandalone() && (!isRemote() || isLocalBrowser()) ? (
        <button
          onClick={() => { pickFolders().then((p) => grantAll(chatId, p, "picker")).catch(reportError("Couldn't open the folder picker")); }}
          className="mt-1 underline hover:text-[var(--color-text)]"
        >
          Give it another folder
        </button>
      ) : null}
    </div>
  );
}

/** The last segment bright, the rest dim — a path reads from its end. */
function RootLabel({ path }: { path: string }) {
  const idx = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  if (idx < 0) return <>{path}</>;
  return (
    <>
      <span className="text-[var(--color-text-muted)]">{path.slice(0, idx + 1)}</span>
      <span className="text-[var(--color-text)]">{path.slice(idx + 1)}</span>
    </>
  );
}

function IconButton({ title, onClick, children }: { title: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      title={title}
      className="shrink-0 rounded p-0.5 coarse:flex coarse:min-h-11 coarse:min-w-11 coarse:items-center coarse:justify-center text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
    >
      {children}
    </button>
  );
}

function Dir({ path, depth, open }: { path: string; depth: number; open: boolean }) {
  const [entries, setEntries] = useState<DirEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [drawn, setDrawn] = useState<ReadonlySet<number>>(FIRST_BLOCK);

  const load = useCallback(() => {
    api.listDir(path)
      .then((e) => { setEntries(e); setError(null); })
      .catch((e) => setError(String(e)));
  }, [path]);

  useEffect(() => {
    if (open && entries === null) load();
  }, [open, entries, load]);

  useEffect(() => {
    const on = (ev: Event) => {
      const dirs = (ev as CustomEvent<Refresh>).detail;
      if (dirs !== "all" && !dirs.has(norm(path))) return;
      // A closed folder forgets its listing, so opening it reads it fresh.
      if (open) load();
      else setEntries(null);
    };
    refreshBus.addEventListener("refresh", on);
    return () => refreshBus.removeEventListener("refresh", on);
  }, [path, open, load]);

  // A folder macOS guards (Downloads) can't be read until its prompt is answered: try again shortly.
  const waiting = !!error?.includes("Waiting for macOS permission");
  useEffect(() => {
    if (!open || !waiting) return;
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [open, waiting, load]);

  if (!open) return null;
  const pad = { paddingLeft: `${depth * 14 + 26}px` };
  if (waiting) return <div style={pad} className="py-0.5 text-2xs text-[var(--color-text-muted)]">Waiting for macOS permission…</div>;
  if (error && depth === 0 && error.includes("not found: folder")) return <FolderGone path={path} />;
  if (error) return <div style={pad}><ErrorNote error={error} className="py-0.5 text-2xs text-[var(--color-danger-ink)]" /></div>;
  if (entries === null) return <div style={pad} className="py-0.5 text-2xs text-[var(--color-text-muted)]">…</div>;
  if (entries.length === 0 && depth === 0) return <EmptyState icon={<FolderOpen size={16} />} title="No files yet">Files you or the agent add to this folder show up here.</EmptyState>;
  if (entries.length === 0) return <div style={pad} className="py-0.5 text-2xs italic text-[var(--color-text-muted)]">empty</div>;

  return (
    // From the top one, over all the rows that show.
    <ul onKeyDown={depth ? undefined : (e) => rovingKeyDown(e, "button", { orientation: "vertical" })}>
      {entries.map((e, i) => {
        const block = Math.floor(i / BLOCK), last = i >= entries.length - BLOCK;
        if (last || drawn.has(block)) return <Row key={e.path} entry={e} depth={depth} />;
        return i % BLOCK ? null : <Undrawn key={`undrawn ${block}`} rows={Math.min(BLOCK, entries.length - BLOCK - i)} onNear={() => setDrawn((d) => new Set(d).add(block))} />;
      })}
    </ul>
  );
}

/**
 * Rows drawn at a time: a folder of 10,000 files froze the window for two seconds while it drew them all. The first and
 * the last lot are drawn from the start (End goes to the last row), the rest once scrolled near, and then they stay.
 */
const BLOCK = 100;
const FIRST_BLOCK: ReadonlySet<number> = new Set([0]);

/** The space of rows not drawn yet. */
function Undrawn({ rows, onNear }: { rows: number; onNear: () => void }) {
  const ref = useRef<HTMLLIElement>(null);
  const near = useRef(onNear);
  near.current = onNear;
  useEffect(() => {
    const el = ref.current!;
    const seen = new IntersectionObserver((e) => { if (e[e.length - 1].isIntersecting) near.current(); }, { root: el.closest("[data-files-tree]"), rootMargin: "100% 0px" });
    seen.observe(el);
    return () => seen.disconnect();
  }, []);
  return <li ref={ref} aria-hidden style={{ "--rows": rows } as React.CSSProperties} className="h-[calc(var(--rows)*1.375rem)] coarse:h-[calc(var(--rows)*2.75rem)]" />;
}

/** Thin guide lines, one per level, so a deep tree still reads as one. */
function Guides({ depth }: { depth: number }) {
  if (depth === 0) return null;
  return (
    <>
      {Array.from({ length: depth }, (_, i) => (
        <span
          key={i}
          className="pointer-events-none absolute inset-y-0 w-px bg-[var(--color-border)]"
          style={{ left: `${i * 14 + 13}px` }}
        />
      ))}
    </>
  );
}

function Row({ entry, depth }: { entry: DirEntry; depth: number }) {
  const [open, setOpen] = useState(false);
  const selected = useApp((s) => isShowing(s.tabLayout, entry.path));
  const openFile = useApp((s) => s.openWorkspaceFile);
  const indent = { paddingLeft: `${depth * 14 + 6}px` };
  const hidden = entry.name.startsWith(".");
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const onContextMenu = (e: React.MouseEvent) => { e.preventDefault(); setMenu({ x: e.clientX, y: e.clientY }); };
  const fileMenu = menu && <FileMenu path={entry.path} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />;

  if (entry.isDir) {
    return (
      <li>
        <button
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
          onContextMenu={onContextMenu}
          className={`relative flex h-[1.375rem] coarse:h-11 w-full items-center gap-1 pr-2 text-left hover:bg-[var(--color-panel-hover)] ${hidden ? "opacity-60" : ""}`}
          style={indent}
        >
          <Guides depth={depth} />
          <span className="flex w-3.5 shrink-0 justify-center text-[var(--color-text-muted)]">
            <Disclosure open={open} size={11} />
          </span>
          {open ? (
            <FolderOpen size={13} className="shrink-0 text-[var(--viz-4)]" />
          ) : (
            <Folder size={13} className="shrink-0 text-[var(--viz-4)]" />
          )}
          <span className="truncate">{titled(isolated(entry.name, true))}</span>
        </button>
        <Dir path={entry.path} depth={depth + 1} open={open} />
        {fileMenu}
      </li>
    );
  }
  const { Icon, color } = iconFor(entry.name);
  return (
    <li>
      <button
        aria-current={selected || undefined}
        onClick={() => openFile(entry.path)}
        // Middle-click opens the file without leaving the tab you are on, the
        // way it does in a browser. `onMouseDown` only to stop Windows from
        // dropping into autoscroll; the open itself is on `onAuxClick`, which
        // is the event a non-primary button actually completes on.
        onMouseDown={(e) => { if (e.button === 1) e.preventDefault(); }}
        onAuxClick={(e) => { if (e.button === 1) openFile(entry.path, true); }}
        onContextMenu={onContextMenu}
        title={`${entry.path}
Middle-click to open in a background tab`}
        className={`group relative flex h-[1.375rem] coarse:h-11 w-full items-center gap-1 pr-2 text-left ${
          selected
            ? "bg-[var(--color-accent)]/15 text-[var(--color-text)]"
            : "hover:bg-[var(--color-panel-hover)]"
        } ${hidden && !selected ? "opacity-60" : ""}`}
        style={indent}
      >
        <Guides depth={depth} />
        {selected && <span className="absolute inset-y-0 left-0 w-0.5 bg-[var(--color-accent)]" />}
        <span className="w-3.5 shrink-0" />
        <Icon size={13} className="shrink-0" style={{ color }} />
        <span className="min-w-0 flex-1 truncate">{titled(isolated(entry.name, true))}</span>
        {entry.size !== null && (
          <span className="shrink-0 font-mono text-2xs text-[var(--color-text-muted)] opacity-0 transition-opacity group-hover:opacity-100">
            {formatBytes(entry.size)}
          </span>
        )}
      </button>
      {fileMenu}
    </li>
  );
}

/** The chat whose Files panel the tree is in, so its menu leaves that chat out. */
const PanelChat = createContext<string>("");

/** The platform's name for its file manager, as its own menus say it. */
const FILE_MANAGER = IS_MAC ? "Finder" : /Win/.test(navigator.userAgent) ? "Explorer" : "the file manager";

/**
 * A file or folder's right-click menu: copy its path, show it in the file
 * manager, or hand it to another recent chat (the same grant a drop makes,
 * `POST /api/chats/:id/paths`). The chat it is handed from is not offered, nor one that is locked.
 */
function FileMenu({ path, x, y, onClose }: { path: string; x: number; y: number; onClose: () => void }) {
  const here = useContext(PanelChat);
  const allChats = useApp((s) => s.chats);
  const [giving, setGiving] = useState(false);
  const unlocked = useChatLocks((s) => s.unlocked);
  const recent = liveChats(allChats, useApp.getState().projects)
    .filter((c) => c.id !== here && !c.initiatedByZoneId && !isLockedNow(allChats, c.id, unlocked))
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .slice(0, 8);
  const act = (f: () => Promise<unknown>, failed: string) => () => { onClose(); void f().catch(reportError(failed)); };
  const item = "flex w-full items-center gap-2 px-3 py-1.5 coarse:min-h-11 text-left text-sm hover:bg-[var(--color-panel-hover)]";
  return (
    <Popover open onClose={onClose} anchorRect={pointRect(x, y)} zIndex={40}
      className="min-w-[12.5rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-lg">
      <div role="menu">
        <button role="menuitem" className={item} onClick={act(() => navigator.clipboard.writeText(path), "Couldn't copy the path")}>
          <Copy size={14} /> Copy path
        </button>
        {!api.filesElsewhere() && <button role="menuitem" className={item} onClick={act(() => api.revealPath(path), "Couldn't show it")}>
          <ExternalLink size={14} /> {`Show in ${FILE_MANAGER}`}
        </button>}
        <button role="menuitem" className={item} aria-expanded={giving} onClick={() => setGiving((v) => !v)} disabled={recent.length === 0}>
          <MessageSquareShare size={14} /> Give to another chat
          <ChevronRight size={12} className={`ml-auto transition-transform ${giving ? "rotate-90" : ""}`} />
        </button>
        {giving && (
          <div className="border-t border-[var(--color-border)] py-0.5">
            {recent.map((c) => (
              <button key={c.id} role="menuitem"
                className="flex w-full items-center px-5 py-1.5 text-left text-sm text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                onClick={act(() => api.grantChatPath(c.id, path, "picker"), `Couldn't give ${c.title} access`)}>
                <span className="truncate">{c.title}</span>
              </button>
            ))}
          </div>
        )}
      </div>
    </Popover>
  );
}

const CODE = new Set([
  "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "go", "java", "kt", "swift", "c", "h", "cpp", "hpp",
  "cs", "rb", "php", "sh", "ps1", "bat", "sql", "css", "scss", "less", "vue", "svelte", "lua", "zig",
]);
const DATA = new Set(["json", "yaml", "yml", "toml", "xml", "ini", "env", "lock"]);
const IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "bmp", "avif"]);
const TABLE = new Set(["csv", "tsv", "xlsx", "xls", "parquet"]);
const DOC = new Set(["md", "mdx", "txt", "rst", "adoc", "pdf", "docx", "rtf", "log"]);

/** An icon and a colour by what the extension says the file is. */
export function iconFor(name: string): { Icon: typeof FileIcon; color: string } {
  const ext = name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toLowerCase() : "";
  if (ext === "html" || ext === "htm") return { Icon: Globe, color: "var(--viz-2)" };
  if (CODE.has(ext)) return { Icon: FileCode2, color: "var(--viz-1)" };
  if (DATA.has(ext)) return { Icon: FileJson2, color: "var(--viz-4)" };
  if (IMAGE.has(ext)) return { Icon: FileImage, color: "var(--viz-3)" };
  if (TABLE.has(ext)) return { Icon: Table2, color: "var(--viz-3)" };
  if (DOC.has(ext)) return { Icon: FileText, color: "var(--color-text-muted)" };
  return { Icon: FileIcon, color: "var(--color-text-muted)" };
}

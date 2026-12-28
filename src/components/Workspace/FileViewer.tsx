import { pageMayReachWeb, showOnce, usePictureRules, wasShown } from "@/lib/webPictures";
import { HeldBack } from "@/components/Renderers/WebPicture";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { folderOf } from "@/lib/folderOf";
import { movedCaret } from "@/lib/movedCaret";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { AlertCircle, ChevronDown, ChevronUp, Code2, Eye, Search, X, FileText as FileTextIcon, Loader2, Minus, Plus, RefreshCw, Save } from "lucide-react";
import { useCloseGuard, useViewBadge } from "@danfessler/trellis-react";
import * as api from "@/lib/tauri";
import { filesElsewhere } from "@/lib/tauri";
import { isLocalBrowser } from "@/lib/remote/transport";
import { useApp } from "@/store/app";
import { formatBytes } from "@/lib/format";
import { Markdown } from "@/components/Renderers/Markdown";
import SyntaxHighlighter from "react-syntax-highlighter/dist/esm/prism-async-light";
import "@/components/Renderers/codeTokens.css";
import { INDENT, indentGuides } from "@/lib/indentGuides";
import { openPdf, drawPdfPage, findInPdf, type PdfDoc } from "@/lib/pdf";
import { usePinchZoom } from "@/lib/pinchZoom";
import type { PdfMatch, PdfRect } from "@/lib/pdfSearch";
import type { FileText as FileTextData } from "@/lib/types";
import { errorText } from "@/lib/errors";
import { draftOf, keepDraft } from "@/lib/drafts";
import { saveText } from "@/lib/unheardText";
import { smoothScroll } from "@/lib/smoothScroll";
import { ErrorNote } from "@/components/common/ErrorNote";

/**
 * The zoom ladder, in place of a percentage that can be any number. Every stop
 * is a size somebody would choose, and stepping through a list means the
 * buttons and the wheel can never disagree about what comes next.
 */
const ZOOMS = [0.5, 0.67, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4];

function stepZoom(current: number, direction: 1 | -1): number {
  const i = ZOOMS.findIndex((z) => z >= current - 0.001);
  // A pinch stops between two stops: the next one up is then the one found.
  const next = i < 0 ? ZOOMS.length - 1 : i + (direction === 1 && ZOOMS[i] > current + 0.001 ? 0 : direction);
  return ZOOMS[Math.min(Math.max(next, 0), ZOOMS.length - 1)];
}

/**
 * Ctrl+wheel zooms the pane, the way it does in a browser and every viewer
 * anyone has used.
 *
 * It is a listener rather than React's `onWheel` because that one is passive:
 * `preventDefault` does nothing there, so the webview would zoom the whole app
 * underneath the pane doing its own zoom. React 19 runs the returned cleanup
 * when the ref detaches, which is what makes a ref callback the right place.
 */
function useCtrlWheelZoom(setZoom: React.Dispatch<React.SetStateAction<number>>) {
  return useCallback(
    (node: HTMLDivElement | null) => {
      if (!node) return;
      const onWheel = (e: WheelEvent) => {
        if (!e.ctrlKey && !e.metaKey) return;
        e.preventDefault();
        setZoom((z) => stepZoom(z, e.deltaY < 0 ? 1 : -1));
      };
      node.addEventListener("wheel", onWheel, { passive: false });
      return () => node.removeEventListener("wheel", onWheel);
    },
    [setZoom],
  );
}

/** Minus, the percentage (click to reset), plus. */
function Zoom({ value, onChange }: { value: number; onChange: (z: number) => void }) {
  return (
    <div className="ml-1 flex shrink-0 items-center overflow-hidden rounded border border-[var(--color-border)]">
      <ModeButton active={false} onClick={() => onChange(stepZoom(value, -1))} title="Zoom out (Ctrl+wheel)">
        <Minus size={11} />
      </ModeButton>
      <button
        onClick={() => onChange(1)}
        title="Reset to 100%"
        className="w-10 px-1 py-0.5 coarse:min-h-11 font-mono text-2xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
      >
        {Math.round(value * 100)}%
      </button>
      <ModeButton active={false} onClick={() => onChange(stepZoom(value, 1))} title="Zoom in (Ctrl+wheel)">
        <Plus size={11} />
      </ModeButton>
    </div>
  );
}

/** An edit past this is not kept: the storage it goes in holds a few MB for everything. */
const KEEP_MAX = 1_000_000;

/** What was typed into this file here and not saved, with the file's time when it was read and the saves nobody answered. */
function unsavedIn(path: string): { modifiedMs: number | null; text: string; tried?: string[]; eol?: string; encoding?: string | null } | null {
  try { return JSON.parse(draftOf(`file:${path}`)); } catch { return null; }
}

/**
 * One file, as a document tab in the main column (0.17.9, moved 0.18).
 *
 * Two ways of looking at a file, and the type picks the default: a **preview**
 * — an HTML page in a frame with its scripts running, Markdown rendered, an
 * SVG drawn — or the **source**, in an editor that is deliberately small: a
 * textarea with line numbers, Tab that indents, and Ctrl+S that saves. It is
 * for the nudge — a typo in a report, a value in a config — not for writing
 * software; that is what the terminal and the agent are for.
 *
 * The HTML frame loads the file from the app's `mzfile` URL scheme, so a page
 * that refers to files beside it — `chart.png`, `app.js` — finds them, the
 * way it would in a browser. That origin is the scheme's own, not the app's,
 * so the page's scripts run without reach into this window. A browser tab on
 * this machine loads it from `/api/local/file/…`, sandboxed by the response's
 * own CSP. A phone has neither and gets the file's text as a `srcdoc`, which
 * the served UI's CSP keeps from running scripts.
 */
const boxed = (text: string) => text.replace(/\r\n?/g, "\n");
/**
 * A file's text as a text box holds it: with "\n" for every line end. Save puts a Windows file's back; an old Mac file's
 * (a lone "\r", `oldMac`) are put back here.
 */
const asTyped = (f: FileTextData) => {
  const oldMac = f.content.includes("\r") && !f.content.includes("\n");
  return { ...f, content: boxed(f.content), oldMac, eol: oldMac ? "\r" : f.content.includes("\r\n") ? "\r\n" : "\n" };
};

/** Calls `changed` when the file at `path` is written, only while `el` is on screen and the window can be seen (and once
 * when they come back), so a hidden view costs nothing. A look reads the folder's listing, never the file: that is left to `changed`. */
function followFile(el: Element, path: string, changed: () => void): () => void {
  const dir = folderOf(path), name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/$/, "");
  // (Not randomUUID: a phone on plain http has none.)
  const id = Math.random().toString(36).slice(2);
  let seen = "", stop: (() => void) | null = null;
  const look = async () => {
    if (document.hidden) return;
    const e = (await api.listDir(dir).catch(() => null))?.find((x) => x.name === name);
    const now = e ? `${e.modifiedMs} ${e.size}` : "";
    if (now && now !== seen) { seen = now; changed(); }
  };
  const start = () => {
    const watch = () => { if (!document.hidden) void api.watchDir(id, dir).catch(() => {}); }; // the focus re-read covers a refusal
    watch();
    const beat = window.setInterval(watch, 30_000); // the watch is a lease
    const off = api.onFilesChanged((dirs) => { if (dirs.some((d) => norm(d) === norm(dir))) void look(); });
    const onBack = () => { watch(); void look(); };
    window.addEventListener("focus", onBack);
    document.addEventListener("visibilitychange", onBack);
    void look();
    return () => {
      window.clearInterval(beat);
      void api.watchDir(id, null).catch(() => {});
      void off.then((f) => f());
      window.removeEventListener("focus", onBack);
      document.removeEventListener("visibilitychange", onBack);
    };
  };
  const view = new IntersectionObserver(([x]) => {
    if (x!.isIntersecting) stop ??= start();
    else { stop?.(); stop = null; }
  });
  view.observe(el);
  return () => { view.disconnect(); stop?.(); };
}

export function FileViewer({ path }: { path: string }) {
  const [file, setFile] = useState<ReturnType<typeof asTyped> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [savedAt, setSavedAt] = useState<number | null>(null);
  /** Counts saves and re-reads: a preview loads the file itself, and again when this moves. */
  const [version, setVersion] = useState(0);
  /** The last save was refused because something else changed the file after it was read here. */
  const [newer, setNewer] = useState(false);
  /** A save found the file deleted or moved: it can be made again, when asked. */
  const [gone, setGone] = useState(false);
  /** The texts of saves nobody answered since the file was read: one may have landed. */
  const [tried, setTried] = useState<string[]>([]);

  const kind = kindOf(path);
  // An image or a PDF has a preview and nothing else: the "source" is bytes,
  // and the editor would offer to save a textarea full of them over the file.
  const viewOnly = kind === "image" || kind === "pdf";
  const previewable = kind !== "text" && !viewOnly;
  const [mode, setMode] = useState<"preview" | "source">(kind === "text" ? "source" : "preview");
  const [zoom, setZoom] = useState(1);
  // A file whose bytes were called binary, opened in the editor anyway on the
  // user's say-so. Read-only: the text is a lossy decode, and saving it back
  // would write that lossiness over the file.
  const [asText, setAsText] = useState(false);
  // A different file starts over: its own default view, its own zoom, its own draft.
  useEffect(() => {
    setMode(kindOf(path) === "text" ? "source" : "preview");
    setZoom(1);
    setAsText(false);
    setSavedAt(null);
    setSaveError(null);
    setNewer(false);
    setGone(false);
  }, [path]);

  const load = useCallback(() => {
    setError(null);
    if (viewOnlyKind(path)) return;
    api.readWorkspaceFile(path)
      .then(asTyped)
      .then((f) => {
        // Unsaved words from before (the pane moved, the window went narrow, a reload), over the file they were typed in:
        // one that has changed since is refused at Save.
        const kept = unsavedIn(path);
        const was = kept && boxed(kept.text) !== f.content ? kept : null;
        if (kept && !was) keepDraft(`file:${path}`, "");
        const own = !!was?.tried?.includes(f.content);
        setFile(was && !own ? { ...f, modifiedMs: was.modifiedMs } : f);
        setTried(was && !own ? was.tried ?? [] : []);
        setDraft(was?.text ?? f.content);
        setSaveError(null);
        setNewer(!!was && !own && was.modifiedMs !== f.modifiedMs);
      })
      .catch((e) => setError(String(e)));
    setGone(false);
  }, [path]);
  useEffect(() => {
    setFile(null);
    load();
  }, [load]);

  const dirty = file !== null && (draft !== file.content || tried.length > 0);
  const tooBig = dirty && draft.length > KEEP_MAX;
  /** This viewer's own edit is kept: only then is it this one's to clear (the file may be open in a card on a board too). */
  const mine = useRef(false);
  useEffect(() => {
    if (file?.path !== path || !(dirty || mine.current)) return;
    mine.current = dirty;
    keepDraft(`file:${path}`, dirty && !tooBig ? () => JSON.stringify({ modifiedMs: file.modifiedMs, eol: file.eol, encoding: file.encoding, text: draft, tried: tried.join("").length > KEEP_MAX ? [] : tried }) : "");
  }, [file, path, draft, dirty, tooBig, tried]);
  /** The file can't be read, and words typed into it before are still kept. */
  const stranded = error !== null && unsavedIn(path) !== null;

  const pane = useRef<HTMLDivElement | null>(null);
  const zoomRef = useCtrlWheelZoom(setZoom);
  const paneRef = useCallback((node: HTMLDivElement | null) => { pane.current = node; return zoomRef(node); }, [zoomRef]);

  const save = useCallback(async (over = false) => {
    if (!file || !dirty || saving) return;
    setSaving(true);
    setSaveError(null);
    try {
      const f = await saveText({
        read: () => api.readWorkspaceFile(path).then(asTyped),
        write: (at) => api.writeWorkspaceFile(path, file.oldMac ? draft.replace(/\n/g, "\r") : draft, at).then(asTyped),
      }, draft, over ? null : file.modifiedMs, tried, (now) => {
        setNewer(now !== null && now.modifiedMs !== file.modifiedMs);
        if (!now) setTried((t) => (t.includes(draft) ? t : [...t, draft]));
        else if (now.modifiedMs === file.modifiedMs) setTried([]);
      });
      setFile(f);
      setTried([]);
      // What was typed while it saved stays, as an unsaved change.
      setDraft((d) => (d === draft ? f.content : d));
      setSavedAt(Date.now());
      setVersion((v) => v + 1);
      setNewer(false);
    } catch (e) {
      if (/is not an existing file/.test(String(e))) setGone(true);
      setSaveError(errorText(e));
    } finally {
      setSaving(false);
    }
  }, [file, dirty, saving, path, draft, tried]);

  const saveAgain = async () => {
    const kept = file ? null : unsavedIn(path);
    const [text, eol, encoding] = file ? [draft, file.eol, file.encoding] : [kept?.text, kept?.eol ?? "\n", kept?.encoding];
    if (text === undefined || saving) return;
    setSaving(true);
    setSaveError(null);
    try {
      const f = asTyped(await api.createWorkspaceFile(path, text.replace(/\n/g, eol), encoding));
      if (!file) keepDraft(`file:${path}`, "");
      setError(null);
      setFile(f);
      setTried([]);
      setDraft((d) => (!file || d === text ? f.content : d));
      setGone(false);
      setNewer(false);
      setSavedAt(Date.now());
      setVersion((v) => v + 1);
    } catch (e) {
      // Something is there again: the ordinary save and its questions take over.
      if (/again meanwhile/.test(String(e))) setGone(false);
      setSaveError(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  const again = (
    <button onClick={() => void saveAgain()} disabled={saving} className="rounded border border-[var(--color-border)] px-2 py-0.5 text-2xs text-[var(--color-text)] hover:bg-[var(--color-panel-hover)] coarse:min-h-11 coarse:px-3">
      Save it again as a new file
    </button>
  );

  // What is on screen, for the look that runs when the file is written (`followFile`).
  const now = useRef({ file, draft, dirty, saving });
  now.current = { file, draft, dirty, saving };
  const reread = useCallback(async () => {
    if (viewOnlyKind(path)) return setVersion((v) => v + 1);
    const was = now.current.file;
    if (!was || was.path !== path || now.current.saving) return;
    const f = await api.readWorkspaceFile(path).then(asTyped).catch(() => null);
    const at = now.current;
    if (!f || at.file !== was || at.saving) return;
    // Unsaved words are never replaced: said instead, and Save refuses as before.
    if (at.dirty) return setNewer(f.content !== was.content);
    if (f.content === was.content) return setFile(f);
    const box = pane.current?.querySelector("textarea");
    const kept = box && { start: movedCaret(at.draft, f.content, box.selectionStart), end: movedCaret(at.draft, f.content, box.selectionEnd), top: box.scrollTop, left: box.scrollLeft };
    flushSync(() => { setFile(f); setDraft(f.content); setNewer(false); setSavedAt(null); setVersion((v) => v + 1); });
    if (box && kept) {
      // Neither WebKit nor Chromium moves the focus or scrolls for this (T445); left out, the cursor would go to the end.
      box.setSelectionRange(kept.start, kept.end);
      box.scrollTop = kept.top;
      box.scrollLeft = kept.left;
    }
  }, [path]);
  useEffect(() => (pane.current ? followFile(pane.current, path, () => void reread()) : undefined), [path, reread]);

  useViewBadge(dirty || null);
  // Ctrl+W is one slip away from Ctrl+S; closing must not drop an unsaved edit.
  const [ask, askDialog] = useConfirmDelete();
  useCloseGuard(async () => {
    if (!dirty && !stranded) return true;
    if (!(await ask({ name, action: "Close without saving", detail: "Your changes to it are lost." }))) return false;
    keepDraft(`file:${path}`, "");
    return true;
  });

  const name = file?.name ?? path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-[var(--color-bg)]">
      {askDialog}
      {/* The tab names the file, marks it unsaved and closes it; opening it
          elsewhere is in the pane's ⋯ menu (0.21.0). */}
      <div className="flex shrink-0 items-center justify-end gap-1.5 border-b border-[var(--color-border)] px-3 py-1">
        {file && (
          <span className="mr-auto shrink-0 font-mono text-2xs text-[var(--color-text-muted)]" title={path}>{formatBytes(file.size)}</span>
        )}
        {previewable && (
          <div className="ml-1 flex shrink-0 overflow-hidden rounded border border-[var(--color-border)]">
            <ModeButton active={mode === "preview"} onClick={() => setMode("preview")} title="Preview">
              <Eye size={11} />
            </ModeButton>
            <ModeButton active={mode === "source"} onClick={() => setMode("source")} title="Source">
              <Code2 size={11} />
            </ModeButton>
          </div>
        )}
        <Zoom value={zoom} onChange={setZoom} />
        {!viewOnly && !asText && (
          <Action title={dirty ? "Save (Ctrl+S)" : "Saved"} onClick={() => save()} disabled={!dirty || saving} accent={dirty}>
            {saving ? <Loader2 size={12} className="animate-spin" /> : <Save size={12} />}
          </Action>
        )}
        <Action title="Read the file again" onClick={async () => {
          if (dirty) {
            if (!(await ask({ name, action: "Re-read", detail: "Your unsaved changes to it are lost." }))) return;
            keepDraft(`file:${path}`, "");
          }
          setVersion((v) => v + 1);
          load();
        }}>
          <RefreshCw size={12} />
        </Action>
      </div>

      {(saveError || newer || tooBig || savedAt) && (
        <div
          role={saveError || newer ? "alert" : "status"}
          className={`flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-[var(--color-border)] px-2 py-1 text-2xs ${
            saveError || newer ? "text-[var(--color-danger-ink)]" : "text-[var(--color-text-muted)]"
          }`}
        >
          {gone && saveError?.includes("is not an existing file") ? "Not saved: this file was deleted or moved."
            : newer ? "Not saved: something else changed this file after you opened it."
            : saveError ? `Couldn't save. ${saveError}`
            : tooBig ? "Not saved. An edit this big isn't kept if the window reloads or closes, so save it."
            : `Saved ${new Date(savedAt!).toLocaleTimeString()}`}
          {gone && again}
          {newer && !gone && (
            <button onClick={() => save(true)} disabled={saving} className="rounded border border-[var(--color-border)] px-2 py-0.5 text-[var(--color-text)] hover:bg-[var(--color-panel-hover)] coarse:min-h-11 coarse:px-3">
              Save mine over it
            </button>
          )}
        </div>
      )}

      {/* Ctrl+wheel is wired once here rather than in each pane. */}
      <div ref={paneRef} className="flex min-h-0 flex-1 flex-col overflow-hidden">
        {/* An image first, ahead of both the loader and the read error: the
            frame fetches its own bytes from the scheme, so it needs neither.
            `read_workspace_file` caps at 4 MB because it is building a
            *string*; a 6 MB screenshot displays perfectly well and used to be
            refused by a limit that had nothing to do with it. */}
        {kind === "image" ? (
          <ImagePreview path={path} name={name} version={version} zoom={zoom} onZoom={setZoom} />
        ) : kind === "pdf" ? (
          <PdfPreview path={path} name={name} version={version} zoom={zoom} onZoom={setZoom} />
        ) : error ? (
          <Notice icon={<AlertCircle size={12} />} danger>
            <ErrorNote error={error} className="" />
            {stranded && (
              <>
                <span className="mt-2">You typed changes into this file that aren't saved. They are kept, and come back when it can be read.</span>
                <span className="mt-2">{again}</span>
                {saveError && <span className="mt-2" role="alert">{saveError}</span>}
              </>
            )}
          </Notice>
        ) : !file ? (
          <Notice icon={<Loader2 size={12} className="animate-spin text-[var(--color-accent)]" />}>Loading…</Notice>
        ) : file.binary && !asText ? (
          // Not "cannot open": the bytes did not decode, which is a verdict
          // the user is allowed to overrule. An extension nobody here has
          // heard of is not evidence of anything, and the editor is the
          // default for everything precisely so a new one needs no release.
          <Notice icon={<AlertCircle size={12} />}>
            <span>
              {name} doesn't look like text.
            </span>
            <button
              onClick={() => setAsText(true)}
              className="mt-2 flex items-center gap-1.5 rounded border border-[var(--color-border)] px-2 py-1 text-2xs text-[var(--color-text)] hover:bg-[var(--color-panel-hover)]"
            >
              <FileTextIcon size={11} />
              Open as text anyway
            </button>
          </Notice>
        ) : mode === "preview" && !asText ? (
          <Preview kind={kind} content={draft} name={name} path={path} version={version} zoom={zoom} onZoom={setZoom} />
        ) : (
          <Editor
            value={draft}
            onChange={setDraft}
            onSave={() => save()}
            path={path}
            zoom={zoom}
            readOnly={asText}
          />
        )}
      </div>
    </div>
  );
}

type Kind = "html" | "markdown" | "svg" | "image" | "pdf" | "text";

function kindOf(path: string): Kind {
  const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
  if (ext === "html" || ext === "htm") return "html";
  if (ext === "md" || ext === "mdx" || ext === "markdown") return "markdown";
  if (ext === "svg") return "svg";
  if (IMAGE.has(ext)) return "image";
  if (ext === "pdf") return "pdf";
  return "text";
}

/** Bytes, not text: nothing to read into a string and nothing to save back. */
function viewOnlyKind(path: string): boolean {
  const k = kindOf(path);
  return k === "image" || k === "pdf";
}

/** Raster formats the `mzfile` scheme already serves with a real media type. */
const IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "ico"]);

function Preview({
  kind,
  content,
  name,
  path,
  version,
  zoom,
  onZoom,
}: {
  kind: Kind;
  content: string;
  name: string;
  path: string;
  version: number;
  zoom: number;
  onZoom: (z: number) => void;
}) {
  const svgSrc = useMemo(
    () => (kind === "svg" ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(content)}` : ""),
    [kind, content],
  );
  // The served file, re-fetched after each save: the frame shows what is on
  // disk, which is what the report's own relative references see too.
  const { url } = usePreviewUrl(path, version);
  // A page runs what it likes, so one that could reach the web waits while pictures from the web are held.
  const rules = usePictureRules();
  const key = `${path}\n${content}`;
  if (kind === "html") {
    if (rules.mode !== "show" && !wasShown(key) && pageMayReachWeb(content))
      return (
        <div className="p-4">
          <HeldBack what="This page can load things from the web" onShow={rules.mode === "ask" ? () => showOnce(key) : undefined} />
        </div>
      );
    if (url === undefined) return null;
    return (
      <iframe
        title={name}
        {...(url ? { src: url } : { srcDoc: content })}
        // Scripts run — that is the point. From the scheme, the origin is the
        // scheme's own, so keeping it lets the page use its storage while
        // still having no reach into this window. A `srcdoc` would inherit
        // *this* origin, so there it stays opaque. Popups so links can open.
        // The API's link (a browser tab) is on the UI's own origin: never same-origin there.
        sandbox={`allow-scripts allow-popups allow-forms allow-modals${url && !isLocalBrowser() ? " allow-same-origin" : ""}`}
        // CSS `zoom` rather than a transform: the page inside reflows to the
        // new size instead of being a scaled picture of the old one, and the
        // frame is cross-origin so its own styles are out of reach anyway.
        style={{ zoom }}
        className="min-h-0 w-full flex-1 border-0 bg-white"
      />
    );
  }
  if (kind === "svg") {
    return (
      <ZoomableImage src={svgSrc} alt={name} zoom={zoom} onZoom={onZoom} checker />
    );
  }
  return (
    <div className="min-h-0 flex-1 overflow-auto px-4 py-3" style={{ fontSize: `${0.8125 * zoom}rem` }}>
      <div className="mx-auto max-w-3xl"><Markdown source={content} /></div>
    </div>
  );
}

/**
 * An image, served by the `mzfile` scheme — which already answers with the
 * right media type, so the file needs no encoding pass to be looked at. Click
 * to toggle between fitting the frame and full size, because a screenshot that
 * fits is unreadable and one at full size needs scrolling; which of those is
 * wanted is not something the viewer can know.
 *
 * A page on another device has no such scheme and gets the bytes themselves.
 */
/**
 * An image that zoom actually scales, fitted to the pane at 100%.
 *
 * The first attempt put CSS `zoom` on the frame and left `max-width: 100%` on
 * the picture, which does nothing at all: `zoom` shrinks the available space in
 * local coordinates, the max-width clamp follows it down by exactly the same
 * factor, and then zoom scales the result back up. A fitted image came out
 * identical at every level — and only an image small enough for the clamp not
 * to bind appeared to zoom, which is why this looked like it worked.
 *
 * So the width is computed instead of clamped. The fit factor is measured once
 * per pane size, never above 1 (a small image is not blown up to fill the
 * column), and `width = natural x fit x zoom` is the whole model: 100% is what
 * fits, 200% is twice that, and the pane scrolls.
 *
 * The frame is centred with `margin: auto` rather than `justify-center`, which
 * is the one way to centre inside a scroll container without making the
 * overflow past the start edge unreachable.
 */
function ZoomableImage({
  src,
  alt,
  zoom,
  onZoom,
  checker,
  onError,
}: {
  src: string;
  alt: string;
  zoom: number;
  onZoom: (z: number) => void;
  /** Behind a format that can be transparent, so transparency reads as itself. */
  checker?: boolean;
  onError?: () => void;
}) {
  const paneRef = useRef<HTMLDivElement>(null);
  const [pane, setPane] = useState<{ w: number; h: number } | null>(null);
  // With the picture it is the size of: one can load before an effect here would have run.
  const [size, setSize] = useState<{ src: string; w: number; h: number } | null>(null);
  const natural = size?.src === src ? size : null;
  usePinchZoom(paneRef, zoom, onZoom, ZOOMS[0], ZOOMS[ZOOMS.length - 1]);

  useEffect(() => {
    const el = paneRef.current;
    if (!el) return;
    // `contentRect` is the content box, so the pane's own padding is already
    // out of the numbers the fit is computed from.
    const ro = new ResizeObserver(([entry]) => {
      setPane({ w: entry.contentRect.width, h: entry.contentRect.height });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fit =
    natural && pane && natural.w > 0 && natural.h > 0
      ? Math.min(1, pane.w / natural.w, pane.h / natural.h)
      : 1;

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <div ref={paneRef} className="flex min-h-0 flex-1 overflow-auto p-4">
        <div
          className="m-auto shrink-0"
          style={
            checker
              ? {
                  backgroundImage:
                    "repeating-conic-gradient(var(--color-panel) 0% 25%, var(--color-bg) 0% 50%)",
                  backgroundSize: "16px 16px",
                }
              : undefined
          }
        >
          <img
            src={src}
            alt={alt}
            onLoad={(e) =>
              setSize({ src, w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })
            }
            onError={onError}
            className="block"
            style={{
              // Floored: a fractional width can overflow by a sub-pixel, which
              // raises a scrollbar, which narrows the pane, which refits
              // smaller, which drops the scrollbar — a loop worth one Math.floor.
              width: natural ? Math.floor(natural.w * fit * zoom) : undefined,
              // Only until the natural size is known: an unconstrained 4000px
              // image would blow the column out for a frame first. Once it is
              // known the clamp goes, because a clamp is what cancelled zoom.
              maxWidth: natural ? "none" : "100%",
              height: "auto",
            }}
          />
        </div>
      </div>
      {/* Outside the scroller, so it stays put while the picture moves. */}
      {natural && (
        <span className="pointer-events-none absolute bottom-1.5 left-1.5 rounded bg-[var(--color-bg)]/85 px-1.5 py-0.5 font-mono text-2xs text-[var(--color-text-muted)]">
          {natural.w}×{natural.h}
        </span>
      )}
    </div>
  );
}

function ImagePreview({
  path,
  name,
  version,
  zoom,
  onZoom,
}: {
  path: string;
  name: string;
  version: number;
  zoom: number;
  onZoom: (z: number) => void;
}) {
  const [failed, setFailed] = useState(false);
  const { url, error } = usePreviewUrl(path, version);

  useEffect(() => setFailed(false), [path, version]);

  if (error) return <Notice icon={<AlertCircle size={12} />} danger><ErrorNote error={error} context={`Couldn't open ${name}`} className="" /></Notice>;
  if (url === undefined) return filesElsewhere() ? <Opening name={name} /> : null;
  if (!url) return <NotHere what="Pictures" />;
  if (failed) {
    return <Notice icon={<AlertCircle size={12} />} danger>Couldn't show {name}.</Notice>;
  }

  return <ZoomableImage src={url} alt={name} zoom={zoom} onZoom={onZoom} checker onError={() => setFailed(true)} />;
}

const Opening = ({ name }: { name: string }) => (
  <Notice icon={<Loader2 size={12} className="animate-spin text-[var(--color-accent)]" />}>
    Opening {name}…
  </Notice>
);

/** No link to load the file by. On another device that means the computer's MultiZone is too old to send it. */
const NotHere = ({ what }: { what: string }) => (
  <Notice icon={<AlertCircle size={12} />}>
    {filesElsewhere()
      ? `${what} open here once MultiZone on the computer is updated.`
      : `${what} open on the computer only. Use the arrow above to open it in its own app.`}
  </Notice>
);

/**
 * The `mzfile` URL the viewer loads `path` from, once the backend has been told
 * the window opened it (it serves nothing else to anybody): undefined until
 * then, null when there is none. `version` busts the cache after a save or a re-read.
 * A page on another device gets a picture or PDF whole, as a data URL.
 */
function usePreviewUrl(path: string, version: number): { url?: string | null; error?: unknown } {
  const [got, setGot] = useState<{ url?: string | null; error?: unknown }>({});
  // The project the file is in: a page there may load from the whole project folder.
  const project = useApp((s) => {
    const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "");
    const file = norm(path);
    return (
      s.projects
        .map((p) => p.directory && norm(p.directory))
        .filter((d): d is string => !!d && file.startsWith(d + "/"))
        .sort((a, b) => b.length - a.length)[0] ?? null
    );
  });
  useEffect(() => {
    let live = true;
    const link = filesElsewhere()
      ? viewOnlyKind(path) ? api.readFileData(path).then((x) => x ?? null) : Promise.resolve(null)
      : api.previewUrl(path, project).then((x) => x && `${x}?v=${version}`);
    link.then((url) => { if (live) setGot({ url }); }, (error) => { if (live) setGot({ error }); });
    return () => { live = false; };
  }, [path, version, project]);
  return got;
}

/**
 * A PDF, drawn page by page with the copy of pdf.js the app already carries
 * for the `read` tool (`lib/pdf.ts`). Viewing only: no form filling, no
 * annotation, no text layer — the toolbar's "open in the default app" is the
 * way to a real PDF reader, and this is the way to glance at one without
 * leaving the window.
 *
 * Only the pages near the view hold a drawing: sixty at 200% held gigabytes.
 * Past `MAX_PAGES` it stops and says so.
 */
const MAX_PAGES = 60;

function PdfPreview({ path, name, version, zoom, onZoom }: { path: string; name: string; version: number; zoom: number; onZoom: (z: number) => void }) {
  const [doc, setDoc] = useState<PdfDoc | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { url, error: unread } = usePreviewUrl(path, version);
  // Find in the document (Mod+F with the viewer focused): hits on the pages drawn.
  const [find, setFind] = useState<string | null>(null); // null = closed
  const [hits, setHits] = useState<PdfMatch[]>([]);
  const [at, setAt] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  usePinchZoom(scroller, zoom, onZoom, ZOOMS[0], ZOOMS[ZOOMS.length - 1], doc);
  const shownPages = doc ? Math.min(doc.numPages, MAX_PAGES) : 0;

  useEffect(() => {
    setHits([]);
    setAt(0);
    if (!doc || !find?.trim()) return;
    const stop = new AbortController();
    const t = setTimeout(() => {
      findInPdf(doc, find, shownPages, stop.signal)
        .then((m) => { if (!stop.signal.aborted) setHits(m); })
        .catch(() => {});
    }, 200);
    return () => { clearTimeout(t); stop.abort(); };
  }, [doc, find, shownPages]);

  // Bring the current hit to the middle of the view.
  useEffect(() => {
    scroller.current?.querySelector("[data-pdf-current]")?.scrollIntoView({ block: "center", behavior: smoothScroll() });
  }, [hits, at]);

  const step = (d: number) => hits.length && setAt((i) => (i + d + hits.length) % hits.length);

  useEffect(() => {
    if (!url) return;
    let live = true;
    let opened: PdfDoc | null = null;
    setDoc(null);
    setError(null);
    openPdf(url)
      .then((d) => {
        opened = d;
        // Arriving after the viewer moved on means this document belongs to a
        // file nobody is looking at: close it rather than leaking a worker.
        if (live) setDoc(d);
        else void d.destroy();
      })
      .catch((e) => {
        if (live) setError(String(e));
      });
    return () => {
      live = false;
      void opened?.destroy();
    };
  }, [url]);

  if (url === null) return <NotHere what="PDFs" />;
  if (error || unread) return <Notice icon={<AlertCircle size={12} />} danger><ErrorNote error={error ?? unread} context={`Couldn't open ${name}`} className="" /></Notice>;
  if (!doc) return <Opening name={name} />;

  const shown = Math.min(doc.numPages, MAX_PAGES);
  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
    {find !== null && (
      <div className="flex shrink-0 items-center gap-1 border-b border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-2xs">
        <Search size={12} className="text-[var(--color-text-muted)]" />
        <input
          autoFocus
          value={find}
          onChange={(e) => setFind(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
            if (e.key === "Escape") { e.stopPropagation(); setFind(null); }
          }}
          placeholder="Find in this PDF"
          aria-label="Find in this PDF"
          className="min-w-0 flex-1 bg-transparent outline-none"
        />
        <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]">
          {find.trim() ? (hits.length ? `${at + 1} of ${hits.length}` : shown < doc.numPages ? `No matches in the first ${shown} pages` : "No matches") : ""}
        </span>
        <button type="button" aria-label="Previous match" disabled={!hits.length} onClick={() => step(-1)} className="rounded p-0.5 disabled:opacity-40"><ChevronUp size={12} /></button>
        <button type="button" aria-label="Next match" disabled={!hits.length} onClick={() => step(1)} className="rounded p-0.5 disabled:opacity-40"><ChevronDown size={12} /></button>
        <button type="button" aria-label="Close find" onClick={() => setFind(null)} className="rounded p-0.5"><X size={12} /></button>
      </div>
    )}
    <div
      ref={scroller}
      tabIndex={0}
      onKeyDown={(e) => {
        if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") { e.preventDefault(); setFind((f) => f ?? ""); }
      }}
      className="min-h-0 flex-1 overflow-auto overscroll-contain bg-[var(--color-panel)] px-4 py-4 outline-none"
    >
      {/* Zoom widens the column and each page re-renders into it, so a zoomed
          page is drawn at that size rather than being a stretched bitmap —
          which is the whole point of zooming into a document. */}
      <div
        className="mx-auto flex flex-col gap-4"
        style={{ width: `calc(min(100%, 48rem) * ${zoom})` }}
      >
        {Array.from({ length: shown }, (_, i) => (
          <PdfPage key={i} doc={doc} n={i + 1} total={doc.numPages} zoom={zoom} scroller={scroller}
            marks={hits.flatMap((h, k) => (h.page === i + 1 ? h.rects.map((r) => ({ r, current: k === at })) : []))} />
        ))}
        {shown < doc.numPages && (
          <p className="pb-2 text-center text-2xs text-[var(--color-text-muted)]">
            Showing the first {MAX_PAGES} of {doc.numPages} pages. Open it in a PDF reader for the rest.
          </p>
        )}
      </div>
    </div>
    </div>
  );
}

function PdfPage({ doc, n, total, zoom, scroller, marks }: { doc: PdfDoc; n: number; total: number; zoom: number; scroller: React.RefObject<HTMLDivElement | null>; marks: { r: PdfRect; current: boolean }[] }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);
  const [near, setNear] = useState(false);
  const drawn = useRef(false);

  useEffect(() => {
    const canvas = ref.current!;
    // Its shape before it is drawn, or the pages below it would jump.
    doc.getPage(n).then((p) => {
      const { width, height } = p.getViewport({ scale: 1 });
      canvas.style.aspectRatio = `${width} / ${height}`;
    }).catch(() => {});
    const seen = new IntersectionObserver((e) => setNear(e[e.length - 1].isIntersecting), { root: scroller.current, rootMargin: "100% 0px" });
    seen.observe(canvas);
    return () => seen.disconnect();
  }, [doc, n, scroller]);

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    if (!near) { canvas.width = canvas.height = 0; drawn.current = false; return; } // gives its memory back
    const stop = new AbortController();
    setFailed(false);
    // The canvas is laid out by CSS before anything is drawn, so its own width
    // is the width to render at — no measuring of ancestors, and correct
    // whatever the panel has been dragged to.
    // Once a pinch rests: until then the drawing it has is stretched.
    const t = setTimeout(() => {
      drawPdfPage(doc, n, canvas, canvas.clientWidth || 700, stop.signal).then(() => { drawn.current = true; }, () => {
        if (!stop.signal.aborted) setFailed(true);
      });
    }, drawn.current ? 120 : 0);
    return () => { clearTimeout(t); stop.abort(); };
    // `zoom` is not read here — the container's width is — but it is what
    // changed that width, so it is what has to trigger the redraw.
  }, [doc, n, zoom, near]);

  return (
    <div className="relative">
      <canvas
        ref={ref}
        aria-label={`Page ${n} of ${total}`}
        className="block w-full rounded-sm bg-white shadow-md"
        style={{ aspectRatio: "1 / 1.414" }}
      />
      <span className="pointer-events-none absolute -top-0.5 right-1.5 translate-y-[-100%] font-mono text-2xs text-[var(--color-text-muted)]">
        {n}/{total}
      </span>
      {marks.map(({ r, current }, i) => (
        <span
          key={i}
          {...(current ? { "data-pdf-current": "" } : {})}
          className={`pointer-events-none absolute rounded-[2px] mix-blend-multiply ${current ? "bg-orange-400/60 ring-1 ring-orange-500" : "bg-yellow-300/60"}`}
          style={{ left: `${r.x * 100}%`, top: `${r.y * 100}%`, width: `${r.w * 100}%`, height: `${r.h * 100}%` }}
        />
      ))}
      {failed && (
        <span className="absolute inset-0 flex items-center justify-center text-2xs text-[var(--color-danger-ink)]">
          Page {n} could not be drawn.
        </span>
      )}
    </div>
  );
}

/**
 * Above this many characters the file is edited as plain text. Highlighting
 * re-tokenises the whole document on every keystroke, and somewhere past a few
 * hundred KB that turns typing into a slideshow.
 *
 * ponytail: one flat ceiling, no incremental tokeniser. If editing large files
 * here ever becomes a thing people do, the answer is a real editor component,
 * not a cleverer version of this.
 */
const HIGHLIGHT_LIMIT = 200_000;

/** Prism's name for a file extension. An unknown one highlights as nothing. */
const LANGUAGES: Record<string, string> = {
  ts: "typescript", tsx: "tsx", js: "javascript", jsx: "jsx", mjs: "javascript", cjs: "javascript",
  rs: "rust", py: "python", go: "go", java: "java", kt: "kotlin", swift: "swift", rb: "ruby",
  php: "php", c: "c", h: "c", cpp: "cpp", hpp: "cpp", cs: "csharp", lua: "lua", zig: "zig",
  sh: "bash", bash: "bash", zsh: "bash", ps1: "powershell", bat: "batch", sql: "sql",
  css: "css", scss: "scss", less: "less", html: "markup", htm: "markup", xml: "markup",
  svg: "markup", vue: "markup", svelte: "markup", json: "json", yaml: "yaml", yml: "yaml",
  toml: "toml", ini: "ini", md: "markdown", mdx: "markdown", diff: "diff", patch: "diff",
  dockerfile: "docker", graphql: "graphql", proto: "protobuf", conf: "ini", cfg: "ini",
  env: "bash", gitignore: "bash", lock: "toml",
};

function languageOf(path: string): string | null {
  const name = path.slice(Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1);
  if (name.toLowerCase() === "dockerfile") return "docker";
  const ext = name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toLowerCase() : "";
  return LANGUAGES[ext] ?? null;
}

/**
 * A textarea with a line-number gutter kept in step by mirroring its scroll,
 * indent guides behind it, and — since 0.18 — Prism's colours between them.
 *
 * Three layers, one set of metrics: guides at the back, highlighting over
 * them, and a textarea with transparent text on top. They stay in register by
 * sharing every property that can move a glyph (family, size, line height,
 * padding, tab size, no wrapping) and by mirroring the textarea's scroll onto
 * the two below it. The caret, the selection and every keystroke still belong
 * to the textarea, which is what keeps this a text box that happens to have
 * colour rather than an editor that has to reimplement one.
 */
function Editor({
  value,
  onChange,
  onSave,
  path,
  zoom,
  readOnly,
}: {
  value: string;
  onChange: (v: string) => void;
  onSave: () => void;
  path: string;
  zoom: number;
  readOnly?: boolean;
}) {
  const gutterRef = useRef<HTMLDivElement>(null);
  const guideRef = useRef<HTMLDivElement>(null);
  const layerRef = useRef<HTMLDivElement>(null);
  const leave = useRef(false);
  const lines = useMemo(() => value.split("\n").length, [value]);
  const numbers = useMemo(() => Array.from({ length: lines }, (_, i) => i + 1).join("\n"), [lines]);
  const guides = useMemo(() => indentGuides(value), [value]);
  const language = languageOf(path);
  const highlight = language !== null && value.length <= HIGHLIGHT_LIMIT;

  function onKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      onSave();
      return;
    }
    // Tab writes spaces; after Escape it goes on to the next control, so the keyboard isn't held here.
    const leaving = leave.current;
    leave.current = e.key === "Escape";
    if (leaving) return;
    // Ctrl+Tab is the pane's, to go to its next tab.
    if (e.key === "Tab" && !readOnly && !e.shiftKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      // Not a value write: this keeps undo, and fires the input event React listens for.
      document.execCommand("insertText", false, " ".repeat(INDENT));
    }
  }

  // Every property that decides where a glyph lands, in one object, applied to
  // the textarea and to both layers under it. They drift the moment they are
  // written down twice.
  const metrics: React.CSSProperties = {
    fontFamily: "inherit",
    fontSize: "inherit",
    lineHeight: "inherit",
    padding: "8px",
    tabSize: INDENT,
    whiteSpace: "pre",
    wordBreak: "normal",
    overflowWrap: "normal",
    border: 0,
  };

  return (
    <div
      className="flex min-h-0 flex-1 font-mono leading-[1.55]"
      // Zoom is the font size here. It is the honest knob for text, and
      // because every layer inherits it they all scale together and stay
      // aligned — which CSS `zoom` on a textarea does not reliably manage.
      style={{ fontSize: `${0.75 * zoom}rem` }}
    >
      <div
        ref={gutterRef}
        aria-hidden
        className="select-none overflow-hidden border-r border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-2 text-right text-[var(--color-text-muted)]"
      >
        <pre className="m-0 font-[inherit] text-[inherit]">{numbers}</pre>
      </div>
      <div className="relative min-w-0 flex-1">
        <div ref={guideRef} aria-hidden className="pointer-events-none absolute inset-0 overflow-hidden">
          <pre className="m-0 text-[var(--color-border)]" style={metrics}>
            {guides}
          </pre>
        </div>
        {highlight && (
          <div ref={layerRef} aria-hidden className="pointer-events-none absolute inset-0 overflow-hidden">
            <SyntaxHighlighter
              language={language}
              useInlineStyles={false}
              className="mz-hl"
              customStyle={{ ...metrics, margin: 0, background: "transparent", overflow: "visible" }}
              codeTagProps={{ style: { ...metrics, padding: 0, background: "transparent" } }}
            >
              {/* A file ending in a newline loses its last (empty) line to the
                  tokeniser, which shifts nothing but does leave the layer one
                  line shorter than the textarea; a space keeps them equal. */}
              {value.endsWith("\n") ? `${value} ` : value}
            </SyntaxHighlighter>
          </div>
        )}
        <textarea
          aria-label={path.split(/[\\/]/).pop()}
          aria-description={readOnly ? undefined : "Tab writes spaces. To leave, press Escape, then Tab."}
          value={value}
          readOnly={readOnly}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={onKeyDown}
          onScroll={(e) => {
            const { scrollTop, scrollLeft } = e.currentTarget;
            if (gutterRef.current) gutterRef.current.scrollTop = scrollTop;
            for (const layer of [guideRef.current, layerRef.current]) {
              if (!layer) continue;
              layer.scrollTop = scrollTop;
              layer.scrollLeft = scrollLeft;
            }
          }}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          wrap="off"
          style={{
            ...metrics,
            // The text is the highlighting layer's job; the caret and the
            // selection are still this element's, so both are given here.
            color: highlight ? "transparent" : "var(--color-text)",
            caretColor: "var(--color-text)",
          }}
          className="absolute inset-0 h-full w-full resize-none overflow-auto bg-transparent outline-none selection:bg-[var(--color-accent)]/30"
        />
      </div>
    </div>
  );
}

function ModeButton({ active, onClick, title, children }: { active: boolean; onClick: () => void; title: string; children: React.ReactNode }) {
  return (
    <button
      onClick={onClick}
      title={title}
      aria-pressed={active}
      className={`px-1.5 py-0.5 coarse:flex coarse:items-center coarse:justify-center coarse:min-h-11 coarse:min-w-11 ${
        active ? "bg-[var(--color-accent-fill)] text-[var(--color-on-accent)]" : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
      }`}
    >
      {children}
    </button>
  );
}

function Action({
  title,
  onClick,
  disabled,
  accent,
  children,
}: {
  title: string;
  onClick: () => void;
  disabled?: boolean;
  accent?: boolean;
  children: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      disabled={disabled}
      title={title}
      className={`shrink-0 rounded p-0.5 coarse:flex coarse:items-center coarse:justify-center coarse:min-h-11 coarse:min-w-11 hover:bg-[var(--color-panel-hover)] disabled:opacity-40 disabled:hover:bg-transparent ${
        accent ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      }`}
    >
      {children}
    </button>
  );
}

function Notice({ icon, danger, children }: { icon: React.ReactNode; danger?: boolean; children: React.ReactNode }) {
  return (
    <div className={`flex items-start gap-2 p-3 text-2xs ${danger ? "text-[var(--color-danger-ink)]" : "text-[var(--color-text-muted)]"}`}>
      <span className="mt-px shrink-0">{icon}</span>
      <div className="flex min-w-0 flex-col items-start">{children}</div>
    </div>
  );
}

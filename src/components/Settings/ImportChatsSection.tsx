import { liveProjects } from "@/lib/archive";
import { useRef, useState } from "react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { errorText } from "@/lib/errors";

const SOURCES: Record<string, string> = { chatgpt: "ChatGPT", claude_ai: "Claude.ai", claude_code: "Claude Code", codex: "Codex" };

/**
 * Bring chats in from another app (0.24): ChatGPT's and Claude.ai's data export
 * (the zip, or its conversations.json) and Claude Code or Codex session files.
 * Choosing a file counts what is in it first; importing the same file again adds nothing.
 */
export function ImportChatsSection() {
  const zones = useApp((s) => s.zones);
  const projects = useApp((s) => s.projects);
  const refreshChats = useApp((s) => s.refreshChats);
  const [zoneId, setZoneId] = useState("");
  const [projectId, setProjectId] = useState("");
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

  const fileRef = useRef<HTMLInputElement>(null);

  /** The file's bytes as base64, in slices so a big zip does not overflow the call stack. */
  async function toBase64(f: File) {
    const bytes = new Uint8Array(await f.arrayBuffer());
    let bin = "";
    for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(bin);
  }

  // The file is sent up rather than named by path: a phone's file is not on the computer it may be paired with.
  async function run(f: File) {
    setBusy(true);
    setMsg(null);
    try {
      if (f.size > 180 * 1024 * 1024) return setMsg("That file is over 180 MB. Pick the conversations.json from inside the zip instead.");
      const data = await toBase64(f);
      const opts = { zoneId: zoneId || null, projectId: projectId || null };
      const peek = await api.importChatsUpload(f.name, data, { ...opts, dryRun: true });
      if (peek.found === 0) return setMsg("No conversations found in that file.");
      const shut = ({ locked: n, deleted: d = 0 }: api.ChatImportReport) =>
        (n === 0 ? "" : ` ${n === 1 ? "One is locked: unlock it" : `${n} are locked: unlock them`} and import again to add what is new.`)
        + (d === 0 ? "" : ` ${d === 1 ? "One was" : `${d} were`} deleted a moment ago: to have ${d === 1 ? "it" : "them"} back, press Undo, or import again in a minute.`);
      const left = (r: api.ChatImportReport) => r.locked + (r.deleted ?? 0);
      if (left(peek) === peek.found) return setMsg(shut(peek).trim());
      if (peek.imported + peek.updated === 0) return setMsg((peek.found === 1 ? "That conversation was already imported, and has nothing new." : left(peek) > 0 ? "The rest were already imported, and have nothing new." : `All ${peek.found} conversations were already imported, and have nothing new.`) + shut(peek));
      const done = await api.importChatsUpload(f.name, data, opts);
      await refreshChats();
      const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
      const did = [
        done.imported > 0 && `imported ${count(done.imported, `${SOURCES[done.source ?? ""] ?? ""} chat`.trim())}`,
        done.updated > 0 && `added ${count(done.added, "new message")} to ${count(done.updated, "chat")}`,
        done.skipped > left(done) && `skipped ${done.skipped - left(done)} with nothing new`,
      ].filter(Boolean).join(", ");
      setMsg((did && did[0].toUpperCase() + did.slice(1) + "." + shut(done)) || shut(done).trim());
    } catch (e) {
      console.error(e);
      setMsg(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section id="import-chats">
      <h3 className="mb-1 text-sm font-medium">Import chats</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        From ChatGPT or Claude.ai exports (the zip or conversations.json), or a Claude Code or Codex session file. A newer export adds only what is new.
      </p>
      <div className="mb-4 flex flex-wrap items-center gap-x-4 gap-y-2 text-xs">
        <label className="flex items-center gap-2">
          Zone
          <select value={zoneId} onChange={(e) => setZoneId(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1 min-w-24">
            <option value="">None</option>
            {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-2">
          Project
          <select value={projectId} onChange={(e) => setProjectId(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1 min-w-24">
            <option value="">None</option>
            {liveProjects(projects).map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      </div>
      <button
        onClick={() => fileRef.current?.click()}
        disabled={busy}
        className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-11 disabled:opacity-50"
      >
        {busy ? "Importing…" : "Choose a file…"}
      </button>
      <input
        ref={fileRef}
        type="file"
        accept=".zip,.json,.jsonl,application/zip,application/json"
        className="hidden"
        onChange={(e) => {
          const f = e.target.files?.[0];
          e.target.value = "";
          if (f) void run(f);
        }}
      />
      {msg && <p className="mt-2 text-xs text-[var(--color-text-muted)]">{msg}</p>}
    </section>
  );
}

import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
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

  async function pick() {
    setBusy(true);
    setMsg(null);
    try {
      const path = await open({ multiple: false, filters: [{ name: "Chat exports", extensions: ["zip", "json", "jsonl"] }] });
      if (typeof path !== "string") return;
      const opts = { zoneId: zoneId || null, projectId: projectId || null };
      const peek = await api.importChats(path, { ...opts, dryRun: true });
      if (peek.found === 0) return setMsg("No conversations found in that file.");
      if (peek.imported === 0) return setMsg(`All ${peek.found} conversation${peek.found === 1 ? " was" : "s were"} already imported.`);
      const done = await api.importChats(path, opts);
      await refreshChats();
      setMsg(
        `Imported ${done.imported} ${SOURCES[done.source ?? ""] ?? ""} chat${done.imported === 1 ? "" : "s"}` +
          (done.skipped ? `, skipped ${done.skipped} already here.` : "."),
      );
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
        From ChatGPT (Settings → Data controls → Export), Claude.ai (Settings → Privacy → Export data), or a Claude Code or Codex session file.
        Pick the zip as it came, or the conversations.json inside it. Importing a file twice adds nothing.
      </p>
      <div className="mb-3 flex flex-wrap items-center gap-2 text-xs">
        <label className="flex items-center gap-1.5">
          Zone
          <select value={zoneId} onChange={(e) => setZoneId(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1">
            <option value="">None</option>
            {zones.map((z) => <option key={z.id} value={z.id}>{z.name}</option>)}
          </select>
        </label>
        <label className="flex items-center gap-1.5">
          Project
          <select value={projectId} onChange={(e) => setProjectId(e.target.value)} className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1">
            <option value="">None</option>
            {projects.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
          </select>
        </label>
      </div>
      <button
        onClick={pick}
        disabled={busy}
        className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] coarse:min-h-10 disabled:opacity-50"
      >
        {busy ? "Importing…" : "Choose a file…"}
      </button>
      {msg && <p className="mt-2 text-xs text-[var(--color-text-muted)]">{msg}</p>}
    </section>
  );
}

import { useState } from "react";
import { X } from "lucide-react";
import { open as pickDir } from "@tauri-apps/plugin-dialog";
import { useApp } from "@/store/app";
import { phoneStandalone } from "@/lib/remote/phone";
import {
  GUEST_SAFE, addAllowedFolder, allowedFolders, folderProblem, removeAllowedFolder, setZoneGuestTools, zoneGuestTools,
} from "@/lib/zoneGuestSandbox";

type Props = { toolConfig: string; setToolConfig: (c: string) => void };

/** Which tools a guest in a shared chat on this zone may use (docs/LIVE_SHARING.md). No own list follows Settings. */
export function ZoneGuestTools({ toolConfig, setToolConfig }: Props) {
  const appList = useApp((s) => s.appSettings.guestTools);
  const own = zoneGuestTools(toolConfig);
  const shown = own ?? appList;
  const toggle = (id: string, on: boolean) =>
    setToolConfig(setZoneGuestTools(toolConfig, on ? [...shown, id] : shown.filter((x) => x !== id)));
  return (
    <div className="mb-2" data-testid="zone-guest-tools">
      <div className="text-sm">
        Tools for guests in a shared chat
        <span className="block text-[11px] text-[var(--color-text-muted)]">
          {own ? "This zone's own list." : "Follows Settings → Phone & remote → Live sharing."} Never files, commands, the browser or memories, whatever is ticked.
          {own && <> <button type="button" className="underline" data-testid="zone-guest-tools-reset" onClick={() => setToolConfig(setZoneGuestTools(toolConfig, null))}>Follow Settings</button></>}
        </span>
      </div>
      <div className="mt-1 flex flex-wrap gap-x-4 gap-y-1">
        {GUEST_SAFE.map((t) => (
          <label key={t.id} className="flex items-center gap-1.5 text-xs">
            <input type="checkbox" data-testid={`zone-guest-${t.id}`} checked={shown.includes(t.id)} onChange={(e) => toggle(t.id, e.target.checked)} />
            {t.label}
          </label>
        ))}
      </div>
    </div>
  );
}

/** Extra folders a sandboxed run may write in (docs/SANDBOX.md); the zone's `shell_sandbox_allow`. */
export function ZoneSandboxFolders({ toolConfig, setToolConfig }: Props) {
  const [path, setPath] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const folders = allowedFolders(toolConfig);
  const add = (p: string) => {
    const problem = folderProblem(p);
    setErr(problem);
    if (problem) return;
    setToolConfig(addAllowedFolder(toolConfig, p));
    setPath("");
  };
  const browse = async () => {
    try {
      const p = await pickDir({ directory: true, multiple: false });
      if (typeof p === "string") add(p);
    } catch { /* no native dialog here: type the path */ }
  };
  return (
    <div className="mb-2" data-testid="zone-sandbox-folders">
      <div className="text-sm">
        Folders sandboxed commands may write in
        <span className="block text-[11px] text-[var(--color-text-muted)]">Commands can always write in the project, temp and tool caches. Add more folders here; never your home folder or anything wider.</span>
      </div>
      <ul className="mt-1 space-y-1">
        {folders.map((f) => (
          <li key={f} className="flex items-center gap-2 text-xs">
            <code className="min-w-0 flex-1 truncate" title={f}>{f}</code>
            <button type="button" aria-label={`Remove ${f}`} title="Remove" className="p-1 coarse:p-2.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              onClick={() => setToolConfig(removeAllowedFolder(toolConfig, f))}><X size={12} /></button>
          </li>
        ))}
      </ul>
      <div className="mt-1 flex gap-2">
        <input className="input min-w-0 flex-1 text-xs" placeholder="/Volumes/data/out" aria-label="Folder to allow" data-testid="zone-sandbox-path"
          value={path} onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), add(path))} />
        <button type="button" className="rounded border border-[var(--color-border)] px-2 text-xs coarse:px-3 hover:border-[var(--color-accent)]" data-testid="zone-sandbox-add" onClick={() => add(path)}>Add</button>
        {!phoneStandalone() && <button type="button" className="rounded border border-[var(--color-border)] px-2 text-xs coarse:px-3 hover:border-[var(--color-accent)]" onClick={() => void browse()}>Browse</button>}
      </div>
      {err && <div className="mt-1 text-[11px] text-[var(--color-danger,#c44)]">{err}</div>}
    </div>
  );
}

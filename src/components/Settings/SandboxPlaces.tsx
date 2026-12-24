import { useState } from "react";
import { X } from "lucide-react";
import { useApp } from "@/store/app";
import { More } from "@/components/common/ClampText";

/** The one-by-one yes for a place with saved keys (docs/SANDBOX.md); the app setting `sandboxReadAllow`. */
export function SandboxPlaces() {
  const places = useApp((s) => s.appSettings.sandboxReadAllow) ?? [];
  const setAppSettings = useApp((s) => s.setAppSettings);
  const [path, setPath] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const add = async () => {
    const p = path.trim();
    if (!p) return;
    if (!places.includes(p)) await setAppSettings((s) => ({ sandboxReadAllow: [...(s.sandboxReadAllow ?? []), p] }));
    // The backend knows the list; a path it turned down is not in what came back.
    const taken = useApp.getState().appSettings.sandboxReadAllow?.includes(p);
    setErr(taken ? null : "Not added: name one place with saved keys, like ~/.aws or ~/.ssh/id_ed25519. Nothing wider, and no other folder.");
    if (taken) setPath("");
  };
  return (
    <div className="mt-4" data-testid="sandbox-places">
      <div className="mb-0.5 text-sm">Places with keys that agents may open</div>
      <p className="text-xs text-[var(--color-text-muted)]">
        Add one only if the work needs it: every agent can then open it without asking.
      </p>
      <More className="mb-2 mt-1">
        Without it, agents ask before they open ~/.ssh, ~/.aws, other tools’ sign-ins, keychains or browser profiles, and sandboxed or unattended runs can’t open them at all. With it, sandboxed commands can read the place too.
      </More>
      <ul className="mt-1 space-y-1">
        {places.map((p) => (
          <li key={p} className="flex items-center gap-2 text-xs">
            <code className="min-w-0 flex-1 truncate" title={p}>{p}</code>
            <button type="button" aria-label={`Remove ${p}`} title="Remove" className="p-1 coarse:p-2.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
              onClick={() => void setAppSettings((s) => ({ sandboxReadAllow: (s.sandboxReadAllow ?? []).filter((x) => x !== p) }))}><X size={12} /></button>
          </li>
        ))}
      </ul>
      <div className="mt-1 flex gap-2">
        <input className="input min-w-0 flex-1 text-xs" placeholder="~/.ssh/id_ed25519" aria-label="Place to allow" data-testid="sandbox-place-path" spellCheck={false} autoCapitalize="off"
          value={path} onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), void add())} />
        <button type="button" className="rounded border border-[var(--color-border)] px-2 text-xs coarse:px-3 hover:border-[var(--color-accent)]" data-testid="sandbox-place-add" onClick={() => void add()}>Add</button>
      </div>
      {err && <div role="alert" className="mt-1 text-2xs text-[var(--color-danger,#c44)]">{err}</div>}
    </div>
  );
}

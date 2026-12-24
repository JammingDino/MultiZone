import { useEffect, useState } from "react";
import { More } from "@/components/common/ClampText";
import { KeyRound, Pencil, Trash2 } from "lucide-react";
import { EmptyState } from "@/components/common/EmptyState";
import * as api from "@/lib/tauri";
import { errorText } from "@/lib/errors";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { KeychainNote } from "../KeychainNote";

/** What `secrets::check_value` asks of a new or changed value. */
const MIN = 8;
const tooShort = (v: string) => v.length > 0 && v.trim().length < MIN;
const hint = (v: string) =>
  tooShort(v)
    ? `Use ${MIN} or more characters: an agent could guess a shorter one. Older short ones keep working.`
    : /^\d+$/.test(v.trim())
      ? "Only digits are easy to guess. Use a longer one."
      : null;

/** Settings → Secrets (docs/designs/secrets.md). Values are write-only: nothing here reads one back. */
export function SecretsTab() {
  const [names, setNames] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [rename, setRename] = useState("");
  const [newValue, setNewValue] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [ask, dialog] = useConfirmDelete();

  useEffect(() => {
    api.listSecrets().then(setNames).catch((e) => setErr(errorText(e)));
  }, []);

  const run = async (p: Promise<string[]>, after?: () => void) => {
    try {
      setNames(await p);
      setErr(null);
      after?.();
    } catch (e) {
      setErr(errorText(e));
    }
  };
  const add = () => run(api.addSecret(name, value), () => { setName(""); setValue(""); });
  const save = (n: string) =>
    run(api.updateSecret(n, { ...(rename.trim() && rename.trim().toUpperCase() !== n ? { rename } : {}), ...(newValue ? { value: newValue } : {}) }), () => setEditing(null));

  return (
    <div className="flex flex-col gap-6">
      {dialog}
      <KeychainNote />
      <section data-testid="secrets-settings">
        <h3 className="mb-1 text-sm font-medium">Secrets</h3>
        <p className="text-xs text-[var(--color-text-muted)]">Tokens and passwords agents can use without seeing them. A zone uses only the ones you tick for it.</p>
        <More className="mb-3 mt-1">
          The model writes <code>&lt;secret:NAME&gt;</code>; the value is filled in when a command, code run, HTTP request,
          terminal or MCP tool runs, and shows as <code>&lt;secret:NAME&gt;</code> in every result. On a Mac, values are kept in the
          keychain, elsewhere in the app&rsquo;s database. They are never shown again. A tool can still leak a value it changes first (reversed, split, hashed): only tick
          a secret for zones you trust with it.
        </More>
        <ul className="mb-3 space-y-1">
          {names.length === 0 && <li><EmptyState icon={<KeyRound size={16} />} title="No secrets yet" className="rounded-lg border border-dashed border-[var(--color-border)]">Add one below; zones see only the ones you tick.</EmptyState></li>}
          {names.map((n) =>
            editing === n ? (
              <li key={n} className="flex flex-wrap items-center gap-2 text-xs">
                <input className="input w-40 font-mono text-xs" aria-label="New name" value={rename} onChange={(e) => setRename(e.target.value)} />
                <input className="input min-w-0 flex-1 text-xs" type="password" autoComplete="new-password" aria-label="New value" placeholder="New value (leave empty to keep)" value={newValue} onChange={(e) => setNewValue(e.target.value)} />
                <button type="button" className="rounded border border-[var(--color-border)] px-2 py-0.5 hover:border-[var(--color-accent)]" disabled={tooShort(newValue)} onClick={() => void save(n)}>Save</button>
                <button type="button" className="px-2 py-0.5 text-[var(--color-text-muted)]" onClick={() => setEditing(null)}>Cancel</button>
                {hint(newValue) && <div className="w-full text-2xs text-[var(--color-text-muted)]">{hint(newValue)}</div>}
              </li>
            ) : (
              <li key={n} className="flex items-center gap-2 text-xs" data-testid={`secret-${n}`}>
                <code className="min-w-0 flex-1 truncate">{n}</code>
                <span className="text-[var(--color-text-muted)]">••••••</span>
                <button type="button" aria-label={`Edit ${n}`} title="Rename or replace the value" className="p-1 coarse:p-2.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                  onClick={() => { setEditing(n); setRename(n); setNewValue(""); }}><Pencil size={12} /></button>
                <button type="button" aria-label={`Delete ${n}`} title="Delete" className="p-1 coarse:p-2.5 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink,#c44)]"
                  onClick={() => void ask({ name: n, detail: "Zones that use it will be refused. This can't be undone." }).then((yes) => { if (yes) void run(api.deleteSecret(n)); })}><Trash2 size={12} /></button>
              </li>
            ),
          )}
        </ul>
        <div className="flex flex-wrap gap-2">
          <div className="w-44 shrink-0">
            <input className="input font-mono text-xs" placeholder="GITHUB_TOKEN" aria-label="Secret name" data-testid="secret-name" value={name} onChange={(e) => setName(e.target.value)} />
          </div>
          <input className="input min-w-52 flex-1 text-xs" type="password" autoComplete="new-password" placeholder="Value (8 or more characters)" aria-label="Secret value" data-testid="secret-value"
            value={value} onChange={(e) => setValue(e.target.value)} onKeyDown={(e) => e.key === "Enter" && !tooShort(value) && void add()} />
          <button type="button" className="rounded border border-[var(--color-border)] px-2 text-xs coarse:px-3 hover:border-[var(--color-accent)]" data-testid="secret-add" disabled={!name.trim() || !value || tooShort(value)} onClick={() => void add()}>Add</button>
        </div>
        {hint(value) && <div className="mt-1 text-2xs text-[var(--color-text-muted)]" data-testid="secret-hint">{hint(value)}</div>}
        {err && <div className="mt-1 text-2xs text-[var(--color-danger-ink,#c44)]">{err}</div>}
      </section>
    </div>
  );
}

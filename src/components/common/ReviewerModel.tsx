import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { ModelCombobox } from "@/components/common/ModelCombobox";

/**
 * Which provider and model the reviewer runs on (0.24). No provider is the
 * answering zone's own, on its side model (Haiku for Claude Code); a provider
 * with no model uses that provider's default model.
 */
type Pick = { providerId?: string; model?: string };

/** Also the zone's lead (leader and worker, option A), with `who` "Lead" and the zone's provider as the default. */
export function ReviewerModel<T extends Pick>({ value, onChange, who = "Reviewer", none = "The answering zone's" }: { value: T; onChange: (v: T) => void; who?: string; none?: string }) {
  const providers = useApp((s) => s.providers);
  const [models, setModels] = useState<string[]>([]);
  const providerId = value.providerId ?? "";
  useEffect(() => {
    if (!providerId) { setModels([]); return; }
    let on = true;
    api.fetchModels(providerId).then((m) => on && setModels(m), () => on && setModels([]));
    return () => { on = false; };
  }, [providerId]);
  const provider = providers.find((p) => p.id === providerId);
  return (
    <div className="grid gap-2 sm:grid-cols-2">
      <label className="block">
        <span className="mb-1 block text-[11px] font-medium">{who} provider</span>
        <select
          value={providerId}
          onChange={(e) => { const { providerId: _p, model: _m, ...rest } = value; onChange({ ...rest, ...(e.target.value ? { providerId: e.target.value } : {}) } as T); }}
          className="input text-xs"
          data-testid={`${who.toLowerCase()}-provider`}
        >
          <option value="">{none}</option>
          {providers.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </label>
      <label className="block">
        <span className="mb-1 block text-[11px] font-medium">{who} model</span>
        <ModelCombobox
          value={value.model ?? ""}
          onChange={(m) => onChange({ ...value, model: m.trim() || undefined })}
          options={models}
          placeholder={provider ? provider.defaultModel || "a model" : "Its side model"}
          className="input text-xs"
        />
      </label>
    </div>
  );
}

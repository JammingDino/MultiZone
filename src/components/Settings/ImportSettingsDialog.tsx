import { useEffect, useMemo, useState } from "react";
import { AlertTriangle, Check, FileUp, Loader2, Plus, RefreshCw, SkipForward } from "lucide-react";
import { useApp } from "@/store/app";
import { Modal, ModalTitle } from "@/components/common/Modal";
import {
  applySettingsBundle,
  describeCounts,
  planSettingsImport,
  summarizePlan,
  type ImportPlan,
  type ImportResult,
  type PlanRow,
} from "@/lib/settingsBundle";
import { carriesKeys, newDestinations, riskyImportChanges } from "@/lib/settingsBundleFile";
import { LongText } from "@/components/common/LongText";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";

/**
 * Confirmation step for a settings import, wherever it was raised from —
 * Settings → Data, the first-run screen, or a settings file dropped onto the
 * window. It reads `pendingImport` from the store, so there is exactly one place
 * that decides what an import does and one dialog that describes it.
 *
 * The point of the preview is to make the *skips* visible. "Import settings"
 * sounds destructive, and the honest answer for most rows is that nothing will
 * happen to them: anything sharing a name with something you already have is
 * left alone. That's much easier to accept when it's counted up front rather
 * than discovered afterwards.
 */
export function ImportSettingsDialog() {
  const pending = useApp((s) => s.pendingImport);
  const clearImport = useApp((s) => s.clearImport);
  const refreshProviders = useApp((s) => s.refreshProviders);
  const refreshZones = useApp((s) => s.refreshZones);
  const refreshSkills = useApp((s) => s.refreshSkills);
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const refreshMemories = useApp((s) => s.refreshMemories);
  const appSettings = useApp((s) => s.appSettings);

  const [plan, setPlan] = useState<ImportPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<ImportResult | null>(null);

  // Reconcile against what's actually here right now — the snapshot has to be
  // read at dialog time, not at pick time, or a provider added in between would
  // be invisible to the plan.
  useEffect(() => {
    if (!pending) {
      setPlan(null);
      setResult(null);
      setPlanError(null);
      return;
    }
    let cancelled = false;
    setPlan(null);
    setPlanError(null);
    planSettingsImport(pending.bundle)
      .then((p) => {
        if (!cancelled) setPlan(p);
      })
      .catch((e) => {
        if (!cancelled) setPlanError(errorText(e));
      });
    return () => { cancelled = true; };
  }, [pending]);

  const summary = useMemo(() => (plan ? summarizePlan(plan) : null), [plan]);
  const zones = useApp((s) => s.zones);
  const providers = useApp((s) => s.providers);
  const risky = useMemo(() => {
    if (!plan) return { approvals: [] };
    const written = plan.zones.filter((r) => r.disposition !== "skip");
    // What the import would write: the plan has already dropped machine-local keys and an old file's defaults.
    const incoming = plan.includePreferences ? plan.appSettings : {};
    const { approvals } = riskyImportChanges(incoming, appSettings, written.map((r) => ({ ...r.item, here: zones.find((z) => z.id === r.targetId) })));
    return { approvals: [...newDestinations(plan, incoming, appSettings, { providers, zones }), ...approvals] };
  }, [plan, appSettings, zones, providers]);

  if (!pending) return null;

  async function confirm() {
    if (!plan || !pending) return;
    setBusy(true);
    try {
      const r = await applySettingsBundle(pending.bundle);
      await Promise.allSettled([ // it is imported by now, whether or not a list can be read again
        refreshProviders(),
        refreshZones(),
        refreshSkills(),
        refreshMcpServers(),
        refreshMemories(),
      ]);
      setResult(r);
      if (r.failures.length) console.warn("settings import failures", r.failures);
    } catch (e) {
      console.error(e);
      setPlanError(`Couldn't import it. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  const close = () => { setResult(null); clearImport(); };

  return (
    <Modal
      onClose={busy ? () => {} : close}
      header={<ModalTitle>{result ? "Import complete" : "Import settings"}</ModalTitle>}
      size="dialog"
      className="w-[35rem]"
    >
      <div className="overflow-y-auto px-5 py-4">
        {result ? (
          <ImportOutcome result={result} />
        ) : planError ? (
          <div className="rounded border border-[var(--color-danger)]/40 bg-[var(--color-danger)]/10 p-3 text-xs text-[var(--color-danger-ink)]">
            {planError}
          </div>
        ) : !plan || !summary ? (
          <div className="flex items-center gap-2 py-6 text-sm text-[var(--color-text-muted)]">
            <Loader2 size={14} className="animate-spin" />
            Checking what's already here…
          </div>
        ) : (
          <>
            <div className="mb-3 flex items-center gap-2 text-sm">
              <FileUp size={14} className="text-[var(--color-text-muted)]" />
              <span className="truncate font-medium">{pending.source}</span>
            </div>

            <div className="flex flex-col gap-2">
              <PlanLine
                icon={<Plus size={13} />}
                tone="add"
                label="To add"
                text={describeCounts(summary.created)}
              />
              <PlanLine
                icon={<RefreshCw size={13} />}
                tone="update"
                label="To update"
                text={describeCounts(summary.updated)}
                hint="You already have these; the file's version replaces yours."
              />
              <PlanLine
                icon={<SkipForward size={13} />}
                tone="skip"
                label="Left as they are"
                text={describeCounts(summary.skipped)}
                hint="You already have them."
              />
            </div>

            <ConflictList plan={plan} />

            {plan.unresolvedProviderZones.length > 0 && (
              <div className="mt-3 flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs">
                <AlertTriangle size={14} className="mt-px shrink-0 text-amber-500" />
                <div>
                  <div className="font-medium">
                    {plan.unresolvedProviderZones.length} zone
                    {plan.unresolvedProviderZones.length === 1 ? " arrives" : "s arrive"} without a provider
                  </div>
                  <div className="mt-0.5 text-[var(--color-text-muted)]">
                    {plan.unresolvedProviderZones.slice(0, 4).join(", ")}
                    {plan.unresolvedProviderZones.length > 4 &&
                      ` and ${plan.unresolvedProviderZones.length - 4} more`}
                    . The file doesn't include their provider, and none here has its name.
                    Pick one in the zone's settings after importing.
                  </div>
                </div>
              </div>
            )}

            {risky.approvals.length > 0 && (
              <RiskBox
                title="This file opens more than you have now"
                lines={risky.approvals}
                after="Change these later in Settings, or in the zone."
              />
            )}

            {plan.words?.length > 0 && (
              <div className="mt-3 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
                <div className="mb-1 text-2xs font-medium text-[var(--color-text-muted)]">What it brings, in its own words</div>
                {plan.words.map((w, i) => {
                  const title = w.kind === "Memories" ? `Memories (${w.name})` : `${w.kind}: ${w.name}`;
                  return (
                    <div key={i} className="py-0.5 text-xs">
                      <LongText name={title} texts={w.texts} line={title} about command={w.kind === "MCP server"} />
                    </div>
                  );
                })}
              </div>
            )}

            <p className="mt-3 text-xs text-[var(--color-text-muted)]">
              {plan.includePreferences && plan.includeTheme
                ? "Preferences and theme are applied too. "
                : plan.includePreferences
                ? "Preferences are applied too. "
                : plan.includeTheme
                ? "The theme is applied too. "
                : ""}
              Your chats, projects and folders stay as they are.
              {plan.unset?.length > 0 && ` Left unset, as the file names one that won't be here: ${plan.unset.join(", ")}.`}
              {plan.keptLocal.length > 0 && ` Kept from your computer: ${keptWords(plan.keptLocal)}.`}
              {!carriesKeys(pending.bundle) &&
                " No API keys in this export; add them after."}
            </p>
          </>
        )}
      </div>

      <div className="flex shrink-0 justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
        {result ? (
          <button
            autoFocus // the Import button that had the keyboard is gone
            onClick={close}
            className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
          >
            Done
          </button>
        ) : (
          <>
            <button
              onClick={close}
              disabled={busy}
              className="rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
            >
              Cancel
            </button>
            <button
              onClick={confirm}
              disabled={busy || !plan}
              className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
            >
              {busy ? <Loader2 size={13} className="animate-spin" /> : <Check size={13} />}
              Import
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

function RiskBox({ title, lines, after }: { title: string; lines: string[]; after: string }) {
  return (
    <div className="mt-3 flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs">
      <AlertTriangle size={14} className="mt-px shrink-0 text-amber-500" />
      <div>
        <div className="font-medium">{title}</div>
        <ul className="mt-0.5 list-inside list-disc text-[var(--color-text-muted)]">
          {lines.map((l, i) => <li key={i}>{l}</li>)}
        </ul>
        <div className="mt-0.5 text-[var(--color-text-muted)]">{after}</div>
      </div>
    </div>
  );
}

const TONES = {
  add: "text-emerald-500",
  update: "text-[var(--color-accent)]",
  skip: "text-[var(--color-text-muted)]",
} as const;

function PlanLine({
  icon, tone, label, text, hint,
}: {
  icon: React.ReactNode;
  tone: keyof typeof TONES;
  label: string;
  text: string;
  hint?: string;
}) {
  const empty = text === "nothing";
  return (
    <div className={`flex items-start gap-2 text-xs ${empty ? "opacity-40" : ""}`}>
      <span className={`mt-px shrink-0 ${TONES[tone]}`}>{icon}</span>
      <div>
        <span className="font-medium">{label}: </span>
        <span>{text}</span>
        {hint && !empty && (
          <span className="text-[var(--color-text-muted)]">. {hint}</span>
        )}
      </div>
    </div>
  );
}

/** Name every skipped row, so "left as they are" isn't a number the user has to trust. */
function ConflictList({ plan }: { plan: ImportPlan }) {
  const rows: { kind: string; name: string }[] = [];
  const collect = (kind: string, list: PlanRow<{ name: string }>[]) => {
    for (const r of list) if (r.disposition === "skip") rows.push({ kind, name: r.item.name });
  };
  collect("Provider", plan.providers);
  collect("Zone", plan.zones);
  collect("Skill", plan.skills);
  collect("MCP server", plan.mcpServers);
  if (!rows.length) return null; // memories have no name to list: the count above says it all

  return (
    <div className="mt-3 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5">
      <div className="mb-1.5 text-2xs font-medium text-[var(--color-text-muted)]">
        Left as they are
      </div>
      <div className="flex flex-col gap-1">
        {rows.slice(0, 8).map((r, i) => (
          <div key={i} className="flex gap-1.5 text-xs">
            <span className="w-[4.75rem] shrink-0 text-[var(--color-text-muted)]">{r.kind}</span>
            <span className="truncate">{r.name}</span>
          </div>
        ))}
        {rows.length > 8 && (
          <div className="text-xs text-[var(--color-text-muted)]">
            and {rows.length - 8} more
          </div>
        )}
      </div>
    </div>
  );
}

function ImportOutcome({ result }: { result: ImportResult }) {
  const wrote = describeCounts(result);
  return (
    <div className="flex flex-col gap-2 text-sm">
      <div className="flex items-center gap-2">
        <Check size={15} className="text-emerald-500" />
        <span>{wrote === "nothing" ? "Nothing new to add." : `Imported ${wrote}.`}</span>
      </div>
      {result.skipped > 0 && (
        <div className="text-xs text-[var(--color-text-muted)]">
          {result.skipped} item{result.skipped === 1 ? "" : "s"} left as {result.skipped === 1 ? "it was" : "they were"} because you already had
          something with the same name.
        </div>
      )}
      {result.unresolvedProviders.length > 0 && (
        <div className="flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs">
          <AlertTriangle size={14} className="mt-px shrink-0 text-amber-500" />
          <span>
            No provider found for: {result.unresolvedProviders.join(", ")}. Pick one in
            the zone editor or in Settings before using them.
          </span>
        </div>
      )}
      {result.failures.length > 0 && (
        <div className="flex gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2.5 text-xs">
          <AlertTriangle size={14} className="mt-px shrink-0 text-amber-500" />
          <div className="min-w-0">
            <div className="font-medium">{result.failures.length === 1 ? "One thing needs" : `${result.failures.length} things need`} a look</div>
            <ul className="mt-1 flex flex-col gap-1">
              {result.failures.map((f, i) => <li key={i} className="break-words first-letter:uppercase">{f}</li>)}
            </ul>
          </div>
        </div>
      )}
    </div>
  );
}

/** The machine-local keys a file carried, as a person would name them. */
function keptWords(keys: string[]): string {
  const word = (k: string) =>
    k.startsWith("api") ? "its API settings"
    : k === "openIn" || k === "restoreWindow" ? "how the app opens"
    : k === "defaultDirectory" || k === "markdownMirrorDir" || k === "skillPackDirs" ? "its folders"
    : k === "sandboxReadAllow" ? "the places agents may open keys from"
    : k === "browserPath" ? "the agent's browser"
    : k === "searxngUrl" ? "its SearXNG address"
    : k;
  return [...new Set(keys.map(word))].join(", ");
}

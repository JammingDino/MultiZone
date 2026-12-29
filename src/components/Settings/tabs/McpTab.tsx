import { useNewDraft } from "@/lib/kept";
import { keepInStep, keepKeys } from "@/lib/rebase";
import { useMaker, type Makes } from "@/lib/useMaker";
import { useEffect, useRef, useState } from "react";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { Toggle } from "@/components/common/Toggle";
import { X, Plus, Trash2, RefreshCw, Loader2, Wifi, WifiOff, Library, ChevronRight, Stethoscope, ExternalLink, Download } from "lucide-react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { useAutosave } from "@/lib/useAutosave";
import type { ConnectorCatalog, ConnectorEntry, ConnectorField, McpDiagnosis, McpServerView, McpTool } from "@/lib/types";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { ClampText } from "@/components/common/ClampText";
import { ErrorNote } from "@/components/common/ErrorNote";
import { EmptyState } from "@/components/common/EmptyState";
import { reportError } from "@/lib/reportError";
import { OptionCards, SettingSelect } from "../controls";
import { mcpToolRule, toolChange, withMcpToolRule, type McpToolRule } from "@/lib/mcpToolRule";
import { WhatChanged } from "@/components/Chat/ToolChanged";
import { phoneStandalone } from "@/lib/remote/phone";
import type { McpDraft } from "@/lib/connect";
import { openConnections } from "@/lib/connections";
import { zonesWith } from "@/lib/zoneTools";
import { ClaudeImportPanel } from "@/components/Settings/ClaudeImportPanel";

/** A phone on its own: it runs hosted servers only, and connects one when something uses it. */
const ALONE = phoneStandalone();

const whereItRuns = (transport: string) => (transport === "stdio" ? "Program" : "Web");

const DANGER_META: Record<number, { label: string; cls: string }> = {
  0: { label: "Safe",      cls: "border-green-600/40  bg-green-600/10  text-green-500" },
  1: { label: "Moderate",  cls: "border-yellow-600/40 bg-yellow-600/10 text-yellow-500" },
  2: { label: "Dangerous", cls: "border-red-600/40    bg-red-600/10    text-red-500" },
};

/** Every action of a server's card: one kind of button. */
const ACT = "flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 text-2xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

function StatusPill({ status }: { status: McpServerView["status"] }) {
  const meta = {
    connected:   { icon: <Wifi size={11} />,    cls: "border-green-600/40 bg-green-600/10 text-green-500", label: "Connected" },
    error:       { icon: <WifiOff size={11} />,  cls: "border-red-600/40   bg-red-600/10   text-red-500",   label: "Error" },
    disconnected:{ icon: <WifiOff size={11} />,  cls: "border-[var(--color-border)] text-[var(--color-text-muted)]", label: ALONE ? "Connects when used" : "Disconnected" },
    connecting:  { icon: <Loader2 size={11} className="animate-spin" />, cls: "border-[var(--color-border)] text-[var(--color-text-muted)]", label: "Connecting…" },
  }[status.state];
  return (
    <span
      title={status.error || undefined}
      className={`flex items-center gap-1 rounded border px-1.5 py-0.5 text-2xs font-medium ${meta.cls}`}
    >
      {meta.icon} {meta.label}
    </span>
  );
}

export function McpTab() {
  const [ask, askDialog] = useConfirmDelete();
  const mcpServers = useApp((s) => s.mcpServers);
  const zones = useApp((s) => s.zones);
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const [editing, setEditing] = useState<McpServerView | "new" | null>(null);
  const [browsing, setBrowsing] = useState(false);
  const [importing, setImporting] = useState(false);
  const [busyIds, setBusyIds] = useState<ReadonlySet<string>>(new Set()); // several can be connecting at once
  const working = (id: string, on: boolean) =>
    setBusyIds((ids) => { const next = new Set(ids); if (on) next.add(id); else next.delete(id); return next; });
  const [errorById, setErrorById] = useState<Record<string, string>>({});
  const [diagById, setDiagById] = useState<Record<string, McpDiagnosis>>({});

  useEffect(() => { refreshMcpServers().catch(reportError("Couldn't load MCP servers")); }, [refreshMcpServers]);

  // The launch autostart connects servers in parallel and reports each one as it
  // settles. Opening this tab while that is still in flight would otherwise show
  // stale "Disconnected" pills that never update.
  useEffect(() => {
    const un = api.onMcpStatusChanged(() => { refreshMcpServers().catch(reportError("Couldn't load MCP servers")); });
    return () => { un.then((f) => f()).catch(() => {}); };
  }, [refreshMcpServers]);

  /** What "Find the problem" said is about the server as it was then. */
  const forgetDiagnosis = (id: string) => setDiagById(({ [id]: _old, ...rest }) => rest);

  async function connect(s: McpServerView) {
    working(s.id, true);
    forgetDiagnosis(s.id);
    setErrorById((e) => ({ ...e, [s.id]: "" }));
    try {
      // One that is off is switched on, or it would say Connected while no chat gets its tools.
      if (!s.enabled) await api.upsertMcpServer({ ...s, enabled: true }, s.updatedAt);
      await api.connectMcpServer(s.id);
    } catch (e) {
      setErrorById((prev) => ({ ...prev, [s.id]: String(e) }));
    } finally {
      working(s.id, false);
      await refreshMcpServers();
    }
  }

  async function approve(s: McpServerView) {
    setErrorById((e) => ({ ...e, [s.id]: "" }));
    try {
      await api.approveMcpServer(s.id, s.trust.fingerprint);
    } catch (e) {
      setErrorById((prev) => ({ ...prev, [s.id]: String(e) }));
    }
    await refreshMcpServers();
  }

  async function keepTools(s: McpServerView) {
    setErrorById((e) => ({ ...e, [s.id]: "" }));
    await api.keepMcpTools(s.id, s.toolsFingerprint).catch((e) => setErrorById((prev) => ({ ...prev, [s.id]: String(e) })));
    await refreshMcpServers();
  }

  async function revoke(s: McpServerView) {
    setErrorById((e) => ({ ...e, [s.id]: "" }));
    await api.revokeMcpServer(s.id).catch((e) => setErrorById((prev) => ({ ...prev, [s.id]: String(e) })));
    await refreshMcpServers();
  }

  async function disconnect(s: McpServerView) {
    forgetDiagnosis(s.id);
    await api.disconnectMcpServer(s.id).catch(reportError("Couldn't disconnect it"));
    await refreshMcpServers();
  }

  // The diagnosis attempts the handshake itself, so it doubles as a connect —
  // refresh afterwards or the panel would show a stale "disconnected" beside a
  // report that says it connected.
  async function diagnose(s: McpServerView) {
    working(s.id, true);
    setErrorById((e) => ({ ...e, [s.id]: "" }));
    try {
      const report = await api.diagnoseMcpServer(s.id);
      setDiagById((d) => ({ ...d, [s.id]: report }));
    } catch (e) {
      setErrorById((prev) => ({ ...prev, [s.id]: String(e) }));
    } finally {
      working(s.id, false);
      await refreshMcpServers();
    }
  }

  async function remove(s: McpServerView) {
    if (!(await ask({ name: s.name, action: "Remove", detail: "Its tools are taken out of every zone." }))) return;
    await api.deleteMcpServer(s.id).catch(reportError(`Couldn't remove ${s.name}`));
    await refreshMcpServers();
  }

  async function setDanger(toolId: string, level: number) {
    await api.setMcpToolDanger(toolId, level).catch(reportError("Couldn't change how risky it is"));
    await refreshMcpServers();
  }

  // As stored now, not as it was when Edit was pressed. Removed elsewhere: back to the list, rather than saving it back.
  const current = editing && editing !== "new" ? mcpServers.find((s) => s.id === editing.id) : null;
  if (editing === "new" || current) {
    return (
      <McpServerEditor
        server={current ?? null}
        onDone={async () => { setEditing(null); await refreshMcpServers(); }}
        onCancel={() => setEditing(null)}
      />
    );
  }

  if (importing) {
    return <ClaudeImportPanel onDone={() => setImporting(false)} onCancel={() => setImporting(false)} />;
  }

  if (browsing) {
    return (
      <ConnectorCatalogPanel
        onDone={async () => { setBrowsing(false); await refreshMcpServers(); }}
        onCancel={() => setBrowsing(false)}
      />
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {askDialog}
      <section data-search="from claude code|local commands or remote endpoints">
        <h3 className="mb-1 text-sm font-medium">MCP servers</h3>
        <p className="text-xs text-[var(--color-text-muted)]">
          {ALONE
            ? "Hosted servers (web addresses) run on this phone. Ones that start a program need a computer."
            : "Tools from other programs and services. Tick them for each zone that may use them."}
        </p>
      </section>

      {!ALONE && <CommandReview />}
      <ApproveAllWaiting servers={mcpServers} />

      <div className="flex flex-wrap items-center gap-2">
        <button
          onClick={() => setBrowsing(true)}
          className="flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3.5 py-2 coarse:min-h-11 text-[0.8125rem] font-medium transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Library size={12} /> Browse the catalogue
        </button>
        <button
          onClick={() => setEditing("new")}
          className="flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3.5 py-2 coarse:min-h-11 text-[0.8125rem] font-medium transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Plus size={12} /> Add manually
        </button>
        {!ALONE && <button
          onClick={() => setImporting(true)}
          className="flex items-center gap-1.5 rounded-lg border border-[var(--color-border)] px-3.5 py-2 coarse:min-h-11 text-[0.8125rem] font-medium transition hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
        >
          <Download size={12} /> From Claude Code
        </button>}
      </div>

      {mcpServers.length === 0 ? (
        <EmptyState icon={<Library size={16} />} title="No MCP servers yet" className="rounded-lg border border-dashed border-[var(--color-border)]">
          Browse the catalogue, add one by hand, or bring yours from Claude Code.
        </EmptyState>
      ) : (
        <div className="flex flex-col gap-4 coarse:gap-5">
          {mcpServers.map((s) => (
            <div key={s.id} className="mz-fold rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-5 narrow:p-3">
              {/* Five actions and four badges fit a 980px panel and not a phone
                  (0.17.3). Unwrapped, the name column collapsed to nothing and
                  the buttons still ran off the right edge — the screenshot that
                  prompted this had a card showing half a Disconnect button and
                  no server name at all. */}
              <div className="mz-fold-line">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <span className="truncate text-sm font-medium">{s.name}</span>
                    <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">
                      {whereItRuns(s.transport)}
                    </span>
                    {s.trust.state === "needsComputer"
                      ? <span className="rounded border border-amber-500/40 bg-amber-500/10 px-1.5 py-0.5 text-2xs font-medium text-amber-500">Needs a computer</span>
                      : s.enabled || s.status.state !== "disconnected" ? <StatusPill status={s.status} />
                      : <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">Off</span>}
                  </div>
                  <div className="mt-0.5 truncate font-mono text-2xs text-[var(--color-text-muted)]">
                    {s.transport === "stdio" ? s.command : s.url}
                  </div>
                  {/* Spelled out, not only the pill's tooltip: a touch screen has no hover. */}
                  {s.status.error && (
                    <ClampText text={s.status.error} className="mt-1 text-2xs text-[var(--color-danger-ink)] [overflow-wrap:anywhere] [&>:first-child]:first-letter:uppercase" />
                  )}
                </div>
                <div className="mz-fold-acts">
                  {s.trust.state !== "needsComputer" && <>
                  <button
                    onClick={() => connect(s)}
                    disabled={busyIds.has(s.id)}
                    className={ACT}
                  >
                    {busyIds.has(s.id) ? <Loader2 size={11} className="animate-spin" /> : <RefreshCw size={11} />}
                    {!s.enabled ? "Switch on" : s.status.state === "connected" ? "Refresh" : "Connect"}
                  </button>
                  <button
                    onClick={() => diagnose(s)}
                    disabled={busyIds.has(s.id)}
                    title="Check it step by step and say what is wrong"
                    className={ACT}
                  >
                    <Stethoscope size={11} /> Find the problem
                  </button>
                  {s.status.state === "connected" && (
                    <button onClick={() => disconnect(s)} className={ACT}>Disconnect</button>
                  )}
                  <button onClick={() => { forgetDiagnosis(s.id); setEditing(s); }} className={ACT}>Edit</button>
                  </>}
                  <button onClick={() => remove(s)} aria-label={`Delete ${s.name}`} className={`${ACT} self-stretch hover:border-[var(--color-danger)] hover:text-[var(--color-danger-ink)] coarse:min-w-11 coarse:justify-center`} title="Delete">
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>

              {s.trust.state === "needsComputer" && (
                <div className="mt-2 text-2xs text-[var(--color-text-muted)]">
                  It starts a program, so it can't run on a phone. Use it from your computer.
                </div>
              )}

              {s.trust.state === "pending" && <ApproveCommand server={s} onApprove={() => void approve(s)} />}
              {s.trust.state === "trusted" && <ApprovedBy server={s} onRevoke={() => void revoke(s)} />}
              {s.trust.state !== "needsComputer" && <ToolsRule server={s} />}
              <ChangedTools server={s} onKeep={() => void keepTools(s)} />

              {errorById[s.id] && (
                <ErrorNote error={errorById[s.id]} className="mt-2 rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />
              )}

              {diagById[s.id] && (
                <DiagnosisPanel
                  diagnosis={diagById[s.id]}
                  said={s.status.state === "error" ? s.status.error : null}
                  onDismiss={() => forgetDiagnosis(s.id)}
                />
              )}

              {s.enabled && s.status.state === "connected" && s.tools.length > 0 && !zonesWith(zones, s.id).length && (
                <p className="mt-2 text-xs text-[var(--color-text-muted)]">
                  No zone has these tools yet, so no chat can use them.{" "}
                  <button type="button" onClick={() => openConnections(`server:${s.id}`)} className="text-[var(--color-accent)] hover:underline coarse:min-h-10">Choose zones</button>
                </p>
              )}
              {s.tools.length > 0 && (
                <McpToolList tools={s.tools} onSetDanger={setDanger} />
              )}
              {s.tools.length === 0 && s.status.state === "connected" && (
                <div className="mt-2 text-2xs text-[var(--color-text-muted)]">This server offers no tools.</div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Why a command waits: Claude's reason, or the user's own take-back (`trust::TAKEN_BACK`). */
const whyWaiting = (reason: string) => (reason.startsWith("you took back") ? "You took back its approval." : `Claude asks you: ${reason}`);

/** "New and changed commands": ask me (the default), or Claude checks them first (R24). */
function CommandReview() {
  const mode = useApp((s) => s.appSettings.mcpCommandReview ?? "ask");
  const setAppSettings = useApp((s) => s.setAppSettings);
  const servers = useApp((s) => s.mcpServers);
  const noModel = useApp((s) => s.zones.length === 0);
  const refresh = useApp((s) => s.refreshMcpServers);
  async function choose(v: "ask" | "claude") {
    await setAppSettings({ mcpCommandReview: v });
    if (v !== "claude") return;
    // The ones already waiting are checked now, not at the next launch.
    const waiting = servers.filter((s) => s.enabled && s.trust.state === "pending" && !s.trust.reason);
    await Promise.all(waiting.map((s) => api.connectMcpServer(s.id).catch(() => {})));
    await refresh().catch(() => {});
  }
  return (
    <section data-testid="mcp-command-review">
      <h3 className="mb-1.5 text-sm font-medium">New and changed commands</h3>
      <OptionCards
        value={mode}
        onChange={(v) => void choose(v)}
        options={[
          ["ask", "Ask me", "Each one waits for your approval."],
          ["claude", "Claude checks them, and asks me only about odd ones", "Ordinary published packages start without asking. A shell, a file by its path, a web address or a package from git always asks."],
        ]}
      />
      {mode === "claude" && noModel && (
        <p className="mt-1 text-2xs text-amber-500">No model is set up for Claude to check with, so each one asks you.</p>
      )}
    </section>
  );
}

/** Two or more commands waiting: approve them in one go, each pinned to what is listed here. */
export function ApproveAllWaiting({ servers, className = "" }: { servers: McpServerView[]; className?: string }) {
  const refresh = useApp((s) => s.refreshMcpServers);
  const [oneByOne, setOneByOne] = useState(false);
  const [busy, setBusy] = useState(false);
  const [skipped, setSkipped] = useState<string[]>([]);
  const waiting = servers.filter((s) => s.trust.state === "pending" && s.trust.fingerprint);
  if (waiting.length < 2 || oneByOne) return null;
  async function approveAll() {
    setBusy(true);
    try {
      const r = await api.approveMcpServers(Object.fromEntries(waiting.map((s) => [s.id, s.trust.fingerprint as string])));
      setSkipped(r.skipped.map((k) => `${servers.find((s) => s.id === k.id)?.name ?? k.id}: ${k.why}`));
    } catch (e) {
      setSkipped([String(e)]);
    } finally {
      setBusy(false);
      await refresh().catch(() => {});
    }
  }
  return (
    <div data-testid="mcp-approve-all" className={`${className} rounded-lg border border-amber-500/40 bg-amber-500/10 p-4 text-xs`}>
      <div className="text-[0.8125rem] font-semibold">{waiting.length} servers are waiting for your approval. They won't run until you approve.</div>
      <ul className="mt-2.5 flex flex-col gap-2">
        {waiting.map((s) => (
          <li key={s.id} className="min-w-0 text-[var(--color-text-muted)]">
            <span className="break-words font-medium text-[var(--color-text)]">{s.name}</span>
            <span className="mt-0.5 block break-words rounded-md bg-black/15 px-2 py-1 font-mono text-[var(--color-text)]/85">{[s.trust.program, ...s.trust.args].join(" ")}{s.trust.envKeys.length > 0 && <> (uses {s.trust.envKeys.join(", ")})</>}</span>
            {s.trust.reason && <div className="text-2xs">{whyWaiting(s.trust.reason)}</div>}
          </li>
        ))}
      </ul>
      <div className="mt-4 flex flex-wrap gap-2.5">
        <button onClick={() => void approveAll()} disabled={busy} className={`rounded-lg px-4 py-2 text-[0.8125rem] font-semibold coarse:min-h-11 ${PRIMARY_ACTION}`}>
          {busy ? <Loader2 size={12} className="animate-spin" /> : `Approve all ${waiting.length}`}
        </button>
        <button onClick={() => setOneByOne(true)} className="rounded-lg border border-[var(--color-border)] px-4 py-2 text-[0.8125rem] font-medium coarse:min-h-11 hover:border-[var(--color-accent)]">
          Choose one by one
        </button>
      </div>
      {skipped.length > 0 && <div className="mt-1.5 text-2xs text-[var(--color-danger-ink)]">Not approved: {skipped.join("; ")}</div>}
    </div>
  );
}

/** Who approved this command, Claude's reason when it was Claude, and the way to take it back. */
function ApprovedBy({ server: s, onRevoke }: { server: McpServerView; onRevoke: () => void }) {
  return (
    <div className="mt-1.5 flex flex-wrap items-baseline gap-x-2 text-2xs text-[var(--color-text-muted)]">
      <span>{s.trust.reviewedBy === "claude" ? `Approved by Claude${s.trust.reason ? `: ${s.trust.reason}` : ""}` : "Approved by you"}</span>
      <button onClick={onRevoke} className="mz-hit underline underline-offset-2 hover:text-[var(--color-danger-ink)]">Take back</button>
    </div>
  );
}

/** "Tools: as in Approvals / always allow / always deny" for this server, kept with the other approval rules. The first is
 *  no rule at all: whether they ask is up to Settings > Approvals, whose usual level asks for nothing (T337). */
function ToolsRule({ server: s }: { server: McpServerView }) {
  const approvals = useApp((st) => st.appSettings.approvals);
  const setAppSettings = useApp((st) => st.setAppSettings);
  const { rule, changed } = mcpToolRule(approvals, s);
  return (
    <div className="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-2xs" data-testid="mcp-tools-rule">
      <span className="text-[var(--color-text-muted)]">Tools:</span>
      {/* Small, as the card's other lines are: the page's own setting switches are text-sm. */}
      <span className="contents [&_[role=radio]]:px-2 [&_[role=radio]]:py-0.5 [&_[role=radio]]:text-2xs [&_[role=radiogroup]]:text-2xs">
      <OptionCards<McpToolRule>
        value={rule}
        onChange={(v) => void setAppSettings((now) => ({ approvals: withMcpToolRule(now.approvals, s, v) }))}
        options={[["ask", "As in Approvals"], ["allow", "Always allow"], ["deny", "Always deny"]]}
      />
      </span>
      {changed && <span className="text-amber-500">Changed since you allowed its tools, so they follow Approvals again.</span>}
    </div>
  );
}

/** Tools whose description or input the server changed since you agreed to them: what each said and says, and the button that agrees. */
function ChangedTools({ server: s, onKeep }: { server: McpServerView; onKeep: () => void }) {
  const names = Object.keys(s.changedTools ?? {});
  if (!names.length) return null;
  return (
    <div data-testid="mcp-changed-tools" className="mt-3 rounded-lg border border-amber-500/40 bg-amber-500/10 p-3 text-xs">
      <div className="font-semibold">{names.length === 1 ? "A tool now says" : `${names.length} tools now say`} something different, so {names.length === 1 ? "it asks" : "they ask"} before running.</div>
      <div className="mt-2 flex max-h-60 flex-col gap-2 overflow-y-auto">
        {names.map((n) => {
          const now = s.tools.find((t) => t.name === n);
          return now && (
            <div key={n} className="break-words">
              <span className="font-mono text-2xs">{n}</span>
              <WhatChanged change={toolChange(s.changedTools![n], now)} />
            </div>
          );
        })}
      </div>
      <button onClick={onKeep} className="mt-2.5 rounded-lg border border-[var(--color-border)] px-3 py-1.5 coarse:min-h-11 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">That's fine, stop asking for this</button>
    </div>
  );
}

/** A command waiting for the user's yes: what it runs, in full, and the one button that lets it. */
export function ApproveCommand({ server: s, onApprove }: { server: McpServerView; onApprove: () => void }) {
  return (
    <div className="mt-4 rounded-lg border border-amber-500/40 bg-amber-500/10 p-4 text-xs">
      <div className="text-[0.8125rem] font-semibold">Waiting for your approval. It won't run until you approve.</div>
      {s.trust.reason && <div className="mt-1">{whyWaiting(s.trust.reason)}</div>}
      <div className="mt-2.5 text-[var(--color-text-muted)]">
        Runs
        <span className="mt-1 block break-words rounded-md bg-black/15 px-2.5 py-1.5 font-mono text-[var(--color-text)]/90">
          {[s.trust.program, ...s.trust.args].join(" ")}
          {s.trust.envKeys.length > 0 && <> with these environment variables: {s.trust.envKeys.join(", ")}</>}
        </span>
      </div>
      <div className="mt-2 text-[var(--color-text-muted)]">Any later change to the command, arguments or environment asks again.</div>
      <button onClick={onApprove} className={`mt-3 rounded-lg px-4 py-2 text-[0.8125rem] font-semibold coarse:min-h-11 ${PRIMARY_ACTION}`}>Approve this command</button>
    </div>
  );
}

/**
 * A server's tools, folded away by default.
 *
 * A connected GitHub server advertises 47 of them, each with a description and
 * a danger dropdown — expanded, one server filled several screens and finding
 * the next one meant scrolling past all of it. The count is on the summary line,
 * which is what you want to know most of the time; the filter appears once the
 * list is long enough that scanning it is the slow part.
 */
function McpToolList({
  tools,
  onSetDanger,
}: {
  tools: McpTool[];
  onSetDanger: (toolId: string, level: number) => void;
}) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");

  const q = filter.trim().toLowerCase();
  const shown = q
    ? tools.filter(
        (t) =>
          t.name.toLowerCase().includes(q) ||
          (t.description ?? "").toLowerCase().includes(q),
      )
    : tools;

  return (
    <div className="mt-3 border-t border-[var(--color-border)] pt-2">
      <button
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full items-center gap-1 text-2xs font-medium text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
      >
        <ChevronRight size={11} className={`transition-transform ${open ? "rotate-90" : ""}`} />
        Tools ({tools.length})
      </button>

      {open && (
        <div className="mt-2 flex flex-col gap-1.5">
          {tools.length > 8 && (
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="Filter tools"
              className="input text-xs"
            />
          )}
          {shown.map((t) => (
            <McpToolRow key={t.id} tool={t} onSetDanger={(lvl) => onSetDanger(t.id, lvl)} />
          ))}
          {shown.length === 0 && (
            <div className="py-2 text-center text-2xs text-[var(--color-text-muted)]">
              Nothing matches “{filter}”.
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** What each check of `diagnose.rs` is called on the page. */
const CHECK_NAMES: Record<string, string> = {
  enabled: "Switched on", computer: "Needs a computer", command: "Command", program: "Program", url: "Address", transport: "Where it runs", credentials: "Keys", handshake: "Connection",
};

/**
 * The report a failed connection should have given in the first place: the
 * checks in the order they can fail, the first false one, and the thing to do
 * about it. The passing checks stay visible — "npx resolved, the key is set,
 * the server itself refused us" is a different problem from "npx is missing",
 * and only the list makes that legible.
 */
function DiagnosisPanel({ diagnosis, said, onDismiss }: { diagnosis: McpDiagnosis; /** The error the row above already shows: not said again. */ said?: string | null; onDismiss: () => void }) {
  const tone = diagnosis.ok
    ? "border-green-600/40 bg-green-600/10"
    : "border-yellow-600/40 bg-yellow-600/10";
  return (
    <div className={`mt-2 rounded border p-2 text-2xs ${tone}`}>
      <div className="flex items-start justify-between gap-2">
        <div className="font-medium first-letter:uppercase">{said?.startsWith(diagnosis.summary) ? "What was checked" : diagnosis.summary}</div>
        <button onClick={onDismiss} className="shrink-0 coarse:-m-2 coarse:p-3 text-[var(--color-text-muted)] hover:text-[var(--color-text)]" title="Dismiss">
          <X size={11} />
        </button>
      </div>
      <ul className="mt-1.5 flex flex-col gap-1">
        {diagnosis.checks.map((c) => (
          <li key={c.name} className="flex items-start gap-1.5">
            <span className={c.ok ? "text-green-500" : "text-red-500"}>{c.ok ? "✓" : "✕"}</span>
            <span className="min-w-0">
              <span className="text-2xs text-[var(--color-text-muted)]">{CHECK_NAMES[c.name] ?? c.name}:</span>{" "}
              <span className="whitespace-pre-wrap break-words">{!c.ok && c.detail.startsWith(diagnosis.summary) ? c.detail.slice(diagnosis.summary.length).replace(/^[.\s]+/, "") || "failed" : c.detail}</span>
            </span>
          </li>
        ))}
      </ul>
      {diagnosis.nextStep && (
        <div className="mt-2 border-t border-[var(--color-border)] pt-1.5">
          <span className="font-medium">Next: </span>{diagnosis.nextStep}
        </div>
      )}
      {diagnosis.docsUrl && (
        <a href={diagnosis.docsUrl} target="_blank" rel="noreferrer" className="mt-1 inline-flex items-center gap-1 text-[var(--color-accent)] hover:underline">
          <ExternalLink size={10} /> {diagnosis.docsUrl}
        </a>
      )}
    </div>
  );
}

/**
 * The catalog: pick a connector, fill in the one thing only you have, install.
 *
 * Entries are files rather than code — the shipped ones come with the app, any
 * imported ones live in the connectors folder — so "import from a URL" is the
 * whole extensibility story and widening the set needs no release.
 */
export function ConnectorCatalogPanel({ onDone, onCancel, start, embedded }: {
  onDone: (serverId: string) => void;
  onCancel: () => void;
  /** In Connections, which has its own heading and way back. */
  embedded?: boolean;
  /** Open on this entry, with these fields filled in (a key pasted in Connections). */
  start?: { entry: string; values: Record<string, string> };
}) {
  const [ask, askDialog] = useConfirmDelete();
  const [catalog, setCatalog] = useState<ConnectorCatalog | null>(null);
  const [chosen, setChosen] = useState<ConnectorEntry | null>(null);
  const startAt = useRef(start);
  useEffect(() => {
    const entry = startAt.current && catalog?.entries.find((e) => e.id === startAt.current!.entry);
    if (entry) setChosen(entry);
  }, [catalog]);
  const [importUrl, setImportUrl] = useState("");
  const [importing, setImporting] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  async function load() {
    try {
      setCatalog(await api.listConnectors());
    } catch (e) {
      setError(String(e));
    }
  }
  useEffect(() => { load().catch(reportError("Couldn't load this page")); }, []);

  async function runImport() {
    if (!importUrl.trim()) return;
    setImporting(true);
    setError("");
    setNote("");
    try {
      const added = await api.importConnectors({ url: importUrl.trim() });
      setImportUrl("");
      const here = added.filter((e) => !(ALONE && e.transport === "stdio"));
      const left = added.length - here.length;
      setNote([
        here.length > 0 && `Imported ${here.length} ${here.length === 1 ? "entry" : "entries"}: ${here.map((e) => e.name).join(", ")}.`,
        left > 0 && `${left} ${left === 1 ? "needs" : "need"} a computer, so ${left === 1 ? "it isn't" : "they aren't"} listed here.`,
      ].filter(Boolean).join(" "));
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setImporting(false);
    }
  }

  async function removeEntry(entry: { id: string; name: string }) {
    if (!(await ask({ name: entry.name, action: "Remove", detail: "Servers already installed from it stay." }))) return;
    try {
      await api.deleteConnector(entry.id);
      await load();
    } catch (e) {
      setError(String(e));
    }
  }

  if (chosen) {
    return (
      <ConnectorInstallForm
        entry={chosen}
        initial={startAt.current?.entry === chosen.id ? startAt.current.values : undefined}
        alreadyInstalled={Boolean(catalog?.installed[chosen.id])}
        onCancel={() => { startAt.current = undefined; setChosen(null); }}
        onInstalled={onDone}
      />
    );
  }

  const byCategory = new Map<string, ConnectorEntry[]>();
  for (const e of catalog?.entries ?? []) {
    const key = e.category || "Other";
    byCategory.set(key, [...(byCategory.get(key) ?? []), e]);
  }

  return (
    <div className="flex flex-col gap-4">
      {askDialog}
      {!embedded && <section data-search="connector catalog|mcp server catalog|import entries from a url" className="flex items-center justify-between">
        <h3 className="text-sm font-medium">MCP server catalogue</h3>
        <button onClick={onCancel} className="text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]">← Back</button>
      </section>}
      <p className="text-xs text-[var(--color-text-muted)]">Installing connects it. If it needs a key, add one under Edit.</p>

      {!catalog ? (
        <div className="flex items-center gap-2 text-xs text-[var(--color-text-muted)]">
          <Loader2 size={12} className="animate-spin" /> Loading…
        </div>
      ) : (
        [...byCategory.entries()].map(([category, entries]) => (
          <section key={category} className="flex flex-col gap-2 coarse:gap-3">
            <div className="text-2xs font-medium text-[var(--color-text-muted)]">{category}</div>
            {entries.map((e) => (
              <div key={e.id} className="mz-fold rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-3 coarse:p-4">
                <div className="mz-fold-line">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                      <span className="truncate text-sm font-medium">{e.name}</span>
                      <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">{whereItRuns(e.transport)}</span>
                      {catalog.installed[e.id] && (
                        <span className="rounded border border-green-600/40 bg-green-600/10 px-1.5 py-0.5 text-2xs text-green-500">Installed</span>
                      )}
                      {!e.curated && (
                        <span className="rounded border border-[var(--color-border)] px-1.5 py-0.5 text-2xs text-[var(--color-text-muted)]">imported</span>
                      )}
                    </div>
                    <div className="mt-0.5 text-xs text-[var(--color-text-muted)]">{e.description}</div>
                  </div>
                  <div className="mz-fold-acts">
                    <button
                      onClick={() => setChosen(e)}
                      className="rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-11 text-2xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
                    >
                      {catalog.installed[e.id] ? "Reinstall" : "Install"}
                    </button>
                    {!e.curated && (
                      <button onClick={() => removeEntry(e)} className="rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)]" title="Remove this catalogue entry">
                        <Trash2 size={12} />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            ))}
          </section>
        ))
      )}

      <section className="rounded border border-dashed border-[var(--color-border)] p-3">
        <div className="mb-1 flex items-center gap-1.5 text-xs font-medium"><Download size={12} /> Add servers from a web address</div>
        <p className="mb-2 text-2xs text-[var(--color-text-muted)]">One entry, a list, or <span className="font-mono">{"{ entries: [...] }"}</span>.</p>
        <div className="flex items-center gap-2">
          <input
            value={importUrl}
            onChange={(e) => setImportUrl(e.target.value)}
            placeholder="https://example.com/connectors.json"
            className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 font-mono text-2xs outline-none focus:border-[var(--color-accent)]"
          />
          <button
            onClick={runImport}
            disabled={importing || !importUrl.trim()}
            className={`shrink-0 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}
          >
            {importing ? "Importing…" : "Import"}
          </button>
        </div>
      </section>

      {catalog?.leftOut?.map((e) => (
        <div key={e.id} className="flex items-start gap-2 rounded border border-amber-500/40 bg-amber-500/10 p-2 text-2xs">
          <span className="min-w-0 flex-1 break-words">
            {/* Its card is gone from the list above; the servers installed from it are not. */}
            “{e.name}”, which you imported, isn't listed: it has the name or id of {e.shipped}, which comes with MultiZone. Servers you installed from it still work. To list it, import it under another name and id.
          </span>
          <button onClick={() => void removeEntry(e)} className="shrink-0 rounded p-1 coarse:min-h-11 coarse:min-w-11 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)]" title="Remove this import" aria-label={`Remove the import ${e.name}`}>
            <Trash2 size={12} />
          </button>
        </div>
      ))}
      {note && <div className="rounded border border-green-600/40 bg-green-600/10 p-2 text-2xs text-green-500">{note}</div>}
      {error && <ErrorNote error={error} className="rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />}
    </div>
  );
}

/**
 * One entry's install form: the prerequisites, then only the values the entry
 * says the user has to supply. Everything else the catalog already knows.
 */
function ConnectorInstallForm({
  entry,
  initial,
  alreadyInstalled,
  onInstalled,
  onCancel,
}: {
  entry: ConnectorEntry;
  initial?: Record<string, string>;
  alreadyInstalled: boolean;
  onInstalled: (serverId: string) => void;
  onCancel: () => void;
}) {
  const fields: ConnectorField[] = [...(entry.env ?? []), ...(entry.headers ?? [])];
  const [start, keepNew] = useNewDraft(`connector.${entry.id}`, {
    values: Object.fromEntries(fields.map((f) => [f.key, initial?.[f.key] ?? f.default ?? ""])) as Record<string, string>,
    name: entry.name,
    suffix: "",
  });
  const [values, setValues] = useState(start.values);
  const [name, setName] = useState(start.name);
  const [suffix, setSuffix] = useState(start.suffix);
  useEffect(() => keepNew({ values, name, suffix }), [values, name, suffix]); // eslint-disable-line react-hooks/exhaustive-deps
  const [replace, setReplace] = useState(alreadyInstalled);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  const missing = fields.filter((f) => f.required && !values[f.key]?.trim()).map((f) => f.label);

  async function install() {
    setSaving(true);
    setError("");
    try {
      const saved = await api.installConnector({
        entryId: entry.id,
        values,
        name: name.trim() || null,
        commandSuffix: suffix.trim() || null,
        replace,
      });
      keepNew(null);
      onInstalled(saved.id);
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between">
        <h3 className="text-sm font-medium">Install {entry.name}</h3>
        <button onClick={onCancel} className="rounded px-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11 coarse:px-3">← Back</button>
      </div>
      <p className="text-xs text-[var(--color-text-muted)]">{entry.description}</p>

      {(entry.prerequisites?.length ?? 0) > 0 && (
        <div className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-2">
          <div className="mb-1 text-2xs font-medium">Before this can work</div>
          <ul className="flex list-disc flex-col gap-0.5 pl-4 text-2xs text-[var(--color-text-muted)]">
            {entry.prerequisites?.map((p) => <li key={p}>{p}</li>)}
          </ul>
        </div>
      )}

      {entry.docsUrl && (
        <a href={entry.docsUrl} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 text-2xs text-[var(--color-accent)] hover:underline coarse:min-h-11">
          <ExternalLink size={11} /> Setup guide
        </a>
      )}

      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name in MultiZone</div>
        <input value={name} onChange={(e) => setName(e.target.value)} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 text-sm outline-none focus:border-[var(--color-accent)]" />
      </label>

      <div>
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">{entry.transport === "stdio" ? "Command" : "Address"}</div>
        <div className="break-all rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 font-mono text-2xs text-[var(--color-text-muted)]">
          {entry.transport === "stdio" ? entry.command : entry.url}
        </div>
      </div>

      {entry.transport === "stdio" && (
        <label className="block">
          <div className="mb-1 text-xs text-[var(--color-text-muted)]">Extra arguments <span className="opacity-60">(appended to the command)</span></div>
          <input value={suffix} onChange={(e) => setSuffix(e.target.value)} placeholder="e.g. a directory the server may read" className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 font-mono text-xs outline-none focus:border-[var(--color-accent)]" />
        </label>
      )}

      {fields.map((f) => (
        <label key={f.key} className="block">
          <div className="mb-1 flex items-center gap-1.5 text-xs text-[var(--color-text-muted)]">
            <span>{f.label}</span>
            {!f.required && <span className="opacity-60">(optional)</span>}
            <span className="font-mono opacity-60">{f.key}</span>
          </div>
          <input
            type={f.secret ? "password" : "text"}
            value={values[f.key] ?? ""}
            onChange={(e) => setValues((v) => ({ ...v, [f.key]: e.target.value }))}
            className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 font-mono text-xs outline-none focus:border-[var(--color-accent)]"
          />
          {f.description && <div className="mt-1 text-2xs text-[var(--color-text-muted)]">{f.description}</div>}
          {f.credentialUrl && (
            <a href={f.credentialUrl} target="_blank" rel="noreferrer" className="mt-1 inline-flex items-center gap-1 text-2xs text-[var(--color-accent)] hover:underline coarse:min-h-11">
              <ExternalLink size={10} /> Where to get this
            </a>
          )}
        </label>
      ))}

      {alreadyInstalled && (
        <label className="flex items-center gap-2 text-2xs text-[var(--color-text-muted)] coarse:min-h-11">
          <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} />
          Update the installed server instead of adding another
        </label>
      )}

      {error && <ErrorNote error={error} className="rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />}

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] pt-3">
        <button onClick={() => { keepNew(null); onCancel(); }} className="rounded px-3 py-1.5 coarse:min-h-11 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
        <button
          onClick={install}
          disabled={saving || missing.length > 0}
          title={missing.length > 0 ? `Still needs: ${missing.join(", ")}` : undefined}
          className={`rounded px-3 py-1.5 coarse:min-h-11 text-xs ${PRIMARY_ACTION}`}
        >
          {saving ? "Installing…" : "Install"}
        </button>
      </div>
      <p className="text-2xs text-[var(--color-text-muted)]">Stored on your computer. Sent only to this service.</p>
    </div>
  );
}

function McpToolRow({ tool, onSetDanger }: { tool: McpTool; onSetDanger: (level: number) => void }) {
  const [open, setOpen] = useState(false);
  const badge = DANGER_META[tool.dangerLevel] ?? DANGER_META[1];
  return (
    <div className="rounded border border-[var(--color-border)] bg-[var(--color-panel)] p-2 text-xs">
      <div className="flex items-start justify-between gap-2">
        <button onClick={() => setOpen((v) => !v)} aria-expanded={open} className="min-w-0 flex-1 text-left">
          <div className="flex items-center gap-1.5">
            <span className="truncate font-mono text-2xs font-medium">{tool.name}</span>
            <span className={`rounded border px-1.5 py-0.5 text-2xs font-medium ${badge.cls}`}>{badge.label}</span>
          </div>
          {tool.description && (
            <div className="mt-0.5 line-clamp-1 text-[var(--color-text-muted)]">{tool.description}</div>
          )}
        </button>
        <select
          value={tool.dangerLevel}
          onChange={(e) => onSetDanger(Number(e.target.value))}
          className="shrink-0 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-1 text-2xs outline-none focus:border-[var(--color-accent)]"
          title="How risky it is (decides if it asks)"
          aria-label={`How risky ${tool.name} is`}
        >
          <option value={0}>Safe</option>
          <option value={1}>Moderate</option>
          <option value={2}>Dangerous</option>
        </select>
      </div>
      {open && (
        <div className="mt-2 border-t border-[var(--color-border)] pt-2">
          {tool.description && <div className="mb-2 text-[var(--color-text-muted)]">{tool.description}</div>}
          <div className="mb-1 text-2xs text-[var(--color-text-muted)]">What it takes (JSON)</div>
          <pre className="max-h-40 overflow-auto rounded bg-[var(--color-bg)] p-2 font-mono text-2xs text-[var(--color-text-muted)]">
            {tool.inputSchema ? prettyJson(tool.inputSchema) : "(none)"}
          </pre>
        </div>
      )}
    </div>
  );
}

function prettyJson(raw: string): string {
  try {
    return JSON.stringify(JSON.parse(raw), null, 2);
  } catch {
    return raw;
  }
}

/** The headers JSON as an object, or null while it isn't one. */
function headerMap(headers: string): Record<string, unknown> | null {
  try {
    const o = JSON.parse(headers.trim() || "{}");
    return o && typeof o === "object" && !Array.isArray(o) ? o : null;
  } catch {
    return null;
  }
}
const authKey = (o: Record<string, unknown>) => Object.keys(o).find((k) => k.toLowerCase() === "authorization") ?? "Authorization";

function bearerOf(headers: string): string {
  const o = headerMap(headers);
  return /^Bearer (.*)$/i.exec(String(o?.[authKey(o)] ?? ""))?.[1] ?? "";
}

/** The headers with this token in `Authorization`, the others kept; unreadable JSON is left for the user to fix. */
function withBearer(headers: string, token: string): string {
  const o = headerMap(headers);
  if (!o) return headers;
  const key = authKey(o);
  const t = token.trim().replace(/^Bearer\s+/i, "");
  if (t) o[key] = `Bearer ${t}`; else delete o[key];
  return Object.keys(o).length ? JSON.stringify(o) : "";
}

/**
 * Names and their hidden values, over the JSON object the server row keeps. The
 * values are keys more often than not, so they are never shown in clear.
 */
function SecretRows({ label, value, onChange, name }: { label: string; value: string; onChange: (json: string) => void; name: string }) {
  const read = (): [string, string][] => Object.entries(headerMap(value) ?? {}).map(([k, v]) => [k, String(v)]);
  const [rows, setRows] = useState(read);
  const wrote = useRef(value);
  // The token field edits the same JSON: follow it, but keep a half-typed row of our own.
  useEffect(() => { if (value !== wrote.current) { wrote.current = value; setRows(read()); } }, [value]); // eslint-disable-line react-hooks/exhaustive-deps
  if (headerMap(value) === null) {
    return (
      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">{label}</div>
        <textarea value={value} onChange={(e) => onChange(e.target.value)} rows={3} className="input font-mono" />
      </label>
    );
  }
  const set = (next: [string, string][]) => {
    setRows(next);
    const o = Object.fromEntries(next.filter(([k]) => k.trim()).map(([k, v]) => [k.trim(), v]));
    wrote.current = Object.keys(o).length ? JSON.stringify(o) : "";
    onChange(wrote.current);
  };
  return (
    <div>
      <div className="mb-1 text-xs text-[var(--color-text-muted)]">{label}</div>
      {rows.map(([k, v], i) => (
        <div key={i} className="mb-1.5 flex gap-1.5">
          <input aria-label={`Name ${i + 1}`} value={k} onChange={(e) => set(rows.map((r, j) => (j === i ? [e.target.value, r[1]] : r)))} autoCapitalize="none" spellCheck={false} placeholder={name} className="input min-w-0 flex-1 font-mono" />
          <input aria-label={`Value of ${k || `name ${i + 1}`}`} type="password" autoComplete="off" value={v} onChange={(e) => set(rows.map((r, j) => (j === i ? [r[0], e.target.value] : r)))} placeholder="Value" className="input min-w-0 flex-[1.5] font-mono" />
          <button type="button" aria-label={`Remove ${k || "this row"}`} onClick={() => set(rows.filter((_, j) => j !== i))} className="shrink-0 rounded px-2 coarse:min-h-11 coarse:min-w-11 text-[var(--color-text-muted)] hover:text-[var(--color-danger-ink)]"><X size={13} /></button>
        </div>
      ))}
      <button type="button" onClick={() => set([...rows, ["", ""]])} className="flex items-center gap-1 py-1 coarse:min-h-11 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"><Plus size={12} /> Add one</button>
    </div>
  );
}

/** A stored server, or a new one's pasted fields, as the editor holds it. */
function toForm(server: McpServerView | null, initial?: McpDraft) {
  return {
    name: server?.name ?? initial?.name ?? "",
    transport: (server ? (server.transport === "stdio" ? "stdio" : "sse") : ALONE ? "sse" : initial?.transport ?? "stdio") as "stdio" | "sse",
    command: server?.command ?? initial?.command ?? "",
    url: server?.url ?? initial?.url ?? "",
    env: server?.env ?? initial?.env ?? "",
    headers: server?.headers ?? initial?.headers ?? "",
    enabled: server?.enabled ?? true,
  };
}

export function McpServerEditor({
  server,
  initial,
  embedded,
  onDone,
  onCancel,
}: {
  server: McpServerView | null;
  /** In Connections, which has its own heading and way back. */
  embedded?: boolean;
  /** A new one's fields, read from what the user pasted. */
  initial?: McpDraft;
  onDone: (serverId?: string) => void;
  onCancel: () => void;
}) {
  const [start, keepNew] = useNewDraft<ReturnType<typeof toForm> & { makes?: Makes }>(server ? `mcp.${server.id}` : "mcp", toForm(server, initial));
  const [makes, setMakes] = useState(start.makes);
  const [name, setName] = useState(start.name);
  const [transport, setTransport] = useState(start.transport);
  const review = useApp((s) => s.appSettings.mcpCommandReview ?? "ask");
  const [command, setCommand] = useState(start.command);
  const [url, setUrl] = useState(start.url);
  const [env, setEnv] = useState(start.env);
  const [headers, setHeaders] = useState(start.headers);
  const [enabled, setEnabled] = useState(start.enabled);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const servers = useApp((s) => s.mcpServers);

  /** What's wrong with the form as it stands, or null when it can be written. */
  function invalid(): string | null {
    if (!name.trim()) return "A server needs a name.";
    if (transport === "stdio" && !command.trim()) return "A server on your computer needs a command.";
    if (transport === "sse" && !url.trim()) return "A server on the web needs an address.";
    if (env.trim()) {
      try { JSON.parse(env); } catch { return "Environment variables must be JSON, like {\"API_KEY\":\"…\"}."; }
    }
    if (headers.trim()) {
      try { JSON.parse(headers); } catch { return "Headers must be JSON, like {\"Authorization\":\"Bearer …\"}."; }
    }
    return null;
  }

  const form = () => ({ name, transport, command, url, env, headers, enabled });
  useEffect(() => { if (!server) keepNew({ ...form(), makes }); }, [name, transport, command, url, env, headers, enabled, makes]); // eslint-disable-line react-hooks/exhaustive-deps
  function payload({ name, transport, command, url, env, headers, enabled } = form()) {
    return {
      id: server?.id,
      name: name.trim(),
      transport,
      command: transport === "stdio" ? command.trim() : null,
      url: transport === "sse" ? url.trim() : null,
      env: transport === "stdio" ? env.trim() || null : null,
      headers: transport === "sse" ? headers.trim() || null : null,
      enabled,
    };
  }

  // A change made elsewhere comes into the form, under what is typed and not saved yet (the next save would undo it).
  const [kept, setKept] = useState(false);
  const [step] = useState(() => keepInStep<ReturnType<typeof toForm>>(keepKeys(["env", "headers"], ["transport", "command", "url"], () => setKept(true))));
  const stored = (s: McpServerView) => ({ ...toForm(s), id: s.id, updatedAt: s.updatedAt });
  useEffect(() => {
    const now = step.arrived(server && stored(server), form);
    if (!now) return;
    setName(now.name); setTransport(now.transport); setCommand(now.command); setUrl(now.url);
    setEnv(now.env); setHeaders(now.headers); setEnabled(now.enabled);
  }, [server?.id, server?.updatedAt]); // eslint-disable-line react-hooks/exhaustive-deps

  const made = ({ id }: { id: string }) => { keepNew(null); onDone(id); };
  // Told to the kept words too: the form may be closed by the time no answer comes.
  const failed = (m: Makes) => { setMakes(m); keepNew((d) => d && { ...d, makes: m }); };
  const make = useMaker<ReturnType<typeof form>, { id: string }>(server ? null : form, (f, id) => api.upsertMcpServer({ ...payload(f), id }), [makes, failed], servers, made);
  async function onCreate() {
    const problem = invalid();
    if (problem) { setError(problem); return; }
    setSaving(true);
    setError("");
    try {
      made(await make());
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }

  // An existing server saves itself. A half-typed JSON blob is simply not
  // written — the reason says so and the last good version stays on disk.
  const problem = server?.id ? invalid() : null;
  useEffect(() => { if (server?.id) setError(problem ?? ""); }, [server?.id, problem]);
  useAutosave(server?.id, server?.id && !problem ? async () => {
    try {
      if (await step.save(server.id, form(), (f, at) => { setSaving(true); return api.upsertMcpServer(payload(f), at); }, async () => (await api.listMcpServers()).filter((s) => s.id === server.id).map(stored)[0])) await refreshMcpServers();
    } catch (e) {
      setError(String(e));
      throw e;
    } finally { setSaving(false); }
  } : null, [name, transport, command, url, env, headers, enabled]);

  return (
    <div className="flex flex-col gap-4">
      {!embedded && <div className="flex items-center justify-between">
        <h3 className="text-sm font-medium">{server ? "Edit MCP server" : "Add MCP server"}</h3>
        <button onClick={onCancel} className="rounded px-1 text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:min-h-11 coarse:px-3">← Back</button>
      </div>}

      <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">Name</div>
        <input autoFocus={!server && !name} value={name} onChange={(e) => setName(e.target.value)} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 text-sm outline-none focus:border-[var(--color-accent)]" placeholder="e.g. Filesystem" />
      </label>

      {!ALONE && <label className="block">
        <div className="mb-1 text-xs text-[var(--color-text-muted)]">Where it runs</div>
        <SettingSelect value={transport} onChange={(v) => setTransport(v as "stdio" | "sse")}>
          <option value="stdio">On your computer (a command)</option>
          <option value="sse">On the web (an address)</option>
        </SettingSelect>
      </label>}

      {transport === "stdio" ? (
        <>
          <label className="block">
            <div className="mb-1 text-xs text-[var(--color-text-muted)]">Command</div>
            <input value={command} onChange={(e) => setCommand(e.target.value)} autoCapitalize="none" autoCorrect="off" spellCheck={false} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 font-mono text-xs outline-none focus:border-[var(--color-accent)]" placeholder="npx -y @modelcontextprotocol/server-filesystem ." />
          </label>
          <SecretRows label="Environment variables" value={env} onChange={setEnv} name="API_KEY" />
        </>
      ) : (
        <>
          <label className="block">
            <div className="mb-1 text-xs text-[var(--color-text-muted)]">URL</div>
            <input value={url} onChange={(e) => setUrl(e.target.value)} inputMode="url" autoCapitalize="none" autoCorrect="off" spellCheck={false} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 font-mono text-xs outline-none focus:border-[var(--color-accent)]" placeholder="https://example.com/mcp" />
          </label>
          <label className="block">
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">Access token <span className="opacity-60">(if the server needs one)</span></div>
              <input type="password" autoComplete="off" value={bearerOf(headers)} onChange={(e) => setHeaders(withBearer(headers, e.target.value))} className="w-full rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-2 coarse:min-h-11 font-mono text-xs outline-none focus:border-[var(--color-accent)]" placeholder="Paste the token, without the word Bearer" />
              <div className="mt-1 text-2xs text-[var(--color-text-muted)]">
                Browser sign-in isn't supported. Paste a token from the service. It is stored on this {ALONE ? "phone" : "computer"}, like your provider keys.
              </div>
            </label>
          <details className="text-xs"><summary className="cursor-pointer py-1 coarse:flex coarse:min-h-11 coarse:items-center text-[var(--color-text-muted)]">All headers</summary><SecretRows label="Sent with every request" value={headers} onChange={setHeaders} name="X-Api-Key" /></details>
        </>
      )}

      <label className="flex cursor-pointer items-center gap-2 text-sm coarse:min-h-11">
        <Toggle checked={enabled} onChange={() => setEnabled((v) => !v)} />
        <span>On: zones can be given its tools</span>
      </label>

      {kept && <p className="text-2xs text-[var(--color-text-muted)]">Its command or address was also changed somewhere else. The one here was kept, as the values you typed are for it.</p>}
      {error && (
        <ErrorNote error={error} className="rounded border border-red-600/40 bg-red-600/10 p-2 text-2xs text-red-500" />
      )}

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] pt-3">
        {server ? (
          <>
            <span className="mr-auto text-2xs text-[var(--color-text-muted)]">
              {saving ? "Saving…" : "Changes save as you make them"}
            </span>
            <button onClick={() => onDone()} className="rounded border border-[var(--color-border)] px-3 py-1.5 coarse:min-h-11 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">Done</button>
          </>
        ) : (
          <>
            <button onClick={() => { keepNew(null); onCancel(); }} className="rounded px-3 py-1.5 coarse:min-h-11 text-xs text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]">Cancel</button>
            <button onClick={onCreate} disabled={saving || !name.trim()} className={`rounded px-3 py-1.5 coarse:min-h-11 text-xs ${PRIMARY_ACTION}`}>
              Add server
            </button>
          </>
        )}
      </div>
      <p className="text-2xs text-[var(--color-text-muted)]">
        {transport !== "stdio" ? "Once saved and on, it connects and lists its tools."
          : review === "claude" ? "Once saved and on, it connects and lists its tools. An odd command waits for your approval first."
          : "Once saved and on, it waits for your approval, then connects and lists its tools."}
      </p>
    </div>
  );
}

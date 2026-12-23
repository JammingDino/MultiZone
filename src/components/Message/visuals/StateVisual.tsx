import { useState } from "react";
import { Brain, BookOpen, Settings2, ArrowRight, Clock, Layers, Check, AlertCircle, Gauge } from "lucide-react";
import { Shaped } from "./Shaped";
import { formatTokens } from "@/lib/format";
import * as api from "@/lib/tauri";
import type { Memory } from "@/lib/types";
import { useApp } from "@/store/app";
import { reportError } from "@/lib/reportError";

/**
 * Families 11, 12 and 13 — memory, skills, and things that changed (0.13.3).
 *
 * These share a shape: a small fact, or a before and an after. They are grouped
 * in one file for that reason rather than for convenience — a card per tool
 * would have been thirteen near-identical components.
 *
 * `get_current_datetime` deliberately renders as a line with no card at all.
 * Not everything deserves a box, and a bordered panel around "it is Tuesday"
 * makes the transcript worse.
 */

export function MemoryVisual({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  if (name === "read_memory") {
    // A fact opened by id comes back alone, as `memory` (3 Dec).
    const memories = result.memory ? [result.memory] : arr(result.memories);
    const topics = arr(result.topics);
    if (memories.length === 0 && topics.length === 0) {
      return <Line icon={Brain}>Nothing remembered for this scope yet.</Line>;
    }
    return (
      <Frame icon={Brain} title={str(result.topic) || "Recalled"} count={`${memories.length}`}>
        {topics.map((t: any, i) => (
          <div key={`t${i}`} className="border-b border-[var(--color-border)]/40 px-2 py-1.5 text-2xs last:border-0">
            <span className="font-medium text-[var(--color-text)]">{str(t.title)}</span>
            <span className="text-[var(--color-text-muted)]"> ({String(t.memories ?? t.facts ?? 0)}){str(t.summary) && ` · ${str(t.summary)}`}</span>
          </div>
        ))}
        {memories.map((m: any, i) => (
          <div key={i} className="border-b border-[var(--color-border)]/40 px-2 py-1.5 last:border-0">
            <Scope scope={str(m.scope)} />
            {str(m.topic) && <span className="ml-1 text-2xs text-[var(--color-text-muted)]">{str(m.topic)}</span>}
            <div className="mt-0.5 whitespace-pre-wrap break-words text-2xs leading-relaxed text-[var(--color-text)]">
              {/* The top level lists facts by their short title only. */}
              {str(m.content) || str(m.label)}
            </div>
          </div>
        ))}
      </Frame>
    );
  }

  if (name === "delete_memory") {
    const deleted = result.deleted;
    return (
      <Frame icon={Brain} title="Forgotten" count={typeof deleted === "number" ? String(deleted) : ""}>
        <div className="px-2 py-1.5 text-2xs text-[var(--color-text-muted)] line-through">
          {str(result.content) || str(args?.content) || str(args?.id) || "entry removed"}
        </div>
      </Frame>
    );
  }

  // save_memory is the one-line `RememberedLine`, lifted out of the rail.
  return <Shaped value={result} />;
}

/**
 * What a `save_memory` call did, as one line in the chat with an undo (0.22):
 * the user should see what the model decided to keep about them, and taking
 * it back should not mean a trip to Settings. Undo deletes a new memory, or
 * puts back the wording an update replaced.
 */
export function RememberedLine({ result }: { result: Record<string, unknown> }) {
  // shortcut: undone-ness is this component's state, so after a reload the
  // Undo shows again (pressing it twice is harmless for an add, and restores
  // the same wording again for an update).
  const [undone, setUndone] = useState(false);
  const [busy, setBusy] = useState(false);
  const action = str(result.action) || "added";
  const content = str(result.content);
  const id = str(result.id);
  if ((!content && !str(result.title)) || !id) return null;
  const filed = str(result.filed_under);
  const label =
    action === "updated" ? "Updated memory"
      : action === "unchanged" ? "Already remembered"
        : action === "renamed" ? ("previous_label" in result ? "Retitled memory" : "Renamed topic")
          : action === "moved" ? "Filed memory"
            : str(result.title) ? "New topic" : "Remembered";

  async function undo() {
    setBusy(true);
    try {
      if (action === "added") {
        await api.deleteMemory(id);
        // Saving it may have pushed the oldest out under the per-scope cap: put those back too
        // (topics come first, so what sat under them has somewhere to go back to).
        for (const m of arr(result.trimmed) as Memory[]) await api.upsertMemory(m);
      } else {
        await api.upsertMemory({
          id,
          scope: (str(result.scope) || "chat") as Memory["scope"],
          scopeId: str(result.scope_id) || null,
          content: action === "updated" ? str(result.previous) : content,
          // The earlier wording keeps its author: undoing the model's edit doesn't make it "You said".
          source: (str(result.previous_source) || "model") as Memory["source"],
          ...("previous_title" in result ? { title: str(result.previous_title) } : {}),
          ...("previous_label" in result ? { label: str(result.previous_label) } : {}),
          ...("previous_parent_id" in result ? { parentId: str(result.previous_parent_id) } : {}),
        });
      }
      // Topics made on the way there go too, deepest first (each is empty once what it held is gone).
      for (const t of [...(arr(result.created_topics) as string[])].reverse()) await api.deleteMemory(t).catch(() => {});
      setUndone(true);
      useApp.getState().refreshMemories().catch(() => {});
    } catch (e) {
      reportError("Couldn't undo the memory")(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div data-memory-line={action} className="flex min-w-0 items-center gap-1.5 text-2xs text-[var(--color-text-muted)]">
      <Brain size={11} className="shrink-0" />
      <span className="flex min-w-0 gap-1" title={`${content}${filed ? ` (in ${filed})` : ""}\nPress to see or change it`}>
        <span className="max-w-[60%] shrink-0 truncate">{undone ? "Undone:" : `${label}${filed ? ` in ${filed}` : ""}:`}</span>
        {undone ? <span className="min-w-0 truncate line-through">{str(result.title) || content}</span> : (
          <button type="button" onClick={() => void import("@/components/Settings/SettingsSearch").then((m) => m.openMemory(id))} className="min-w-0 truncate text-[var(--color-text)] hover:underline">{str(result.title) || content}</button>
        )}
      </span>
      {action !== "unchanged" && !undone && (action !== "updated" || str(result.previous) !== content) && (
        <button
          onClick={undo}
          disabled={busy}
          className="shrink-0 rounded px-1.5 py-0.5 text-2xs text-[var(--color-accent)] hover:bg-[var(--color-panel-hover)] disabled:opacity-50"
          title={action === "added" ? "Forget this memory" : action === "updated" ? "Put back the earlier wording" : "Put it back as it was"}
        >
          Undo
        </button>
      )}
    </div>
  );
}

export function SkillVisual({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  const title = str(result.name) || str(args?.name) || str(result.id) || str(args?.id);
  const files = arr(result.files).length ? arr(result.files) : arr(result.available_files);
  const content = str(result.content) || str(result.instructions);

  // `load_skill` with no arguments is a catalogue rather than one skill.
  const available = arr(result.available_skills);
  if (available.length > 0) {
    return (
      <Frame icon={BookOpen} title="Skills available" count={String(available.length)}>
        {available.map((s: any, i) => (
          <div key={i} className="border-b border-[var(--color-border)]/40 px-2 py-1.5 last:border-0">
            <div className="text-2xs text-[var(--color-text)]">{str(s.name) || str(s.id)}</div>
            {str(s.description) && (
              <div className="text-2xs text-[var(--color-text-muted)]">{str(s.description)}</div>
            )}
          </div>
        ))}
      </Frame>
    );
  }

  if (!title && !content) return <Shaped value={result} />;

  return (
    <Frame
      icon={BookOpen}
      title={title || "skill"}
      count={name === "create_skill" ? "new" : name === "update_skill" ? "updated" : "loaded"}
    >
      {str(result.description) && (
        <div className="border-b border-[var(--color-border)] px-2 py-1 text-2xs text-[var(--color-text-muted)]">
          {str(result.description)}
        </div>
      )}
      {files.length > 0 && (
        <div className="flex flex-wrap gap-1 border-b border-[var(--color-border)] px-2 py-1.5">
          {files.map((f: any, i) => (
            <span
              key={i}
              className="rounded bg-[var(--color-panel)] px-1.5 py-0.5 font-mono text-2xs text-[var(--color-text-muted)]"
            >
              {typeof f === "string" ? f : str(f.file) || str(f.name)}
            </span>
          ))}
        </div>
      )}
      {content && (
        <div className="max-h-[13.75rem] overflow-auto px-2 py-1.5">
          <pre className="whitespace-pre-wrap break-words text-2xs leading-relaxed text-[var(--color-text-muted)]">
            {content}
          </pre>
        </div>
      )}
    </Frame>
  );
}

export function ChangeVisual({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  if (name === "get_current_datetime") {
    return <Line icon={Clock}>{str(result.datetime) || str(result.iso) || summarise(result)}</Line>;
  }

  if (name === "compact_context") {
    const compacted = result.messages_compacted;
    return (
      <Frame
        icon={Layers}
        title="Conversation shortened"
        count={typeof compacted === "number" ? `${compacted} messages` : ""}
      >
        {str(result.summary) && (
          <div className="max-h-[13.75rem] overflow-auto px-2 py-1.5 text-2xs leading-relaxed text-[var(--color-text-muted)]">
            {str(result.summary)}
          </div>
        )}
        {str(result.note) && (
          <div className="border-t border-[var(--color-border)] px-2 py-1 text-2xs text-[var(--color-text-muted)]">
            {str(result.note)}
          </div>
        )}
      </Frame>
    );
  }

  if (name === "smart_compact") {
    const compacted = result.messages_compacted;
    return (
      <Line icon={Layers}>
        {typeof compacted === "number"
          ? `Trimmed old tool output across ${compacted} messages`
          : str(result.note) || "Nothing to shorten yet"}
      </Line>
    );
  }

  if (name === "mark_important" || name === "forget_important") {
    const note = str(args?.note);
    return (
      <Line icon={Layers}>
        {name === "mark_important" ? `Marked important: ${note || "…"}` : "Dropped an important note"}
      </Line>
    );
  }

  if (name === "schedule_run" && typeof result.next_run === "string") {
    return <Line icon={Clock}>{`Scheduled “${str(result.name)}” — next ${str(result.next_run)}`}</Line>;
  }

  if (name === "read_context") {
    return <ContextReadout result={result} />;
  }

  if (name === "change_zone") {
    const to = str(result.switched_to) || str(result.zone) || str(args?.zone_id);
    return (
      <Line icon={Settings2}>
        Zone <Chip>{to}</Chip>
        {str(result.model) && (
          <span className="text-2xs text-[var(--color-text-muted)]"> · {str(result.model)}</span>
        )}
      </Line>
    );
  }

  if (name === "list_zones") {
    const zones = arr(result.zones);
    if (zones.length === 0) return <Shaped value={result} />;
    return (
      <div className="flex flex-wrap gap-1">
        {zones.map((z: any, i) => (
          <Chip key={i}>{str(z.name) || str(z)}</Chip>
        ))}
      </div>
    );
  }

  if (name === "tag_chat") {
    const tag = result.tag && typeof result.tag === "object" ? (result.tag as any) : null;
    const label = str(tag?.name) || str(args?.name);
    const verb = result.newly_assigned === true ? "Tagged" : "Already tagged";
    return (
      <Line icon={Settings2}>
        {verb} <Chip color={str(tag?.color)}>{label}</Chip>
        {result.created_new_tag === true && (
          <span className="text-2xs text-[var(--color-text-muted)]"> · new tag</span>
        )}
      </Line>
    );
  }

  // app_read / app_control — what the app said back.
  //
  // This used to render as "path → 200", which answers "did it work" only for
  // people who know their status codes, and shows nothing of what was actually
  // read. So: a plain worked / didn't-work flag, and the response itself.
  if (name === "app_read" || name === "app_control") {
    return <AppResultCard name={name} args={args} result={result} />;
  }

  // enter_plan_mode and anything else in this family — a setting and where it landed.
  const path = str(args?.path);
  const value = result.body ?? result.status ?? null;
  if (!path && value === null) return <Shaped value={result} />;
  return (
    <Line icon={Settings2}>
      <span className="font-mono">{path || name}</span>
      {value !== null && (
        <>
          <ArrowRight size={10} className="opacity-60" />
          <span className="min-w-0 truncate">
            {typeof value === "object" ? summarise(value) : String(value)}
          </span>
        </>
      )}
    </Line>
  );
}

/**
 * The app's own API, answered in words (0.17.8).
 *
 * `app_read` returns `{ status, ok, result }`; the card leads with whether it
 * worked, names the route it asked, and previews the body — the three things
 * you would otherwise have had to decode from a number and a JSON blob. An
 * `error` field (a refusal, or a route that never ran) is a failure too, even
 * though it carries no status at all.
 */
function AppResultCard({
  name,
  args,
  result,
}: {
  name: string;
  args: any;
  result: Record<string, unknown>;
}) {
  const error = str(result.error);
  const status = typeof result.status === "number" ? result.status : null;
  const ok = error ? false : result.ok === true || (status !== null && status >= 200 && status < 300);
  const path = str(args?.path) || name;
  const method = name === "app_read" ? "GET" : (str(args?.method) || "POST").toUpperCase();
  const body = result.result ?? null;
  const note = str(result.note);

  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)] bg-[var(--color-bg)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5 text-2xs">
        <span
          className={`flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-2xs ${
            ok
              ? "bg-emerald-500/10 text-emerald-400"
              : "bg-[var(--color-danger)]/10 text-[var(--color-danger-ink)]"
          }`}
        >
          {ok ? <Check size={10} /> : <AlertCircle size={10} />}
          {ok ? "Success" : "Error"}
        </span>
        <span className="shrink-0 font-mono text-2xs text-[var(--color-text-muted)]">{method}</span>
        <span className="min-w-0 truncate font-mono text-[var(--color-text)]" title={path}>
          {path}
        </span>
        {status !== null && (
          <span
            className="ml-auto shrink-0 text-2xs tabular-nums text-[var(--color-text-muted)]"
            title="HTTP status code"
          >
            {status}
          </span>
        )}
      </div>

      {error ? (
        <div className="px-2 py-1.5 text-2xs text-[var(--color-danger-ink)]">{error}</div>
      ) : body != null ? (
        <div className="max-h-[17.5rem] overflow-auto px-2 py-1.5">
          <Shaped value={body} />
        </div>
      ) : (
        <div className="px-2 py-1.5 text-2xs text-[var(--color-text-muted)]">
          {ok ? "Done — the app returned nothing to show." : "No response body."}
        </div>
      )}

      {note && (
        <div className="border-t border-[var(--color-border)] px-2 py-1 text-2xs text-[var(--color-text-muted)]">
          {note}
        </div>
      )}
    </div>
  );
}

function Frame({
  icon: Icon,
  title,
  count,
  children,
}: {
  icon: React.ComponentType<{ size?: number; className?: string }>;
  title: string;
  count: string;
  children: React.ReactNode;
}) {
  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)] bg-[var(--color-bg)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5 text-2xs">
        <Icon size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <span className="min-w-0 truncate text-[var(--color-text)]">{title}</span>
        {count && (
          <span className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]">{count}</span>
        )}
      </div>
      <div className="max-h-[20rem] overflow-auto">{children}</div>
    </div>
  );
}

/**
 * `read_context` (0.17.10): the model's own reading of the meter, as a few
 * lines rather than the JSON it was handed. The workspace panel has the bars;
 * this only needs to show the user which figures the model is reasoning from.
 */
function ContextReadout({ result }: { result: Record<string, unknown> }) {
  const next = obj(result.next_request);
  const win = obj(result.context_window);
  const spent = obj(result.spent_this_chat);
  const limit = obj(result.session_limit);
  const total = num(next.total_tokens_est);
  const system = num(obj(next.system_prompt).tokens_est);
  const tools = obj(next.tool_schemas);
  const conv = obj(next.conversation);
  const rows: Array<[string, string]> = [
    ["Next request", `${formatTokens(total)}${win.tokens ? ` of ${formatTokens(num(win.tokens))} (${num(win.used_pct)}%)` : ""}`],
    ["System prompt", formatTokens(system)],
    ["Tools", `${formatTokens(num(tools.tokens_est))} · ${num(tools.count)} tools`],
    ["Conversation", `${formatTokens(num(conv.tokens_est))} · ${num(conv.messages)} messages`],
  ];
  if (num(spent.requests) > 0) {
    const hit = spent.cache_hit_pct != null ? ` · ${num(spent.cache_hit_pct)}% cached` : "";
    rows.push(["Spent", `${formatTokens(num(spent.total_tokens))} over ${num(spent.requests)} requests${hit}`]);
  }
  if (limit.limit_tokens) {
    rows.push(["Chat token limit", `${num(limit.used_pct)}% of ${formatTokens(num(limit.limit_tokens))}`]);
  }
  return (
    <Frame icon={Gauge} title="Context read" count={str(result.model)}>
      <div className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 px-2 py-1.5 text-2xs">
        {rows.map(([k, v]) => (
          <div key={k} className="contents">
            <span className="text-[var(--color-text-muted)]">{k}</span>
            <span className="font-mono text-[var(--color-text)]">{v}</span>
          </div>
        ))}
      </div>
    </Frame>
  );
}

function obj(v: unknown): Record<string, any> {
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, any>) : {};
}

function num(v: unknown): number {
  return typeof v === "number" && Number.isFinite(v) ? v : 0;
}

/** No border, no panel — some results are one sentence and should look it. */
function Line({
  icon: Icon,
  children,
}: {
  icon: React.ComponentType<{ size?: number; className?: string }>;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center gap-1.5 text-2xs text-[var(--color-text)]">
      <Icon size={11} className="shrink-0 text-[var(--color-text-muted)]" />
      {children}
    </div>
  );
}

function Chip({ children, color }: { children: React.ReactNode; color?: string }) {
  return (
    <span
      className="rounded px-1.5 py-0.5 text-2xs"
      style={
        color
          ? { background: `${color}22`, color }
          : { background: "var(--color-panel)", color: "var(--color-text)" }
      }
    >
      {children}
    </span>
  );
}

function Scope({ scope }: { scope: string }) {
  if (!scope) return null;
  return (
    <span className="rounded bg-[var(--color-accent)]/10 px-1.5 py-0.5 text-2xs text-[var(--color-accent)]">
      {scope}
    </span>
  );
}

function summarise(v: unknown): string {
  if (v === null || v === undefined) return "";
  if (typeof v === "object") {
    const keys = Object.keys(v as object);
    return keys.length ? keys.slice(0, 4).join(", ") : "(empty)";
  }
  return String(v);
}

function arr(v: unknown): any[] {
  return Array.isArray(v) ? v : [];
}

function str(v: unknown): string {
  return typeof v === "string" ? v : "";
}

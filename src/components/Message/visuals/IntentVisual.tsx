import { Terminal, FileText, FolderTree, Search, Globe, Send, Users, Plug, Wrench } from "lucide-react";
import { commandKey, familyOf, fieldLines, pathsOf, plainly, variablesOf } from "./families";
import { Ordered, WholeText } from "./WholeText";
import { humanizeTool, useToolName } from "@/lib/useToolName";
import { useApp } from "@/store/app";

/**
 * What a tool call is *about to do*, drawn from its arguments alone (0.14.3).
 *
 * Every other visual in this folder is driven by a tool's **result**, which is
 * exactly what an approval prompt does not have yet. So the prompt said "the
 * model wants to run run command" and hid the one fact the decision turns on —
 * *which command* — behind a "Show arguments" link that unfolded raw JSON.
 * Approving a shell call without reading the command is not approval, it is
 * assent, and the UI was asking for assent.
 *
 * Same families as the step card, so the thing you approve looks like the thing
 * you will later inspect. Anything with no shaped intent falls back to the same
 * key/value rendering the step card's Input tab uses — never raw JSON, and never
 * nothing.
 */
export function IntentVisual({ name, args }: { name: string; args: any }): React.ReactElement {
  const a = (args ?? {}) as Record<string, unknown>;
  const str = (k: string): string => (typeof a[k] === "string" ? plainly(a[k] as string) : "");
  /** The fields not named here, whole. */
  const more = (...shown: string[]) => {
    const text = fieldLines(a, shown, zones);
    // On a phone the card itself is the box that scrolls.
    return text && <WholeText text={text} testid="approval-more" className="max-h-60 text-2xs text-[var(--color-text-muted)] not-first:mt-1 narrow:max-h-none" />;
  };
  const shown = useToolName(name);
  const zones = useApp((s) => s.zones);

  // Acting in the user's name: every field in full, since Approve sends exactly this.
  if (name === "gmail_create_draft" || name === "github_comment" || name === "github_add_label") {
    const where = name === "gmail_create_draft" ? `To: ${str("to")}` : `${str("repo")}#${String(a.issue ?? "")}`;
    const text = name === "gmail_create_draft" ? str("body") : name === "github_comment" ? str("body") : `Add label “${str("label")}”`;
    return (
      <Frame icon={Send} title={name === "gmail_create_draft" ? "Put this draft in your Gmail Drafts (not sent)" : name === "github_comment" ? "Post this comment on GitHub" : "Label a GitHub issue"}>
        <p className="mb-1 break-all text-xs font-medium" data-testid="outward-where">{where}</p>
        {name === "gmail_create_draft" && (
          <p className="mb-1 text-xs" data-testid="draft-subject"><span className="text-[var(--color-text-muted)]">Subject: </span>{str("subject")}{str("replyTo") && <span className="text-[var(--color-text-muted)]"> · a reply in the same thread</span>}</p>
        )}
        <pre data-testid="outward-text" style={{ unicodeBidi: "plaintext" }} className="max-h-[50vh] overflow-auto whitespace-pre-wrap break-words rounded bg-[var(--color-bg)] px-2 py-1.5 text-[0.75rem] leading-relaxed text-[var(--color-text)]">{text}</pre>
        {name === "gmail_create_draft" ? more("to", "subject", "body", "replyTo") : more("repo", "issue", name === "github_comment" ? "body" : "label")}
      </Frame>
    );
  }

  switch (familyOf(name)) {
    case "terminal": {
      // The command, as a command. This is the case the whole component exists
      // for: it is the difference between "run a tool" and "run `rm -rf /`".
      const key = commandKey(name, a);
      if (!key) break;
      return (
        <Frame icon={Terminal} title={label(name)}>
          <WholeText command text={str(key)} className="text-[0.75rem] text-[var(--color-text)]" />
          {more(key)}
        </Frame>
      );
    }

    case "diff":
    case "file": {
      // A diff is rendered by the caller when the backend produced a preview;
      // this is the fallback for a create with no previous version to diff.
      const [from, to] = [str("from"), str("to")];
      const paths = pathsOf(a);
      if (from && to) return <Frame icon={FileText} title={label(name)} subtitle={`${from} → ${to}`}>{more("from", "to")}</Frame>;
      if (!paths.length) break;
      return (
        <Frame icon={FileText} title={label(name)} subtitle={plainly(paths.join(", "))}>
          {paths.includes(String(a.path ?? "").trim()) ? more("path") : more()}
        </Frame>
      );
    }

    case "tree": {
      const path = str("path") || str("dir") || ".";
      return <Frame icon={FolderTree} title={label(name)} subtitle={`${path}${str("pattern") ? `  ${str("pattern")}` : ""}`}>{more(str("path") ? "path" : "dir", "pattern")}</Frame>;
    }

    case "match": {
      const key = ["query", "pattern", "text"].find((k) => str(k)) ?? "query";
      return <Frame icon={Search} title={label(name)} subtitle={[str(key), str("path")].filter(Boolean).join("  in ") || undefined}>{more(key, "path")}</Frame>;
    }

    case "web":
    case "page": {
      const q = [str("url"), str("query")].filter(Boolean).join("  ");
      return <Frame icon={Globe} title={label(name)} subtitle={q || undefined}>{more("url", "query")}</Frame>;
    }

    case "http": {
      const url = str("url");
      if (!url) break;
      return <Frame icon={Send} title={label(name)} subtitle={`${(str("method") || "GET").toUpperCase()} ${url}`}>{more("url", "method")}</Frame>;
    }

    case "agent": {
      const zone = str("zone") ? "zone" : "subchat_id";
      const task = str("task") ? "task" : "message";
      return (
        <Frame icon={Users} title={label(name)} subtitle={str(zone) || undefined}>
          {str(task) && <p className="whitespace-pre-wrap text-xs leading-relaxed text-[var(--color-text)] [overflow-wrap:anywhere]">{str(task)}</p>}
          {more(zone, task)}
        </Frame>
      );
    }

    default:
      break;
  }

  // MCP tools carry a server-defined schema we know nothing about, so the
  // arguments themselves are the intent, each whole.
  return (
    <Frame icon={shown.server ? Plug : Wrench} title={shown.label} subtitle={shown.server ?? undefined}>
      {more() || <p className="text-xs text-[var(--color-text-muted)]">No arguments.</p>}
    </Frame>
  );
}

/** A built-in tool's name as a person reads it. */
function label(name: string): string {
  return humanizeTool(name);
}

function Frame({
  icon: Icon,
  title,
  subtitle,
  children,
}: {
  icon: React.ComponentType<{ size?: number; className?: string }>;
  title: string;
  subtitle?: string;
  children?: React.ReactNode;
}) {
  return (
    <div className="rounded border border-[var(--color-border)] bg-[var(--color-panel)]">
      <div className="flex items-center gap-2 border-b border-[var(--color-border)] px-2 py-1.5">
        <Icon size={12} className="shrink-0 text-[var(--color-text-muted)]" />
        <span className="text-xs font-medium">{title}</span>
        {/* Whole, never cut: it is the path or address being approved. */}
        {subtitle && (
          <span className="min-w-0 flex-1 text-right font-mono [overflow-wrap:anywhere] text-2xs text-[var(--color-text-muted)]">
            <Ordered text={subtitle} />
          </span>
        )}
      </div>
      {children && <div className="p-2">{children}</div>}
    </div>
  );
}

/**
 * The command a shell-ish call will run, or null for anything else — the hook
 * the approval prompt uses to offer "always allow this".
 */
export function shellCommandOf(name: string, args: any): string | null {
  if (familyOf(name) !== "terminal") return null;
  const a = (args ?? {}) as Record<string, unknown>;
  for (const key of ["command", "code", "input"]) {
    const v = a[key];
    if (typeof v === "string" && v.trim()) return v.trim();
  }
  return null;
}

/**
 * Prefixes worth offering as a rule, longest first: `npm run build` suggests
 * "npm run build", "npm run" and "npm".
 *
 * Three at most. A rule is a standing decision about every future command that
 * starts this way, and a list of eight candidates invites picking one without
 * reading it — which is the failure this whole prompt is trying to avoid.
 *
 * Without the variables set before it: a rule that starts with one matches nothing.
 */
export function rulePrefixes(command: string): string[] {
  const words = variablesOf(command).rest.split(/\s+/).filter(Boolean);
  if (/^\w+=/.test(words[0] ?? "")) return [];
  // Flags are not a category of command: "git --version" as a rule would allow
  // exactly one invocation and read as though it allowed a family.
  const meaningful = words.filter((w) => !w.startsWith("-"));
  const out: string[] = [];
  for (let n = Math.min(3, meaningful.length); n >= 1; n--) {
    out.push(meaningful.slice(0, n).join(" "));
  }
  return [...new Set(out)];
}

/**
 * The path a write-ish call will touch, or null for anything else — the same
 * hook as `shellCommandOf`, for the path rules (0.14.5).
 *
 * `move_file` and `copy_file` have two, and the destination is the one a rule
 * should be written about: it is where the bytes end up.
 */
export function editPathOf(name: string, args: any): string | null {
  // By name rather than by family: `read` shares the file card with
  // `delete_file`, and offering a rule about where edits may land from a read
  // prompt would write a rule the user was never asked about. This list is the
  // frontend's copy of the backend's edit category (`approvals::category_for`).
  const EDITS = [
    "write",
    "edit",
    "delete_file",
    "move_file",
    "copy_file",
    "create_folder",
  ];
  if (!EDITS.includes(name)) return null;
  const a = (args ?? {}) as Record<string, unknown>;
  for (const key of ["to", "path"]) {
    const v = a[key];
    if (typeof v === "string" && v.trim()) return v.trim();
  }
  return null;
}

/**
 * Directories worth offering as a path rule, narrowest first: a write to
 * `src/components/Chat/ChatPanel.tsx` suggests its own folder, then its parent,
 * then the project.
 *
 * Narrowest first — and so pre-selected — because the broad end of this list is
 * a much larger grant than the broad end of a command list. "Anything under the
 * project" is a reasonable rule to *choose*; it is not a reasonable rule to
 * arrive at by pressing a button labelled "always".
 */
export function pathRulePrefixes(path: string): string[] {
  const unix = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const relative = !/^([a-zA-Z]:\/|\/|~)/.test(unix);
  const parts = unix.split("/").filter((p) => p && p !== ".");
  const out: string[] = [];
  // Drop the filename, then walk up. Three at most, for the same reason the
  // command list stops at three.
  for (let n = parts.length - 1; n >= 1 && out.length < 3; n--) {
    const dir = parts.slice(0, n).join("/");
    if (dir && dir !== "~") out.push(relative ? dir : (unix.startsWith("/") ? `/${dir}` : dir));
  }
  if (relative) out.push("{project}");
  return [...new Set(out)];
}

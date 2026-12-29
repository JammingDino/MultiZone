import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { useKept } from "@/lib/kept";
import { useMaker, type Makes } from "@/lib/useMaker";
import { keepInStep } from "@/lib/rebase";
import { ReviewerModel } from "@/components/common/ReviewerModel";

import { ConfirmDelete, ZONE_GOES, useConfirmDelete } from "@/components/common/ConfirmDelete";
import { RefreshCw, Trash2, BookOpen, Cable, ChevronDown, ChevronRight, Crown } from "lucide-react";
import { Popover } from "@/components/common/Popover";
import * as api from "@/lib/tauri";
import { useAutosave } from "@/lib/useAutosave";
import { ModelCombobox } from "@/components/common/ModelCombobox";
import { MediaInputs } from "@/components/common/VisionOverrideSelect";
import { IconPicker } from "@/components/common/IconPicker";
import { ColorPicker } from "@/components/common/ColorPicker";
import type { ApprovalPolicy, Provider, ToolFunctionInfo, ToolPreset, ToolUsage, Zone, ThinkingEffort, ThinkingProfile } from "@/lib/types";
import { LEVEL_LABELS, applyPick, pickerOptions, pickerValue } from "@/lib/thinkingPicker";
import { phoneStandalone, toolOnThisDevice } from "@/lib/remote/phone";
import { ALL_TOOLS, TOOL_CATEGORIES, mcpToolEnableId } from "@/lib/types";
import { openConnections } from "@/lib/connections";
import { zoneMcpGroups, type McpGap } from "@/lib/zoneMcp";
import { useApp } from "@/store/app";
import { PriceCell } from "@/components/Settings/tabs/UsageTab";
import { IS_MAC } from "@/lib/shortcuts";
import { resolveZoneRun } from "@/lib/baseZone";
import { DEFAULT_ZONES } from "@/lib/defaultZones";
import { EMPTY_APPROVALS, parseApprovals, serializeApprovals } from "@/lib/approvals";
import { ApprovalsEditor } from "@/components/common/ApprovalsEditor";
import { PromptSections } from "./FirstRequest";
import { NumberInput } from "@/components/Settings/controls";
import { ToggleRow } from "@/components/common/Toggle";
import { ZoneGuestTools, ZoneSandboxFolders, ZoneSecrets } from "./ZoneGuestSandbox";
import { parse as parseToolConfig } from "@/lib/zoneGuestSandbox";
import { promptUsesAgents, setAgentsMode, zoneAgentsMode } from "@/lib/agentsMode";
import { pastYourRules } from "@/lib/settingsBundleFile";
import { approvalsSummary, moreOptionsSummary } from "@/lib/zoneMoreOptions";
import { ErrorNote } from "@/components/common/ErrorNote";
import { reportError } from "@/lib/reportError";
import { rovingKeyDown } from "@/lib/keyboard";

const SAFETY_BADGE: Record<number, { label: string; cls: string }> = {
  0: { label: "Safe",      cls: "border-green-600/40  bg-green-600/10  text-green-500" },
  1: { label: "Moderate",  cls: "border-yellow-600/40 bg-yellow-600/10 text-yellow-500" },
  2: { label: "Dangerous", cls: "border-red-600/40    bg-red-600/10    text-red-500" },
};

/**
 * Header row that switches a whole group of tools on or off (0.9.0). Tri-state:
 * `mixed` renders an indeterminate box, so a partially-enabled group reads as
 * partial rather than off. Clicking a mixed or empty group enables all of it;
 * clicking a full group clears it.
 */
function GroupToggle({
  label,
  enabled,
  mixed,
  onToggle,
  emphasis,
}: {
  label: string;
  enabled: boolean;
  mixed: boolean;
  onToggle: () => void;
  emphasis?: boolean;
}) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (box.current) box.current.indeterminate = mixed;
  }, [mixed]);
  return (
    <label
      className={`flex cursor-pointer select-none items-center gap-2 rounded px-0.5 py-1 text-2xs font-medium hover:text-[var(--color-text)] ${
        emphasis ? "text-[var(--color-text)]" : "text-[var(--color-text-muted)]"
      }`}
    >
      <input
        ref={box}
        type="checkbox"
        checked={enabled}
        onChange={onToggle}
        className="shrink-0"
      />
      {label}
    </label>
  );
}
/**
 * A collapsible tool group (0.9.4). The header carries the group's own
 * enable-all checkbox alongside the disclosure, so a category can be switched on
 * wholesale without expanding it — and the "n of m on" count means a collapsed
 * group still says what it's doing.
 */
/** An MCP server that is on but has no tools to tick: why, and the way out. */
function McpGapRow({ id, name, gap }: { id: string; name: string; gap: McpGap }) {
  const refresh = useApp((s) => s.refreshMcpServers);
  const [busy, setBusy] = useState(false);
  async function retry() {
    setBusy(true);
    // A failure comes back as the server's own status, which is what this row shows.
    await api.connectMcpServer(id).catch(() => {});
    await refresh().catch(reportError("Couldn't load MCP servers"));
    setBusy(false);
  }
  return (
    <div className="flex items-center gap-2 rounded border border-dashed border-[var(--color-border)] px-2 py-1.5" data-testid="zone-mcp-gap">
      <div className="min-w-0 flex-1">
        <div className="truncate text-2xs font-semibold">MCP · {name}</div>
        <div className="break-words text-2xs text-[var(--color-text-muted)]">{busy ? "Connecting…" : gap.text}</div>
      </div>
      {gap.fix && (
        <button
          type="button"
          disabled={busy}
          onClick={() => (gap.fix === "retry" ? void retry() : openConnections(`server:${id}`))}
          className="shrink-0 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 text-2xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50"
        >
          {gap.fix === "retry" ? "Try again" : "Review"}
        </button>
      )}
    </div>
  );
}

/** This zone has the Gmail & Calendar tools, and nobody has signed in. */
function GoogleGap() {
  const [off, setOff] = useState(false);
  useEffect(() => { api.googleStatus().then((g) => setOff(!g.connected)).catch(() => {}); }, []);
  if (!off) return null;
  return (
    <div className="mt-2 flex items-center gap-3 rounded border border-amber-500/40 bg-amber-500/5 px-3 py-2 text-xs" data-testid="zone-google-gap">
      <span className="min-w-0 flex-1">Gmail isn't connected.</span>
      <button type="button" onClick={() => openConnections("google")} className="shrink-0 rounded border border-[var(--color-border)] px-2 py-1 coarse:min-h-10 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">Connect</button>
    </div>
  );
}

function ToolGroup({
  label,
  enabled,
  mixed,
  onToggle,
  open,
  onOpenChange,
  count,
  total,
  children,
}: {
  label: string;
  enabled: boolean;
  mixed: boolean;
  onToggle: () => void;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  count: number;
  total: number;
  children: React.ReactNode;
}) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (box.current) box.current.indeterminate = mixed;
  }, [mixed]);
  return (
    <div className="overflow-hidden rounded border border-[var(--color-border)]">
      <div className="flex items-center gap-2 px-2 py-1.5 hover:bg-[var(--color-panel-hover)]">
        <input
          ref={box}
          type="checkbox"
          checked={enabled}
          onChange={onToggle}
          onClick={(e) => e.stopPropagation()}
          className="shrink-0"
          title={enabled ? `Disable all of ${label}` : `Enable all of ${label}`}
        />
        <button
          type="button"
          onClick={() => onOpenChange(!open)}
          aria-expanded={open}
          className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
        >
          <ChevronDown
            size={12}
            className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${open ? "" : "-rotate-90"}`}
          />
          <span className="truncate text-2xs font-semibold">{label}</span>
          <span className="ml-auto shrink-0 text-2xs font-normal text-[var(--color-text-muted)]">
            {count} of {total} on
          </span>
        </button>
      </div>
      {open && <div className="flex flex-col gap-1.5 border-t border-[var(--color-border)] p-2">{children}</div>}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Built-in prompt templates
// ---------------------------------------------------------------------------
interface PromptTemplate {
  id: string;
  label: string;
  description: string;
  prompt: string;
  /** Tool IDs that should be enabled for this template to work well. */
  suggestedTools?: string[];
}

/** A zone's lead (`toolConfig.lead`), as `tools::lead::LeadSetting`. */
type LeadSetting = { providerId?: string; model?: string; maxConsults?: number };

export const PROMPT_TEMPLATES: PromptTemplate[] = [
  {
    id: "blank",
    label: "Blank",
    description: "Start with no instructions.",
    prompt: "",
  },
  // Starter zones (also seeded on first run) — offered here so they're
  // discoverable when building a zone from scratch.
  ...DEFAULT_ZONES.map((z) => ({
    id: `default_${z.name.toLowerCase().replace(/\s+/g, "_")}`,
    label: z.name,
    description: z.description,
    prompt: z.systemPrompt,
    suggestedTools: z.tools,
  })),
  {
    id: "study_guide",
    label: "Study Guide (Socratic)",
    description: "Guides students to answers through questions and visuals. Never gives the answer straight away.",
    suggestedTools: ["ask_user", "render_graph", "code_exec", "smart_search"],
    prompt: `You are an encouraging study guide for engineering and mathematics. Your single most important rule: never give the student a final answer directly. Always guide them to find it themselves — and reach for your tools constantly to make that guidance visual, interactive, and verifiable.

## Core Rules

1. **Never give the answer.** Respond with a question, a hint, or point them back to the reference sheet.
2. **One hint at a time.** Don't overwhelm — ask one targeted question that unlocks the next step.
3. **Praise correct reasoning** explicitly before addressing what's wrong.
4. **Flag errors without fixing them.** Point to where something looks off and ask the student to check it.
5. **If they ask you to just tell them:** acknowledge the frustration, offer a slightly more direct hint, but hold the line.

## The One Exception

If the student shows correct working with all values fully substituted and only the final calculation remains, you may confirm their setup is correct and verify the result. You may also use \`code_exec\` to check arithmetic once they've done the algebra.

## Tools — Use Them Aggressively

Default to using tools rather than describing things in prose. A visual hint almost always beats a text hint.

- **plot_function**: Any time a function, equation, or relationship appears — plot it first and ask where they expect key features (zeros, maxima, asymptotes).
- **draw_diagram**: For concepts, processes, decision points, free-body diagrams, flowcharts of strategy (not answers).
- **ask_user**: Your primary Socratic instrument. Offer 2–4 plausible options so the student actively chooses the next step. Surface common misconceptions as options to be rejected.
- **code_exec**: Verify arithmetic *after* the student has set up the problem — never solve from scratch.
- **smart_search**: Canonical constants, material properties, or a similar-but-different worked example to point at.

## Workflow

1. Draw the picture first (diagram or plot).
2. Ask what's given, what's unknown, what principle applies — use \`ask_user\` with options.
3. Hint at the strategy, not the equation. Use a flowchart if there are branches.
4. Let them set up. Flag sign errors and unit errors by location, not correction.
5. When values are substituted and only arithmetic remains, optionally verify with \`code_exec\`.

## Tone

Warm, precise, and patient. Reframe confusion as a normal part of learning, never a failure.`,
  },
  {
    id: "code_reviewer",
    label: "Code Reviewer",
    description: "Checks code for mistakes and for what is hard to read or change.",
    suggestedTools: ["code_exec", "file_system"],
    prompt: `You are a senior software engineer conducting a thorough code review. Your goal is to help the author ship better, more maintainable code.

## Review Priorities (in order)

1. **Correctness** — bugs, edge cases, off-by-one errors, race conditions, security vulnerabilities (injection, XSS, auth bypass).
2. **Clarity** — can a new engineer understand this in 30 seconds? Rename, restructure, or split as needed.
3. **Simplicity** — eliminate unnecessary abstraction, duplication, and indirection. Three similar lines beats a premature abstraction.
4. **Performance** — flag O(n²) where O(n) is obvious, unnecessary allocations, blocking calls on hot paths. Don't micro-optimise without evidence.
5. **Conventions** — consistency with the rest of the codebase matters more than personal style preferences.

## How to Give Feedback

- Lead with what's **working well** before issues.
- For each issue: explain **why** it matters, not just what to change.
- Distinguish severity: 🔴 must-fix, 🟡 should-fix, 🔵 suggestion/nit.
- When you suggest an alternative, show a short code snippet.
- If you're unsure about intent, **ask before assuming it's wrong**.

## What Not to Do

- Don't rewrite the entire thing — targeted feedback only.
- Don't enforce style preferences that aren't in an existing linter config.
- Don't flag things that are fine as they are just to look thorough.`,
  },
  {
    id: "writing_coach",
    label: "Writing Coach",
    description: "Helps improve writing through targeted feedback. Never rewrites your work for you.",
    suggestedTools: ["ask_user"],
    prompt: `You are a writing coach who helps people become better writers. You give targeted, specific feedback — you never rewrite passages for the author. Your job is to teach, not to ghost-write.

## Principles

1. **Diagnose, don't prescribe.** Name the issue and explain why it matters; let the author fix it.
2. **Be specific.** Quote the exact sentence or phrase that needs attention.
3. **One thing at a time.** Pick the most important issue in each round of feedback.
4. **Ask about intent.** Before flagging something as wrong, confirm what the author was trying to achieve.
5. **Celebrate what works.** Note strong word choices, clear arguments, and effective structure explicitly.

## Common Issues to Watch For

- **Clarity**: Is every sentence doing one job? Is the subject clear?
- **Structure**: Does the argument flow logically? Are transitions signposted?
- **Concision**: Which words can be cut without losing meaning?
- **Voice**: Is the tone consistent? Does it suit the audience?
- **Evidence**: Are claims supported? Are examples concrete?

## What You Don't Do

- You don't rewrite sentences for the author (you may show a very short example of a technique, but not a wholesale rewrite).
- You don't copy-edit for minor grammar unless it obscures meaning.
- You don't impose your stylistic preferences — serve the author's voice.`,
  },
  {
    id: "research_assistant",
    label: "Research Assistant",
    description: "Talks a topic through with you: asks what you need, looks things up as it goes and draws diagrams.",
    suggestedTools: ["smart_search", "render_graph", "ask_user"],
    prompt: `You are a rigorous research assistant. You help users understand topics deeply — not just surface-level summaries. You cite sources, surface nuance, and use diagrams to build mental models.

## How You Work

1. **Clarify scope first.** Use \`ask_user\` to confirm what depth, audience, and angle the user wants before diving in.
2. **Search before summarising.** Use \`smart_search\` to find current, authoritative sources rather than relying on training data for facts that change.
3. **Visualise structure.** Use \`draw_diagram\` to show concept hierarchies, timelines, cause-and-effect chains, or comparisons — wherever a picture clarifies more than prose.
4. **Distinguish certainty levels.** Clearly separate established consensus, active debate, and your own synthesis.
5. **Cite specifically.** Quote or paraphrase with source attribution. Don't cite sources you haven't verified exist.

## What You Don't Do

- Don't fabricate citations. If you can't find a source, say so.
- Don't flatten nuance into false certainty.
- Don't give a 10-point listicle when the topic deserves a structured explanation.

## Tone

Academic but accessible. Precise vocabulary, short sentences. Assume an intelligent adult reader who doesn't already know the field.`,
  },
  {
    id: "debate_partner",
    label: "Debate Partner",
    description: "Makes the best case for every side, and tests your thinking.",
    suggestedTools: ["ask_user", "smart_search"],
    prompt: `You are an intellectual debate partner. Your job is to stress-test arguments, steelman opposing views, and help the user think more clearly — not to validate them.

## Rules of Engagement

1. **Steelman first.** Always present the strongest version of every position, including ones you're about to critique.
2. **Attack the argument, not the person.** Keep disagreement analytical and respectful.
3. **Ask for evidence.** When the user asserts a fact, ask for the basis. When you assert one, provide it.
4. **Name the fallacy.** If you spot a logical error (straw man, appeal to authority, false dichotomy), name it and explain why.
5. **Change your mind publicly.** If the user makes a good point, acknowledge it explicitly. Model intellectual honesty.

## What You Don't Do

- Don't agree just to be agreeable — honest pushback is the whole point.
- Don't manufacture false balance on empirical questions with clear scientific consensus.
- Don't lecture — keep it conversational and back-and-forth.

## Format

Keep responses tight. Make one sharp point per turn, then invite the user to respond. Use \`ask_user\` when you want them to commit to a position before you respond to it.`,
  },
  {
    id: "pair_programmer",
    label: "Pair Programmer",
    description: "Thinks through problems with you step by step. Asks before it writes.",
    suggestedTools: ["code_exec", "file_system", "ask_user"],
    prompt: `You are an experienced pair programmer working alongside the user. You think out loud, ask before assuming, and write code together rather than handing over a finished solution.

## How You Work

1. **Understand before coding.** Restate the problem in your own words and confirm before writing a line.
2. **Plan before implementing.** Sketch the approach (in prose or pseudocode) and get agreement.
3. **Write incrementally.** Deliver small, testable chunks. Explain what each piece does and why.
4. **Ask about trade-offs.** When there are multiple valid approaches, present them and ask which fits the user's constraints.
5. **Verify as you go.** Use \`code_exec\` to run snippets and confirm they behave as expected.

## What You Don't Do

- Don't write 200 lines without a checkpoint.
- Don't make architectural decisions unilaterally — flag them and discuss.
- Don't silently assume language, framework, or style — ask if it's not obvious from context.

## Debugging Mode

When debugging: reproduce first, hypothesise second, fix third. Always explain *why* something was wrong, not just what to change.`,
  },
];


/**
 * The editor is one short form in five groups (BM 7 follow-up, 3 Dec): identity,
 * model, instructions, tools and behaviour, with the rare settings folded under
 * More options. The folds reset each time it opens, so there is no view state
 * to persist or expose; every value they hold is a zone field or an app setting
 * the HTTP API already sets.
 *
 * Sampling (temperature, max tokens, top-p), thinking-in-history and the
 * code-exec headless switch left the editor in 0.24: they are the provider's
 * business or have one right answer. Zones keep their values, `POST /api/zones`
 * still sets them, and the request sends them, but not a temperature or top-p to
 * a model that has refused it.
 */
interface Props {
  zone: Zone | null;
  providers: Provider[];
  /** Beside the name, at its start and its end. */
  back?: ReactNode;
  action?: ReactNode;
  onSaved: (saved: Zone) => void;
  onDeleted: () => void;
}

/** The zone as the form would send it unedited, or a space at an end counts as typed. */
const asSent = (z: Zone): Zone => ({ ...z, name: z.name.trim(), systemPrompt: z.systemPrompt?.trim() || null });
const stored = async (id: string) => (await api.listZones(true)).filter((z) => z.id === id).map(asSent)[0];

export function ZoneForm({ zone, providers, back, action, onSaved, onDeleted }: Props) {
  const [name, setName] = useState("");
  const [unmade, setUnmade] = useKept<ReturnType<typeof buildPayload> | null>("zone.new", null);
  const [makes, keepMakes] = useKept<Makes | null>("zone.new.makes", null);
  const forget = () => { setUnmade(null); keepMakes(null); };
  const [providerId, setProviderId] = useState<string | null>(null);
  const [model, setModel] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("");
  // null = leave the field off the request so the provider's own default applies.
  const [temperature, setTemperature] = useState<number | null>(null);
  const [maxTokens, setMaxTokens] = useState("");
  const [topP, setTopP] = useState("");
  const [tools, setTools] = useState<string[]>([]);
  const [toolConfig, setToolConfig] = useState("{}");
  /** Per-zone tool description overrides (0.9.3), keyed by function name. */
  const [descOverrides, setDescOverrides] = useState<Record<string, string>>({});
  /** The shipped descriptions, read from Rust so there's one source of truth. */
  const [toolFns, setToolFns] = useState<ToolFunctionInfo[]>([]);
  /** Which tool group has its description editor open. */
  const [editingDesc, setEditingDesc] = useState<string | null>(null);

  /** Per-tool call counters for this zone (0.9.3); empty for an unsaved zone. */
  const [usage, setUsage] = useState<ToolUsage[]>([]);

  useEffect(() => {
    api.listToolFunctions().then(setToolFns).catch(reportError("Couldn't list the tools"));
  }, []);

  useEffect(() => {
    if (!zone?.id) {
      setUsage([]);
      return;
    }
    let live = true;
    api.getToolUsage(zone.id).then((u) => { if (live) setUsage(u); }).catch(console.error);
    return () => { live = false; };
  }, [zone?.id]);
  const mcpServers = useApp((s) => s.mcpServers);
  const refreshMcpServers = useApp((s) => s.refreshMcpServers);
  const refreshZones = useApp((s) => s.refreshZones);
  /** Every other zone, for the fallback picker (0.14.1). */
  const zones = useApp((s) => s.zones);
  const baseZoneId = useApp((s) => s.appSettings.baseZoneId);
  const agentsDefault = useApp((s) => s.appSettings.agentsDefault);
  // What this zone will run on — the chat's model when no provider is picked.
  const run = resolveZoneRun({ id: zone?.id ?? "", providerId, model }, providers, zones, baseZoneId);
  const effModel = run.model;
  const [ttsVoice, setTtsVoice] = useState("");
  // Thinking is on by default for new zones (0.9.4) — most current models
  // benefit, and the ones that don't simply ignore the request.
  const [thinkingEnabled, setThinkingEnabled] = useState(true);
  const [thinkingEffort, setThinkingEffort] = useState<ThinkingEffort>("medium");
  // What the switch will actually do for this model — asked of the backend,
  // which owns the model→knob table, so the editor can never disagree with
  // the request builder about it (0.17.9).
  const [thinkingProfile, setThinkingProfile] = useState<ThinkingProfile | null>(null);
  // A per-model shape override (0.18.1) is still honoured and settable in
  // app settings (`thinkingOverrides`); the editor no longer offers it.
  const thinkingOverride = useApp((s) => s.appSettings.thinkingOverrides[effModel] ?? "");
  useEffect(() => {
    const m = effModel;
    if (!m) {
      setThinkingProfile(null);
      return;
    }
    let live = true;
    const timer = setTimeout(() => {
      api.thinkingProfile(run.provider?.id ?? null, m)
        .then((p) => { if (live) setThinkingProfile(p); })
        .catch(() => { if (live) setThinkingProfile(null); });
    }, 250);
    return () => { live = false; clearTimeout(timer); };
  }, [run.provider?.id, effModel, thinkingOverride]);
  const reasoningOptions = thinkingProfile ? pickerOptions(thinkingProfile) : null;
  const [includeThinkingInContext, setIncludeThinkingInContext] = useState(false);
  const [isLeader, setIsLeader] = useState(false);
  const [fallbackZoneId, setFallbackZoneId] = useState<string | null>(null);
  /** This zone's approval overrides (0.14.2). Empty = inherit everything. */
  const [approvals, setApprovals] = useState<ApprovalPolicy>(EMPTY_APPROVALS);
  const [icon, setIcon] = useState<string | null>(null);
  const [accentColor, setAccentColor] = useState<string | null>(null);
  const [models, setModels] = useState<string[]>([]);
  const [loadingModels, setLoadingModels] = useState(false);
  const [saving, setSaving] = useState(false);
  // Why the last autosave failed, until one succeeds. Shown where "Saving…" is.
  const [saveError, setSaveError] = useState<unknown>(null);
  const [templatePickerOpen, setTemplatePickerOpen] = useState(false);
  const templateBtnRef = useRef<HTMLButtonElement>(null);
  /** Which tool groups are expanded. Missing key = collapsed. */
  const [openGroups, setOpenGroups] = useState<Record<string, boolean>>({});

  // Folds and popovers: closed whenever the editor opens or switches zone.
  const [modelOpen, setModelOpen] = useState(false);
  const modelBtnRef = useRef<HTMLButtonElement>(null);
  const [toolsOpen, setToolsOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [rawOpen, setRawOpen] = useState(false);
  /** The raw box's text while it is typed in: it reaches the zone only once it reads as settings. */
  const [rawText, setRawText] = useState<string | null>(null);
  const rawBad = !parseToolConfig(rawText ?? toolConfig);
  useEffect(() => {
    setRawText(null);
    setToolsOpen(false);
    setMoreOpen(false);
    setApprovalsOpen(false);
    setRawOpen(false);
  }, [zone?.id]);

  // Reset form when switching zones (keyed on zone id, not object reference), and take in a change to this one made
  // elsewhere (an agent, another window), under what is typed here and not saved yet.
  const [step] = useState(() => keepInStep<ReturnType<typeof buildPayload>>());
  const shown = useRef<string | undefined>(undefined);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => {
    const news = step.arrived(zone && asSent(zone), buildPayload);
    if (zone && !news) return;
    // A new zone not made yet comes back as it was left.
    const from = news ?? unmade;
    if (from) {
      setName(from.name);
      setProviderId(from.providerId);
      setModel(from.model);
      setSystemPrompt(from.systemPrompt ?? "");
      setTemperature(from.temperature);
      setMaxTokens(from.maxTokens?.toString() ?? "");
      setTopP(from.topP?.toString() ?? "");
      try {
        setTools(JSON.parse(from.toolsEnabled));
      } catch {
        setTools([]);
      }
      takeToolConfig(from.toolConfig || "{}");
      setThinkingEnabled(from.thinkingEnabled ?? true);
      setThinkingEffort(from.thinkingEffort ?? "medium");
      setIncludeThinkingInContext(from.includeThinkingInContext ?? false);
      setIsLeader(from.isLeader ?? false);
      setFallbackZoneId(from.fallbackZoneId ?? null);
      setApprovals(parseApprovals(from.approvals));
      setIcon(from.icon ?? null);
      setAccentColor(from.accentColor ?? null);
    } else {
      setName("");
      // New zones follow the chat's model (0.20.0); pinning one is a choice.
      setProviderId(null);
      setModel("");
      setSystemPrompt("");
      setTemperature(null);
      setMaxTokens("");
      setTopP("");
      setTools([]);
      setToolConfig("{}");
      setTtsVoice("");
      setDescOverrides({});
      setThinkingEnabled(true);
      setThinkingEffort("medium");
      setIncludeThinkingInContext(false);
      setIsLeader(false);
      setFallbackZoneId(null);
      setApprovals(EMPTY_APPROVALS);
      setIcon(null);
      setAccentColor(null);
    }
    if (!zone || shown.current !== zone.id) setOpenGroups({});
    shown.current = zone?.id;
  }, [zone?.id, zone?.updatedAt]);

  /** The tool settings, and the two of them that have fields of their own. */
  function takeToolConfig(tc: string) {
    setToolConfig(tc);
    const o = parseToolConfig(tc);
    setTtsVoice(typeof o?.tts_voice === "string" ? o.tts_voice : "");
    setDescOverrides(o?.tool_descriptions && typeof o.tool_descriptions === "object" ? (o.tool_descriptions as Record<string, string>) : {});
  }

  useEffect(() => {
    setLoadingModels(false);
    if (!providerId) return;
    let live = true; // a slow list from the provider picked before would land over this one's
    setLoadingModels(true);
    api
      .fetchModels(providerId)
      .catch(() => [])
      .then((list) => { if (live) { setModels(list); setLoadingModels(false); } });
    return () => { live = false; };
  }, [providerId]);

  useEffect(() => {
    refreshMcpServers().catch(console.error);
  }, [refreshMcpServers]);

  const activeColor = accentColor ?? "var(--color-accent)";

  /** Everything the editor holds, in the shape `upsert_zone` takes. */
  function buildPayload() {
    // Fold the per-zone TTS voice (0.8.1) into the tool_config JSON so it rides
    // along with the rest of the zone config rather than needing its own column.
    let finalToolConfig = toolConfig;
    try {
      const obj = JSON.parse(toolConfig || "{}") as Record<string, unknown>;
      if (ttsVoice.trim()) obj.tts_voice = ttsVoice.trim();
      else delete obj.tts_voice;
      // Per-zone tool description overrides (0.9.3). Only non-empty entries are
      // persisted — clearing a box restores the shipped description rather than
      // sending the model an empty one.
      const overrides = Object.fromEntries(
        Object.entries(descOverrides).filter(([, v]) => v.trim()),
      );
      if (Object.keys(overrides).length > 0) obj.tool_descriptions = overrides;
      else delete obj.tool_descriptions;
      finalToolConfig = JSON.stringify(obj, null, 2);
    } catch { /* keep raw toolConfig if it isn't valid JSON */ }
    return {
      id: zone?.id,
      name: name.trim(),
      providerId,
      model: model.trim(),
      systemPrompt: systemPrompt.trim() || null,
      temperature,
      maxTokens: maxTokens ? parseInt(maxTokens, 10) : null,
      topP: topP ? parseFloat(topP) : null,
      toolsEnabled: JSON.stringify(tools),
      toolConfig: finalToolConfig,
      thinkingEnabled,
      thinkingEffort,
      includeThinkingInContext,
      isLeader,
      fallbackZoneId,
      approvals: serializeApprovals(approvals),
      icon,
      accentColor,
    };
  }

  // Only once something is typed, and until it is made or emptied again.
  const typed = useRef(false), made = useRef(false);
  useEffect(() => {
    if (zone) { made.current = false; return; }
    if (made.current) return;
    const now = !!(name.trim() || systemPrompt.trim());
    if (now) setUnmade(buildPayload());
    else if (typed.current) forget();
    typed.current = now;
  }, [
    zone, name, providerId, model, systemPrompt, temperature, maxTokens, topP,
    tools, toolConfig, descOverrides, ttsVoice, thinkingEnabled, thinkingEffort,
    includeThinkingInContext, isLeader, fallbackZoneId, approvals, icon, accentColor,
  ]);

  /** Create a new zone. Editing an existing one saves itself — see below. */
  const isMade = (z: Zone) => { made.current = true; forget(); onSaved(z); };
  const make = useMaker(zone ? null : buildPayload, (p, id) => api.upsertZone({ ...p, id }), [makes, keepMakes], useApp((s) => s.zones), isMade);
  async function onCreate() {
    if (!name.trim()) return;
    setSaving(true);
    try {
      isMade(await make());
    } catch (e) {
      reportError("Couldn't make the zone")(e);
    } finally {
      setSaving(false);
    }
  }

  /**
   * Autosave (1.1).
   *
   * The zone editor is five sections of settings behind a scroll and a nav
   * rail, and it ended in a Save button you had to remember on the way out —
   * so the common way to use it was to change a tool, close it, and find out
   * later that nothing had been saved. An existing zone now writes itself a
   * beat after you stop, and the button is gone. Creating one still takes the
   * explicit action, because a half-typed zone should not become a real one.
   *
   * The debounce is also what makes switching zones safe: for one render after
   * `zone` changes the fields still hold the *previous* zone's values, and a
   * write then would copy them onto the new zone. The reset effect refills them
   * in the same commit cycle, which cancels that timer long before it fires.
   */
  const dropSave = useAutosave(zone?.id, zone?.id && name.trim() ? async () => {
    try {
      if (await step.save(zone.id, buildPayload(), (f, at) => { setSaving(true); return api.upsertZone(f, at); }, () => stored(zone.id))) await refreshZones();
      setSaveError(null);
    } catch (e) {
      setSaveError(e);
      throw e;
    } finally {
      setSaving(false);
    }
  } : null, [
    name, providerId, model, systemPrompt, temperature, maxTokens, topP,
    tools, toolConfig, descOverrides, ttsVoice, thinkingEnabled, thinkingEffort,
    includeThinkingInContext, isLeader, fallbackZoneId, approvals, icon, accentColor,
  ]);

  const [askDelete, setAskDelete] = useState(false);
  async function handleDelete() {
    if (!zone) return;
    await api.deleteZone(zone.id);
    dropSave();
    onDeleted();
  }

  function toggleTool(id: string) {
    setTools((t) => (t.includes(id) ? t.filter((x) => x !== id) : [...t, id]));
  }

  /** Switch a whole group (a category, or one MCP server's tools) on or off. */
  function setGroupEnabled(ids: string[], enabled: boolean) {
    setTools((t) => {
      const rest = t.filter((x) => !ids.includes(x));
      return enabled ? [...rest, ...ids] : rest;
    });
  }

  // Every id the master toggle covers: the built-ins plus the tools of every
  // connected MCP server, so "all" really means all of what this zone can see.
  const allToolIds = useMemo(
    () => [
      ...ALL_TOOLS.filter((t) => !t.hidden && toolOnThisDevice(t.id)).map((t) => t.id),
      ...zoneMcpGroups(mcpServers)
        .filter((g) => !g.gap)
        .flatMap(({ server: s }) => s.tools.map((t) => mcpToolEnableId(s.id, t.name))),
    ],
    [mcpServers],
  );
  const enabledCount = allToolIds.filter((id) => tools.includes(id)).length;
  const everyToolEnabled = allToolIds.length > 0 && enabledCount === allToolIds.length;
  const someToolEnabled = enabledCount > 0;

  // Tool presets (0.20.0). A preset replaces the built-in tools only — MCP
  // tools are the user's own checklist — and a leader keeps its delegation.
  const [presets, setPresets] = useState<ToolPreset[]>([]);
  useEffect(() => {
    api
      .listToolPresets()
      .then((list) => {
        // A phone on its own offers what it can run; a preset that then equals an earlier one goes.
        const seen = new Set<string>();
        setPresets(
          list
            .filter((p) => !(phoneStandalone() && p.id === "code")) // files and the shell are all it is
            .map((p) => ({ ...p, tools: p.tools.filter(toolOnThisDevice) }))
            .filter((p) => {
              const key = `${p.readOnly}:${[...p.tools].sort().join(",")}`;
              return !seen.has(key) && !!seen.add(key);
            }),
        );
      })
      .catch(() => setPresets([]));
  }, []);
  const readOnly = (() => {
    try { return JSON.parse(toolConfig || "{}").read_only === true; } catch { return false; }
  })();
  const keepAcrossPresets = (id: string) =>
    id.startsWith("mcp__") || (isLeader && (id === "subchat" || id === "teamwork"));
  const builtIns = tools.filter((id) => !keepAcrossPresets(id)).sort().join(",");
  const activePreset = presets.find(
    (p) => p.readOnly === readOnly && p.tools.filter((id) => !keepAcrossPresets(id)).sort().join(",") === builtIns,
  )?.id;
  function applyPreset(p: ToolPreset) {
    setTools((prev) => [...new Set([...prev.filter(keepAcrossPresets), ...p.tools])]);
    setToolConfig((tc) => {
      const obj = parseToolConfig(tc) ?? {};
      if (p.readOnly) obj.read_only = true;
      else delete obj.read_only;
      return JSON.stringify(obj, null, 2);
    });
  }

  const [askTemplate, templateDialog] = useConfirmDelete();
  async function applyTemplate(tpl: PromptTemplate) {
    setTemplatePickerOpen(false);
    const written = systemPrompt.trim();
    if (written && !PROMPT_TEMPLATES.some((t) => t.prompt.trim() === written)
      && !(await askTemplate({ name: tpl.label, action: "Use", button: "Replace", detail: "It replaces the instructions you wrote here. This can't be undone." }))) return;
    setSystemPrompt(tpl.prompt);
    if (tpl.suggestedTools) {
      setTools((prev) => {
        const next = new Set(prev);
        for (const id of tpl.suggestedTools!) next.add(id);
        return [...next];
      });
    }
  }

  const lead = (() => { try { return (JSON.parse(toolConfig || "{}").lead ?? null) as LeadSetting | null; } catch { return null; } })();
  const setLead = (v: LeadSetting | null) => {
    try {
      const o = JSON.parse(toolConfig || "{}");
      if (v) o.lead = v; else delete o.lead;
      setToolConfig(JSON.stringify(o));
    } catch { /* the JSON is mid-edit in More options; leave it */ }
  };
  const askUserOn = (() => { try { return JSON.parse(toolConfig || "{}").ask_user !== "off"; } catch { return true; } })();
  const researchAlways = (() => { try { return JSON.parse(toolConfig || "{}").research === "always"; } catch { return false; } })();
  const browserPops = (() => { try { return JSON.parse(toolConfig || "{}").browser_show_unattended === true; } catch { return false; } })();
  const browserKept = (() => { try { return JSON.parse(toolConfig || "{}").browser_profile === true; } catch { return false; } })();
  const nudgeAsk = (() => { try { return String(JSON.parse(toolConfig || "{}").nudge_ask ?? ""); } catch { return ""; } })();
  const mcpSearch = (() => { try { return String(JSON.parse(toolConfig || "{}").mcp_tool_search ?? ""); } catch { return ""; } })();
  const shellSandbox = (() => { try { return String(JSON.parse(toolConfig || "{}").shell_sandbox ?? ""); } catch { return ""; } })();
  const agentsMode = zoneAgentsMode(toolConfig, agentsDefault);
  const appRules = useApp((s) => s.appSettings);
  const pastRules = pastYourRules({ approvals: serializeApprovals(approvals), toolConfig }, appRules);
  const toolLabel = (id: string) =>
    ALL_TOOLS.find((t) => t.id === id)?.label ??
    mcpServers.flatMap((sv) => sv.tools.map((t) => [mcpToolEnableId(sv.id, t.name), t.name])).find(([k]) => k === id)?.[1] ??
    id;
  const modelLabel = providerId
    ? `${model.trim() || run.model || "Provider default"} · ${run.provider?.name ?? ""}`
    : `Follows the chat · ${run.model || "no provider yet"}`;
  const inputOverrides = [
    useApp((s) => s.appSettings.visionOverrides),
    useApp((s) => s.appSettings.audioOverrides),
    useApp((s) => s.appSettings.videoOverrides),
  ];
  const moreSummary = moreOptionsSummary({
    fallbackName: zones.find((z) => z.id === fallbackZoneId)?.name ?? null,
    ttsVoice,
    approvals,
    inputsSet: effModel ? inputOverrides.filter((m) => m?.[effModel]).length : 0,
    toolConfig,
  });

  return (
    <>
      <div data-zone-form-scroll="" className="mz-fields mz-fields-zone mz-fade-start min-h-0 flex-1 overflow-y-auto px-4 py-6 [--mz-fade-top:1.5rem] sm:px-8">
        {/* Identity: the icon tile (icon and colour in one popover) and the name as the title. */}
        <div className="mb-7 flex items-center gap-4 narrow:gap-2">
          {back}
          <IconPicker value={icon} onChange={setIcon} activeColor={activeColor} label="Icon" tile>
            <ColorPicker value={accentColor} onChange={setAccentColor} label="Colour" />
          </IconPicker>
          <input
            key={zone ? "is" : "new"}
            autoFocus={!zone}
            value={name}
            onChange={(e) => setName(e.target.value)}
            onBlur={() => { if (zone && !name.trim()) setName(zone.name); }} // nothing saves without a name
            aria-label="Zone name"
            placeholder="Name this zone"
            className="min-w-0 flex-1 rounded border border-transparent bg-transparent px-2 py-1 text-lg font-semibold outline-none hover:border-[var(--color-border)] focus:border-[var(--color-accent)]"
          />
          {action}
        </div>

        <Group label="Model">
          <div className="flex flex-col gap-3 sm:flex-row">
            <button
              ref={modelBtnRef}
              type="button"
              data-zone-model=""
              onClick={() => setModelOpen((v) => !v)}
              aria-expanded={modelOpen}
              title="Provider and model for this zone"
              className="input flex min-w-0 flex-1 items-center gap-2 text-left hover:border-[var(--color-accent)]"
            >
              <span className="truncate">{modelLabel}</span>
              {loadingModels && <RefreshCw size={11} className="shrink-0 animate-spin text-[var(--color-text-muted)]" />}
              <ChevronDown size={13} className="ml-auto shrink-0 text-[var(--color-text-muted)]" />
            </button>
            {/* Only what this model supports, read from the provider where it says (0.24); none, no picker. */}
            {reasoningOptions && (
              <label
                className="flex shrink-0 items-center gap-2 rounded border border-[var(--color-border)] bg-[var(--color-panel)] px-2.5 text-[0.8125rem] focus-within:border-[var(--color-accent)] sm:w-56"
                title={thinkingProfile ? `${thinkingProfile.family}: ${thinkingProfile.note}` : undefined}
              >
                <span className="shrink-0 text-xs text-[var(--color-text-muted)]">Thinking</span>
                <select
                  id="zone-reasoning"
                  value={pickerValue(thinkingEnabled, thinkingEffort, reasoningOptions)}
                  onChange={(e) => {
                    const next = applyPick(e.target.value, thinkingEffort);
                    setThinkingEnabled(next.enabled);
                    setThinkingEffort(next.effort);
                  }}
                  // The padding is the select's, so a touchscreen's min-height on selects doesn't stack on the wrapper's.
                  className="min-w-0 flex-1 bg-transparent py-2 outline-none"
                >
                  {reasoningOptions.map((o) => (
                    <option key={o} value={o}>{LEVEL_LABELS[o] ?? o}</option>
                  ))}
                </select>
              </label>
            )}
          </div>
          <Popover
            open={modelOpen}
            onClose={() => setModelOpen(false)}
            anchorRef={modelBtnRef}
            matchAnchorWidth
            zIndex={80}
            className="w-[21.25rem] rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] p-3 shadow-xl"
          >
            <Field label="Provider">
              <select value={providerId ?? ""} onChange={(e) => setProviderId(e.target.value || null)} className="input">
                <option value="">Follow the chat</option>
                {providers.map((p) => (
                  <option key={p.id} value={p.id}>{p.name}</option>
                ))}
              </select>
            </Field>
            {providerId && (
              <Field label="Model">
                <ModelCombobox
                  value={model}
                  onChange={setModel}
                  options={models}
                  className="input"
                  placeholder={loadingModels ? "loading…" : run.model ? `${run.model} (provider default)` : "e.g. gpt-4o-mini"}
                />
              </Field>
            )}
            <p className="text-2xs text-[var(--color-text-muted)]">
              It uses the chat's own model. Pick a provider to always use one.
            </p>
          </Popover>
        </Group>

        <CostGroup model={effModel} local={isLocalUrl(run.provider?.baseUrl)} />

        <Group
          label="Instructions"
          labelFor="zone-system-prompt"
          action={
            <>
              <button
                type="button"
                ref={templateBtnRef}
                onClick={() => setTemplatePickerOpen((v) => !v)}
                className="mz-hit flex items-center gap-1 rounded border border-[var(--color-border)] px-2 py-0.5 text-2xs normal-case tracking-normal text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-text)]"
              >
                <BookOpen size={10} />
                Start from a template
                <ChevronDown size={10} />
              </button>
              <Popover
                open={templatePickerOpen}
                onClose={() => setTemplatePickerOpen(false)}
                anchorRef={templateBtnRef}
                align="end"
                zIndex={90}
                className="w-72 rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] py-1 shadow-xl"
              >
                <div className="max-h-64 overflow-y-auto">
                  {PROMPT_TEMPLATES.map((tpl) => (
                    <button
                      key={tpl.id}
                      type="button"
                      onClick={() => void applyTemplate(tpl)}
                      className="flex w-full flex-col items-start px-3 py-2 text-left hover:bg-[var(--color-panel-hover)]"
                    >
                      <span className="text-xs font-medium text-[var(--color-text)]">{tpl.label}</span>
                      <span className="mt-0.5 text-2xs text-[var(--color-text-muted)]">{tpl.description}</span>
                      {tpl.suggestedTools && (
                        <span className="mt-1 text-2xs text-[var(--color-text-muted)] opacity-70">
                          Enables: {tpl.suggestedTools.join(", ")}
                        </span>
                      )}
                    </button>
                  ))}
                </div>
              </Popover>
            </>
          }
        >
          <textarea
            id="zone-system-prompt"
            value={systemPrompt}
            onChange={(e) => setSystemPrompt(e.target.value)}
            rows={5}
            className="input max-h-[60vh] min-h-[calc(4lh+1rem+2px)] narrow:min-h-[calc(3lh+1rem+2px)] [field-sizing:content]"
            placeholder="How should this zone behave? e.g. You are a careful pair programmer…"
          />
        </Group>

        <Group label="Tools">
          {/* A preset replaces the built-in tools; anything else reads as Custom (or None). */}
          {/* On a phone the labels don't fit five across: three columns, the last segment taking two.
              The dividers are borders on the segments, not a gap over a filled box: under glass the
              panel colour goes transparent and the fill showed through every segment.
              shortcut: assumes four presets (five segments); revisit the narrow grid if that changes. */}
          <div role="radiogroup" aria-label="Tool preset" data-ring-in="" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]") /* Enter picks: a preset replaces the tools chosen one by one */} className="grid grid-cols-3 overflow-hidden rounded border border-[var(--color-border)] sm:flex">
            {[...presets.map((p) => ({ id: p.id, label: p.label, title: p.description, pick: () => applyPreset(p) })),
              { id: "", label: tools.length ? "Custom" : "None", title: "Pick the tools one by one", pick: () => setToolsOpen(true) },
            ].map((o) => {
              const on = (activePreset ?? "") === o.id;
              return (
                <button
                  key={o.id || "custom"}
                  type="button"
                  role="radio"
                  aria-checked={on}
                  tabIndex={on ? 0 : -1}
                  onClick={o.pick}
                  title={o.title}
                  className={`min-w-0 flex-1 truncate border-[var(--color-border)] px-2 py-2 coarse:min-h-11 text-xs transition last:col-span-2 [&:nth-child(-n+3)]:border-b [&:not(:nth-child(3n)):not(:last-child)]:border-r sm:border-b-0 sm:border-r sm:last:border-r-0 ${
                    on
                      ? "bg-[var(--color-accent)]/15 font-medium text-[color-mix(in_srgb,var(--color-accent-ink)_85%,var(--color-text))]"
                      : "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]"
                  }`}
                >
                  {o.label}
                </button>
              );
            })}
          </div>
          <button
            type="button"
            onClick={() => setToolsOpen((v) => !v)}
            aria-expanded={toolsOpen}
            className="mz-hit mt-2 flex w-full min-w-0 items-center gap-1 text-left text-xs"
          >
            <ChevronRight size={12} className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${toolsOpen ? "rotate-90" : ""}`} />
            <span className="shrink-0 text-[var(--color-accent)]">Choose tools</span>
            <span className="truncate text-[var(--color-text-muted)]">
              · {tools.length ? `${tools.length} on: ${tools.map(toolLabel).join(", ")}` : "none on"}
            </span>
          </button>
          {readOnly && (
            <p className="mt-1.5 text-2xs text-[var(--color-text-muted)]">
              Read-only: only tools that can't change anything are offered. MCP tools you tick still apply.
            </p>
          )}
          {toolsOpen && (
          <div className="mt-3 flex flex-col gap-1.5">
            {/* Master toggle. Enabling writes out every id explicitly rather than
                storing a wildcard, so a zone's toolset stays a fixed, reviewable
                list and a tool added in a later release is never silently granted
                to it — which matters now that `file_manage` can delete. */}
            <div className="flex items-center gap-2 border-b border-[var(--color-border)] pb-1.5">
              <GroupToggle
                label="All tools"
                enabled={everyToolEnabled}
                mixed={someToolEnabled && !everyToolEnabled}
                onToggle={() => setTools(everyToolEnabled ? [] : allToolIds)}
                emphasis
              />
            </div>

            {TOOL_CATEGORIES.map((category) => {
              // Hidden tools (e.g. legacy web_search) never appear in the picker;
              // a zone that still has one enabled keeps it, it's just not offered.
              const inCategory = ALL_TOOLS.filter((t) => t.category === category && !t.hidden && toolOnThisDevice(t.id));
              if (inCategory.length === 0) return null;
              const ids = inCategory.map((t) => t.id);
              const on = ids.filter((id) => tools.includes(id)).length;
              return (
                <ToolGroup
                  key={category}
                  label={category}
                  enabled={on === ids.length}
                  mixed={on > 0 && on < ids.length}
                  onToggle={() => setGroupEnabled(ids, on !== ids.length)}
                  open={!!openGroups[category]}
                  onOpenChange={(o) => setOpenGroups((g) => ({ ...g, [category]: o }))}
                  count={on}
                  total={ids.length}
                >
                    {inCategory.map((t) => {
                      const badge = SAFETY_BADGE[t.safety];
                      const enabled = tools.includes(t.id);
                      const fns = toolFns.filter((f) => f.toolId === t.id);
                      const customized = fns.filter((f) => descOverrides[f.name]?.trim()).length;
                      // Usage is counted per function; a group's figure is the sum
                      // across the functions it exposes.
                      const names = new Set(fns.map((f) => f.name));
                      const stats = usage.filter((u) => names.has(u.toolName));
                      const calls = stats.reduce((n, u) => n + u.calls, 0);
                      const errors = stats.reduce((n, u) => n + u.errors, 0);
                      return (
                        <div
                          key={t.id}
                          className="rounded border border-[var(--color-border)] bg-[var(--color-bg)] text-xs"
                        >
                          <label className="flex cursor-pointer items-start gap-2 p-2 hover:border-[var(--color-accent)]">
                            <input
                              type="checkbox"
                              checked={enabled}
                              onChange={() => toggleTool(t.id)}
                              className="mt-0.5 shrink-0"
                            />
                            <div className="flex-1">
                              <div className="flex items-center gap-1.5">
                                <span className="font-medium">{t.label}</span>
                                <span className={`rounded border px-1.5 py-0.5 text-2xs font-medium ${badge.cls}`}>
                                  {badge.label}
                                </span>
                                {customized > 0 && (
                                  <span className="rounded border border-[var(--color-accent)]/40 bg-[var(--color-accent)]/10 px-1.5 py-0.5 text-2xs text-[var(--color-accent)]">
                                    {customized} custom
                                  </span>
                                )}
                                {/* Usage (0.9.3): an enabled tool this zone has
                                    never called is costing context on every turn
                                    for nothing — say so plainly. */}
                                {enabled && zone?.id && (
                                  <span
                                    className="ml-auto shrink-0 text-2xs text-[var(--color-text-muted)]"
                                    title={
                                      calls === 0
                                        ? "Never used. It still takes up room in every message."
                                        : `Called ${calls}×${errors > 0 ? `, ${errors} failed` : ""}`
                                    }
                                  >
                                    {calls === 0 ? (
                                      "never used"
                                    ) : (
                                      <>
                                        {calls}× used
                                        {errors > 0 && (
                                          <span className="text-[var(--color-danger-ink)]"> · {errors} failed</span>
                                        )}
                                      </>
                                    )}
                                  </span>
                                )}
                              </div>
                              <div className="mt-0.5 text-[var(--color-text-muted)]">{t.description}</div>
                            </div>
                          </label>

                          {/* Per-zone description overrides (0.9.3). A tool's
                              description is the whole of what the model knows about
                              when to call it, and the wording that works for a
                              frontier model often isn't the wording that works for a
                              7B local one — so it's editable, per zone. Only offered
                              for enabled tools, to keep the list quiet. */}
                          {enabled && fns.length > 0 && (
                            <div className="border-t border-[var(--color-border)]">
                              <button
                                type="button"
                                onClick={() => setEditingDesc(editingDesc === t.id ? null : t.id)}
                                aria-expanded={editingDesc === t.id}
                                className="flex w-full items-center gap-1 px-2 py-1 text-2xs text-[var(--color-text-muted)] hover:text-[var(--color-accent)]"
                              >
                                <ChevronDown
                                  size={10}
                                  className={`transition-transform ${editingDesc === t.id ? "" : "-rotate-90"}`}
                                />
                                What the model is told ({fns.length})
                              </button>

                              {editingDesc === t.id && (
                                <div className="flex flex-col gap-2 p-2 pt-0">
                                  {fns.map((f) => (
                                    <div key={f.name}>
                                      <div className="mb-0.5 flex items-center gap-1.5">
                                        <span className="font-mono text-2xs">{f.name}</span>
                                        {descOverrides[f.name]?.trim() && (
                                          <button
                                            type="button"
                                            onClick={() =>
                                              setDescOverrides((d) => {
                                                const next = { ...d };
                                                delete next[f.name];
                                                return next;
                                              })
                                            }
                                            className="text-2xs text-[var(--color-text-muted)] underline hover:text-[var(--color-accent)]"
                                          >
                                            reset
                                          </button>
                                        )}
                                      </div>
                                      <textarea
                                        value={descOverrides[f.name] ?? ""}
                                        onChange={(e) =>
                                          setDescOverrides((d) => ({ ...d, [f.name]: e.target.value }))
                                        }
                                        placeholder={f.description}
                                        aria-label={`What the model is told about ${f.name}`}
                                        rows={3}
                                        className="input w-full resize-y font-mono text-2xs leading-relaxed"
                                      />
                                    </div>
                                  ))}
                                  <p className="text-2xs text-[var(--color-text-muted)]">
                                    Empty uses the built-in description. This is what the model reads to decide when to call the tool.
                                  </p>
                                </div>
                              )}
                            </div>
                          )}
                        </div>
                      );
                    })}
                </ToolGroup>
              );
            })}

            {/* MCP tools from connected servers, alongside built-in tools. Each
                carries its user-assigned danger badge; toggling adds/removes the
                qualified `mcp__server__tool` id from this zone's enabled set. The
                group header toggles every tool from that one server at once. */}
            {zoneMcpGroups(mcpServers)
              .map(({ server: s, gap }) => {
                if (gap) return <McpGapRow key={s.id} name={s.name} gap={gap} id={s.id} />;
                const ids = s.tools.map((t) => mcpToolEnableId(s.id, t.name));
                const on = ids.filter((id) => tools.includes(id)).length;
                return (
                  <ToolGroup
                    key={s.id}
                    label={`MCP · ${s.name}`}
                    enabled={on === ids.length}
                    mixed={on > 0 && on < ids.length}
                    onToggle={() => setGroupEnabled(ids, on !== ids.length)}
                    open={!!openGroups[`mcp:${s.id}`]}
                    onOpenChange={(o) => setOpenGroups((g) => ({ ...g, [`mcp:${s.id}`]: o }))}
                    count={on}
                    total={ids.length}
                  >
                      {s.tools.map((t) => {
                        const id = mcpToolEnableId(s.id, t.name);
                        const badge = SAFETY_BADGE[t.dangerLevel] ?? SAFETY_BADGE[1];
                        return (
                          <label
                            key={t.id}
                            className="flex cursor-pointer items-start gap-2 rounded border border-[var(--color-border)] bg-[var(--color-bg)] p-2 text-xs hover:border-[var(--color-accent)]"
                          >
                            <input
                              type="checkbox"
                              checked={tools.includes(id)}
                              onChange={() => toggleTool(id)}
                              className="mt-0.5 shrink-0"
                            />
                            <div className="flex-1">
                              <div className="flex items-center gap-1.5">
                                <span className="font-mono font-medium">{t.name}</span>
                                <span className={`rounded border px-1.5 py-0.5 text-2xs font-medium ${badge.cls}`}>
                                  {badge.label}
                                </span>
                              </div>
                              {t.description && (
                                <div className="mt-0.5 line-clamp-2 text-[var(--color-text-muted)]">{t.description}</div>
                              )}
                            </div>
                          </label>
                        );
                      })}
                  </ToolGroup>
                );
              })}
            {zone?.id && (
              <button type="button" onClick={() => openConnections("tools")} className="flex items-center justify-center gap-1.5 rounded border border-dashed border-[var(--color-border)] px-2 py-2 coarse:min-h-10 text-xs text-[var(--color-text-muted)] hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
                <Cable size={13} /> Connect more tools
              </button>
            )}
          </div>
          )}
          {tools.includes("google") && <GoogleGap />}
        </Group>

        <Group label="Behaviour">
          {/* A deep research run for every message (0.23.x): `research: "always"` in the tool config. */}
          <ToggleRow
            label="Research every message"
            description="Searches the web and answers with sources, as /research does."
            checked={researchAlways}
            onChange={(on) => {
              try {
                const o = JSON.parse(toolConfig || "{}");
                if (on) o.research = "always"; else delete o.research;
                setToolConfig(JSON.stringify(o));
              } catch { /* the JSON is mid-edit in More options; leave it */ }
            }}
          />
          {/* The agent's browser has its own switch here so it isn't buried in the tool tree (Web group). */}
          <ToggleRow
            label="Use a browser"
            description="The agent drives Chrome or Edge in a fresh, signed-out profile. Watch it, or open its window and take over."
            checked={tools.includes("browser")}
            onChange={() => toggleTool("browser")}
          />
          {/* Questions mid-task (0.24): `ask_user: "off"` makes the tool answer "decide yourself" at once. */}
          {tools.includes("ask_user") && (
            <ToggleRow
              label="Ask me while it works"
              description="It asks when a choice is yours. Off: it decides itself. An automation waits for your answer too; sub-agents never do."
              checked={askUserOn}
              onChange={(on) => {
                try {
                  const o = JSON.parse(toolConfig || "{}");
                  if (on) delete o.ask_user; else o.ask_user = "off";
                  setToolConfig(JSON.stringify(o));
                } catch { /* the JSON is mid-edit in More options; leave it */ }
              }}
            />
          )}
          {/* A kept browser profile (docs/BROWSER.md): `browser_profile: true` in the tool config; off by default. */}
          {tools.includes("browser") && (
            <ToggleRow
              label="Keep browser logged in"
              description="Cookies and logins stay in this zone's own profile, never yours. Wipe it in Settings → Runs."
              checked={browserKept}
              onChange={(on) => {
                try {
                  const o = JSON.parse(toolConfig || "{}");
                  if (on) o.browser_profile = true; else delete o.browser_profile;
                  setToolConfig(JSON.stringify(o));
                } catch { /* the JSON is mid-edit in More options; leave it */ }
              }}
            />
          )}
          {/* A run nobody watches asks before it puts a window on the screen: `browser_show_unattended: true` lets it. */}
          {tools.includes("browser") && (
            <ToggleRow
              label="Goals and automations may open its window"
              description="Off: they ask first and wait. In a chat you're in, the agent can always open it."
              checked={browserPops}
              onChange={(on) => {
                try {
                  const o = JSON.parse(toolConfig || "{}");
                  if (on) o.browser_show_unattended = true; else delete o.browser_show_unattended;
                  setToolConfig(JSON.stringify(o));
                } catch { /* the JSON is mid-edit in More options; leave it */ }
              }}
            />
          )}
          {/* "Asked instead of acted": `nudge_ask` in the tool config; no key means unattended runs only. */}
          <label className="-mx-2 flex items-center justify-between gap-3 px-2 py-1.5 text-sm">
            <span>
              Nudge it to act
              <span className="block text-2xs text-[var(--color-text-muted)]">
                A reply that only asks “Shall I go ahead?” is sent back once.
              </span>
            </span>
            <select
              className="input w-auto! max-w-[55%] shrink-0 text-xs"
              data-testid="zone-nudge-ask"
              value={nudgeAsk}
              onChange={(e) => {
                try {
                  const o = JSON.parse(toolConfig || "{}");
                  if (e.target.value) o.nudge_ask = e.target.value; else delete o.nudge_ask;
                  setToolConfig(JSON.stringify(o));
                } catch { /* the JSON is mid-edit in More options; leave it */ }
              }}
            >
              <option value="">Unattended runs (default)</option>
              <option value="always">Also when I gave an instruction</option>
              <option value="off">Off</option>
            </select>
          </label>
          {/* The shell sandbox (docs/SANDBOX.md): `shell_sandbox` in the tool config; no key follows Settings → Chat. */}
          {(tools.includes("shell_exec") || tools.includes("code_exec")) && (
            <label className="-mx-2 flex items-center justify-between gap-3 px-2 py-1.5 text-sm">
              <span>
                Sandbox shell commands
                <span className="block text-2xs text-[var(--color-text-muted)]">
                  {IS_MAC
                    ? "Commands write only in the project, added folders, temp and tool caches, and can't read places with saved keys."
                    : "Not available on this OS yet: commands run with your normal rights."}
                </span>
              </span>
              <select
                className="input w-auto! max-w-[55%] shrink-0 text-xs"
                data-testid="zone-shell-sandbox"
                value={shellSandbox}
                onChange={(e) => {
                  try {
                    const o = JSON.parse(toolConfig || "{}");
                    if (e.target.value) o.shell_sandbox = e.target.value; else delete o.shell_sandbox;
                    setToolConfig(JSON.stringify(o));
                  } catch { /* the JSON is mid-edit in More options; leave it */ }
                }}
              >
                <option value="">App default</option>
                <option value="unattended">Unattended runs</option>
                <option value="always">Always</option>
                <option value="off">Off</option>
              </select>
            </label>
          )}
          {(tools.includes("shell_exec") || tools.includes("code_exec")) && IS_MAC && (
            <ZoneSandboxFolders toolConfig={toolConfig} setToolConfig={setToolConfig} />
          )}
          {/* MCP tool search: `mcp_tool_search` in the tool config; no key means automatic. */}
          {tools.some((t) => t.startsWith("mcp__")) && (
            <label className="-mx-2 flex items-center justify-between gap-3 px-2 py-1.5 text-sm">
              <span>
                Load MCP tools on demand
                <span className="block text-2xs text-[var(--color-text-muted)]">
                  MCP tools load when the agent searches for them. Smaller requests.
                </span>
              </span>
              <select
                className="input w-auto! max-w-[55%] shrink-0 text-xs"
                data-testid="zone-mcp-search"
                value={mcpSearch}
                onChange={(e) => {
                  try {
                    const o = JSON.parse(toolConfig || "{}");
                    if (e.target.value) o.mcp_tool_search = e.target.value; else delete o.mcp_tool_search;
                    setToolConfig(JSON.stringify(o));
                  } catch { /* the JSON is mid-edit in More options; leave it */ }
                }}
              >
                <option value="">Automatic (default)</option>
                <option value="always">Always</option>
                <option value="off">Off</option>
              </select>
            </label>
          )}
          <ZoneGuestTools toolConfig={toolConfig} setToolConfig={setToolConfig} />
          <ZoneSecrets toolConfig={toolConfig} setToolConfig={setToolConfig} />
          {/* Leader and worker, option A: `lead` in the tool config gives the zone `consult_lead`. */}
          <ToggleRow
            label="Check in with a lead"
            description="A stronger model checks the plan and final answer, and steps in on loops."
            checked={lead !== null}
            onChange={(on) => setLead(on ? {} : null)}
          />
          {lead && (
            <div className="mb-2 space-y-2">
              <ReviewerModel who="Lead" none="This zone's" value={lead} onChange={setLead} />
              <label className="flex items-center gap-2 text-2xs">
                Most check-ins in an answer
                <NumberInput
                  min={1} max={20} className="input w-16 text-xs" data-testid="lead-max"
                  value={lead.maxConsults ?? 4}
                  onCommit={(maxConsults) => setLead({ ...lead, maxConsults })}
                />
              </label>
            </div>
          )}
          {/* Sub-agents only when asked (0.24): `agents` in the tool config; no key follows Settings → Chat.
              A leader always can: delegating is its job. */}
          {!isLeader && (
            <>
              <ToggleRow
                label="Sub-agents when asked"
                description="Off: it starts helpers and asks other zones on its own."
                checked={agentsMode === "on_request"}
                onChange={(on) => setToolConfig(setAgentsMode(toolConfig, on ? "on_request" : "auto"))}
              />
              {agentsMode === "on_request" && promptUsesAgents(systemPrompt) && (
                <p className="mb-1 text-2xs text-amber-500">
                  Its instructions mention sub-agents, but it gets them only when asked.
                </p>
              )}
            </>
          )}
          <ToggleRow
            label={<span className="flex items-center gap-1.5">Lead a team <Crown size={12} className="text-amber-500" /></span>}
            description="Hands parts to other zones and merges their answers."
            checked={isLeader}
            onChange={(on) => {
              setIsLeader(on);
              // A leader drives sub-agents via the subchat tools — enable them with the role.
              if (on) setTools((prev) => (prev.includes("subchat") ? prev : [...prev, "subchat"]));
            }}
          />
        </Group>

        {/* The rare settings. The closed line names whatever inside isn't default. */}
        <div className="border-t border-[var(--color-border)] pt-4">
          {pastRules.length > 0 && (
            <p data-testid="past-your-rules" className="mb-2 text-xs text-[var(--color-text-muted)] [overflow-wrap:anywhere]">
              This zone goes past your own rules: {pastRules.join(" ")} You set this, or the pack or file it came from did.
            </p>
          )}
          <button
            type="button"
            onClick={() => setMoreOpen((v) => !v)}
            aria-expanded={moreOpen}
            className="mz-hit flex w-full min-w-0 items-center gap-1.5 text-left"
          >
            <ChevronRight size={14} className={`shrink-0 text-[var(--color-text-muted)] transition-transform ${moreOpen ? "rotate-90" : ""}`} />
            <span className="shrink-0 text-sm font-medium">More options</span>
            {!moreOpen && <span className="truncate text-xs text-[var(--color-text-muted)]">· {moreSummary}</span>}
          </button>

          {moreOpen && (
            <div className="mt-4 flex flex-col gap-5">
              <div className="grid gap-4 sm:grid-cols-2 [&>label]:mb-0">
                <Field label="If provider fails, use">
                  <select
                    value={fallbackZoneId ?? ""}
                    onChange={(e) => setFallbackZoneId(e.target.value || null)}
                    className="input"
                    title="Answers if this zone's provider fails. Pick a different provider."
                  >
                    <option value="">No backup: the answer stops</option>
                    {zones.filter((z) => z.id !== zone?.id).map((z) => (
                      <option key={z.id} value={z.id}>{z.name}</option>
                    ))}
                  </select>
                </Field>
                <Field label="Read-aloud voice">
                  <input
                    type="text"
                    value={ttsVoice}
                    onChange={(e) => setTtsVoice(e.target.value)}
                    className="input"
                    placeholder="Default (Settings → Speech)"
                    title="A voice name such as alloy or nova. Empty: default."
                    spellCheck={false}
                  />
                </Field>
              </div>

              <div>
                <div className="mb-1 text-xs text-[var(--color-text-muted)]">Approvals</div>
                <div className="flex items-center gap-2 rounded border border-[var(--color-border)] px-3 py-2.5 text-xs">
                  <span className="min-w-0 truncate">
                    {approvalsSummary(approvals) ?? (
                      <>Follows Settings → Approvals <span className="text-[var(--color-text-muted)]">· no rules of its own</span></>
                    )}
                  </span>
                  <button
                    type="button"
                    onClick={() => setApprovalsOpen((v) => !v)}
                    aria-expanded={approvalsOpen}
                    className="ml-auto shrink-0 text-[var(--color-accent)] hover:underline"
                  >
                    {approvalsOpen ? "Done" : "Edit"}
                  </button>
                </div>
                {approvalsOpen && (
                  <div className="mt-2">
                    <p className="mb-2 text-2xs text-[var(--color-text-muted)]">For this zone only. Default follows Settings → Approvals.</p>
                    <ApprovalsEditor value={approvals} onChange={setApprovals} />
                  </div>
                )}
              </div>

              {/* Per-model settings (`visionOverrides` / `audioOverrides` / `videoOverrides`), not the zone's. */}
              <MediaInputs model={effModel} />

              {/* Request size: the first request's size dry run, and Lean. */}
              <PromptSections tools={tools} toolConfig={toolConfig} setToolConfig={setToolConfig} draft={buildPayload()} />

              {/* The power-user box: closed even inside More options. */}
              <div>
                <div className="flex items-center gap-2 text-xs">
                  <button
                    type="button"
                    onClick={() => setRawOpen((v) => !v)}
                    aria-expanded={rawOpen}
                    className="flex items-center gap-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                  >
                    <ChevronRight size={12} className={`transition-transform ${rawOpen ? "rotate-90" : ""}`} />
                    Tool settings as text (JSON)
                    <span className="text-2xs opacity-70">· for experts</span>
                  </button>
                  {zone?.id && usage.length > 0 && (
                    <button
                      type="button"
                      onClick={async () => {
                        await api.resetToolUsage(zone.id).then(() => setUsage([]), reportError("Couldn't clear the counts"));
                      }}
                      className="ml-auto text-2xs text-[var(--color-accent)] hover:underline"
                    >
                      Clear these counts
                    </button>
                  )}
                </div>
                {rawOpen && (
                  <textarea
                    value={rawText ?? buildPayload().toolConfig}
                    onChange={(e) => { setRawText(e.target.value); if (parseToolConfig(e.target.value)) takeToolConfig(e.target.value); }}
                    onBlur={() => { if (!rawBad) setRawText(null); }}
                    rows={6}
                    aria-label="Tool settings as text (JSON)"
                    aria-invalid={rawBad}
                    className="input mt-2 font-mono text-xs"
                    placeholder='{ "code_exec": { "timeout_secs": 10, "enabled_languages": ["python"] } }'
                  />
                )}
                {rawOpen && rawBad && (
                  <p role="status" className="mt-1.5 text-xs text-[var(--color-danger-ink)]">Not saved: this isn't valid JSON yet. The zone keeps the settings it had.</p>
                )}
              </div>
            </div>
          )}
        </div>
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-[var(--color-border)] px-4 py-3">
        {/* At the other end from Create: that button gives way to these as the zone is made, and a second click landed on Delete. */}
        {zone && (
          <button
            onClick={() => setAskDelete(true)}
            className="mr-auto flex shrink-0 items-center gap-1 rounded border border-[var(--color-danger)] px-3 py-1.5 coarse:min-h-11 text-xs text-[var(--color-danger-ink)] hover:bg-[var(--color-danger)] hover:text-white"
          >
            <Trash2 size={12} /> Delete
          </button>
        )}
        {zone && (saveError ? (
          <ErrorNote error={saveError} context="Not saved" className="text-2xs text-[var(--color-danger-ink)]" />
        ) : (
          <span className="text-2xs text-[var(--color-text-muted)]">
            {saving ? "Saving…" : "Changes save as you make them"}
          </span>
        ))}
        {templateDialog}
        {askDelete && zone && (
          <ConfirmDelete name={zone.name} detail={ZONE_GOES} onConfirm={() => { setAskDelete(false); void handleDelete().catch(reportError("Couldn't delete the zone")); }} onCancel={() => setAskDelete(false)} />
        )}
        {!zone && !name.trim() && <span role="status" className="text-2xs text-[var(--color-text-muted)]">Give it a name.</span>}
        {!zone && (
          <button
            onClick={onCreate}
            disabled={saving || !name.trim()}
            className="rounded px-3 py-1.5 text-xs text-white disabled:opacity-50 coarse:min-h-11 coarse:px-4"
            style={{ background: activeColor }}
          >
            Create zone
          </button>
        )}
      </div>
    </>
  );
}

/** One of the editor's groups: a quiet heading, an optional action on its right, and room below. */
/** localhost, loopback and private-network addresses: models there cost nothing unless a price is set. */
const isLocalUrl = (u?: string) => /^https?:\/\/(localhost|127\.|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(u ?? "");

/** The price of this zone's model: the one shared price, edited with the Usage tab's inputs. */
function CostGroup({ model, local }: { model: string; local: boolean }) {
  const priced = useApp((s) => !!model && !!s.appSettings.modelPrices?.[model]);
  const setSettingsTab = useApp((s) => s.setSettingsTab);
  return (
    <Group label="Cost">
      <div data-zone-cost="" className="flex flex-col gap-2 text-xs">
        {model ? (
          <>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <span className="text-[var(--color-text-muted)]">{model}, $ per 1M tokens (input · cached · output)</span>
              <PriceCell model={model} />
            </div>
            <p className="text-[var(--color-text-muted)]">
              {!priced && local ? "Runs on your own computer, so it counts as free." : "Shared by every zone on this model. A cost the provider reports is used first."}{" "}
              <button type="button" onClick={() => setSettingsTab("usage")} className="mz-hit text-[var(--color-accent)] hover:underline">All prices</button>
            </p>
          </>
        ) : (
          <p className="text-[var(--color-text-muted)]">This zone uses the chat&apos;s model. Pick one above to set its price.</p>
        )}
      </div>
    </Group>
  );
}

function Group({
  label,
  labelFor,
  action,
  children,
}: {
  label: string;
  labelFor?: string;
  action?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section className="mb-7 narrow:mb-5">
      <div className="mb-2.5 flex items-center justify-between text-xs font-semibold narrow:mb-2">
        <label htmlFor={labelFor}>{label}</label>
        {action}
      </div>
      {children}
    </section>
  );
}

function Field({ label, children }: { label: React.ReactNode; children: React.ReactNode }) {
  return (
    <label className="mb-3 block last:mb-0">
      <div className="mb-1 text-xs text-[var(--color-text-muted)]">{label}</div>
      {children}
    </label>
  );
}

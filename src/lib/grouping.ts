import type { ContentPart, Message, ToolCall } from "@/lib/types";
import type { StreamingState } from "@/store/app";

export type Step = ThinkingStep | ToolStep;

export interface ThinkingStep {
  kind: "thinking";
  key: string;
  text: string;
  /** True while reasoning content is actively streaming. */
  streaming: boolean;
  /** Set for a research draft that was sent back: the rail's label in place of "Thinking". */
  label?: string;
}

export interface ToolStep {
  kind: "tool";
  /** Stable identity for React keys: assistant message id + tool_call id. */
  key: string;
  /** Assistant message that issued the call — needed to write a fix back to it. */
  messageId: string;
  toolCall: ToolCall;
  toolResult: Message | null;
  /** True while the tool is being constructed by streaming deltas. */
  pending: boolean;
}

/** A single ordered item in a bot turn — either a text chunk or a step (thinking/tool). */
export type TurnBlock =
  | { kind: "text"; text: string; streaming?: boolean }
  /** Pictures in an answer itself: one brought over from ChatGPT, which made them. */
  | { kind: "pictures"; urls: string[] }
  | { kind: "step"; step: Step };

export interface PerspectiveTurn {
  /** Where this reply streams: the zone id, or `zone~consult` for an answer to
   *  another zone's `ask_zone` (the same zone can be doing both at once). */
  lane: string;
  zoneId: string;
  /** For an answer to `ask_zone`: the zone that asked. */
  askedBy: string | null;
  /** Last assistant message id in the turn (for copy/regenerate targeting). */
  messageId: string;
  /** All assistant message ids in this perspective turn, ordered. */
  messageIds: string[];
  /** Ordered text/step blocks — identical structure to the primary turn. */
  blocks: TurnBlock[];
  /** Combined plain text of the answer (for the copy action). */
  text: string;
  /** When this reply last wrote a message — its place in chronological order. */
  lastAt: number;
  streaming?: StreamingState;
}

export interface BotTurn {
  type: "bot";
  /** All assistant message ids in this turn, ordered. */
  messageIds: string[];
  /** Ordered sequence of text chunks and steps, preserving the model's actual output order. */
  blocks: TurnBlock[];
  streaming?: StreamingState;
  /** Perspective zone responses attached to this turn. */
  perspectives: PerspectiveTurn[];
  /** The zone that answered this turn (from the first assistant message's activeZoneId). */
  zoneId: string | null;
  /** When the primary reply last wrote a message — see `PerspectiveTurn.lastAt`. */
  lastAt: number;
}

export interface UserUnit {
  type: "user";
  message: Message;
}

export type RenderUnit = UserUnit | BotTurn;

/**
 * What a message's JSON holds, read once per message object. A streamed token regroups the chat, and reading the
 * whole chat's JSON again each time was most of what a token cost in a long one. The store replaces a message that
 * changed, never mutates it.
 */
function perMessage<V>(read: (m: Message) => V): (m: Message) => V {
  const seen = new WeakMap<Message, { v: V }>();
  return (m) => {
    let hit = seen.get(m);
    if (!hit) seen.set(m, (hit = { v: read(m) }));
    return hit.v;
  };
}
export const textOf = perMessage((m) => extractText(m.content));
const picturesOf = perMessage((m) => (m.content.includes('"image_url"') ? pictureUrls(m.content) : []));
const draftOf = perMessage((m) => researchDraft(m.content));
const callsOf = perMessage((m) => parseToolCalls(m.toolCalls));

function extractText(json: string): string {
  try {
    const arr = JSON.parse(json) as ContentPart[];
    if (!Array.isArray(arr)) return json;
    return arr
      .filter((p): p is Extract<ContentPart, { type: "text" }> => p.type === "text")
      .map((p) => p.text)
      .join("\n\n");
  } catch {
    return json;
  }
}

function pictureUrls(json: string): string[] {
  try {
    return (JSON.parse(json) as ContentPart[]).flatMap((p) => (p.type === "image_url" ? [p.image_url.url] : []));
  } catch {
    return [];
  }
}

/** The line a sent-back research draft is stored under (`draft_marker` in research.rs). */
/** The rail's label while a draft that will be sent back streams. */
export const DRAFT_LIVE_LABEL = "Writing a draft: more research needed";

const DRAFT_MARKER = /^\[(Draft answer sent back at [^\]\n]*)\]\n\n/;

/**
 * A research draft the run sent back for more research (4 Dec review), read off
 * its stored hidden text: the label and the draft, or null for any other message.
 */
export function researchDraft(json: string): { label: string; text: string } | null {
  try {
    const arr = JSON.parse(json) as ContentPart[];
    const part = Array.isArray(arr) ? arr.find((p) => p.type === "hidden_text") : undefined;
    const m = part && part.type === "hidden_text" ? DRAFT_MARKER.exec(part.text) : null;
    return m && part?.type === "hidden_text" ? { label: m[1], text: part.text.slice(m[0].length) } : null;
  } catch {
    return null;
  }
}

function parseToolCalls(json: string | null): ToolCall[] {
  if (!json) return [];
  try {
    const arr = JSON.parse(json);
    if (Array.isArray(arr)) return arr;
  } catch {}
  return [];
}

/** The zone behind a stream lane (`zone` or `zone~consult`). */
export function laneZone(lane: string): string {
  return lane.split("~")[0];
}

/** The zone that asked, when a lane is an answer to `ask_zone`. */
function laneAsker(lane: string): string | null {
  const consult = lane.split("~")[1];
  return consult ? consult.split(".")[0] : null;
}

function lastAt(msgs: Message[]): number {
  return msgs.reduce((t, m) => Math.max(t, m.createdAt), 0);
}

/**
 * The replies of one round in the order they arrived: finished ones by when
 * they last wrote, then the ones still streaming, in their original order.
 * Stable, so equal times keep the chat's own zone first.
 */
export function chronological<T extends { lastAt: number; streaming?: unknown }>(replies: T[]): T[] {
  return replies
    .map((r, i) => ({ r, i }))
    .sort((a, b) =>
      Number(!!a.r.streaming) - Number(!!b.r.streaming) ||
      (a.r.streaming ? 0 : a.r.lastAt - b.r.lastAt) ||
      a.i - b.i,
    )
    .map(({ r }) => r);
}

/** Joins the text of a block list (for the copy action). */
function blocksText(blocks: TurnBlock[]): string {
  return blocks
    .filter((b): b is Extract<TurnBlock, { kind: "text" }> => b.kind === "text")
    .map((b) => b.text)
    .join("\n\n");
}

/**
 * Builds the ordered block list for one participant's turn from its persisted
 * assistant + tool messages (in chronological order). Shared by the primary
 * turn and each perspective turn so they render identically.
 */
function buildBlocks(msgs: Message[]): { blocks: TurnBlock[]; messageIds: string[] } {
  const blocks: TurnBlock[] = [];
  const messageIds: string[] = [];
  /** The steps still without a result, by call id: looked up, not searched for, or a run of thousands of steps is slow on every token. */
  const waiting = new Map<string, ToolStep[]>();

  for (const m of msgs) {
    if (m.role === "assistant") {
      messageIds.push(m.id);
      // Emit blocks in the order the model produced them: reasoning → text → tools.
      if (m.reasoning && m.reasoning.trim()) {
        blocks.push({
          kind: "step",
          step: { kind: "thinking", key: `${m.id}:thinking`, text: m.reasoning, streaming: false },
        });
      }
      // Models routinely emit a couple of newlines alongside a tool call. That
      // renders as nothing, but as a block it would split the turn's steps into
      // two activity rails around an empty gap — so only real prose counts.
      const text = textOf(m);
      const urls = picturesOf(m);
      if (urls.length) blocks.push({ kind: "pictures", urls });
      if (text.trim()) blocks.push({ kind: "text", text });
      // A draft the research run sent back is a step, folded with the others, not a second answer.
      const draft = draftOf(m);
      if (draft) {
        blocks.push({
          kind: "step",
          step: { kind: "thinking", key: `${m.id}:draft`, text: draft.text, streaming: false, label: draft.label },
        });
      }
      for (const tc of callsOf(m)) {
        const step: ToolStep = { kind: "tool", key: `${m.id}:${tc.id}`, messageId: m.id, toolCall: tc, toolResult: null, pending: false };
        blocks.push({ kind: "step", step });
        const same = waiting.get(tc.id);
        if (same) same.push(step);
        else waiting.set(tc.id, [step]);
      }
    } else if (m.role === "tool") {
      // Attach the tool result to its matching pending ToolStep block.
      const step = waiting.get(m.toolCallId ?? "")?.shift();
      if (step) step.toolResult = m;
    }
  }

  return { blocks, messageIds };
}

/** Appends the live streaming state (reasoning / text / pending tools) to a block list. */
function appendStreamingBlocks(blocks: TurnBlock[], streaming: StreamingState): void {
  if (streaming.reasoning) {
    blocks.push({
      kind: "step",
      step: {
        kind: "thinking",
        key: `streaming:${streaming.messageId}:thinking`,
        text: streaming.reasoning,
        streaming: true,
      },
    });
  }
  if (streaming.content.trim() && streaming.draft) {
    // Keyed as the saved draft will be, so the step stays put when it folds.
    blocks.push({
      kind: "step",
      step: { kind: "thinking", key: `${streaming.messageId}:draft`, text: streaming.content, streaming: true, label: DRAFT_LIVE_LABEL },
    });
  } else if (streaming.content.trim()) {
    blocks.push({ kind: "text", text: streaming.content, streaming: true });
  }
  for (const pt of streaming.pendingTools) {
    blocks.push({
      kind: "step",
      step: {
        kind: "tool",
        key: `streaming:${streaming.messageId}:${pt.index}`,
        messageId: streaming.messageId,
        toolCall: {
          id: `pending-${pt.index}`,
          callType: "function",
          function: { name: pt.name, arguments: pt.args },
        },
        toolResult: null,
        pending: true,
      },
    });
  }
}

export function groupMessages(
  messages: Message[],
  streaming: StreamingState | undefined,
  perspectiveStreams: Record<string, StreamingState> = {},
  /** The chat's perspective zones in the order they were added: columns follow it, not who finished first. */
  zoneOrder: string[] = [],
): RenderUnit[] {
  // Split primary (zone_id null) from perspective messages.
  const primaryMsgs = messages.filter((m) => !m.zoneId);
  const perspMsgs = messages.filter((m) => !!m.zoneId);

  const units: RenderUnit[] = [];
  // Messages collected for the bot turn currently being built.
  let turnMsgs: Message[] = [];
  let turnZoneId: string | null = null;
  let turnOpen = false;

  const flushTurn = (turnStreaming?: StreamingState) => {
    if (!turnOpen && !turnStreaming) return;
    const { blocks, messageIds } = buildBlocks(turnMsgs);
    if (turnStreaming) appendStreamingBlocks(blocks, turnStreaming);
    units.push({
      type: "bot",
      messageIds,
      blocks,
      perspectives: [],
      zoneId: turnZoneId,
      lastAt: lastAt(turnMsgs),
      streaming: turnStreaming,
    });
    turnMsgs = [];
    turnZoneId = null;
    turnOpen = false;
  };

  for (const m of primaryMsgs) {
    if (m.role === "user") {
      flushTurn();
      units.push({ type: "user", message: m });
      continue;
    }
    if (m.role === "system") continue;
    turnOpen = true;
    turnMsgs.push(m);
    if (m.role === "assistant" && turnZoneId === null && m.activeZoneId) {
      turnZoneId = m.activeZoneId;
    }
  }
  // The trailing turn folds in any active primary stream.
  flushTurn(streaming);

  // ── Attach perspective turns (persisted) to their rounds ───────────────────
  const userTimestamps: number[] = units
    .filter((u): u is UserUnit => u.type === "user")
    .map((u) => u.message.createdAt);

  // turnIdx → zoneId → ordered messages (assistant + tool) for that participant.
  const byTurn = new Map<number, Map<string, Message[]>>();
  for (const pm of perspMsgs) {
    if (!pm.zoneId) continue;
    if (pm.role !== "assistant" && pm.role !== "tool") continue;
    let turnIdx = -1;
    for (let i = userTimestamps.length - 1; i >= 0; i--) {
      if (pm.createdAt >= userTimestamps[i]) {
        turnIdx = i;
        break;
      }
    }
    if (turnIdx < 0) continue;
    const lane = pm.consultId ? `${pm.zoneId}~${pm.consultId}` : pm.zoneId;
    const zmap = byTurn.get(turnIdx) ?? new Map<string, Message[]>();
    const list = zmap.get(lane) ?? [];
    list.push(pm);
    zmap.set(lane, list);
    byTurn.set(turnIdx, zmap);
  }

  // A question only other zones answered (the main zone failed, or hasn't written) still has a turn to hold them.
  const noReply = (): BotTurn => ({ type: "bot", messageIds: [], blocks: [], perspectives: [], zoneId: null, lastAt: 0 });
  if (byTurn.size) {
    for (let i = 0, asked = -1; i < units.length; i++) {
      if (units[i].type !== "user") continue;
      const zmap = byTurn.get(++asked);
      if (units[i + 1]?.type !== "bot" && zmap && [...zmap.values()].some((l) => l.some((m) => m.role === "assistant"))) units.splice(i + 1, 0, noReply());
    }
  }

  let precedingUserIdx = -1;
  for (const unit of units) {
    if (unit.type === "user") {
      precedingUserIdx++;
    } else if (unit.type === "bot") {
      const zmap = byTurn.get(precedingUserIdx);
      if (!zmap) continue;
      for (const [lane, msgs] of zmap.entries()) {
        const { blocks, messageIds } = buildBlocks(msgs);
        unit.perspectives.push({
          lane,
          zoneId: laneZone(lane),
          askedBy: laneAsker(lane),
          messageIds,
          messageId: messageIds[messageIds.length - 1] ?? "",
          blocks,
          text: blocksText(blocks),
          lastAt: lastAt(msgs),
        });
      }
    }
  }

  // ── Attach active streaming perspectives to the current round ──────────────
  if (Object.keys(perspectiveStreams).length > 0) {
    // Never the round before: a zone can be writing before the main one has begun, or after it failed.
    let lastBot = units[units.length - 1];
    if (lastBot?.type !== "bot") units.push((lastBot = noReply()));
    for (const [lane, st] of Object.entries(perspectiveStreams)) {
      let pt = lastBot.perspectives.find((p) => p.lane === lane);
      if (!pt) {
        pt = {
          lane,
          zoneId: laneZone(lane),
          askedBy: laneAsker(lane),
          messageId: st.messageId,
          messageIds: [],
          blocks: [],
          text: "",
          lastAt: 0,
        };
        lastBot.perspectives.push(pt);
      }
      appendStreamingBlocks(pt.blocks, st);
      pt.streaming = st;
      pt.text = blocksText(pt.blocks);
    }
  }

  if (zoneOrder.length) {
    const rank = (p: { zoneId: string }) => {
      const i = zoneOrder.indexOf(p.zoneId);
      return i < 0 ? zoneOrder.length : i;
    };
    for (const u of units) if (u.type === "bot" && u.perspectives.length > 1) u.perspectives.sort((a, b) => rank(a) - rank(b));
  }

  return units;
}

/** A call with no result that can't be running any more reads as stopped, not as a spinner that never ends: one before a
 * later step of its own column, or, in a chat that isn't running (`idle`), the last one too unless its column is being
 * written (`live`, by lane). Stop, an error or a close may have done it, before the call began or while it ran: the words
 * fit them all. For drawing only; nothing is stored, so Resume still sees the call as unanswered. */
export function closedCalls(messages: Message[], idle = false, live: Record<string, unknown> = {}): Message[] {
  const answered = new Set(messages.filter((m) => m.role === "tool").map((m) => m.toolCallId));
  const lane = (m: Message) => (m.consultId ? `${m.zoneId}~${m.consultId}` : m.zoneId ?? "");
  const lastStep = new Map(messages.filter((m) => m.role === "assistant").map((m) => [lane(m), m.id]));
  const content = JSON.stringify([{ type: "text", text: JSON.stringify({ error: "Stopped before it finished.", error_kind: "stopped" }) }]);
  let cut = false;
  const out = messages.flatMap((m) => {
    if (m.role !== "assistant" || (lastStep.get(lane(m)) === m.id && (!idle || lane(m) in live))) return [m];
    const rows = callsOf(m).filter((c) => !answered.has(c.id))
      .map((c): Message => ({ ...m, id: `cut-${m.id}-${c.id}`, role: "tool", content, toolCalls: null, toolCallId: c.id }));
    cut ||= rows.length > 0;
    return [m, ...rows];
  });
  return cut ? out : messages; // the same list when nothing is cut: `groupThread` keeps what it grouped by it
}

/**
 * `groupMessages`, regrouping only what a token can change. Everything before the chat's last question is settled, so
 * it is grouped once per message list and handed back as the same units; the last round is grouped each time.
 */
export function groupThread(
  messages: Message[],
  streaming: StreamingState | undefined,
  perspectiveStreams: Record<string, StreamingState> = {},
  zoneOrder: string[] = NO_ORDER,
): RenderUnit[] {
  let s = settledOf.get(messages);
  if (!s || s.zoneOrder !== zoneOrder) {
    const at = lastRoundStart(messages);
    s = { zoneOrder, at, head: at > 0 ? groupMessages(messages.slice(0, at), undefined, {}, zoneOrder) : [] };
    settledOf.set(messages, s);
  }
  const round = messages.slice(Math.max(0, s.at));
  if (s.at <= 0) return groupMessages(messages, streaming, perspectiveStreams, zoneOrder);
  return [...s.head, ...groupMessages(round, streaming, perspectiveStreams, zoneOrder)];
}
const NO_ORDER: string[] = [];
const settledOf = new WeakMap<Message[], { zoneOrder: string[]; at: number; head: RenderUnit[] }>();

/** Index of the chat's last question, or 0 where the rounds can't be told apart by position (a zone's reply dated before it). */
function lastRoundStart(messages: Message[]): number {
  let at = messages.length - 1;
  while (at > 0 && (messages[at].zoneId || messages[at].role !== "user")) at--;
  if (at <= 0) return 0;
  const asked = messages[at].createdAt;
  return messages.every((m, i) => !m.zoneId || (i > at ? m.createdAt >= asked : m.createdAt < asked)) ? at : 0;
}

/** Tool results attached so far: a result arrives as a tool message, which is not in `messageIds`. */
const resultCount = (blocks: TurnBlock[]) =>
  blocks.reduce((n, b) => n + (b.kind === "step" && b.step.kind === "tool" && b.step.toolResult ? 1 : 0), 0);

const sameBlocks = (a: TurnBlock[], b: TurnBlock[]) =>
  a.length === b.length && resultCount(a) === resultCount(b) &&
  a.every((x, i) => { const y = b[i]; return x.kind !== "text" || (y.kind === "text" && x.text === y.text); });

/**
 * Whether a turn can skip re-rendering (BotTurnView's memo). `groupMessages`
 * rebuilds a `BotTurn` whenever its message list changes, so reference equality
 * seldom holds; compare what changes instead: the assistant message ids, the
 * `streaming` reference (new every token, only on the turn generating), the text
 * (an answer edited in place keeps its id) and the tool results attached. Without the last, a window that joined mid-turn — no stream state of
 * its own, e.g. reloaded while a turn resumed after an approval ran on — kept a
 * step spinning on "Proposing a plan" after its result arrived (4 Dec).
 */
export function sameBotTurn(a: BotTurn, b: BotTurn): boolean {
  if (a === b) return true;
  if (a.streaming !== b.streaming || a.zoneId !== b.zoneId) return false;
  if (a.messageIds.length !== b.messageIds.length || a.messageIds.some((id, i) => id !== b.messageIds[i])) return false;
  if (!sameBlocks(a.blocks, b.blocks)) return false;
  if (a.perspectives.length !== b.perspectives.length) return false;
  return a.perspectives.every((pa, i) => {
    const pb = b.perspectives[i];
    return pa.lane === pb.lane && pa.messageId === pb.messageId && pa.streaming === pb.streaming && sameBlocks(pa.blocks, pb.blocks);
  });
}

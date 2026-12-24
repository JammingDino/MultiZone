/**
 * A host's shared chat as a guest sees it, kept from its stream events: the guest's page in a browser
 * (src/guest/chat.tsx), and asking the host's agent from a joined board (live sharing phase 4).
 * Pure, so the old pitfall (a missed `done` leaving the page busy for good) is tested.
 */
import { friendlyError } from "./errors.ts";

export interface HostMsg { id: string; role: "user" | "assistant"; who: string; text: string; tool?: string; at?: number;
  /** The guest who sent it: none of these is the host. */
  author?: string; authorId?: string; icon?: string;
  /** What the agent did for this answer, by tool name; the host tells a guest no more than that. */
  steps?: string[];
  /** Being written: the stream's words are its own. */
  live?: true }
export interface HostAsk { busy: boolean; notice: string; msgs: HostMsg[]; canEdit: boolean; spentUsd: number; capUsd: number;
  /** The host's token limit stopped the agent. No more than that: the amounts are the host's own. */
  limited: boolean }
export const emptyAsk: HostAsk = { busy: false, notice: "", msgs: [], canEdit: true, spentUsd: 0, capUsd: 0, limited: false };

/** Said on the guest's page and on a joined board's panel. */
export const HOST_LIMIT = "The agent stopped at the host's limit. The host can continue it.";

/** Some models think aloud in their answer; that is never shown (a tag in quotes is one the answer talks about). Words still arriving may not have closed it yet. */
export const stripThink = (t: string) => t.replace(/(^|[^`"'])<think>[\s\S]*?(<\/think>|$)/g, "$1").trim();
function textOf(content: unknown): string {
  if (typeof content !== "string") return "";
  try {
    const v = JSON.parse(content);
    if (Array.isArray(v)) return v.filter((p) => p?.type === "text").map((p) => p.text).join("\n");
    if (typeof v === "string") return v;
  } catch { /* plain text */ }
  return content;
}
function msgOf(m: any): HostMsg | null {
  if (!m || (m.role !== "user" && m.role !== "assistant")) return null;
  const text = stripThink(textOf(m.content));
  const steps = Array.isArray(m.steps) ? m.steps.filter((n: unknown) => typeof n === "string") : [];
  if (!text && !steps.length) return null;
  return { id: m.id, role: m.role, who: m.role === "assistant" ? "Host's agent" : (m.author || "Host"), text, at: m.createdAt,
    author: m.author ?? undefined, authorId: m.authorId ?? undefined, icon: m.authorIcon ?? undefined, steps };
}
/** An answer that came to nothing (stopped, failed, or only steps a guest is not told of) leaves nothing behind. */
const settled = (msgs: HostMsg[]) => msgs.filter((m) => m.role === "user" || m.text.trim() || m.steps?.length).map((m) => (m.tool || m.live ? { ...m, tool: undefined, live: undefined } : m));
const put = (msgs: HostMsg[], m: HostMsg) => (msgs.some((x) => x.id === m.id) ? msgs.map((x) => (x.id === m.id ? m : x)) : [...msgs, m]);

/** `GET /api/boards/:id/host-ask`. */
export function fromChat(r: any): HostAsk {
  return { busy: !!r.busy, limited: !!r.limited, notice: "", canEdit: r.canEdit !== false, spentUsd: r.spentUsd ?? 0, capUsd: r.capUsd ?? 0,
    msgs: (r.messages ?? []).map(msgOf).filter(Boolean) as HostMsg[] };
}

/** The chat as the host has it now: `me` says whether it is answering, `messages` when they were read too. */
export function reread(s: HostAsk, me: any, messages?: unknown): HostAsk {
  const fresh = fromChat({ ...me, canEdit: me.me?.canEdit ?? me.canEdit, messages });
  if (!messages) return { ...fresh, msgs: s.msgs, notice: s.notice };
  // Mid-answer the stream can be ahead of a read: what came after the read's last message stays. A last message the
  // page doesn't know means the page is the one behind.
  const last = fresh.msgs[fresh.msgs.length - 1], at = s.msgs.findIndex((m) => m.id === last?.id);
  const ahead = s.busy && me.busy && (!last || at >= 0) ? s.msgs.slice(at + 1) : [];
  return { ...fresh, msgs: [...fresh.msgs, ...ahead], notice: s.notice };
}

/** A failed answer in plain words. The provider's own text is written for the host, who sees it in full. */
function whyNot(message: unknown): string {
  const say = friendlyError(message ?? "", { headline: "The host can see why", hint: "", action: null }).headline.replace("your API key", "the API key");
  return /[.!?]$/.test(say) ? say : say + ".";
}

/** One `host-ask` stream event from the host. The end of a turn (done, cancelled, error) always frees the panel. */
export function onStream(s: HostAsk, e: any): HostAsk {
  switch (e?.type) {
    case "user_message_saved": { const m = msgOf(e.message); return m ? { ...s, msgs: put(s.msgs, m) } : s; }
    case "assistant_start": return { ...s, busy: true, msgs: put(s.msgs, { id: e.messageId, role: "assistant", who: "Host's agent", text: "", live: true }) };
    case "token": {
      const last = s.msgs[s.msgs.length - 1];
      return last?.live ? { ...s, msgs: [...s.msgs.slice(0, -1), { ...last, text: last.text + (e.delta ?? "") }] } : s;
    }
    case "tool_call_start": {
      const last = s.msgs[s.msgs.length - 1];
      return last?.live ? { ...s, msgs: [...s.msgs.slice(0, -1), { ...last, tool: String(e.name ?? "").replace(/_/g, " "), steps: [...(last.steps ?? []), String(e.name ?? "")] }] } : s;
    }
    case "assistant_saved": {
      const m = msgOf(e.message);
      return { ...s, msgs: m ? put(s.msgs, m) : s.msgs.filter((x) => x.id !== e.message?.id) };
    }
    case "answer_removed": return { ...s, msgs: s.msgs.filter((x) => !e.ids?.includes(x.id)) };
    case "done": case "cancelled": return { ...s, busy: false, msgs: settled(s.msgs) };
    case "error": return { ...s, busy: false, msgs: settled(s.msgs), notice: `The host's agent couldn't answer. ${whyNot(e.message)}` };
    default: return s;
  }
}

/** A question went out: busy until the stream ends the turn. */
export const sent = (s: HostAsk): HostAsk => ({ ...s, busy: true, notice: "", limited: false });

/** The host refused (daily cap, view-only, still answering, a /command): its own words, and the panel is free to try again. */
export const refused = (s: HostAsk, why: string): HostAsk => ({ ...s, busy: false, notice: why });

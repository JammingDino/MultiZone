// A shared chat's messages as the guest's page draws them: what one person said, or one answer of the agent's with its
// text and steps in the order they came.
import { fromChat, stripThink, type HostAsk, type HostMsg } from "../lib/hostAsk.ts";

export type Block = { kind: "text"; id: string; text: string } | { kind: "steps"; id: string; names: string[] };
export type Unit = { kind: "person"; msg: HostMsg } | { kind: "agent"; id: string; at?: number; blocks: Block[]; thinking: boolean; running: boolean };

export function thread(msgs: HostMsg[], busy: boolean): Unit[] {
  const out: Unit[] = [];
  for (const m of msgs) {
    if (m.role === "user") { out.push({ kind: "person", msg: m }); continue; }
    let turn = out[out.length - 1];
    if (turn?.kind !== "agent") out.push((turn = { kind: "agent", id: m.id, at: m.at, blocks: [], thinking: false, running: false }));
    const text = stripThink(m.text);
    if (text) turn.blocks.push({ kind: "text", id: m.id, text });
    if (m.steps?.length) {
      const last = turn.blocks[turn.blocks.length - 1];
      if (last?.kind === "steps") last.names.push(...m.steps);
      else turn.blocks.push({ kind: "steps", id: m.id + ":s", names: [...m.steps] });
    }
  }
  if (busy) {
    const end = msgs[msgs.length - 1];
    let turn = out[out.length - 1];
    if (turn?.kind !== "agent") out.push((turn = { kind: "agent", id: "next", blocks: [], thinking: true, running: false }));
    turn.running = turn.blocks[turn.blocks.length - 1]?.kind === "steps" && !!end?.steps?.length;
    turn.thinking = !turn.running && !(end?.role === "assistant" && stripThink(end.text));
  }
  // Never an empty answer: one with nothing to show is not there.
  return out.filter((u) => u.kind === "person" || u.blocks.length || u.thinking);
}

/** Whether two drawings of a unit are the same: every message is gone through again on each word that arrives. */
export const sameUnit = (a: Unit, b: Unit): boolean =>
  a.kind === "agent" && b.kind === "agent"
    ? a.id === b.id && a.at === b.at && a.thinking === b.thinking && a.running === b.running && a.blocks.length === b.blocks.length &&
      a.blocks.every((x, i) => { const y = b.blocks[i]; return x.id === y.id && (x.kind === "text" ? y.kind === "text" && x.text === y.text : y.kind === "steps" && x.names.join() === y.names.join()); })
    : a.kind === "person" && b.kind === "person" && a.msg === b.msg;

/** The chat as the host has it now: `GET /api/guest/me`, and `messages` when they were read too. */
export function reread(s: HostAsk, me: any, messages?: unknown): HostAsk {
  const fresh = fromChat({ ...me, canEdit: me.me?.canEdit, messages });
  // Mid-answer the stream is ahead of a read; otherwise the host's word frees a page that missed the turn's end.
  return { ...fresh, msgs: messages && !(s.busy && me.busy && s.msgs.length) ? fresh.msgs : s.msgs, notice: s.notice };
}

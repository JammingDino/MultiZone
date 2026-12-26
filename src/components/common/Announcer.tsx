import { isolated } from "@/lib/scripts";
import { wantsTo } from "@/components/Message/visuals/families";
import { useEffect, useRef, useState } from "react";
import { useApp } from "@/store/app";
import { isLockedNow, useChatLocks } from "@/lib/chatLock";
import { useReported } from "@/lib/reportError";
import { heard, turnEnd } from "@/lib/errorCards";
import { friendlyError } from "@/lib/errors";
import { TURN_FAILED } from "@/components/Chat/TurnErrorNotice";

/**
 * What a screen reader is told as it happens: a reply finishing, a turn waiting on
 * you. One line for the whole app. The streaming text itself is never live, or it
 * would be read out a word at a time.
 */
export function Announcer() {
  const [text, setText] = useState("");
  const ended = useRef(0), said = useRef(0);
  const say = (line: string) => {
    const recent = Date.now() - said.current < 1000;
    said.current = Date.now();
    setText((before) => heard(before, line, recent));
  };
  useEffect(() => useApp.subscribe((s, was) => {
    const name = (id: string) => isolated(s.chats.find((c) => c.id === id)?.title || "a chat");
    const grew = <T,>(now: Record<string, T[]>, before: Record<string, T[]>) =>
      now === before ? undefined : Object.keys(now).find((id) => now[id].length > (before[id]?.length ?? 0));
    const approval = grew(s.pendingApprovalByChat, was.pendingApprovalByChat);
    const question = grew(s.questionsByChat, was.questionsByChat);
    const id = s.activeChatId;
    if (approval) {
      const a = s.pendingApprovalByChat[approval].at(-1)!;
      say(`${name(approval)} needs your approval${isLockedNow(s.chats, approval, useChatLocks.getState().unlocked) ? "" : ` to ${wantsTo(a.name, a.arguments, s.mcpServers)}`}`);
    }
    else if (question) say(`${name(question)} has a question for you`);
    else if (id && was.streamingByChat[id] && !s.streamingByChat[id]) {
      // A stop is written down a moment after the words end.
      clearTimeout(ended.current);
      ended.current = window.setTimeout(() => {
        const now = useApp.getState();
        if (!now.streamingByChat[id]) say(turnEnd(name(id), now.errorsByChat[id] ?? [], now.interruptedByChat[id], (m) => friendlyError(m, TURN_FAILED).headline));
      }, 600);
    }
    else if (id && !was.streamingByChat[id] && s.streamingByChat[id]) setText(""); // so the same words are said again next time
  }), []);
  // A notice with Undo comes and goes: said here, for a box that arrives with its words in it is often not read out.
  useEffect(() => useReported.subscribe((s, was) => {
    const item = s.items.at(-1);
    if (item?.undo && !was.items.includes(item)) say(`${item.context}. Undo: F6, then Enter.`);
  }), []);
  return <div role="status" className="sr-only" data-announcer>{text}</div>;
}

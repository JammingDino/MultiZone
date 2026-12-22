import { useEffect, useState } from "react";
import { useApp } from "@/store/app";

/**
 * What a screen reader is told as it happens: a reply finishing, a turn waiting on
 * you. One line for the whole app. The streaming text itself is never live, or it
 * would be read out a word at a time.
 */
export function Announcer() {
  const [text, setText] = useState("");
  useEffect(() => useApp.subscribe((s, was) => {
    const name = (id: string) => s.chats.find((c) => c.id === id)?.title || "a chat";
    const grew = <T,>(now: Record<string, T[]>, before: Record<string, T[]>) =>
      now === before ? undefined : Object.keys(now).find((id) => now[id].length > (before[id]?.length ?? 0));
    const approval = grew(s.pendingApprovalByChat, was.pendingApprovalByChat);
    const question = grew(s.questionsByChat, was.questionsByChat);
    const id = s.activeChatId;
    if (approval) setText(`${name(approval)} needs your approval to use ${s.pendingApprovalByChat[approval].at(-1)!.name}`);
    else if (question) setText(`${name(question)} has a question for you`);
    else if (id && was.streamingByChat[id] && !s.streamingByChat[id]) setText(`Reply finished in ${name(id)}`);
    else if (id && !was.streamingByChat[id] && s.streamingByChat[id]) setText(""); // so the same words are said again next time
  }), []);
  return <div role="status" className="sr-only" data-announcer>{text}</div>;
}

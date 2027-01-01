// When to show a version's release notes after an update, and the "Try it" rows under them (pure, so it is testable).

export interface WhatsNewInput {
  enabled: boolean;
  /** Version whose notes were last shown or recorded; "" on an install that never recorded one. */
  seen: string;
  current: string;
  /** Nothing configured yet: a brand-new install is not an update. */
  freshInstall: boolean;
  hasNotes: boolean;
}

/** `show`: open the dialog. `record`: remember `current` as seen. */
export function whatsNewDecision(i: WhatsNewInput): { show: boolean; record: boolean } {
  if (!i.current || i.seen === i.current) return { show: false, record: false };
  // A fresh install, or a version with no notes, is recorded silently so the next update compares correctly.
  if (i.freshInstall || !i.hasNotes) return { show: false, record: true };
  return { show: i.enabled, record: !i.enabled };
}

// The "Try it" rows: WhatsNew.tsx maps each id to the action that opens it.

export type TryId = "goals" | "automations" | "everything" | "notebook" | "share" | "packs" | "browser" | "join" | "secrets" | "mcp" | "speed";

export interface TryItem { id: TryId; title: string; blurb: string }

const ITEMS: Record<string, TryItem[]> = {
  "0.23.8": [
    { id: "goals", title: "Goals", blurb: "A goal that takes days: a lead plans, workers do the items, you review the cards." },
    { id: "automations", title: "Automations", blurb: "Start a run when a file lands, mail arrives or a calendar event nears; drafts and comments wait for your Approve." },
    { id: "everything", title: "Everything", blurb: "Search and ask across chats, boards, memories, files and email." },
    { id: "notebook", title: "New notebook", blurb: "Record a meeting: transcript with speakers, decisions and to-dos." },
    { id: "share", title: "Share a chat", blurb: "A friend joins live from a browser and the agent answers in the room." },
    { id: "join", title: "Join a shared board", blurb: "Paste a friend's MultiZone link and draw on their board live, with your own agent." },
    { id: "packs", title: "Packs", blurb: "Send zones, skills and boards to a friend as one file." },
    { id: "browser", title: "Agent browser", blurb: "Let an agent drive a browser: turn on Use a browser in a zone." },
    { id: "secrets", title: "Secrets", blurb: "Save a token once; the agent writes <secret:NAME> and never sees the value." },
    { id: "mcp", title: "MCP approval", blurb: "A stdio MCP server starts only for the command you approved." },
    { id: "speed", title: "Speed report", blurb: "How fast MultiZone starts and draws on this computer, as text to copy." },
  ],
};

/** What to offer for a version; nothing for a version without a list. */
export const tryItems = (version: string): TryItem[] => ITEMS[version] ?? [];

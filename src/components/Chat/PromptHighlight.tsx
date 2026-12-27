import { forwardRef, useEffect, useRef, useState, type RefObject } from "react";
import * as api from "@/lib/tauri";
import { lastFirst } from "@/lib/lastFirst";
import { holdsCommandOrPath, replaceTyped, segments, slashAt } from "@/lib/promptTokens";
import { skillPartText } from "@/lib/skillRuns";
import { usePaneChatId } from "@/lib/paneChat";
import { useApp } from "@/store/app";

/**
 * Everything a composer needs for commands and folders as words (0.20.1): the
 * caret's `/word` for the menu, what a pick does, and the overlay's state. One
 * hook so the chat composer and the Home screen's behave the same.
 */
export function usePromptTokens(
  text: string,
  setText: (t: string) => void,
  taRef: RefObject<HTMLTextAreaElement | null>,
  paths: string[],
  /** The app's own commands this composer understands (`plan`), drawn like skills. */
  builtins: string[] = [],
  /** The home screen's chosen project (null for none); see `useSkillCommands`. */
  home?: string | null,
) {
  // Null until the person has put it somewhere (a click, a key, typing): a draft "/" come back to must not open the menu.
  const [caret, setCaret] = useState<number | null>(null);
  const [dismissed, setDismissed] = useState(false);
  // A send empties the box without an onChange; the next `/` should open the menu.
  useEffect(() => { if (!text) setDismissed(false); }, [text]);
  const word = dismissed ? null : slashAt(text, caret);
  const skills = useSkillCommands(home);
  const names = builtins.length ? new Set([...skills.names, ...builtins]) : skills.names;
  // The `/word` being typed, while the menu is open for it, draws as becoming a command.
  const typingAt = word ? caret! : undefined;
  const highlighted = hasTokens(text, names, paths, typingAt);
  const overlayRef = useRef<HTMLDivElement>(null);
  // A box that opens with a draft in it has its caret at the start: typing on would go in front of the draft.
  useEffect(() => { const el = taRef.current; el?.setSelectionRange(el.value.length, el.value.length); }, []);
  return {
    /** The menu's query, or null when the caret is not in a `/word`. */
    slash: word?.query ?? null,
    names,
    /** Skills only: what `skillParts` should look up. */
    skillNames: skills.names,
    /** Turned-off skills, for the composer to say a `/name` of one won't run. */
    offNames: skills.off,
    highlighted,
    /** The overlay's caret: set only while the menu is open for its `/word`. */
    caret: typingAt,
    overlayRef,
    /** Put a pick in place of the caret's `/word`. */
    pick(insert: string) {
      if (!word) return;
      // An MCP server's text takes a moment to come: what was typed on meanwhile stays, and a `/word` taken out wants none.
      const now = taRef.current?.value ?? text;
      const next = replaceTyped(text, now, word.start, word.end, insert);
      if (!next) return;
      const caret = now === text ? next.caret : (taRef.current?.selectionStart ?? now.length) + next.text.length - now.length;
      setText(next.text);
      setCaret(caret);
      setDismissed(true);
      requestAnimationFrame(() => {
        taRef.current?.focus();
        taRef.current?.setSelectionRange(caret, caret);
      });
    },
    dismiss: () => setDismissed(true),
    /** Call from the textarea's onChange, after setting the text. */
    changed(value: string, at: number) {
      setCaret(at);
      // Re-arm once the caret leaves a `/word`, so dismissing once does not
      // disable the menu for the session.
      if (slashAt(value, at) === null) setDismissed(false);
    },
    textareaProps: {
      // Off for the whole box while it holds a command or a path: the
      // attribute is per element, and red underlines on those read as typos.
      spellCheck: !holdsCommandOrPath(text),
      // The app moves the caret and the focus by itself too: only once it is placed does a move of those count.
      onSelect: (e: React.SyntheticEvent<HTMLTextAreaElement>) => { const at = e.currentTarget.selectionStart ?? 0; setCaret((c) => (c === null ? c : at)); },
      onPointerUp: (e: React.PointerEvent<HTMLTextAreaElement>) => setCaret(e.currentTarget.selectionStart ?? 0),
      onKeyUp: (e: React.KeyboardEvent<HTMLTextAreaElement>) => { if (!e.altKey && !e.ctrlKey && !e.metaKey && /^(Tab|Arrow|Home|End)/.test(e.key)) setCaret(e.currentTarget.selectionStart ?? 0); },
      onScroll: (e: React.UIEvent<HTMLTextAreaElement>) => {
        if (overlayRef.current) overlayRef.current.scrollTop = e.currentTarget.scrollTop;
      },
    },
    /**
     * Classes for the textarea: its own text hides while the overlay draws it.
     * Important, because styles.css gives textarea an unlayered `color: inherit`
     * that beats Tailwind's layered utility: without it the plain text painted
     * over the overlay and every token looked like ordinary words.
     */
    textClass: highlighted ? "text-transparent! caret-[var(--color-text)]" : "",
  };
}

/** Put `insert` at the textarea's caret, with a space either side as needed. */
export function insertAtCaret(cur: string, ta: HTMLTextAreaElement | null, insert: string): string {
  const at = Math.min(ta?.selectionStart ?? cur.length, cur.length);
  const before = cur.slice(0, at);
  const after = cur.slice(at);
  const lead = before && !/\s$/.test(before) ? " " : "";
  const trail = /^\s/.test(after) ? "" : " ";
  return `${before}${lead}${insert}${trail}${after}`;
}

/**
 * The composer's commands and folders, drawn behind its textarea (0.20.1).
 *
 * The textarea stays a textarea — dictation, paste, undo and IME are unchanged
 * — and its text is made transparent only while there is something to draw.
 * This layer repeats the text in the same font, box and wrapping, with
 * `/commands` and granted paths styled; it never changes a glyph's width, so
 * the caret stays where the eye expects it. The parent keeps `scrollTop` in
 * step.
 */
export const PromptHighlight = forwardRef<HTMLDivElement, { text: string; commands: Set<string>; paths: string[]; caret?: number; className: string }>(
  function PromptHighlight({ text, commands, paths, caret, className }, ref) {
    const segs = segments(text, commands, paths, caret);
    return (
      <div ref={ref} aria-hidden style={{ scrollbarGutter: "stable" }} className={`pointer-events-none absolute inset-0 overflow-hidden whitespace-pre-wrap break-words ${className}`}>
        {segs.map((s, i) =>
          s.kind === "text" ? (
            <span key={i}>{s.text}</span>
          ) : (
            <span key={i} className={`mz-prompt-${s.kind}`}>{s.text}</span>
          ),
        )}
        {/* A trailing newline needs a character after it to take up its line. */}
        {text.endsWith("\n") && " "}
      </div>
    );
  },
);

/** Whether a prompt has anything for the overlay to draw. */
export function hasTokens(text: string, commands: Set<string>, paths: string[], caret?: number): boolean {
  return segments(text, commands, paths, caret).some((s) => s.kind !== "text");
}

// One list per chat ("" for no chat: the app-wide one), refreshed when the
// window regains focus — a skill installed in Settings or by an installer shows
// up without a restart. A chat's list adds its project folder's own skills.
type Command = { name: string; description: string; off?: boolean };
export const cached = new Map<string, Command[]>();
const listeners = new Set<() => void>();
// A failed load used to leave the list empty until the window next regained
// focus, so every skill read as plain text while `/plan` (built in) still
// lit up. Retry a failure, backing off, until one load succeeds.
const retryMs = new Map<string, number>();
// One at a time: each list rereads every skill folder, and a board of chats asks for dozens at once. Those held all
// six of a browser's connections, so the words of the board's cards waited behind them.
export const load = lastFirst((key) => {
  const project = key.startsWith("project:") ? key.slice(8) : null;
  return api.listSkillCommands(project ? null : key || null, project)
    .then((l) => {
      // Most chats have the same skills: they share one list, or each chat ever opened would keep its own.
      const said = JSON.stringify(l);
      cached.set(key, [...new Set(cached.values())].find((had) => JSON.stringify(had) === said) ?? l);
      retryMs.delete(key);
    })
    .catch(() => {
      const ms = retryMs.get(key) ?? 1000;
      setTimeout(() => load(key), ms);
      retryMs.set(key, Math.min(ms * 2, 30_000));
    })
    .finally(() => listeners.forEach((f) => f()));
});

/**
 * The skills a prompt can invoke as `/name` in the chat on this pane. The home
 * screen has no chat yet and passes its chosen project (null for none) — or a
 * project skill typed there would be offered nowhere and sent as a plain word.
 */
export function useSkillCommands(home?: string | null): { list: Command[]; names: Set<string>; off: Set<string> } {
  const chat = usePaneChatId();
  const key = home === undefined ? chat ?? "" : home ? "project:" + home : "";
  const [, bump] = useState(0);
  useEffect(() => {
    const f = () => bump((n) => n + 1);
    const reload = () => load(key);
    listeners.add(f);
    if (!cached.has(key)) load(key);
    window.addEventListener("focus", reload);
    // One made, switched off or deleted in Settings: the menu went on offering it.
    const said = ({ skills, skillPacks }: { skills: unknown; skillPacks: unknown }) => JSON.stringify([skills, skillPacks]);
    const settings = useApp.subscribe((s, p) => { if ((s.skills !== p.skills || s.skillPacks !== p.skillPacks) && said(s) !== said(p)) reload(); });
    return () => { listeners.delete(f); window.removeEventListener("focus", reload); settings(); };
  }, [key]);
  // Until the chat's own list arrives, the app-wide one stands in.
  const all = cached.get(key) ?? cached.get("") ?? [];
  const list = all.filter((c) => !c.off);
  // Skills that exist but are turned off: `/name` of one says so instead of running.
  const off = new Set(all.filter((c) => c.off).map((c) => c.name.toLowerCase()));
  return { list, names: new Set(list.map((c) => c.name.toLowerCase())), off };
}

/**
 * What the commands in a prompt hand the model: each invoked skill's
 * instructions, exactly as `load_skill` returns them, as a part the model reads
 * and the transcript does not show. A name that turns out not to be a skill is
 * left as the word it is.
 */
export async function skillParts(names: string[], chatId?: string | null): Promise<{ type: "hidden_text"; text: string }[]> {
  const out: { type: "hidden_text"; text: string }[] = [];
  for (const name of names) {
    try {
      const r = JSON.parse(await api.invokeSkill(name, chatId));
      if (r.status !== "loaded") continue;
      out.push({ type: "hidden_text", text: skillPartText(r.name, r.instructions, Array.isArray(r.files) ? r.files : []) });
    } catch {
      // Unreachable or not a skill: the word goes as typed.
    }
  }
  return out;
}

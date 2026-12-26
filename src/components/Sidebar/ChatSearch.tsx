import { goneChats, liveProjects } from "@/lib/archive";
import { fold } from "@/lib/foldText";
import { useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "@/components/common/EmptyState";
import { Search, X, Loader2, Library, PenLine, Folder } from "lucide-react";
import { openEverything } from "@/lib/everything";
import * as api from "@/lib/tauri";
import { byId } from "@/lib/byId";
import { useChatLocks } from "@/lib/chatLock";
import { rovingKeyDown } from "@/lib/keyboard";
import { useApp } from "@/store/app";
import { drawnAt, shortTime } from "@/lib/sideList";
import { phoneNow } from "@/lib/mobileLayout";
import { openBoard } from "./BoardList";
import { openBoardMenu } from "./BoardOptions";
import { SIDEBAR_ROW, rowTone, useMarks } from "./rows";
import type { SearchHit } from "@/lib/types";

/**
 * Cross-chat message search (0.15.0).
 *
 * Sub-agents, perspectives and branches multiply the number of conversations by
 * the size of the panel, and the sidebar only ever offered titles — most of
 * which the model wrote. This searches what was actually said.
 *
 * It opens in the tabs' place (0.23.13) and finds chats, boards and projects by name too.
 * Results replace the chat list rather than opening over it: the question being
 * answered is "which chat was that in", and the answer belongs where the chats
 * normally are.
 */

/** When it was: chats on one subject share their names. */
const when = (at: number) => <time className="shrink-0 text-[0.71875rem] font-normal tabular-nums text-[var(--color-text-muted)]">{shortTime(at, Date.now())}</time>;

/** The backend marks hits with STX/ETX; see `search.rs`. */
const OPEN = "\u0002";
const CLOSE = "\u0003";

/**
 * Splits a marked snippet into plain and highlighted runs. Control characters
 * rather than markup means message text can never inject anything — the parts
 * are rendered as React children, so the worst a crafted message can do is show
 * its own text.
 */
export function splitSnippet(snippet: string): { text: string; hit: boolean }[] {
  const out: { text: string; hit: boolean }[] = [];
  let rest = snippet;
  while (rest.length > 0) {
    const start = rest.indexOf(OPEN);
    if (start === -1) {
      out.push({ text: rest, hit: false });
      break;
    }
    if (start > 0) out.push({ text: rest.slice(0, start), hit: false });
    const end = rest.indexOf(CLOSE, start + 1);
    if (end === -1) {
      // Unterminated — treat the remainder as a hit rather than dropping it.
      out.push({ text: rest.slice(start + 1), hit: true });
      break;
    }
    out.push({ text: rest.slice(start + 1, end), hit: true });
    rest = rest.slice(end + 1);
  }
  return out.filter((r) => r.text.length > 0);
}

export function ChatSearch({
  onActiveChange,
  onClose,
  trailing,
}: {
  onActiveChange: (active: boolean) => void;
  /** `left`: another page takes the keyboard. */
  onClose: (left?: boolean) => void;
  /** Sits to the right of the box, at its height — the tag filter. */
  trailing?: React.ReactNode;
}) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [busy, setBusy] = useState(false);
  const jumpToMessage = useApp((s) => s.jumpToMessage);
  const chats = useApp((s) => s.chats);
  // Archived chats are still found, and say so.
  const gone = useApp((s) => goneChats(s.chats, s.projects));
  const inputRef = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLDivElement>(null);

  const active = query.trim().length > 0;
  /** On a phone the drawer closes once what was picked is on screen. */
  const away = () => { if (phoneNow()) useApp.getState().setSidebarOpen(false); };

  // Opened by a press, or by the palette's "Search chats", which also comes here when it is open already.
  const focusNonce = useApp((s) => s.focusChatSearchNonce);
  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, [focusNonce]);
  useEffect(() => onActiveChange(active), [active, onActiveChange]);

  // A chat locked since is not to be read here either, and one unlocked is found.
  const shut = useChatLocks((s) => s.shut);
  useEffect(() => setHits((l) => (l.some((h) => shut.has(h.chatId)) ? l.filter((h) => !shut.has(h.chatId)) : l)), [shut]);

  // How long the last search took: one that answers at once (this computer, a few thousand messages) needn't wait for a pause.
  const took = useRef(15);
  // Debounced so a fast typist runs one query per pause rather than one per
  // keystroke. `cancelled` guards against an older query landing after a newer
  // one — the results are ordered by relevance, not by when they were asked for.
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits([]);
      setBusy(false);
      return;
    }
    let cancelled = false;
    setBusy(true);
    const t = window.setTimeout(() => {
      const asked = performance.now();
      api
        .searchMessages(q)
        .then((r) => {
          took.current = performance.now() - asked;
          if (!cancelled) setHits(r);
        })
        .catch(() => {
          if (!cancelled) setHits([]);
        })
        .finally(() => {
          if (!cancelled) setBusy(false);
        });
    }, Math.min(140, 2 * took.current));
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [query, shut]);

  // A sub-agent or branch is shown under the conversation it belongs to, since
  // its own title is rarely one anybody chose.
  const parentTitle = useMemo(() => {
    const byId = new Map(chats.map((c) => [c.id, c.title]));
    return (hit: SearchHit) => (hit.parentChatId ? byId.get(hit.parentChatId) ?? null : null);
  }, [chats]);

  // The chats of that name, which their words alone may not find: a rename is only in the title.
  const named = useMemo(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    const said = new Set(hits.map((h) => h.chatId));
    return words.length ? chats.filter((c) => !said.has(c.id) && words.every((w) => fold(c.title).includes(w))).slice(0, 20) : [];
  }, [query, chats, hits]);

  const boards = useApp((s) => s.boards);
  const projects = useApp((s) => s.projects);
  const marks = useMarks();
  const drawn = useMemo(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    return words.length ? boards.filter((b) => words.every((w) => fold(b.title).includes(w))).slice(0, 10) : [];
  }, [query, boards]);
  const folders = useMemo(() => {
    const words = fold(query).split(/\s+/).filter(Boolean);
    return words.length ? liveProjects(projects).filter((p) => words.every((w) => fold(p.name).includes(w))).slice(0, 10) : [];
  }, [query, projects]);
  const found = hits.length + named.length + drawn.length + folders.length;

  return (
    // When results are showing this becomes the sidebar's scrolling region, so
    // a hundred hits scroll inside the panel rather than growing it.
    <div role="search" className={`mx-2 flex min-h-0 flex-col ${active ? "flex-1 pb-1" : ""}`}>
      <div className="flex shrink-0 gap-1.5">
      <div className="relative min-w-0 flex-1">
        <Search
          size={13}
          className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--color-text-muted)]"
        />
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              onClose();
            } else if (e.key === "ArrowDown" && !e.nativeEvent.isComposing) {
              const first = results.current?.querySelector("button");
              if (first) { e.preventDefault(); first.focus(); }
            }
          }}
          placeholder="Search"
          aria-label="Search chats, boards and projects: their names, and every message"
          className={`h-[2.125rem] coarse:h-11 w-full rounded-lg border border-[var(--color-border)] bg-transparent pl-8 pr-8 coarse:pr-11 text-sm outline-none transition placeholder:text-[var(--color-text-muted)] focus:border-[var(--color-accent)]`}
        />
        {busy && <Loader2 size={13} className="absolute right-8 top-1/2 -translate-y-1/2 animate-spin text-[var(--color-text-muted)] coarse:right-11" />}
        <button onClick={() => onClose()} title="Close search" aria-label="Close search"
          className="absolute inset-y-0 right-0 flex w-8 items-center justify-center rounded-lg text-[var(--color-text-muted)] hover:text-[var(--color-text)] coarse:w-11">
          <X size={14} />
        </button>
      </div>
      {trailing}
      </div>

      {active && (
        // Arrows move among the results; Escape goes back to the box.
        <div ref={results} className="flex min-h-0 flex-1 flex-col" onKeyDown={(e) => {
          if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); inputRef.current?.focus(); }
          else rovingKeyDown(e, "button", { orientation: "vertical" });
        }}>
        <button onClick={() => { openEverything(query); onClose(true); /* or "Nothing matches" stays beside what it found */ }} className="mt-1 flex w-full items-center gap-[0.5625rem] rounded-[7px] px-[0.5625rem] py-1.5 coarse:min-h-11 text-left text-xs text-[var(--color-text-muted)] transition hover:bg-[var(--color-panel-hover)] hover:text-[var(--color-text)]">
          <Library size={14} className="w-4 shrink-0" /> <span className="truncate">Search everything for “{query.trim()}”</span>
        </button>

        {!busy && found === 0 && (
          <EmptyState icon={<Search size={16} />} title={`Nothing matches “${query.trim()}”`}>
            Try another word.
          </EmptyState>
        )}

        {found > 0 && (
          <ul className="mt-1 flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto">
            {/* Found by name: rows as the list has them, with the same marks. */}
            {folders.map((p) => (
              <li key={p.id}>
                <button onClick={() => { useApp.getState().openProjectsPanel(p.id); away(); }} className={`${SIDEBAR_ROW} ${rowTone(false)}`}>
                  <Folder role="img" aria-label="Project" size={16} className="w-4 shrink-0" style={{ color: marks.project(p) }} />
                  <span className="min-w-0 flex-1 truncate" title={p.name}>{p.name}</span>
                </button>
              </li>
            ))}
            {drawn.map((b) => (
              <li key={b.id}>
                <button onClick={() => { openBoard(b.id); away(); }} onContextMenu={(e) => openBoardMenu(e, b.id)} className={`${SIDEBAR_ROW} ${rowTone(false)}`}>
                  <PenLine role="img" aria-label="Board" size={15} className="w-4 shrink-0" style={{ color: marks.board(byId(projects, b.projectId)) }} />
                  <span className="min-w-0 flex-1 truncate" title={b.title}>{b.title}</span>{when(drawnAt(b))}
                </button>
              </li>
            ))}
            {named.map((c) => {
              const project = byId(projects, c.projectId);
              return (
                <li key={c.id}>
                  <button onClick={() => { void useApp.getState().setActiveChat(c.id); away(); }} className={`${SIDEBAR_ROW} ${rowTone(false)}`}>
                    <span className="flex w-4 shrink-0 justify-center">{project && <span role="img" aria-label={`In ${project.name}`} title={`In ${project.name}`} className="h-2 w-2 rounded-[2px]" style={{ background: marks.project(project) }} />}</span>
                    <span className="min-w-0 flex-1 truncate" title={c.title}>{c.title}</span>{gone.has(c.id) && <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">Archived</span>}{when(c.updatedAt)}
                  </button>
                </li>
              );
            })}
            {hits.map((hit) => {
              const under = parentTitle(hit);
              return (
                <li key={hit.messageId}>
                  <button
                    onClick={() => { void jumpToMessage(hit.chatId, hit.messageId); away(); }}
                    className="w-full rounded-[7px] px-[0.5625rem] py-1.5 text-left transition hover:bg-[var(--color-panel-hover)]"
                  >
                    <div className="flex items-baseline gap-1.5">
                      <span className="truncate text-sm">{hit.chatTitle}</span>
                      {under && (
                        <span className="truncate text-2xs text-[var(--color-text-muted)]">
                          in {under}
                        </span>
                      )}
                      <span className="flex-1" />
                      {gone.has(hit.chatId) && <span className="shrink-0 text-2xs text-[var(--color-text-muted)]">Archived</span>}{when(hit.createdAt)}
                    </div>
                    <p className="mt-0.5 line-clamp-2 text-xs leading-snug text-[var(--color-text-muted)]">
                      <span className="mr-1">
                        {hit.role === "user" ? "You" : "Reply"}<span className="sr-only">: </span>
                      </span>
                      {splitSnippet(hit.snippet).map((run, i) =>
                        run.hit ? (
                          <mark
                            key={i}
                            className="rounded-sm bg-[color-mix(in_srgb,var(--color-accent)_30%,transparent)] px-0.5 text-[var(--color-text)]"
                          >
                            {run.text}
                          </mark>
                        ) : (
                          <span key={i}>{run.text}</span>
                        ),
                      )}
                    </p>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        </div>
      )}
    </div>
  );
}

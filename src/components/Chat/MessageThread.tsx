import { memo, startTransition, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { ArrowDown, ChevronDown, ChevronUp, Search, VolumeX, X } from "lucide-react";
import { openMessages, cutChats, useApp, type StreamingState } from "@/store/app";
import { byId } from "@/lib/byId";
import { useTts, zoneVoice } from "@/store/tts";
import type { Message, SessionEvent } from "@/lib/types";
import { stoppedAnswers } from "@/lib/errorCards";
import { UserMessage, BotTurnView, StoppedAnswers } from "@/components/Message/Message";
import { RemotePictures } from "@/components/Renderers/Markdown";
import { ActionsReady } from "@/components/Message/MessageActions";
import { AsksFirstLine, TurnErrorNotice } from "./TurnErrorNotice";
import { SpendLimitNotice } from "./SpendLimitNotice";
import { WaitingRun } from "@/components/Automations/WaitingRun";
import * as api from "@/lib/tauri";
import { openGoals } from "@/components/Goals/openGoals";
import { reportError } from "@/lib/reportError";
import { closedCalls, groupThread, textOf, type RenderUnit } from "@/lib/grouping";
import { closeFind, findHits, openFind, rangesIn, stepHit, useFind } from "@/lib/chatFind";
import { FromAnswer, useFrontNow, useInFront } from "@/lib/paneChat";
import { afterPaint } from "@/lib/afterPaint";
import { watchChat } from "@/lib/streamDrain";
import { plainReply } from "@/lib/goals";
import { goalRetryError, goalTurnNotice, systemTurnNotice } from "@/lib/systemTurn";
import type { ContentPart } from "@/lib/types";
import { afterRelease, afterScroll, afterUpIntent, distanceFromBottom, followNewUserMessage, showJump, takeLocalSend, type ScrollGeom } from "@/lib/stickToBottom";
import { KeptScope } from "@/lib/kept";
import { firstTurns, nextRange, rangeIn, spacers, THREAD_PAGE, turnHeight, type Range } from "@/lib/threadWindow";
import { zoneById } from "@/lib/zoneById";

const geomOf = (c: HTMLElement): ScrollGeom => ({
  scrollTop: c.scrollTop,
  scrollHeight: c.scrollHeight,
  clientHeight: c.clientHeight,
});

// Stable fallbacks — reusing the same reference across renders keeps the
// per-chat selectors below from reporting a "change" (and re-rendering the
// whole thread) on every unrelated store update when a chat has no
// messages/perspectives yet.
const NONE_STOPPED: ReadonlySet<string> = new Set();
const EMPTY_MESSAGES: Message[] = [];
const EMPTY_PERSPECTIVE_STREAMS: Record<string, StreamingState> = {};

/** A measured turn's stand-in size: `contain-intrinsic-size` is the content box, so the row's `pb-5` (20 px) comes off. */
const standIn = (h: number) => `auto ${Math.max(0, h - 20)}px`;

export function MessageThread({ chatId, bottomInset = 0, inCard = false }: {
  chatId: string;
  /** Height of whatever floats over the bottom of the thread — the composer
   *  (0.18.1). The transcript is padded by it so nothing ends up beneath. */
  bottomInset?: number;
  /** In a card on a board, where the words are few: what floats over them in a tab has a line of its own under them. */
  inCard?: boolean;
}) {
  // Selected per-chat (rather than destructuring the whole store) so a token
  // streaming into a different chat, or any unrelated store update, doesn't
  // force this thread — and its whole message list — to re-render.
  const messages = useApp((s) => s.messagesByChat[chatId] ?? EMPTY_MESSAGES);
  const messagesLoaded = useApp((s) => s.messagesByChat[chatId] !== undefined);
  const streaming = useApp((s) => s.streamingByChat[chatId]);
  const perspectiveStreams = useApp((s) => s.perspectiveStreamsByChat[chatId] ?? EMPTY_PERSPECTIVE_STREAMS);
  const chatZones = useApp((s) => s.chatZonesByChat[chatId]);
  const zoneOrder = useMemo(() => (chatZones ?? []).map((z) => z.zoneId), [chatZones]);
  const layout = useApp((s) => byId(s.chats, chatId)?.zoneLayout ?? s.appSettings.zoneLayout);
  const containerRef = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const endRef = useRef<HTMLDivElement>(null);

  // "pinned" = the reader wants to follow the latest content. It is intent,
  // not geometry — see `lib/stickToBottom.ts` for why. A ref, because the
  // listeners below read it and nothing renders from it directly.
  const pinnedRef = useRef(true);
  const pressedRef = useRef(false), busyRef = useRef(false);
  const fromAnswerRef = useRef<boolean | "placed">(useContext(FromAnswer)), openedRef = useRef(0);
  // The last geometry seen, so a scroll event can tell which way it moved.
  const lastGeomRef = useRef<ScrollGeom>({ scrollTop: 0, scrollHeight: 0, clientHeight: 0 });
  const [jumpShown, setJumpShown] = useState(false);

  const shownMessages = useShownMessages(chatId, messages);
  const units = useMemo(
    () => groupThread(shownMessages, streaming, perspectiveStreams, zoneOrder),
    [shownMessages, streaming, perspectiveStreams, zoneOrder],
  );
  // Which answers Stop cut short. Read once the chat is on screen and when a turn ends, never while words arrive.
  const busy = !!streaming;
  const [stops, setStops] = useState<{ chatId: string; events: SessionEvent[] } | null>(null);
  const stopsRef = useRef(stops);
  stopsRef.current = stops;
  const stopsRead = useRef("");
  // A zone Stop reached before it began only adds a message, with the chat already idle.
  const lastId = messages.at(-1)?.id;
  useEffect(() => {
    if (!messagesLoaded || (busy && stopsRead.current === chatId)) return;
    let live = true;
    const cancel = afterPaint(() => void api.listSessionEvents(chatId, undefined, "cancelled").then((events) => {
      if (live) stopsRead.current = chatId;
      // Nothing stopped and nothing marked: set nothing, so the thread is not drawn again.
      if (live && (events.length || stopsRef.current?.events.length)) setStops({ chatId, events });
    }, () => {}));
    return () => { live = false; cancel(); };
  }, [chatId, busy, messagesLoaded, lastId]);
  // While the "You stopped this run" card is under the last answer, that one needs no second word for it.
  const cardShown = useApp((s) => s.interruptedByChat[chatId]?.reason === "stopped");
  const stopped = useMemo(() => {
    // The same empty set each time: a new one would draw every turn again for each new message.
    if (stops?.chatId !== chatId || !stops.events.length) return NONE_STOPPED;
    const ids = stoppedAnswers(messages, stops.events);
    const last = cardShown ? [...messages].reverse().find((m) => m.role === "assistant" && !m.zoneId) : undefined;
    if (last) ids.delete(last.id);
    return ids;
  }, [chatId, messages, stops, cardShown]);
  // Index of the most recent bot turn — regenerate is only offered there so
  // re-running a participant always appends cleanly at the end of the chat.
  let lastBotIdx = -1;
  units.forEach((u, i) => {
    if (u.type === "bot") lastBotIdx = i;
  });

  // Only the turns on screen and a screen around them are drawn (lib/threadWindow.ts); the rest is padding of their
  // measured height, or a guess from their length until they have been drawn once.
  const rowsRef = useRef<HTMLDivElement>(null);
  const heightsRef = useRef(new Map<string, number>());
  // Turns marked `data-seen` (measured while out of view); a re-render keeps the mark and adds none.
  const markedRef = useRef(new Set<string>());
  const chars = useMemo(() => new Map(messages.map((m) => [m.id, m.content.length])), [messages]);
  const keys = useMemo(() => units.map(unitKey), [units]);
  const lengths = useMemo(
    () => units.map((u) => (u.type === "user" ? u.message.content.length : u.messageIds.reduce((n, id) => n + (chars.get(id) ?? 0), 0))),
    [units, chars],
  );
  // 20: the gap below each turn (pb-5).
  const guesses = useMemo(() => lengths.map((l) => turnHeight(l) + 20), [lengths]);
  const sizesNow = useCallback(() => keys.map((k, i) => heightsRef.current.get(k) ?? guesses[i]), [keys, guesses]);
  // What is on screen first, the margin around it after: parsing 40 answers before drawing any was most of a chat switch.
  // After the first frame is out: a transition started from a click's effects was drawn before that frame.
  const [pageMounted, setPageMounted] = useState(false);
  useEffect(() => (messagesLoaded ? afterPaint(() => startTransition(() => setPageMounted(true))) : undefined), [messagesLoaded]);
  // `tail`: the range runs to the latest turn and grows with it, so a new turn is drawn in the frame it arrives in.
  const [range, setRange] = useState<(Range & { tail: boolean }) | null>(null);
  const guessed = useMemo(() => (range ? 0 : firstTurns(window.innerHeight, lengths.slice(-THREAD_PAGE).reverse())), [range, lengths]);
  const n = units.length;
  const end = range ? (range.tail ? n : Math.min(range.end, n)) : n;
  const start = range ? Math.max(0, Math.min(range.start, end - 1)) : Math.max(0, n - guessed);
  const drawn = useRef<Range>({ start, end });
  drawn.current = { start, end };
  // The turn the reader's place hangs on: the first one reaching into the view, and how far its top is from the view's.
  // Turns drawn or grown above it (a guess replaced by the real height, a picture loading) move it back there.
  const anchorRef = useRef<{ key: string; top: number } | null>(null);
  const focusRef = useRef(-1);
  // A search jump has asked for its turn to be drawn: nothing else moves the range until it has landed.
  const jumpingRef = useRef(false);
  const pageRef = useRef(false);
  pageRef.current = pageMounted;
  const rowEls = () => Array.from(rowsRef.current?.children ?? []) as HTMLElement[];
  const recordAnchor = useCallback(() => {
    const c = containerRef.current;
    if (!c) return;
    const top = c.getBoundingClientRect().top;
    const el = rowEls().find((r) => r.getBoundingClientRect().bottom > top);
    anchorRef.current = el?.dataset.key ? { key: el.dataset.key, top: el.getBoundingClientRect().top - top } : null;
  }, []);
  /** Put the turn the reader's place hangs on back where it was in the view. */
  const holdPlace = useCallback(() => {
    const c = containerRef.current, a = anchorRef.current;
    if (!c || !a || pinnedRef.current) return;
    const el = rowEls().find((r) => r.dataset.key === a.key);
    const d = el ? el.getBoundingClientRect().top - c.getBoundingClientRect().top - a.top : 0;
    if (Math.abs(d) >= 0.5) c.scrollTop += d;
  }, []);
  // While a divider or a floating pane is dragged (Trellis marks its root `data-resizing`) the chat is resized every frame,
  // and measuring every turn and redrawing the range then cost up to tens of ms a frame (docs/designs/panes-feel.md). Only
  // the reader's place is held (or the bottom followed) until it is let go; then the full pass runs once.
  const settleRef = useRef<MutationObserver | null>(null);
  const settleAfter = useCallback((held: Element) => {
    if (settleRef.current) return;
    const mo = (settleRef.current = new MutationObserver(() => {
      if (held.hasAttribute("data-resizing")) return;
      mo.disconnect();
      settleRef.current = null;
      layoutPassRef.current("resize");
    }));
    mo.observe(held, { attributes: true, attributeFilter: ["data-resizing"] });
  }, []);
  /** Measure the drawn turns, hold the reader's place, and draw what the view now needs. */
  const layoutPass = useCallback((from: "commit" | "frame" | "scroll" | "resize") => {
    const c = containerRef.current, rows = rowsRef.current;
    if (!c || !rows || jumpingRef.current) return;
    // Before any read of the layout: a scroll event comes ahead of the frame's own layout, so a read here does it early.
    const held = from === "scroll" || from === "resize" ? c.closest("[data-resizing]") : null;
    if (held) {
      settleAfter(held);
      if (from === "resize") holdPlace(); // the follow observer below snaps to the bottom
      return;
    }
    if (c.clientHeight === 0) return;
    rows.removeAttribute("data-wait"); // measured now, so laid out now (see the effect below)
    // Reaching the bottom follows again before the turns drawn there change its height (the listener below says the same).
    if (from === "scroll") pinnedRef.current = afterScroll(pinnedRef.current, lastGeomRef.current, geomOf(c));
    // A turn drawn in full (not yet measured) or in view is measured. Once measured it skips layout and paint while out of
    // view (`data-seen`, styles.css), standing in at that height, so the turns kept around the view cost little.
    // All reads before any write: a write between two reads lays the page out again for each turn.
    // Following: snap first, so the turns are measured where the view will be.
    if (from !== "scroll" && pinnedRef.current) c.scrollTop = c.scrollHeight;
    const box = c.getBoundingClientRect();
    // Held there until the reader moves: the card is still gliding up to its size, its turns are still being measured, and
    // its message box can grow a row (what an arrow hands it), so an answer that just fits is looked at again for a second.
    const follow = fromAnswerRef.current;
    if (follow === "placed" && (pinnedRef.current || Math.abs(c.scrollTop - Math.min(lastGeomRef.current.scrollTop, c.scrollHeight - c.clientHeight)) > 2 /* not a taller view's own clamp */)) fromAnswerRef.current = false;
    else if (follow && from !== "scroll") {
      const last = rows.lastElementChild as HTMLElement, top = last.getBoundingClientRect().top - box.top;
      const answered = !!last.dataset.key?.startsWith("bot-") && !useApp.getState().streamingByChat[chatId];
      openedRef.current ||= performance.now();
      const place = answered && (top < 0 || follow === "placed");
      fromAnswerRef.current = place ? "placed" : answered && performance.now() - openedRef.current < 1000;
      if (place) {
        pinnedRef.current = false;
        c.scrollTop += (top * c.offsetHeight) / box.height - 12; // the glide scales what the box measures
        lastGeomRef.current = geomOf(c);
        anchorRef.current = null;
      }
    }
    const changed: [HTMLElement, string, number][] = [];
    for (const el of rowEls()) {
      const key = el.dataset.key, seen = el.hasAttribute("data-seen");
      if (!key) continue;
      const r = el.getBoundingClientRect(), inView = r.bottom > box.top && r.top < box.bottom;
      if (seen && !inView) continue;
      heightsRef.current.set(key, r.height);
      // Marked once out of view: marking a turn in view makes the browser lay it out again for nothing.
      if (seen ? el.style.containIntrinsicSize !== standIn(r.height) : !inView) changed.push([el, key, r.height]);
    }
    for (const [el, key, h] of changed) {
      markedRef.current.add(key);
      el.style.containIntrinsicSize = standIn(h);
      el.setAttribute("data-seen", "");
    }
    // A scroll is the reader's (or focus moving up a turn while following, left where it went, as before).
    if (from !== "scroll") holdPlace();
    if (!pinnedRef.current) recordAnchor();
    const sizes = sizesNow();
    const rowsTop = rows.getBoundingClientRect().top - c.getBoundingClientRect().top + c.scrollTop;
    const top = c.scrollTop - rowsTop;
    const cur = drawn.current;
    const next = nextRange(cur, sizes, top, c.clientHeight, pageRef.current ? c.clientHeight : 0, focusRef.current);
    if (next === cur) return;
    const set = () => setRange({ ...next, tail: next.end >= sizes.length });
    const view = rangeIn(sizes, top, c.clientHeight, 0);
    // Only the margin is missing: it can wait behind a key or a click. The view itself is drawn before this frame.
    if (cur.start <= view.start && cur.end >= view.end) startTransition(set);
    else if (from === "scroll" || from === "frame") flushSync(set);
    else set();
  }, [sizesNow, recordAnchor, holdPlace, settleAfter, chatId]);
  const layoutPassRef = useRef(layoutPass);
  layoutPassRef.current = layoutPass;
  useLayoutEffect(() => {
    if (heightsRef.current.size) return layoutPassRef.current("commit");
    // Nothing measured yet (a thread just opened): its first turns are drawn held (`data-wait`, styles.css), so whatever
    // reads the layout during the commit (a composer sizing itself, a focus, the tiles) does not style and lay them out
    // inside it: at start-up that was most of the longest task (docs/PERFORMANCE.md). Let go and measured in the frame's
    // own layout, which a resize observer reports before that frame is painted (in a hidden tab, once it is shown).
    const rows = rowsRef.current;
    if (!rows) return;
    const ro = new ResizeObserver(() => {
      ro.disconnect();
      rows.removeAttribute("data-wait");
      layoutPassRef.current("frame");
    });
    ro.observe(rows);
    return () => ro.disconnect();
  }, [start, end, messagesLoaded, pageMounted]);
  useEffect(() => {
    const c = containerRef.current;
    if (!c) return;
    const onScroll = () => layoutPassRef.current("scroll");
    // Keyboard focus in a turn keeps that turn drawn while it is near.
    const onFocus = (e: FocusEvent) => {
      const row = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-i]") : null;
      focusRef.current = row && rowsRef.current?.contains(row) ? Number(row.dataset.i) : -1;
    };
    const onBlur = (e: FocusEvent) => {
      if (!(e.relatedTarget instanceof Node && c.contains(e.relatedTarget))) focusRef.current = -1;
    };
    c.addEventListener("scroll", onScroll, { passive: true });
    c.addEventListener("focusin", onFocus);
    c.addEventListener("focusout", onBlur);
    return () => {
      settleRef.current?.disconnect();
      settleRef.current = null; // else a later drag could never wait for its release again
      c.removeEventListener("scroll", onScroll);
      c.removeEventListener("focusin", onFocus);
      c.removeEventListener("focusout", onBlur);
    };
  }, []);
  const pad = useMemo(() => spacers(sizesNow(), { start, end }), [sizesNow, start, end]);

  // In side-by-side columns mode, the thread widens so each column can grow up
  // to the normal single-chat width (max-w-3xl) — on a wide/fullscreen display
  // the columns render as that many full-width chat sections. User messages and
  // single-zone turns stay centered at the normal width inside the wider frame.
  // The frame is capped to fit exactly `maxColumns` full-width columns; `w-full`
  // keeps it bounded by the available window (columns shrink/wrap when narrower).
  const maxColumns = units.reduce(
    (n, u) => (u.type === "bot" ? Math.max(n, 1 + u.perspectives.length) : n),
    0,
  );
  const columnsMode = layout === "columns" && maxColumns > 1;
  // 48rem = max-w-3xl per column; 1rem = gap-4 between columns.
  const columnsMaxWidth = `calc(${maxColumns} * 48rem + ${maxColumns - 1} * 1rem)`;

  // Playback belongs to the chat it started in.
  // (lastStreamRef: a half-streamed answer of this chat must not be spoken in the next one.)
  const lastStreamRef = useRef<{ id: string; text: string } | null>(null);
  // Not what another chat is reading out: closing any chat cut that off too.
  useEffect(() => () => {
    lastStreamRef.current = null;
    const { activeMessageId: speaking, stop } = useTts.getState();
    const { messagesByChat, streamingByChat } = useApp.getState();
    const others = new Set([...Object.keys(messagesByChat), ...Object.keys(streamingByChat)].filter((c) => c !== chatId));
    if (![...others].some((c) => streamingByChat[c]?.messageId === speaking || messagesByChat[c]?.some((m) => m.id === speaking))) stop();
  }, [chatId]);

  useEffect(() => {
    if (!messagesLoaded) void openMessages(chatId);
  }, [chatId, messagesLoaded]);

  // Auto-speak (0.8.1): stream the primary answer to TTS as it arrives, so
  // speech starts before the full response completes. A ref tracks which
  // message we've opened a streaming session for so we start/finish exactly once.
  // Auto-speak when the setting is on, or whenever conversation mode is active
  // for this chat (spoken responses are required for the hands-free loop).
  const autoSpeakSetting = useApp((s) => s.appSettings.ttsAutoSpeak);
  const conversationActive = useApp((s) => s.conversationChatId === chatId);
  // Only the chat on screen speaks: an answer finishing in a tab the user has left stays quiet.
  const onScreen = useApp((s) => autoSpeakSetting && s.activeChatId === chatId);
  const autoSpeak = onScreen || conversationActive;
  const ttsConfigured = useApp((s) => !!s.appSettings.ttsProviderId && !!s.appSettings.ttsModel);
  const globalVoice = useApp((s) => s.appSettings.ttsVoice);
  const chatZone = useApp((s) => {
    const zid = byId(s.chats, chatId)?.zoneId ?? null;
    return zoneById(s, zid);
  });
  const autoSpokenIdRef = useRef<string | null>(null);
  // No TTS provider (a phone on its own, say): speak the finished answer with
  // the device's voice instead.
  const deviceSpeech = autoSpeak && !ttsConfigured && typeof speechSynthesis !== "undefined";
  useEffect(() => {
    if (!deviceSpeech) {
      lastStreamRef.current = null;
      return;
    }
    if (streaming) lastStreamRef.current = { id: streaming.messageId, text: streaming.content };
    else if (lastStreamRef.current) {
      const l = lastStreamRef.current;
      lastStreamRef.current = null;
      useTts.getState().speakDevice(l.id, l.text);
    }
  }, [deviceSpeech, streaming]);
  const ttsStatus = useTts((s) => s.status);
  useEffect(() => {
    const tts = useTts.getState();
    if (streaming) {
      if (!autoSpeak || !ttsConfigured) return;
      if (autoSpokenIdRef.current !== streaming.messageId) {
        autoSpokenIdRef.current = streaming.messageId;
        const voice = zoneVoice(chatZone?.toolConfig) ?? (globalVoice || null);
        tts.startStreaming(streaming.messageId, voice);
      }
      if (streaming.content) tts.feedStreaming(streaming.content);
    } else if (autoSpokenIdRef.current) {
      // Stream ended — flush the tail so the last sentence is spoken. Ended out of sight, it is closed all the same:
      // left open, the player waited for more of it, many times a second, until something else was read out.
      if (tts.activeMessageId === autoSpokenIdRef.current) tts.finishStreaming(autoSpeak && ttsConfigured);
      autoSpokenIdRef.current = null;
    }
  }, [autoSpeak, ttsConfigured, globalVoice, chatZone, streaming?.messageId, streaming?.content, streaming]);

  // Re-measure: remember where the view is and whether to offer the button.
  const sync = useCallback(() => {
    const c = containerRef.current;
    if (!c) return;
    const g = geomOf(c);
    lastGeomRef.current = g;
    setJumpShown(showJump(pinnedRef.current, g));
  }, []);

  // Whether the turns have room to hang their avatar outside the column ("Turn gutters" in styles.css). Before the first paint:
  // the observer reports a new element in the same frame.
  useLayoutEffect(() => {
    const c = containerRef.current;
    if (!c) return;
    const ro = new ResizeObserver(([e]) => {
      if (e.contentRect.width > 0) c.toggleAttribute("data-wide", e.contentRect.width >= 52 * parseFloat(getComputedStyle(document.documentElement).fontSize));
    });
    ro.observe(c);
    return () => ro.disconnect();
  }, []);

  // Follow the bottom on any change of size, not on a list of store fields:
  // tokens, a diagram or image finishing late, a block expanding, the composer
  // (the thread's bottom padding) growing, the pane being resized, or shown
  // again after being zoomed away (a 0-tall pane is left alone). The observer
  // runs after layout and before paint, so the snap is never a frame late and
  // is instant — a smooth scroll here would fight the growth and the reader.
  useEffect(() => {
    const c = containerRef.current;
    const inner = innerRef.current;
    if (!c || !inner) return;
    // Streamed words are drawn by the turn itself, outside this component's commits, and the observer below only runs once
    // the frame's layout is done: a task landing in between saw the view a line short of the bottom. So snap on the change
    // itself (a microtask, still before the frame). Not before anything is measured: the first commit must not be laid out.
    let watching = false;
    const mo = new MutationObserver(() => {
      if (pinnedRef.current && heightsRef.current.size && c.clientHeight > 0) c.scrollTop = c.scrollHeight;
    });
    const ro = new ResizeObserver(() => {
      if (!watching) {
        // Only once the first frame is out: recording every node the first commit adds was a cost of its own.
        watching = true;
        mo.observe(inner, { childList: true, characterData: true, subtree: true });
      }
      if (pinnedRef.current && c.clientHeight > 0) c.scrollTop = c.scrollHeight;
      layoutPassRef.current("resize");
      // The pass measured turns (a guess replaced by the real height): snap again to where the bottom now is.
      if (pinnedRef.current && c.clientHeight > 0) c.scrollTop = c.scrollHeight;
      sync();
    });
    ro.observe(inner);
    ro.observe(c);
    // A tab shown again was skipped (not laid out) while behind another: snap in the task that shows it, so the first frame's
    // scripts do not read the stale place; the observers above only run later in that frame.
    const behind = c.closest("[data-trellis-part=surface]");
    if (behind) mo.observe(behind, { attributes: true, attributeFilter: ["data-behind", "inert"] });
    return () => {
      ro.disconnect();
      mo.disconnect();
    };
  }, [sync]);

  // Only the reader's own upward gesture unpins. Scroll events can't say who
  // moved the view (us, growth, scroll anchoring, a resize), so they only ever
  // re-pin — see `lib/stickToBottom.ts`.
  useEffect(() => {
    const c = containerRef.current;
    if (!c) return;
    const upIntent = () => {
      pinnedRef.current = afterUpIntent(pinnedRef.current, geomOf(c));
      sync();
    };
    // A gesture over a code block or tool output that can still scroll up
    // scrolls that, not the thread.
    const nestedTakesIt = (t: EventTarget | null) => {
      for (let el = t instanceof Element ? t : null; el && el !== c; el = el.parentElement) {
        if (el.scrollTop > 0 && /auto|scroll/.test(getComputedStyle(el).overflowY)) return true;
      }
      return false;
    };
    const onWheel = (e: WheelEvent) => {
      if (e.deltaY < 0 && !e.ctrlKey && !nestedTakesIt(e.target)) upIntent();
    };
    let touchY = 0;
    const onTouchStart = (e: TouchEvent) => {
      touchY = e.touches[0]?.clientY ?? 0;
    };
    const onTouchMove = (e: TouchEvent) => {
      const y = e.touches[0]?.clientY ?? touchY;
      // Finger moving down drags the content down: the view goes up.
      if (y > touchY && !nestedTakesIt(e.target)) upIntent();
      touchY = y;
    };
    // Keys scroll whichever scroller holds focus, or the one last clicked.
    let clickedInside = false;
    let grabbedScrollbar = false;
    const onPointerDown = (e: PointerEvent) => {
      // A pointer event aimed at the window itself has no Node target.
      clickedInside = e.target instanceof Node && c.contains(e.target);
      // The scrollbar belongs to the scroller itself, right of its client box.
      if (e.target === c && e.offsetX >= c.clientWidth) {
        grabbedScrollbar = true;
        upIntent();
      }
    };
    const onPointerUp = () => {
      if (!grabbedScrollbar) return;
      grabbedScrollbar = false;
      pinnedRef.current = afterRelease(pinnedRef.current, geomOf(c));
      sync();
    };
    const onKey = (e: KeyboardEvent) => {
      const up = e.key === "ArrowUp" || e.key === "PageUp" || e.key === "Home" || (e.key === " " && e.shiftKey);
      if (!up || e.ctrlKey || e.altKey || e.metaKey) return;
      const t = e.target as HTMLElement;
      if (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)) return;
      const a = document.activeElement;
      if (c.contains(a) || ((!a || a === document.body) && clickedInside)) upIntent();
    };
    // A fold opened or a quiz answered at the end of a finished chat grows below what was pressed: following the bottom
    // slid it out from under the pointer. Held where it is instead; if nothing grew, following goes on.
    let pressed = 0;
    const onPress = (e: MouseEvent) => {
      if (!pinnedRef.current || busyRef.current || !(e.target as Element).closest("button, summary, [role=button]")) return;
      pinnedRef.current = false;
      pressedRef.current = true;
      recordAnchor();
      clearTimeout(pressed);
      pressed = window.setTimeout(() => {
        if (pressedRef.current && distanceFromBottom(geomOf(c)) < 1) pinnedRef.current = true;
        pressedRef.current = false;
      }, 500);
    };
    const onScroll = () => {
      // A divider being dragged: reading the geometry here would lay the page out ahead of the frame. The follow
      // observer's sync() keeps up instead.
      if (c.closest("[data-resizing]")) return;
      const g = geomOf(c);
      pinnedRef.current = afterScroll(pinnedRef.current, lastGeomRef.current, g);
      lastGeomRef.current = g;
      setJumpShown(showJump(pinnedRef.current, g));
    };
    c.addEventListener("scroll", onScroll, { passive: true });
    c.addEventListener("click", onPress, true);
    c.addEventListener("wheel", onWheel, { passive: true });
    c.addEventListener("touchstart", onTouchStart, { passive: true });
    c.addEventListener("touchmove", onTouchMove, { passive: true });
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("pointerup", onPointerUp, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      c.removeEventListener("scroll", onScroll);
      clearTimeout(pressed);
      c.removeEventListener("click", onPress, true);
      c.removeEventListener("wheel", onWheel);
      c.removeEventListener("touchstart", onTouchStart);
      c.removeEventListener("touchmove", onTouchMove);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("pointerup", onPointerUp, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [sync, recordAnchor]);
  // The press started an answer (Regenerate, Continue): that is followed.
  const answering = busy || Object.keys(perspectiveStreams).length > 0;
  busyRef.current = answering;
  useLayoutEffect(() => {
    if (answering && pressedRef.current) pinnedRef.current = true;
  }, [answering]);

  // Sending a message means "show me the reply": follow again. The thread is
  // keyed by chat, so a chat switch remounts it pinned and the observer's
  // first callback puts it at the bottom.
  const last = messages[messages.length - 1];
  const lastUserId = last?.role === "user" ? last.id : null;
  // One from elsewhere (API, phone, schedule) doesn't pull a reader who has
  // scrolled up down to the bottom; the jump button offers the way down.
  useEffect(() => {
    const c = containerRef.current;
    if (!lastUserId || !c) return;
    pinnedRef.current = followNewUserMessage(pinnedRef.current, takeLocalSend(chatId), lastGeomRef.current);
    if (pinnedRef.current && c.clientHeight > 0) c.scrollTop = c.scrollHeight;
    sync();
  }, [lastUserId, sync, chatId]);

  // Cross-chat search lands here (0.15.0): scroll the hit into view and flash
  // it, so arriving in a 200-message chat shows *where* the match was rather
  // than dropping the user at the bottom to hunt for it.
  //
  // Waits on `messagesLoaded` because the anchor does not exist until the
  // thread has rendered, and clears the flag either way — a jump to a message
  // that has since been deleted should not re-fire on every later visit.
  // Only this chat's jump: another chat's thread mounted in a hidden tab would
  // otherwise look for the message, miss it, and clear the jump first.
  const pendingJumpMessageId = useApp((s) => (s.pendingJump?.chatId === chatId ? s.pendingJump.messageId : null));
  const clearPendingJump = useApp((s) => s.clearPendingJump);
  const findOpen = useFind((f) => f.chatId === chatId);
  // Followed only while a jump or a find wants to land here: a thread not asked for is not drawn again as its tab comes and goes (R17).
  const inFront = useInFront(!!pendingJumpMessageId || findOpen);
  // Before the frame, and only once this tab is in front: a thread behind another has no size to scroll in.
  useLayoutEffect(() => {
    const c = containerRef.current;
    if (!pendingJumpMessageId) jumpingRef.current = false;
    if (!pendingJumpMessageId || !messagesLoaded || !inFront || !c || c.clientHeight === 0) return;
    const idx = units.findIndex((u) =>
      u.type === "user" ? u.message.id === pendingJumpMessageId : u.messageIds.includes(pendingJumpMessageId),
    );
    // Reading the hit is the point: stop following, or the next token would carry the reader straight back down.
    // A hit not drawn: draw it and its neighbours first; this effect runs again once they are.
    if (idx >= 0 && (idx < start || idx >= end)) {
      pinnedRef.current = false;
      jumpingRef.current = true;
      setRange({ start: Math.max(0, idx - 2), end: Math.min(n, idx + 3), tail: false });
      return;
    }
    jumpingRef.current = false;
    rowsRef.current?.removeAttribute("data-wait");
    const el = rowsRef.current?.querySelector<HTMLElement>(`[data-msg~="${CSS.escape(pendingJumpMessageId)}"]`);
    const target = (el?.firstElementChild ?? el) as HTMLElement | null;
    if (el && target) {
      pinnedRef.current = false;
      target.scrollIntoView({ block: "center" });
      // The turns drawn around it, before this frame, hold it where it landed.
      anchorRef.current = { key: el.dataset.key ?? "", top: el.getBoundingClientRect().top - c.getBoundingClientRect().top };
      layoutPass("commit");
      target.classList.add("mz-jump-flash");
      window.setTimeout(() => target.classList.remove("mz-jump-flash"), 1600);
    }
    clearPendingJump();
  }, [pendingJumpMessageId, messagesLoaded, clearPendingJump, units, start, end, n, inFront, layoutPass]);

  // Find in this chat (lib/chatFind.ts): every turn's text from the store, so turns not drawn are found too. Each hit is
  // drawn and its words centred the way a search jump lands; every match drawn is highlighted, the current one stronger.
  const findQuery = useFind((f) => (f.chatId === chatId ? f.query : ""));
  const findAt = useFind((f) => (f.chatId === chatId ? f.at : 0));
  const findOpened = useFind((f) => f.opened);
  const hits = useMemo(() => {
    if (!findOpen || !findQuery.trim()) return [];
    const msgs = new Map(messages.map((m) => [m.id, m]));
    const texts = units.map((u) => (u.type === "user" ? textOf(u.message) : u.messageIds.map((id) => { const m = msgs.get(id); return m ? textOf(m) : ""; }).join("\n")));
    return findHits(texts, findQuery);
  }, [findOpen, findQuery, units, messages]);
  const hitAt = hits.length ? Math.min(findAt, hits.length - 1) : -1;
  const hit = hitAt >= 0 ? hits[hitAt] : null;
  const landedRef = useRef("");
  const askedRef = useRef("");
  useLayoutEffect(() => {
    const c = containerRef.current;
    if (!hit || !inFront || !c || c.clientHeight === 0) return;
    rowsRef.current?.removeAttribute("data-wait");
    // New words start from the view, as a browser's find does: the first hit at or below the top of the screen.
    const asked = `${findOpened}|${findQuery}`;
    if (askedRef.current !== asked) {
      askedRef.current = asked;
      const top = rowEls().find((r) => r.getBoundingClientRect().bottom > c.getBoundingClientRect().top);
      const from = top ? hits.findIndex((h) => h.unit >= Number(top.dataset.i)) : -1;
      if (from > 0 && from !== hitAt) return void useFind.setState({ at: from });
    }
    const sig = `${findOpened}|${findQuery}|${hitAt}`;
    if (landedRef.current === sig) return;
    if (hit.unit < start || hit.unit >= end) {
      pinnedRef.current = false;
      jumpingRef.current = true;
      setRange({ start: Math.max(0, hit.unit - 2), end: Math.min(n, hit.unit + 3), tail: false });
      return;
    }
    jumpingRef.current = false;
    const row = rowsRef.current?.querySelector<HTMLElement>(`[data-i="${hit.unit}"]`);
    if (!row) return;
    landedRef.current = sig;
    const words = rangesIn(row, findQuery);
    const box = c.getBoundingClientRect(), at = (words[Math.min(hit.k, words.length - 1)] ?? row).getBoundingClientRect();
    pinnedRef.current = false;
    c.scrollTop += at.top + at.height / 2 - (box.top + c.clientHeight / 2);
    anchorRef.current = { key: row.dataset.key ?? "", top: row.getBoundingClientRect().top - box.top };
    layoutPass("commit");
  }, [hit, hits, hitAt, findOpened, findQuery, inFront, start, end, n, layoutPass]);
  // Highlights with the CSS Custom Highlight API: nothing is added to the turns, so nothing re-renders or moves.
  useLayoutEffect(() => {
    const rows = rowsRef.current;
    if (!findOpen || !findQuery.trim() || !rows || typeof CSS === "undefined" || !("highlights" in CSS)) return;
    const all = rangesIn(rows, findQuery);
    const row = hit ? rows.querySelector(`[data-i="${hit.unit}"]`) : null;
    const mine = row ? all.filter((r) => row.contains(r.startContainer)) : [];
    const now = mine[Math.min(hit?.k ?? 0, mine.length - 1)];
    CSS.highlights.set("mz-find", new Highlight(...all.filter((r) => r !== now)));
    if (now) CSS.highlights.set("mz-find-now", new Highlight(now));
    return () => {
      CSS.highlights.delete("mz-find");
      CSS.highlights.delete("mz-find-now");
    };
  }, [findOpen, findQuery, hit, start, end, units]);
  // Ctrl+F (Cmd+F) while this chat has focus, or nothing in a pane has it and this is the chat in use. A board or Settings that
  // took the key first, or a dialog in front, keeps it.
  const rootRef = useRef<HTMLDivElement>(null);
  const frontNow = useFrontNow();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.key.toLowerCase() !== "f" || e.defaultPrevented || !frontNow()) return;
      const pane = rootRef.current?.parentElement, a = document.activeElement;
      if (!pane || [...document.querySelectorAll('[role="dialog"]')].some((d) => d.getClientRects().length)) return;
      // Focus on something holding the pane (the tiles take it on a click in the thread) counts as nothing having it.
      if (a && !a.contains(pane) ? !pane.contains(a) : useApp.getState().activeChatId !== chatId) return;
      e.preventDefault();
      openFind(chatId);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [chatId]);

  const scrollToBottom = useCallback(() => {
    const c = containerRef.current;
    if (!c) return;
    pinnedRef.current = true;
    setJumpShown(false);
    // At once: a slide set off, and the pin put the view at the bottom a few frames later.
    c.scrollTop = c.scrollHeight;
  }, []);

  // A guest can steer what the agent writes here (docs/LIVE_SHARING.md), so no picture is fetched for them.
  const guests = useMemo(() => messages.some((m) => m.author), [messages]);

  return (
    <div ref={rootRef} className="relative flex flex-1 flex-col overflow-hidden">
      {findOpen && <FindBar key={findOpened} query={findQuery} at={hitAt} count={hits.length} />}
      <div
        className="mz-thread flex-1 overflow-y-auto px-3 pt-4 sm:px-6"
        style={{ paddingBottom: bottomInset + 16 }}
        ref={containerRef}
      >
        <div
          data-mz-column
          className={`mx-auto flex w-full flex-col gap-5 ${columnsMode ? "" : "max-w-3xl"}`}
          style={columnsMode ? { maxWidth: columnsMaxWidth } : undefined}
          ref={innerRef}
        >
          <RemotePictures value={!guests}>
          <ActionsReady value={pageMounted}>
          <StoppedAnswers value={stopped}>
            {n > 0 && (
              <div ref={rowsRef} data-wait={heightsRef.current.size ? undefined : ""} data-finding={findOpen && findQuery.trim() ? "" : undefined} role="feed" aria-label="Messages" aria-busy={!!streaming} className="-mb-5" style={{ paddingTop: pad.above, paddingBottom: pad.below }}>
                {units.slice(start, end).map((unit, j) => {
                  const i = start + j;
                  const spansFull = columnsMode && unit.type === "bot" && unit.perspectives.length > 0;
                  // Anchor for cross-chat search (0.15.0). A bot turn lists every assistant message it merged, so a hit
                  // on any of them finds the turn that rendered it.
                  const h = markedRef.current.has(keys[i]) ? heightsRef.current.get(keys[i]) : undefined;
                  return (
                    <div
                      key={keys[i]}
                      data-key={keys[i]}
                      data-seen={h === undefined ? undefined : ""}
                      style={h === undefined ? undefined : { containIntrinsicSize: standIn(h) }}
                      data-i={i}
                      data-msg={unit.type === "user" ? unit.message.id : unit.messageIds.join(" ")}
                      role="article"
                      aria-label={unit.type === "user" ? "Your message" : "Answer"}
                      aria-posinset={i + 1}
                      aria-setsize={n}
                      className={`pb-5 ${spansFull ? "" : columnsMode ? "mx-auto w-full max-w-3xl" : "flex flex-col gap-5"}`}
                    >
                      <KeptScope chat={chatId} id={unit.type === "user" ? unit.message.id : unit.messageIds[0] ?? keys[i]}>
                        <Row unit={unit} isLatest={i === lastBotIdx} />
                      </KeptScope>
                    </div>
                  );
                })}
              </div>
            )}
          </StoppedAnswers>
          </ActionsReady>
          </RemotePictures>
          {/* Each participant's live status renders inside its own response
              block (see `Message.tsx`), so in a side-by-side turn the numbers
              sit in the column of the zone they describe. */}
          {/* A failed turn saves no message, so its explanation lives outside
              the unit list — otherwise the turn renders as nothing at all. */}
          <WatchWhileInFront chatId={chatId} />
          <AsksFirstLine chatId={chatId} />
          <TurnErrorNotice chatId={chatId} />
          {/* A run stopped by the spend limit (0.14.3) — a question with
              actions rather than a report, so it sits below the transcript it
              stopped and stays until it is answered. */}
          <SpendLimitNotice chatId={chatId} />
          <WaitingRun chatId={chatId} />
          <div ref={endRef} />
        </div>
      </div>

      {ttsStatus !== "idle" && (
        <button
          onClick={() => useTts.getState().stop()}
          style={inCard ? undefined : { bottom: bottomInset + 56 }}
          className={`${inCard ? "my-1 self-center" : "absolute left-1/2 z-20 -translate-x-1/2 shadow-lg"} flex items-center gap-1.5 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text)]`}
          title="Stop speaking"
        >
          <VolumeX size={12} className="text-[var(--color-accent)]" />
          Stop speaking
        </button>
      )}

      {jumpShown && (
        <button
          onClick={scrollToBottom}
          style={inCard ? undefined : { bottom: bottomInset + 16 }}
          className={`${inCard ? "my-1 self-center" : "absolute left-1/2 z-20 -translate-x-1/2 shadow-lg"} flex items-center gap-1.5 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text)]`}
          title="Jump to latest"
        >
          <ArrowDown size={12} className="text-[var(--color-accent)]" />
          {streaming ? "New content below" : "Jump to latest"}
        </button>
      )}
    </div>
  );
}

/** The find bar over a chat (Ctrl+F): the words, "n of m", up and down, close. Looks like a board's. */
function FindBar({ query, at, count }: { query: string; at: number; count: number }) {
  const step = (by: number) => useFind.setState((f) => ({ at: stepHit(Math.min(f.at, Math.max(0, count - 1)), by, count) }));
  return (
    <div role="search" aria-label="Find in this chat" className="absolute right-3 top-2 z-30 flex w-80 max-w-[calc(100%-1.5rem)] items-center gap-1 rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] px-2 py-1 text-xs shadow-md">
      <Search size={14} className="shrink-0 text-[var(--color-text-muted)]" />
      <input
        autoFocus
        onFocus={(e) => e.currentTarget.select()}
        aria-label="Find in this chat"
        placeholder="Find in this chat"
        value={query}
        onChange={(e) => useFind.setState({ query: e.target.value, at: 0 })}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
          else if (e.key === "Escape") closeFind();
        }}
        className="min-w-0 flex-1 bg-transparent py-1 outline-none"
      />
      <span className="shrink-0 tabular-nums text-[var(--color-text-muted)]" aria-live="polite">{query.trim() ? (count ? `${at + 1} of ${count}` : "none") : ""}</span>
      <button type="button" aria-label="Previous match" title="Previous (Shift+Enter)" disabled={!count} onClick={() => step(-1)} className="rounded p-1 disabled:opacity-40"><ChevronUp size={14} /></button>
      <button type="button" aria-label="Next match" title="Next (Enter)" disabled={!count} onClick={() => step(1)} className="rounded p-1 disabled:opacity-40"><ChevronDown size={14} /></button>
      <button type="button" aria-label="Close find" title="Close (Esc)" onClick={closeFind} className="rounded p-1"><X size={14} /></button>
    </div>
  );
}

/** Tells the app which chat is being watched while its tab is in front. On its own so the tab coming and going draws no turn again. */
function WatchWhileInFront({ chatId }: { chatId: string }) {
  const inFront = useInFront();
  useEffect(() => (inFront ? watchChat(chatId) : undefined), [inFront, chatId]);
  return null;
}

/** The chat's messages as drawn: a call that was cut off doesn't spin (`closedCalls`). */
export function useShownMessages(chatId: string, messages: Message[]): Message[] {
  // Known not to be running: a run left to resume (its card may be dismissed by now), or a turn that ended on an error.
  const idle = useApp((s) => !s.streamingByChat[chatId] && (!!s.interruptedByChat[chatId] || cutChats.has(chatId) || !!s.errorsByChat[chatId]?.some((e) => !e.zoneId && !e.kind)));
  const live = useApp((s) => s.perspectiveStreamsByChat[chatId]);
  return useMemo(() => closedCalls(messages, idle, live), [idle, live, messages]);
}

/** What one turn draws. Memoized: settled turns are the same objects from one token to the next (groupThread). */
export const Row = memo(function Row({ unit, isLatest }: { unit: RenderUnit; isLatest: boolean }) {
  const notice = unit.type === "user" ? noticeFor(unit.message) : null;
  return unit.type === "bot" ? <BotTurnView turn={unit} isLatest={isLatest} /> : notice ? <SystemNotice {...notice} chatId={unit.message.chatId} /> : <UserMessage message={unit.message} />;
});

/** A turn's key: its message, or its place for a bot turn (turns are only ever added at the end). */
const unitKey = (u: RenderUnit, i: number) => (u.type === "user" ? u.message.id : `bot-${i}`);

/**
 * The system line a turn the app sent renders as — a plan approval, today.
 *
 * Parsed here rather than inside `UserMessage` so the turn never becomes a
 * message bubble at all: it has no author, nothing to copy, and nothing to edit
 * or resend.
 */
function noticeFor(message: Message): { text: string; goal?: boolean; raw?: string } | null {
  try {
    const parts = JSON.parse(message.content) as ContentPart[];
    const text = systemTurnNotice(parts);
    if (text) return { text };
    const raw = goalRetryError(parts);
    // The reply itself is one click away; "its chat has the details" would point at this very line.
    if (raw) return { text: `The goal asked again. The last try failed: ${plainReply(raw).replace("; its chat has the details", "")}`, raw };
    const goal = goalTurnNotice(parts);
    return goal ? { text: goal, goal: true } : null;
  } catch {
    return null;
  }
}

function SystemNotice({ text, goal, raw, chatId }: { text: string; goal?: boolean; raw?: string; chatId: string }) {
  if (raw) return (
    <details className="py-0.5 text-center text-xs text-[var(--color-text-muted)]">
      <summary className="cursor-pointer hover:text-[var(--color-text)] coarse:min-h-11">{text} <span className="underline">Details</span></summary>
      <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] p-2.5 text-left text-2xs">{raw}</pre>
    </details>
  );
  return (
    <div className="flex items-center gap-2 py-0.5 text-xs text-[var(--color-text-muted)]">
      <span className="h-px flex-1 bg-[var(--color-border)]" />
      <span className="shrink-0">{text}</span>
      {goal && <button type="button" className="shrink-0 underline hover:text-[var(--color-text)] coarse:min-h-11" onClick={() => void api.listGoals().then((l) => openGoals(l.find((g) => g.leadChatId === chatId)?.id)).catch(reportError("Couldn't open the goal"))}>Open the goal</button>}
      <span className="h-px flex-1 bg-[var(--color-border)]" />
    </div>
  );
}

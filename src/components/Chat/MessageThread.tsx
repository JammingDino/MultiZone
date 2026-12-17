import { memo, startTransition, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { ArrowDown, VolumeX } from "lucide-react";
import { useApp, type StreamingState } from "@/store/app";
import { byId } from "@/lib/byId";
import { useTts, zoneVoice } from "@/store/tts";
import type { Message } from "@/lib/types";
import { UserMessage, BotTurnView } from "@/components/Message/Message";
import { RemotePictures } from "@/components/Renderers/Markdown";
import { ActionsReady } from "@/components/Message/MessageActions";
import { TurnErrorNotice } from "./TurnErrorNotice";
import { SpendLimitNotice } from "./SpendLimitNotice";
import { groupThread, type RenderUnit } from "@/lib/grouping";
import { useInFront } from "@/lib/paneChat";
import { afterPaint } from "@/lib/afterPaint";
import { watchChat } from "@/lib/streamDrain";
import { systemTurnNotice } from "@/lib/systemTurn";
import type { ContentPart } from "@/lib/types";
import { afterRelease, afterScroll, afterUpIntent, followNewUserMessage, showJump, takeLocalSend, type ScrollGeom } from "@/lib/stickToBottom";
import { KeptScope } from "@/lib/kept";
import { firstTurns, nextRange, rangeIn, spacers, THREAD_PAGE, turnHeight, type Range } from "@/lib/threadWindow";

const geomOf = (c: HTMLElement): ScrollGeom => ({
  scrollTop: c.scrollTop,
  scrollHeight: c.scrollHeight,
  clientHeight: c.clientHeight,
});

// Stable fallbacks — reusing the same reference across renders keeps the
// per-chat selectors below from reporting a "change" (and re-rendering the
// whole thread) on every unrelated store update when a chat has no
// messages/perspectives yet.
const EMPTY_MESSAGES: Message[] = [];
const EMPTY_PERSPECTIVE_STREAMS: Record<string, StreamingState> = {};

export function MessageThread({ chatId, bottomInset = 0 }: {
  chatId: string;
  /** Height of whatever floats over the bottom of the thread — the composer
   *  (0.18.1). The transcript is padded by it so nothing ends up beneath. */
  bottomInset?: number;
}) {
  // Selected per-chat (rather than destructuring the whole store) so a token
  // streaming into a different chat, or any unrelated store update, doesn't
  // force this thread — and its whole message list — to re-render.
  const inFront = useInFront();
  useEffect(() => (inFront ? watchChat(chatId) : undefined), [inFront, chatId]);
  const messages = useApp((s) => s.messagesByChat[chatId] ?? EMPTY_MESSAGES);
  const messagesLoaded = useApp((s) => s.messagesByChat[chatId] !== undefined);
  const streaming = useApp((s) => s.streamingByChat[chatId]);
  const perspectiveStreams = useApp((s) => s.perspectiveStreamsByChat[chatId] ?? EMPTY_PERSPECTIVE_STREAMS);
  const chatZones = useApp((s) => s.chatZonesByChat[chatId]);
  const zoneOrder = useMemo(() => (chatZones ?? []).map((z) => z.zoneId), [chatZones]);
  const loadMessages = useApp((s) => s.loadMessages);
  const layout = useApp((s) => s.appSettings.zoneLayout);
  const containerRef = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const endRef = useRef<HTMLDivElement>(null);

  // "pinned" = the reader wants to follow the latest content. It is intent,
  // not geometry — see `lib/stickToBottom.ts` for why. A ref, because the
  // listeners below read it and nothing renders from it directly.
  const pinnedRef = useRef(true);
  // The last geometry seen, so a scroll event can tell which way it moved.
  const lastGeomRef = useRef<ScrollGeom>({ scrollTop: 0, scrollHeight: 0, clientHeight: 0 });
  const [jumpShown, setJumpShown] = useState(false);

  const units = useMemo(
    () => groupThread(messages, streaming, perspectiveStreams, zoneOrder),
    [messages, streaming, perspectiveStreams, zoneOrder],
  );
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
  /** Measure the drawn turns, hold the reader's place, and draw what the view now needs. */
  const layoutPass = useCallback((from: "commit" | "scroll" | "resize") => {
    const c = containerRef.current, rows = rowsRef.current;
    if (!c || !rows || c.clientHeight === 0 || jumpingRef.current) return;
    for (const el of rowEls()) if (el.dataset.key) heightsRef.current.set(el.dataset.key, el.getBoundingClientRect().height);
    const a = anchorRef.current;
    // A scroll is the reader's (or focus moving up a turn while following, left where it went, as before).
    if (from !== "scroll" && pinnedRef.current) c.scrollTop = c.scrollHeight;
    else if (from !== "scroll" && a) {
      const el = rowEls().find((r) => r.dataset.key === a.key);
      const d = el ? el.getBoundingClientRect().top - c.getBoundingClientRect().top - a.top : 0;
      if (Math.abs(d) >= 0.5) c.scrollTop += d;
    }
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
    else if (from === "scroll") flushSync(set);
    else set();
  }, [sizesNow, recordAnchor]);
  const layoutPassRef = useRef(layoutPass);
  layoutPassRef.current = layoutPass;
  useLayoutEffect(() => layoutPassRef.current("commit"), [start, end, messagesLoaded, pageMounted]);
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
  useEffect(() => () => {
    lastStreamRef.current = null;
    useTts.getState().stop();
  }, [chatId]);

  useEffect(() => {
    if (!messagesLoaded) loadMessages(chatId);
  }, [chatId, messagesLoaded, loadMessages]);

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
    return s.zones.find((z) => z.id === zid);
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
    if (!autoSpeak || !ttsConfigured) return;
    const tts = useTts.getState();
    if (streaming) {
      if (autoSpokenIdRef.current !== streaming.messageId) {
        autoSpokenIdRef.current = streaming.messageId;
        const voice = zoneVoice(chatZone?.toolConfig) ?? (globalVoice || null);
        tts.startStreaming(streaming.messageId, voice);
      }
      if (streaming.content) tts.feedStreaming(streaming.content);
    } else if (autoSpokenIdRef.current) {
      // Stream ended — flush the tail so the last sentence is spoken.
      autoSpokenIdRef.current = null;
      tts.finishStreaming();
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
    const ro = new ResizeObserver(() => {
      if (pinnedRef.current && c.clientHeight > 0) c.scrollTop = c.scrollHeight;
      layoutPassRef.current("resize");
      sync();
    });
    ro.observe(inner);
    ro.observe(c);
    return () => ro.disconnect();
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
    const onScroll = () => {
      const g = geomOf(c);
      pinnedRef.current = afterScroll(pinnedRef.current, lastGeomRef.current, g);
      lastGeomRef.current = g;
      setJumpShown(showJump(pinnedRef.current, g));
    };
    c.addEventListener("scroll", onScroll, { passive: true });
    c.addEventListener("wheel", onWheel, { passive: true });
    c.addEventListener("touchstart", onTouchStart, { passive: true });
    c.addEventListener("touchmove", onTouchMove, { passive: true });
    window.addEventListener("pointerdown", onPointerDown, true);
    window.addEventListener("pointerup", onPointerUp, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      c.removeEventListener("scroll", onScroll);
      c.removeEventListener("wheel", onWheel);
      c.removeEventListener("touchstart", onTouchStart);
      c.removeEventListener("touchmove", onTouchMove);
      window.removeEventListener("pointerdown", onPointerDown, true);
      window.removeEventListener("pointerup", onPointerUp, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [sync]);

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

  const scrollToBottom = useCallback(() => {
    const c = containerRef.current;
    if (!c) return;
    pinnedRef.current = true;
    setJumpShown(false);
    // Instant while a reply streams: a smooth scroll chases a moving target.
    c.scrollTo({ top: c.scrollHeight, behavior: streaming ? "auto" : "smooth" });
  }, [streaming]);

  // A guest can steer what the agent writes here (docs/LIVE_SHARING.md), so no picture is fetched for them.
  const guests = useMemo(() => messages.some((m) => m.author), [messages]);

  return (
    <div className="relative flex flex-1 flex-col overflow-hidden">
      <div
        className="mz-thread flex-1 overflow-y-auto px-3 pt-4 sm:px-6"
        style={{ paddingBottom: bottomInset + 16 }}
        ref={containerRef}
      >
        <div
          className={`mx-auto flex w-full flex-col gap-5 ${columnsMode ? "" : "max-w-3xl"}`}
          style={columnsMode ? { maxWidth: columnsMaxWidth } : undefined}
          ref={innerRef}
        >
          <RemotePictures value={!guests}>
          <ActionsReady value={pageMounted}>
            {n > 0 && (
              <div ref={rowsRef} role="feed" aria-busy={!!streaming} className="-mb-5" style={{ paddingTop: pad.above, paddingBottom: pad.below }}>
                {units.slice(start, end).map((unit, j) => {
                  const i = start + j;
                  const spansFull = columnsMode && unit.type === "bot" && unit.perspectives.length > 0;
                  // Anchor for cross-chat search (0.15.0). A bot turn lists every assistant message it merged, so a hit
                  // on any of them finds the turn that rendered it.
                  return (
                    <div
                      key={keys[i]}
                      data-key={keys[i]}
                      data-i={i}
                      data-msg={unit.type === "user" ? unit.message.id : unit.messageIds.join(" ")}
                      role="article"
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
          </ActionsReady>
          </RemotePictures>
          {/* Each participant's live status renders inside its own response
              block (see `Message.tsx`), so in a side-by-side turn the numbers
              sit in the column of the zone they describe. */}
          {/* A failed turn saves no message, so its explanation lives outside
              the unit list — otherwise the turn renders as nothing at all. */}
          <TurnErrorNotice chatId={chatId} />
          {/* A run stopped by the spend limit (0.14.3) — a question with
              actions rather than a report, so it sits below the transcript it
              stopped and stays until it is answered. */}
          <SpendLimitNotice chatId={chatId} />
          <div ref={endRef} />
        </div>
      </div>

      {ttsStatus !== "idle" && (
        <button
          onClick={() => useTts.getState().stop()}
          style={{ bottom: bottomInset + 56 }}
          className="absolute left-1/2 z-20 flex -translate-x-1/2 items-center gap-1.5 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text)] shadow-lg"
          title="Stop speaking"
        >
          <VolumeX size={12} className="text-[var(--color-accent)]" />
          Stop speaking
        </button>
      )}

      {jumpShown && (
        <button
          onClick={scrollToBottom}
          style={{ bottom: bottomInset + 16 }}
          className="absolute left-1/2 z-20 flex -translate-x-1/2 items-center gap-1.5 rounded-full border border-[var(--color-border)] bg-[var(--color-panel)] px-3 py-1.5 text-xs text-[var(--color-text)] shadow-lg"
          title="Jump to latest"
        >
          <ArrowDown size={12} className="text-[var(--color-accent)]" />
          {streaming ? "New content below" : "Jump to latest"}
        </button>
      )}
    </div>
  );
}

/** What one turn draws. Memoized: settled turns are the same objects from one token to the next (groupThread). */
const Row = memo(function Row({ unit, isLatest }: { unit: RenderUnit; isLatest: boolean }) {
  const notice = unit.type === "user" ? noticeFor(unit.message) : null;
  return unit.type === "bot" ? <BotTurnView turn={unit} isLatest={isLatest} /> : notice ? <SystemNotice text={notice} /> : <UserMessage message={unit.message} />;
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
function noticeFor(message: Message): string | null {
  try {
    return systemTurnNotice(JSON.parse(message.content) as ContentPart[]);
  } catch {
    return null;
  }
}

function SystemNotice({ text }: { text: string }) {
  return (
    <div className="flex items-center gap-2 py-0.5 text-xs text-[var(--color-text-muted)]">
      <span className="h-px flex-1 bg-[var(--color-border)]" />
      <span className="shrink-0">{text}</span>
      <span className="h-px flex-1 bg-[var(--color-border)]" />
    </div>
  );
}

// A shared chat's guest page (docs/LIVE_SHARING.md), served by the API at /guest: one chat, live, in the host's colours.
// Not the app: it shares the app's styles, theme and Markdown, and its token works on /api/guest/… only.
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { ArrowDown, ArrowLeft, ArrowUp, ChevronDown, Moon, Sun } from "lucide-react";
import { PersonAvatar } from "@/components/Message/PersonAvatar";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { GUEST_ICONS } from "@/lib/guestIcons";
import { emptyAsk, onStream, refused, reread, sent, type HostAsk, HOST_LIMIT } from "@/lib/hostAsk";
import { plainError } from "@/lib/errors";
import { costText } from "@/lib/goals";
import { holdImeKeys, imeEnter, sendsMessage } from "@/lib/keyboard";
import { paintTheme } from "@/lib/themeDom";
import type { SharePerson } from "@/lib/types";
import type { ThemePrefs } from "@/store/app";
import { beOn, chatHere, chatWithCode, draftOf, forgetChat, fromBoard, keepChat, keepDraft, linkCode } from "./chats";
import { noPage } from "@/lib/plainHttp";
import { askOnce } from "./once";
import { follow } from "./stream";
import { guestTheme, MODE, readTheme, system, THEME } from "./theme";
import { thread } from "./thread";
import { UnitView } from "./units";
import { BOARD_KEY, keepWho, recall, remember, who, type Who } from "./who";
import "@/styles.css";
import "./guest.css";

// For a page served by Vite: ?api=http://127.0.0.1:port. Served by the app, the API is this page's own origin.
const API = (import.meta.env.DEV && new URLSearchParams(location.search).get("api")) || "";
/** The board this page was opened from, if it was. */
const BOARD = fromBoard() && (import.meta.env.DEV ? `/guest-board.html${location.search}` : "/guest/board");
const GONE = "The host has stopped sharing this chat with you.";
let token = "";
const dollars = (n: number) => `$${n.toFixed(2)}`;

interface Me { id: string; name: string; icon: string | null; canEdit: boolean }
interface Room {
  chat: { id: string; title: string }; me: Me; people: SharePerson[]; theme?: ThemePrefs; busy: boolean;
  spentUsd: number; togetherUsd: number; unpriced?: boolean; togetherUnpriced?: boolean; capUsd: number; capped: boolean; limited: boolean; ownKey: boolean; keyFor?: { provider: string; host: string };
}

async function call<T = any>(method: string, path: string, body?: unknown): Promise<{ status: number; body: T & { error?: string } }> {
  try {
    const url = API + "/api/guest" + path, headers = { "Content-Type": "application/json", ...(token && { Authorization: `Bearer ${token}` }) };
    const once = method === "POST" && (path === "/join" || path === "/messages");
    const r = once ? await askOnce(url, { method, headers, body: JSON.stringify(body) }) : noPage(await fetch(url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) }));
    const b = await r.json().catch(() => ({}));
    return { status: r.status, body: b.error ? { ...b, error: plainError(b.error) } : b };
  } catch {
    return { status: 0, body: { error: "Can't reach the host just now. Try again in a moment." } as T & { error?: string } };
  }
}

// ─── Colours ────────────────────────────────────────────────────────────────

/** The host's theme, kept for the next visit's first paint, with the guest's own light or dark over it if they chose one. */
function useTheme() {
  const [host, setHost] = useState(readTheme);
  const [own, setOwn] = useState(() => recall(MODE));
  const { mode } = guestTheme(host, own);
  useLayoutEffect(() => paintTheme(guestTheme(host, own)), [host, own]);
  return {
    mode,
    wear: useCallback((t: ThemePrefs) => { setHost(t); remember(THEME, JSON.stringify(t)); }, []),
    flip: () => {
      const next = mode === "light" ? "dark" : "light";
      const choice = next === (host?.mode ?? system()) ? null : next; // back to the host's: follow them again
      setOwn(choice);
      remember(MODE, choice);
    },
  };
}

function ModeButton({ theme }: { theme: ReturnType<typeof useTheme> }) {
  const label = theme.mode === "light" ? "Use dark" : "Use light";
  return <button type="button" onClick={theme.flip} title={label} aria-label={label} className={`flex h-9 w-9 items-center justify-center rounded-lg ${CHROME_QUIET}`}>{theme.mode === "light" ? <Moon size={17} /> : <Sun size={17} />}</button>;
}

// ─── Who I am ───────────────────────────────────────────────────────────────

const FIELD = "min-h-11 w-full rounded-lg border border-[var(--color-border-strong)] bg-[var(--color-panel)] px-3 py-2 text-base text-[var(--color-text)] outline-none placeholder:text-[var(--color-text-muted)] focus:border-[var(--color-accent)]";
const BUTTON = `rounded-lg px-4 py-2 text-sm font-semibold ${PRIMARY_ACTION}`;
const LABEL = "mb-1.5 block text-sm text-[var(--color-text-muted)]";

function WhoFields({ value, onChange, focus }: { value: Who; onChange: (w: Who) => void; focus?: boolean }) {
  return (
    <>
      <label className="block">
        <span className={LABEL}>Your name</span>
        <input id="name" className={FIELD} value={value.name} onChange={(e) => onChange({ ...value, name: e.target.value })} autoComplete="nickname" maxLength={40} required autoFocus={focus} />
      </label>
      <fieldset className="mt-4">
        <legend className={LABEL}>Your icon</legend>
        <div className="grid grid-cols-[repeat(auto-fill,minmax(2.75rem,1fr))] gap-1.5">
          {[...GUEST_ICONS].map(([name, Icon]) => (
            <button key={name} type="button" aria-label={name} title={name} aria-pressed={value.icon === name} data-icon={name} onClick={() => onChange({ ...value, icon: name })}
              className="mz-icon-pick flex h-11 items-center justify-center rounded-lg">
              <Icon size={19} />
            </button>
          ))}
        </div>
      </fieldset>
    </>
  );
}

function Join({ theme, why, onIn }: { theme: ReturnType<typeof useTheme>; why: string; onIn: () => Promise<void> }) {
  const linked = linkCode();
  const [me, setMe] = useState(who);
  const [code, setCode] = useState(linked);
  const [error, setError] = useState(why);
  const [busy, setBusy] = useState(false);
  const known = useRef(!!me.name && !!linked).current;
  const join = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError("");
    const r = await call("POST", "/join", { code, ...me });
    if (r.status !== 201) { setError(r.body.error ?? "Couldn't join."); return setBusy(false); }
    keepWho(me);
    if (r.body.boardId) { // an invite to a board, not a chat: its page goes on as who just joined
      remember(BOARD_KEY, JSON.stringify({ token: r.body.token, code }));
      return location.replace(`/guest/board#${code}`);
    }
    token = r.body.token;
    beOn(token, code);
    history.replaceState(null, "", location.pathname + location.search);
    await onIn();
  };
  return (
    <main className="h-full overflow-y-auto">
      <div className="absolute right-3 top-3"><ModeButton theme={theme} /></div>
      <form onSubmit={join} className="mx-auto w-full max-w-sm px-5 pb-10 pt-[max(4rem,14vh)]">
        <PersonAvatar kind="me" icon={me.icon} className="mb-5 h-14 w-14 rounded-2xl" />
        <h1 className="text-balance text-2xl font-semibold tracking-tight">{known ? `Welcome back, ${me.name}` : "Join the chat"}</h1>
        <p className="mb-6 mt-1.5 text-pretty text-[0.95rem] text-[var(--color-text-muted)]">You'll see this one chat live and can ask its agent. The others see your name and icon.</p>
        <WhoFields value={me} onChange={setMe} focus={!known} />
        {(!linked || error) && (
          <label className="mt-4 block">
            <span className={LABEL}>Invite code</span>
            <input id="code" className={FIELD} value={code} onChange={(e) => setCode(e.target.value)} autoComplete="off" autoCapitalize="characters" placeholder="ABCD-EFGH-JKMN" required />
          </label>
        )}
        <button id="joinBtn" type="submit" disabled={busy} autoFocus={known} className={`mt-6 min-h-12 w-full ${BUTTON} py-2.5 text-base`}>Join</button>
        <p id="joinErr" role="alert" className="mt-3 text-sm text-[var(--color-danger)]">{error}</p>
      </form>
    </main>
  );
}

// ─── The room ───────────────────────────────────────────────────────────────

function People({ people, me }: { people: SharePerson[]; me: Me }) {
  const others = people.filter((p) => p.id !== me.id);
  return (
    <ul className="flex min-w-0 items-center gap-1 sm:gap-3" aria-label="Who's here" id="people">
      {others.slice(0, 5).map((p) => (
        <li key={p.id} className="flex min-w-0 items-center gap-1.5 text-sm text-[var(--color-text-muted)]" title={p.name}>
          <PersonAvatar kind={p.kind === "guest" ? "guest" : p.kind === "host" ? "host" : "agent"} id={p.id} icon={p.icon} className="h-6 w-6 rounded-md" />
          <span className="max-w-28 truncate max-sm:sr-only">{p.name}</span>
        </li>
      ))}
      {others.length > 5 && <li className="text-sm text-[var(--color-text-muted)]">+{others.length - 5}</li>}
    </ul>
  );
}

/** Safari before 17 and Firefox before 125 have no popover, and would show it in the page for good: there it opens and closes by hand. */
const POPS = "popover" in HTMLElement.prototype;

/** Behind my own name: change it, and who pays for what I ask. */
function You({ room, reload }: { room: Room; reload: () => void }) {
  const [me, setMe] = useState<Who>({ name: room.me.name, icon: room.me.icon ?? "person" });
  const [key, setKey] = useState("");
  const [note, setNote] = useState("");
  const panel = useRef<HTMLDivElement>(null), button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false); // without popover only
  useEffect(() => {
    if (!open) return;
    const away = (e: Event) => { if (![panel, button].some((r) => r.current?.contains(e.target as Node))) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") { setOpen(false); button.current?.focus(); } };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", esc); };
  }, [open]);
  const changed = me.name.trim() !== room.me.name || me.icon !== (room.me.icon ?? "person");
  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    const r = await call("PATCH", "/me", me);
    if (r.status !== 200) return setNote(r.body.error ?? "Couldn't change it.");
    keepWho(me);
    setNote("");
    reload();
    if (POPS) panel.current?.hidePopover(); else setOpen(false);
  };
  const pay = async (body?: { key: string }) => {
    setKey("");
    const r = await call(body ? "POST" : "DELETE", "/key", body);
    setNote(r.status === 200 ? "" : r.body.error ?? "Couldn't use that key.");
    reload();
  };
  return (
    <>
      <button ref={button} type="button" popoverTarget="guest-you" {...(!POPS && { onClick: () => setOpen((o) => !o), "aria-expanded": open })} id="youBtn" title="You" className={`flex h-9 items-center gap-1.5 rounded-lg px-1.5 text-sm ${CHROME_QUIET}`}>
        <PersonAvatar kind="me" icon={room.me.icon} className="h-6 w-6 rounded-md" />
        <span className="max-w-28 truncate max-sm:sr-only">{room.me.name}</span>
        <ChevronDown size={13} />
      </button>
      <div ref={panel} popover="auto" hidden={!POPS && !open} id="guest-you" className="fixed z-50 max-h-[calc(100dvh-4.5rem)] overflow-y-auto w-[min(21rem,calc(100vw-1.5rem))] rounded-xl border border-[var(--color-border-strong)] bg-[var(--color-panel)] p-4 text-[var(--color-text)] shadow-xl">
        <form onSubmit={save}>
          <WhoFields value={me} onChange={setMe} />
          <button type="submit" id="whoSave" disabled={!changed || !me.name.trim()} className={`mt-4 w-full ${BUTTON}`}>Save</button>
        </form>
        <div className="mt-4 border-t border-[var(--color-border)] pt-3 text-sm">
          <p id="spend">{room.ownKey ? "Your own API key pays for your messages." : `You've used ${costText(room.spentUsd, room.unpriced, dollars)} today. All guests together: ${costText(room.togetherUsd, room.togetherUnpriced, dollars)} of ${dollars(room.capUsd)}. The host pays.`}</p>
          {room.ownKey && <button type="button" id="keyOff" className="mt-2 underline underline-offset-2" onClick={() => void pay()}>Stop using my key</button>}
          {!room.ownKey && room.keyFor && (
            <details className="mt-2">
              <summary className="cursor-pointer text-[var(--color-text-muted)]">Use my own API key</summary>
              <p className="my-2 text-pretty text-xs text-[var(--color-text-muted)]">Pay for your own messages with your {room.keyFor.provider} key. It goes only to {room.keyFor.host}, is held in memory for this visit, and is never saved.</p>
              <form className="flex gap-2" onSubmit={(e) => { e.preventDefault(); if (key.trim()) void pay({ key: key.trim() }); }}>
                <input id="key" type="password" autoComplete="off" spellCheck={false} aria-label="Your API key" placeholder="Your API key" className={FIELD} value={key} onChange={(e) => setKey(e.target.value)} />
                <button type="submit" className={`shrink-0 ${BUTTON}`}>Use it</button>
              </form>
            </details>
          )}
        </div>
        {note && <p role="alert" className="mt-3 text-sm text-[var(--color-danger)]">{note}</p>}
      </div>
    </>
  );
}

function Room({ first, theme, onOut }: { first: Room; theme: ReturnType<typeof useTheme>; onOut: () => void }) {
  const [room, setRoom] = useState(first);
  const [ask, setAsk] = useState<HostAsk>({ ...emptyAsk, busy: first.busy });
  const [ended, setEnded] = useState(false);
  const [away, setAway] = useState(false);
  const [text, setText] = useState(() => draftOf(first.chat.id));
  useEffect(() => keepDraft(first.chat.id, text), [first.chat.id, text]);
  const log = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const pinned = useRef(true);
  const [jump, setJump] = useState(false);
  const { wear } = theme;

  const end = useCallback(() => { setEnded(true); forgetChat(token); }, []);
  /** Who's here, what I've used and whether the agent is answering; with `all`, the messages too. */
  const reload = useCallback(async (all = false) => {
    const [r, m] = await Promise.all([call<Room>("GET", "/me"), all ? call("GET", "/messages") : null]);
    if (r.status === 401) return end();
    if (r.status === 423) return location.reload(); // locked while this page was away: what it shows goes, and the invite is kept
    setAway([0, 502, 504].includes(r.status)); // the last two: something in between, answering for a host that is away
    if (r.status !== 200) return;
    setRoom(r.body);
    if (r.body.theme) wear(r.body.theme);
    setAsk((s) => reread(s, r.body, m?.status === 200 ? m.body : undefined));
  }, [end, wear]);

  useEffect(() => {
    const stop = new AbortController(), heard: Record<string, (d: any) => void> = {};
    const on = (name: string, f: (d: any) => void) => { heard[name] = f; };
    on("stream", (env) => {
      if (env.perspectiveZoneId) return;
      setAsk((s) => onStream(s, env.event)); // words come in steps of 33 ms (messages/hold.rs): one draw each
      if (["done", "cancelled"].includes(env.event?.type)) void reload();
      // The host is still winding a failed turn up, and would say it is answering.
      if (env.event?.type === "error") window.setTimeout(() => void reload(), 1500);
    });
    on("share-presence", (d) => { setRoom((r) => ({ ...r, people: d.people })); if (d.changed) void reload(); });
    on("chat-title-updated", (d) => d.title && setRoom((r) => ({ ...r, chat: { ...r.chat, title: d.title } })));
    on("theme", wear);
    on("lagged", () => void reload(true));
    // On every (re)connect: what was missed while the stream was down may be a whole answer, or the end of one.
    on("ready", () => void reload(true));
    on("ended", () => { stop.abort(); end(); });
    void follow(`${API}/api/guest/events`, token, stop.signal, (name, d) => { if (!stop.signal.aborted) heard[name]?.(d); }, (status) => (status === 401 ? end() : location.reload()), () => void reload());
    // Closing the page ends the stream at once, and with it the guest's place in "who's here".
    const bye = () => stop.abort();
    addEventListener("pagehide", bye);
    // Back to a page the browser kept as it was: its stream is closed, so it starts afresh.
    const back = (e: PageTransitionEvent) => { if (e.persisted) location.reload(); };
    addEventListener("pageshow", back);
    return () => { removeEventListener("pagehide", bye); removeEventListener("pageshow", back); stop.abort(); };
  }, [end, reload, wear]);

  useEffect(() => { document.title = `${room.chat.title || "Shared chat"} · shared`; }, [room.chat.title]);
  // Quiet for a while in the middle of an answer: is there one still? Its end may have been missed.
  useEffect(() => {
    if (!ask.busy || ended) return;
    const t = window.setTimeout(() => void reload(), 8000);
    return () => clearTimeout(t);
  }, [ask, ended, reload]);
  // "Typing" lapses with no event to say so.
  useEffect(() => {
    if (!room.people.some((p) => p.typing)) return;
    const t = window.setTimeout(() => setRoom((r) => ({ ...r, people: r.people.map((p) => ({ ...p, typing: false })) })), 6500);
    return () => clearTimeout(t);
  }, [room.people]);

  // Follow the newest message, unless the reader has gone up to read.
  useLayoutEffect(() => {
    const l = log.current!;
    const follow = () => { if (pinned.current) l.scrollTop = l.scrollHeight; };
    const ro = new ResizeObserver(follow);
    ro.observe(l);
    ro.observe(l.firstElementChild!);
    return () => ro.disconnect();
  }, []);
  const lastTop = useRef(0);
  const onScroll = () => {
    const l = log.current!, near = l.scrollHeight - l.scrollTop - l.clientHeight < 60;
    if (near) pinned.current = true;
    else if (l.scrollTop < lastTop.current) pinned.current = false;
    lastTop.current = l.scrollTop;
    setJump(!pinned.current);
  };
  const toEnd = () => { pinned.current = true; setJump(false); log.current!.scrollTop = log.current!.scrollHeight; };

  useLayoutEffect(() => { const t = box.current; if (t) { t.style.height = "auto"; t.style.height = `${t.scrollHeight}px`; } }, [text]);
  const typingAt = useRef(0);
  const typing = (on: boolean) => {
    if (on ? Date.now() - typingAt.current < 3000 : !typingAt.current) return;
    typingAt.current = on ? Date.now() : 0;
    void call("POST", "/typing", { typing: on });
  };
  const send = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const say = text.trim();
    if (!say || ended) return;
    if (ask.busy) return setAsk((s) => ({ ...s, notice: "The agent is still answering. Send yours when it's done." }));
    setAsk(sent);
    toEnd();
    const r = await call("POST", "/messages", { text: say });
    if (r.status === 401) return end();
    if (r.status !== 202) { setAsk((s) => refused(s, r.body.error ?? "Couldn't send that.")); return; }
    setText((t) => (t.startsWith(text) ? t.slice(text.length) : t)); // what was typed while it went stays
    typingAt.current = 0;
    // A turn that fails before it starts says nothing on the stream: ask the host after a moment.
    window.setTimeout(() => void reload(), 6000);
  };

  const { me, capped, limited, ownKey, capUsd } = room;
  const writing = room.people.filter((p) => p.typing && p.id !== me.id).map((p) => p.name);
  const notice = ended ? GONE
    : away ? "Can't reach the host just now. This page keeps trying."
    : !me.canEdit ? "The host made you view-only: you can read along, but not write."
    : ask.notice ? ask.notice.replace("The host's agent", "The agent")
    : capped && !ownKey ? `This chat has reached today's limit of $${capUsd.toFixed(2)} for all its guests together, so the agent can't answer you until tomorrow. You can still read along, and the host can raise the limit.`
    // Says no more than that: the amounts and the limit are the host's own.
    : limited && !ask.busy ? HOST_LIMIT : "";
  const units = thread(ask.msgs, ask.busy && !ended);
  return (
    <main id="room" className="mz-guest-page flex h-dvh flex-col">
      <header className="border-b border-[var(--color-border)] pt-[env(safe-area-inset-top)]">
        <div className="mx-auto flex h-14 w-full max-w-[49.5rem] items-center gap-2 px-3 sm:gap-3">
          {BOARD && <a id="toBoard" href={BOARD} title="Back to the board" aria-label="Back to the board" className={`-ml-1 flex h-9 shrink-0 items-center gap-1 rounded-lg px-1.5 text-sm ${CHROME_QUIET}`}><ArrowLeft size={17} />Board</a>}
          <h1 id="title" className="min-w-0 flex-1 truncate text-[0.95rem] font-semibold">{room.chat.title || "Shared chat"}</h1>
          <People people={room.people} me={me} />
          <span className="flex items-center"><ModeButton theme={theme} /><You key={me.name + me.icon} room={room} reload={reload} /></span>
        </div>
      </header>
      <div className="relative min-h-0 flex-1">
        <div id="log" ref={log} onScroll={onScroll} role="log" aria-label="Messages" aria-busy={ask.busy} tabIndex={0} className="h-full overflow-y-auto overscroll-contain outline-none">
          <div className="mx-auto flex w-full max-w-[49.5rem] flex-col gap-7 px-3 py-6">
            {units.length === 0 && <p className="py-10 text-center text-[0.95rem] text-[var(--color-text-muted)]">Nothing here yet. Say hello, or ask the agent something.</p>}
            {units.map((u) => <UnitView key={u.kind === "agent" ? u.id : u.msg.id} unit={u} me={me} />)}
          </div>
        </div>
        {jump && (
          <button type="button" onClick={toEnd} className="absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-1.5 rounded-full border border-[var(--color-border-strong)] bg-[var(--color-panel)] px-3 py-1.5 text-sm shadow-lg hover:border-[var(--color-accent)]">
            <ArrowDown size={14} />Latest
          </button>
        )}
      </div>
      <footer className="mx-auto w-full max-w-[49.5rem] px-3 pb-[max(0.75rem,env(safe-area-inset-bottom))]">
        <div className="flex h-6 items-center text-xs text-[var(--color-text-muted)]" aria-live="polite">{writing.length > 0 && `${writing.join(", ")} ${writing.length > 1 ? "are" : "is"} typing…`}</div>
        {notice && <p id="notice" role="status" className="mz-guest-note mb-2 text-pretty rounded-lg px-3 py-2 text-sm">{notice}</p>}
        {ended && <button type="button" onClick={onOut} className="mb-2 text-sm underline underline-offset-2">I have a new code</button>}
        {(ended ? text.trim() : me.canEdit) && (
          <form id="say" onSubmit={send} className="mz-composer flex items-end gap-2 border p-1.5">
            <textarea id="text" ref={box} rows={1} value={text} readOnly={ended} placeholder="Message everyone and the agent" aria-label="Message"
              className="max-h-[38vh] min-h-9 flex-1 resize-none bg-transparent px-2 py-1.5 text-base leading-6 outline-none"
              onChange={(e) => { setText(e.target.value); if (e.target.value.trim()) typing(true); }} onBlur={() => typing(false)}
              onKeyDown={(e) => { if (sendsMessage(e, "enter") && !imeEnter(e.nativeEvent)) { e.preventDefault(); void send(); } }} />
            <button id="sendBtn" type="submit" aria-label="Send" title={ask.busy ? "The agent is answering" : "Send"} disabled={ended || ask.busy || !text.trim()} className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-lg ${PRIMARY_ACTION}`}><ArrowUp size={18} /></button>
          </form>
        )}
      </footer>
    </main>
  );
}

function Page() {
  const theme = useTheme();
  const [room, setRoom] = useState<Room | null>(null);
  const [why, setWhy] = useState<string | null>(null);
  const [away, setAway] = useState("");
  const enter = useCallback(async () => {
    const r = await call<Room>("GET", "/me");
    if (r.status === 200 || r.status === 401) setAway("");
    if (r.status === 200) { if (r.body.theme) theme.wear(r.body.theme); keepChat({ chat: r.body.chat.id, token, code: chatHere().code }); setRoom(r.body); return; }
    if (r.status === 401) { forgetChat(token); token = ""; setWhy("Your invite has ended. Ask the host for a new link."); return; }
    // Out of reach is not the end of it: the invite is kept, and the host asked again.
    setAway(r.body.error ?? "Couldn't open the chat.");
    window.setTimeout(() => void enter(), 4000);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    // Someone who joined before comes straight back in as themselves, unless the link is for another chat.
    const code = linkCode();
    const known = code ? chatWithCode(code) : null;
    if (known) beOn(known.token, known.code);
    token = known?.token ?? (code && code !== chatHere().code ? "" : chatHere().token);
    if (token) void enter(); else setWhy("");
  }, [enter]);
  if (room) return <Room first={room} theme={theme} onOut={() => { token = ""; history.replaceState(null, "", location.pathname + location.search); setRoom(null); setWhy(""); }} />;
  if (away) return <p role="status" className="mx-auto max-w-sm px-5 pt-[30vh] text-pretty text-center text-[0.95rem] text-[var(--color-text-muted)]">{away} This page keeps trying.</p>;
  return why === null ? null : <Join theme={theme} why={why} onIn={enter} />;
}

holdImeKeys(window);
createRoot(document.getElementById("root")!).render(<Page />);

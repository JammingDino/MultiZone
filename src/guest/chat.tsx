// A shared chat's guest page (docs/LIVE_SHARING.md), served by the API at /guest: one chat, live, in the host's colours.
// Not the app: it shares the app's styles, theme and Markdown, and its token works on /api/guest/… only.
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { Activity, ArrowDown, ArrowUp, BarChart3, ChevronDown, ChevronRight, Clock, Globe, LineChart, Loader2, Moon, PenLine, Sun, Workflow, Wrench, type LucideIcon } from "lucide-react";
import { PersonAvatar, whoStyle } from "@/components/Message/PersonAvatar";
import { CHROME_QUIET, PRIMARY_ACTION } from "@/lib/chrome";
import { GUEST_ICONS } from "@/lib/guestIcons";
import { emptyAsk, fromChat, onStream, refused, sent, type HostAsk, type HostMsg } from "@/lib/hostAsk";
import { imeEnter } from "@/lib/keyboard";
import { paintTheme } from "@/lib/themeDom";
import type { SharePerson } from "@/lib/types";
import type { ThemePrefs } from "@/store/app";
import { GuestMarkdown } from "./GuestMarkdown";
import { sameUnit, thread, type Unit } from "./thread";
import { keepWho, recall, remember, who, type Who } from "./who";
import "@/styles.css";
import "./guest.css";

// For a page served by Vite: ?api=http://127.0.0.1:port. Served by the app, the API is this page's own origin.
const API = (import.meta.env.DEV && new URLSearchParams(location.search).get("api")) || "";
const TOKEN = "mzGuest", CODE = "mzGuestCode", THEME = "mzGuestTheme", MODE = "mzGuestMode";
const GONE = "The host has stopped sharing this chat with you.";
let token = "";

interface Me { id: string; name: string; icon: string | null; canEdit: boolean }
interface Room {
  chat: { title: string }; me: Me; people: SharePerson[]; theme?: ThemePrefs; busy: boolean;
  spentUsd: number; capUsd: number; capped: boolean; ownKey: boolean; keyFor?: { provider: string; host: string };
}

async function call<T = any>(method: string, path: string, body?: unknown): Promise<{ status: number; body: T & { error?: string } }> {
  try {
    const r = await fetch(API + "/api/guest" + path, { method, headers: { "Content-Type": "application/json", ...(token && { Authorization: `Bearer ${token}` }) }, body: body === undefined ? undefined : JSON.stringify(body) });
    return { status: r.status, body: await r.json().catch(() => ({})) };
  } catch {
    return { status: 0, body: { error: "Can't reach the host just now. Try again in a moment." } as T & { error?: string } };
  }
}

// ─── Colours ────────────────────────────────────────────────────────────────

const PLAIN: Partial<ThemePrefs> = { accent: "#4f9cf9" };
const system = () => (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");

/** The host's theme, kept for the next visit's first paint, with the guest's own light or dark over it if they chose one. */
function useTheme() {
  const [host, setHost] = useState<Partial<ThemePrefs> | null>(() => { try { return JSON.parse(recall(THEME) ?? "null"); } catch { return null; } });
  const [own, setOwn] = useState(() => recall(MODE));
  const mode: ThemePrefs["mode"] = own === "light" || own === "dark" ? own : host?.mode ?? system();
  useLayoutEffect(() => paintTheme({ ...PLAIN, ...host, mode } as ThemePrefs), [host, mode]);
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

const FIELD = "w-full rounded-lg border border-[var(--color-border-strong)] bg-[var(--color-panel)] px-3 py-2 text-base text-[var(--color-text)] outline-none placeholder:text-[var(--color-text-muted)] focus:border-[var(--color-accent)]";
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
        <div className="grid grid-cols-[repeat(auto-fill,minmax(2.5rem,1fr))] gap-1.5">
          {[...GUEST_ICONS].map(([name, Icon]) => (
            <button key={name} type="button" aria-label={name} title={name} aria-pressed={value.icon === name} data-icon={name} onClick={() => onChange({ ...value, icon: name })}
              className="mz-icon-pick flex h-10 items-center justify-center rounded-lg">
              <Icon size={19} />
            </button>
          ))}
        </div>
      </fieldset>
    </>
  );
}

function Join({ theme, why, onIn }: { theme: ReturnType<typeof useTheme>; why: string; onIn: () => Promise<void> }) {
  const linked = decodeURIComponent(location.hash.slice(1));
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
    if (r.body.boardId) return location.replace(`/guest/board#${code}`); // an invite to a board, not a chat
    token = r.body.token;
    remember(TOKEN, token);
    remember(CODE, code);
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
        {!linked && (
          <label className="mt-4 block">
            <span className={LABEL}>Invite code</span>
            <input id="code" className={FIELD} value={code} onChange={(e) => setCode(e.target.value)} autoComplete="off" autoCapitalize="characters" placeholder="ABCD-EFGH-JKMN" required />
          </label>
        )}
        <button id="joinBtn" type="submit" disabled={busy} autoFocus={known} className={`mt-6 w-full ${BUTTON} py-2.5 text-base`}>Join</button>
        <p id="joinErr" role="alert" className="mt-3 text-sm text-[var(--color-danger)]">{error}</p>
      </form>
    </main>
  );
}

// ─── Messages ───────────────────────────────────────────────────────────────

/** The tools a guest is told of, in plain words (`GUEST_SAFE` in remote/share.rs, and a shared board's own). */
const STEPS = new Map<string, [LucideIcon, string, string]>(Object.entries({
  smart_search: [Globe, "Searched the web", "Searching the web"],
  web_search: [Globe, "Searched the web", "Searching the web"],
  get_current_datetime: [Clock, "Checked the date and time", "Checking the date and time"],
  render_chart: [BarChart3, "Made a chart", "Making a chart"],
  plot_function: [LineChart, "Plotted a function", "Plotting a function"],
  draw_diagram: [Workflow, "Drew a diagram", "Drawing a diagram"],
  board_write: [PenLine, "Drew on the board", "Drawing on the board"],
}));
const step = (name: string) => STEPS.get(name) ?? ([Wrench, "Used a tool", "Using a tool"] as [LucideIcon, string, string]);

const clock = (at?: number) => (at ? new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "");

const RULE = <span className="h-px min-w-4 flex-1 bg-[var(--color-border)]" />;

function Steps({ names, running }: { names: string[]; running: boolean }) {
  const [open, setOpen] = useState(false);
  const last = step(names[names.length - 1]);
  const label = running ? `${last[2]}…` : names.length === 1 ? last[1] : `Worked through ${names.length} steps`;
  return (
    <div data-steps={names.length} className="text-sm">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2 rounded py-1 text-left text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text)] coarse:min-h-10">
        {running ? <Loader2 size={14} className="shrink-0 animate-spin text-[var(--color-accent)]" /> : <Activity size={14} className="shrink-0" />}
        <span className="truncate">{label}</span>
        {RULE}
        {open ? <ChevronDown size={14} className="shrink-0" /> : <ChevronRight size={14} className="shrink-0" />}
      </button>
      {open && (
        <div className="pb-1 pl-[1.375rem] pt-1">
          <ol className="flex flex-col gap-1.5">
            {names.map((n, i) => {
              const [Icon, did, doing] = step(n);
              const now = running && i === names.length - 1;
              return <li key={i} className="flex items-center gap-2"><Icon size={14} className="shrink-0 text-[var(--color-accent-ink)]" />{now ? `${doing}…` : did}</li>;
            })}
          </ol>
          <p className="mt-2 text-xs text-[var(--color-text-muted)]">Only the host can see what went in and came back.</p>
        </div>
      )}
    </div>
  );
}

function Person({ msg, mine }: { msg: HostMsg; mine: boolean }) {
  if (mine)
    return <div className="mz-user-bubble ml-auto w-fit max-w-[85%] whitespace-pre-wrap [overflow-wrap:anywhere]" data-mine title={clock(msg.at)}>{msg.text}</div>;
  const id = msg.authorId ?? msg.author ?? "";
  return (
    <div className="flex gap-3" style={msg.author ? whoStyle(id) : undefined}>
      <PersonAvatar kind={msg.author ? "guest" : "host"} id={id} icon={msg.icon} className="mt-0.5 h-8 w-8" />
      <div className="min-w-0 max-w-[85%]">
        <Name name={msg.author ?? "Host"} tag={msg.author && "guest"} at={msg.at} />
        <div className="mz-guest-bubble w-fit whitespace-pre-wrap [overflow-wrap:anywhere]">{msg.text}</div>
      </div>
    </div>
  );
}

function Name({ name, tag, at }: { name: string; tag?: string; at?: number }) {
  return (
    <div className="mb-1 flex items-baseline gap-2 text-xs text-[var(--color-text-muted)]">
      <span className="mz-who-name truncate text-[0.8125rem]">{name}</span>
      {tag && <span>{tag}</span>}
      <time className="shrink-0 tabular-nums">{clock(at)}</time>
    </div>
  );
}

const UnitView = memo(function UnitView({ unit, me }: { unit: Unit; me: Me }) {
  if (unit.kind === "person") return <Person msg={unit.msg} mine={unit.msg.authorId ? unit.msg.authorId === me.id : unit.msg.author === me.name} />;
  return (
    <div className="flex gap-3" data-agent>
      <PersonAvatar kind="agent" className="mt-0.5 h-8 w-8" />
      <div className="min-w-0 flex-1">
        <Name name="Agent" at={unit.at} />
        <div className="flex flex-col gap-2">
          {unit.blocks.map((b, i) => (b.kind === "text" ? <GuestMarkdown key={b.id} source={b.text} /> : <Steps key={b.id} names={b.names} running={unit.running && i === unit.blocks.length - 1} />))}
          {unit.thinking && <div className="flex items-center gap-2 py-1 text-sm text-[var(--color-text-muted)]" data-thinking><Loader2 size={14} className="animate-spin text-[var(--color-accent)]" />Thinking…</div>}
        </div>
      </div>
    </div>
  );
}, (a, b) => a.me.id === b.me.id && a.me.name === b.me.name && sameUnit(a.unit, b.unit));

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

/** Behind my own name: change it, and who pays for what I ask. */
function You({ room, reload }: { room: Room; reload: () => void }) {
  const [me, setMe] = useState<Who>({ name: room.me.name, icon: room.me.icon ?? "person" });
  const [key, setKey] = useState("");
  const [note, setNote] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const changed = me.name.trim() !== room.me.name || me.icon !== (room.me.icon ?? "person");
  const save = async (e: React.FormEvent) => {
    e.preventDefault();
    const r = await call("PATCH", "/me", me);
    if (r.status !== 200) return setNote(r.body.error ?? "Couldn't change it.");
    keepWho(me);
    setNote("");
    reload();
    panel.current?.hidePopover();
  };
  const pay = async (body?: { key: string }) => {
    setKey("");
    const r = await call(body ? "POST" : "DELETE", "/key", body);
    setNote(r.status === 200 ? "" : r.body.error ?? "Couldn't use that key.");
    reload();
  };
  return (
    <>
      <button type="button" popoverTarget="guest-you" id="youBtn" title="You" className={`flex h-9 items-center gap-1.5 rounded-lg px-1.5 text-sm ${CHROME_QUIET}`}>
        <PersonAvatar kind="me" icon={room.me.icon} className="h-6 w-6 rounded-md" />
        <span className="max-w-28 truncate max-sm:sr-only">{room.me.name}</span>
        <ChevronDown size={13} />
      </button>
      <div ref={panel} popover="auto" id="guest-you" className="w-[min(21rem,calc(100vw-1.5rem))] rounded-xl border border-[var(--color-border-strong)] bg-[var(--color-panel)] p-4 text-[var(--color-text)] shadow-xl">
        <form onSubmit={save}>
          <WhoFields value={me} onChange={setMe} />
          <button type="submit" id="whoSave" disabled={!changed || !me.name.trim()} className={`mt-4 w-full ${BUTTON}`}>Save</button>
        </form>
        <div className="mt-4 border-t border-[var(--color-border)] pt-3 text-sm">
          <p id="spend">{room.ownKey ? "Your own API key pays for your messages." : `You've used $${room.spentUsd.toFixed(2)} of $${room.capUsd.toFixed(2)} today. The host pays.`}</p>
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
  const [tries, setTries] = useState(0);
  const [text, setText] = useState("");
  const log = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const pinned = useRef(true);
  const [jump, setJump] = useState(false);
  const { wear } = theme;

  const end = useCallback(() => { setEnded(true); remember(TOKEN, null); }, []);
  /** Who's here, what I've used and whether the agent is answering; with `all`, the messages too. */
  const reload = useCallback(async (all = false) => {
    const [r, m] = await Promise.all([call<Room>("GET", "/me"), all ? call("GET", "/messages") : null]);
    if (r.status === 401) return end();
    if (r.status !== 200) return;
    setRoom(r.body);
    if (r.body.theme) wear(r.body.theme);
    setAsk((s) => {
      const fresh = fromChat({ ...r.body, canEdit: r.body.me.canEdit, messages: m?.status === 200 ? m.body : [] });
      // Mid-answer the stream is ahead of a read; otherwise the host's word frees a page that missed the turn's end.
      const msgs = m?.status === 200 && !(s.busy && r.body.busy && s.msgs.length) ? fresh.msgs : s.msgs;
      return { ...fresh, msgs, notice: s.notice };
    });
  }, [end, wear]);

  useEffect(() => {
    const es = new EventSource(`${API}/api/guest/events?token=${encodeURIComponent(token)}`);
    const on = (name: string, f: (d: any) => void) => es.addEventListener(name, (e) => f(JSON.parse((e as MessageEvent).data)));
    // The host sends words in steps of 33 ms (messages/hold.rs): what comes together is drawn together, one draw a step.
    let held: any[] = [], timer = 0;
    const flush = () => { timer = 0; const evs = held; held = []; setAsk((s) => evs.reduce(onStream, s)); };
    on("stream", (env) => {
      if (env.perspectiveZoneId) return;
      held.push(env.event);
      timer ||= window.setTimeout(flush, 16);
      if (["done", "cancelled", "error"].includes(env.event?.type)) void reload();
    });
    on("share-presence", (d) => setRoom((r) => ({ ...r, people: d.people })));
    on("chat-title-updated", (d) => d.title && setRoom((r) => ({ ...r, chat: { ...r.chat, title: d.title } })));
    on("theme", wear);
    es.addEventListener("lagged", () => void reload(true));
    // On every (re)connect: what was missed while the stream was down may be a whole answer, or the end of one.
    es.addEventListener("ready", () => void reload(true));
    es.addEventListener("ended", () => { es.close(); end(); });
    let again = 0;
    es.onerror = () => {
      void reload();
      // The browser tries again by itself, but gives up when something in between answers for the host.
      if (es.readyState === EventSource.CLOSED) again = window.setTimeout(() => setTries((n) => n + 1), 5000);
    };
    // Closing the page ends the stream at once, and with it the guest's place in "who's here".
    const bye = () => es.close();
    addEventListener("pagehide", bye);
    return () => { removeEventListener("pagehide", bye); clearTimeout(timer); clearTimeout(again); es.close(); };
  }, [end, reload, wear, tries]);

  useEffect(() => { document.title = `${room.chat.title || "Shared chat"} · shared`; }, [room.chat.title]);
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
    setText("");
    typingAt.current = 0;
    // A turn that fails before it starts says nothing on the stream: ask the host after a moment.
    window.setTimeout(() => void reload(), 6000);
  };

  const { me, capped, ownKey, capUsd } = room;
  const writing = room.people.filter((p) => p.typing && p.id !== me.id).map((p) => p.name);
  const notice = ended ? GONE
    : !me.canEdit ? "The host made you view-only: you can read along, but not write."
    : ask.notice ? ask.notice.replace("The host's agent", "The agent")
    : capped && !ownKey ? `You've reached today's limit of $${capUsd.toFixed(2)}, so the agent can't answer you until tomorrow. You can still read along, and the host can raise the limit.` : "";
  const units = thread(ask.msgs, ask.busy && !ended);
  return (
    <main id="room" className="mz-guest-page flex h-dvh flex-col">
      <header className="border-b border-[var(--color-border)] pt-[env(safe-area-inset-top)]">
        <div className="mx-auto flex h-14 w-full max-w-[49.5rem] items-center gap-2 px-3 sm:gap-3">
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
        {ended ? <button type="button" onClick={onOut} className="mb-2 text-sm underline underline-offset-2">I have a new code</button> : me.canEdit && (
          <form id="say" onSubmit={send} className="mz-composer flex items-end gap-2 border p-1.5">
            <textarea id="text" ref={box} rows={1} value={text} placeholder="Message everyone and the agent" aria-label="Message" enterKeyHint="send"
              className="max-h-[38vh] min-h-9 flex-1 resize-none bg-transparent px-2 py-1.5 text-base leading-6 outline-none"
              onChange={(e) => { setText(e.target.value); if (e.target.value.trim()) typing(true); }} onBlur={() => typing(false)}
              onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !imeEnter(e.nativeEvent)) { e.preventDefault(); void send(); } }} />
            <button id="sendBtn" type="submit" aria-label="Send" title={ask.busy ? "The agent is answering" : "Send"} disabled={ask.busy || !text.trim()} className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-lg ${PRIMARY_ACTION}`}><ArrowUp size={18} /></button>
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
  const enter = useCallback(async () => {
    const r = await call<Room>("GET", "/me");
    if (r.status === 200) { if (r.body.theme) theme.wear(r.body.theme); setRoom(r.body); return; }
    if (r.status === 401) { token = ""; remember(TOKEN, null); setWhy("Your invite has ended. Ask the host for a new link."); return; }
    setWhy(r.body.error ?? "Couldn't open the chat.");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    // Someone who joined before comes straight back in as themselves, unless the link is for another chat.
    const code = decodeURIComponent(location.hash.slice(1));
    token = code && code !== recall(CODE) ? "" : recall(TOKEN) ?? "";
    if (token) void enter(); else setWhy("");
  }, [enter]);
  if (room) return <Room first={room} theme={theme} onOut={() => { token = ""; setRoom(null); setWhy(""); }} />;
  return why === null ? null : <Join theme={theme} why={why} onIn={enter} />;
}

createRoot(document.getElementById("root")!).render(<Page />);

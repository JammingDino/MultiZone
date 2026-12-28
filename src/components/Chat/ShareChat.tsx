/**
 * Live sharing, the host's side (docs/LIVE_SHARING.md): the Share button in a
 * chat's header with who's here, and the Share dialog — the link, the guests
 * with their spend against the cap, remove a guest, stop sharing. A board's
 * share (phase 2) is the same dialog keyed "board:<id>": its share is that of
 * the board's room chat, and guests can be made view-only.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { Check, Copy, Eye, Loader2, Pencil, Users, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { PersonAvatar } from "@/components/Message/PersonAvatar";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { More } from "@/components/common/ClampText";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText, plainError } from "@/lib/errors";
import { costText } from "@/lib/goals";
import { toolLabel } from "@/lib/stepSummary";
import { emptyAsk, onStream, refused, reread, sent, type HostAsk, HOST_LIMIT } from "@/lib/hostAsk";
import { currentSession } from "@/lib/remote/transport";
import { boardTab, chatTab, openBeside, openTab } from "@/lib/tabLayout";
import type { Board, ChatShare } from "@/lib/types";

const INPUT =
  "rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1.5 text-sm outline-none coarse:min-h-10 focus:border-[var(--color-accent)]";
const SECONDARY =
  "mz-tap rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

/** Chats shared right now, so typing in one tells its guests (`noteHostTyping`). */
const shared = new Set<string>();
let lastTyping = 0;

/** The host typed in a chat: its guests see "Host · typing…" if it is shared. */
export function noteHostTyping(chatId: string) {
  const now = Date.now();
  if (!shared.has(chatId) || now - lastTyping < 3000) return;
  lastTyping = now;
  void api.chatSharePresence(chatId, true).catch(() => {});
}

/** "board:<id>" names a board's share; anything else is a chat id. */
const boardOf = (key: string) => (key.startsWith("board:") ? key.slice(6) : null);

/** Each share as last read, so the dialog opens at its full height from what its button knows, then reads it again. */
const lastRead = new Map<string, ChatShare | null>();

/** The chat's (or board's) share, kept current by the share-presence event. */
export function useShare(chatId: string): [ChatShare | null, (s: ChatShare | null) => void, () => void] {
  const [share, put] = useState<ChatShare | null>(() => lastRead.get(chatId) ?? null);
  const setShare = (s: ChatShare | null) => { lastRead.set(chatId, s); put(s); };
  const board = boardOf(chatId);
  const reload = () => void (board ? api.getBoardShare(board) : api.getChatShare(chatId)).then(setShare).catch(() => {});
  useEffect(() => {
    reload();
    let off: (() => void) | undefined;
    let dead = false;
    api.onSharePresence((e) => (board || e.chatId === chatId) && reload()).then((u) => (dead ? u() : (off = u)));
    return () => {
      dead = true;
      off?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chatId]);
  useEffect(() => {
    if (share?.active) shared.add(chatId);
    else shared.delete(chatId);
  }, [share?.active, chatId]);
  // "Typing" lapses on the computer after a few seconds with no event to say so: look again.
  useEffect(() => {
    if (!share?.people.some((p) => p.typing)) return;
    const t = window.setTimeout(reload, 7000);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [share]);
  return [share, setShare, reload];
}

/** In the chat's header: Share, or who's here once it is shared. */
export function ShareButton({ chatId }: { chatId: string }) {
  const [share] = useShare(chatId);
  const openShare = useApp((s) => s.openShare);
  // The host counts as here while the chat is on screen.
  useEffect(() => {
    if (!share?.active) return;
    void api.chatSharePresence(chatId).catch(() => {});
    const t = window.setInterval(() => void api.chatSharePresence(chatId).catch(() => {}), 20_000);
    return () => window.clearInterval(t);
  }, [share?.active, chatId]);
  const guests = (share?.people ?? []).filter((p) => p.kind === "guest");
  const typing = guests.filter((p) => p.typing).map((p) => p.name);
  return (
    <button
      type="button"
      onClick={() => openShare(chatId)}
      data-share-button={chatId}
      className={`mz-hit flex items-center gap-1 rounded px-1.5 py-0.5 text-xs hover:bg-[var(--color-surface-hover)] ${share?.active ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}
      title={share?.active ? `Shared: ${guests.map((g) => g.name).join(", ") || "nobody here yet"}` : "Share this chat with someone on your network"}
      aria-label={share?.active ? "Sharing: who's here" : "Share chat"}
    >
      {guests.length ? guests.slice(0, 3).map((g) => <PersonAvatar key={g.id} id={g.id} icon={g.icon} className="h-4 w-4 rounded" />) : <Users size={13} />}
      {share?.active ? (
        <span data-share-people className="max-w-[12.5rem] truncate whitespace-nowrap">
          {guests.length === 0 ? "Shared" : guests.map((g) => g.name).join(", ")}
          {typing.length > 0 && <span className="text-[var(--color-text-muted)]"> · {typing.join(", ")} typing…</span>}
        </span>
      ) : (
        <span className="mz-share-label">Share</span>
      )}
    </button>
  );
}

/** On a board's toolbar: Share, or who's here once it is shared. `onShare` tells the board whether it is live, and its room chat. */
export function BoardShareButton({ boardId, onShare }: { boardId: string; onShare: (s: ChatShare | null) => void }) {
  const [share] = useShare(`board:${boardId}`);
  const openShare = useApp((s) => s.openShare);
  useEffect(() => onShare(share), [share, onShare]);
  useEffect(() => {
    const chat = share?.active ? share.chatId : undefined;
    if (!chat) return;
    void api.chatSharePresence(chat).catch(() => {});
    const t = window.setInterval(() => void api.chatSharePresence(chat).catch(() => {}), 20_000);
    return () => window.clearInterval(t);
  }, [share?.active, share?.chatId]);
  const guests = (share?.people ?? []).filter((p) => p.kind === "guest");
  return (
    <button type="button" onClick={() => openShare(`board:${boardId}`)} data-board-share={boardId}
      className={`flex items-center gap-1 rounded p-1.5 text-xs ${share?.active ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)] hover:text-[var(--color-text)]"}`}
      title={share?.active ? `Shared: ${guests.map((g) => g.name).join(", ") || "nobody here yet"}` : "Share this board: draw on it live with someone on your network"}
      aria-label={share?.active ? "Sharing: who's here" : "Share board"}>
      <Users size={16} />
      {share?.active && <span data-share-people className="max-w-[8.75rem] truncate whitespace-nowrap">{guests.length ? guests.map((g) => g.name).join(", ") : "Shared"}</span>}
    </button>
  );
}

/** Mounted once; shows the dialog for `shareChatId`. */
export function ShareDialogHost() {
  const chatId = useApp((s) => s.shareChatId);
  const openShare = useApp((s) => s.openShare);
  if (chatId === JOIN || chatId?.startsWith(`${JOIN}:`)) return <JoinBoardDialog start={chatId.slice(JOIN.length + 1)} onClose={() => openShare(null)} />;
  return chatId ? <ShareDialog chatId={chatId} onClose={() => openShare(null)} /> : null;
}

/** `openShare(JOIN)` opens "Join a shared board…" (live sharing phase 4); `join:<link>` with the link filled in. */
export const JOIN = "join";

/** Join another MultiZone app's shared board by its link: the board opens as a tab synced live with the host. */
function JoinBoardDialog({ start, onClose }: { start: string; onClose: () => void }) {
  const [link, setLink] = useState(start);
  const [name, setName] = useState(() => { try { return localStorage.getItem("mz.joinName") ?? ""; } catch { return ""; } });
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const join = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await api.joinBoard(link, name);
      try { localStorage.setItem("mz.joinName", name.trim()); } catch { /* private window */ }
      await useApp.getState().loadBoards();
      useApp.getState().updateTabLayout((l) => openTab(l, boardTab(r.boardId)));
      onClose();
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal onClose={onClose} header={<ModalTitle>Join a shared board</ModalTitle>} size="dialog" className="w-[28.75rem]">
      <form className="flex flex-col gap-3 px-5 py-4 text-sm" onSubmit={(e) => { e.preventDefault(); void join(); }}>
        <p className="text-[var(--color-text-muted)]">Paste a link from someone's MultiZone to draw on their board live. Your own agent can draw too, on your models.</p>
        <label className="flex flex-col gap-1">Share link
          <input autoFocus className={INPUT} value={link} onChange={(e) => setLink(e.target.value)} placeholder="http://100.101.102.103:8765/guest/board#ABCD-EFGH-JKMN" data-join-link />
        </label>
        <label className="flex flex-col gap-1">Your name, as the others see it
          <input className={INPUT} value={name} onChange={(e) => setName(e.target.value)} maxLength={40} data-join-name />
        </label>
        {err && <p role="alert" className="text-[var(--color-danger-ink,#c0392b)]">{err}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className={SECONDARY} onClick={onClose}>Cancel</button>
          <button type="submit" className={`mz-tap rounded-lg px-3.5 py-1.5 text-[0.78125rem] font-semibold disabled:opacity-50 ${PRIMARY_ACTION}`} disabled={busy || !link.trim() || !name.trim()} data-join-go>
            {busy ? <Loader2 size={14} className="animate-spin" /> : "Join"}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** An ended joined board as an ordinary board of yours, opened in a tab beside it. */
export async function makeEditableCopy(boardId: string): Promise<Board> {
  const b = await api.copyJoinedBoard(boardId);
  useApp.getState().updateTabLayout((l) => openTab(l, boardTab(b.id), true));
  return b;
}

/** The host's agent, asked from a joined board: its room chat, answering as it streams. Same limits as a browser guest. */
function HostAskPanel({ boardId, host, onClose }: { boardId: string; host: string; onClose: () => void }) {
  const [st, setSt] = useState<HostAsk>(emptyAsk);
  const [text, setText] = useState("");
  const log = useRef<HTMLDivElement>(null);
  const read = useCallback(() => api.getHostAgent(boardId).then(
    (r) => setSt((s) => reread(s, r, r.messages)),
    (e) => setSt((s) => refused(s, plainError(e))),
  ), [boardId]);
  useEffect(() => {
    void read();
    const off = api.onHostAsk((e) => {
      if (e.boardId !== boardId) return;
      if (e.ready) void read(); // the stream came back: a `done` may have been missed
      else {
        setSt((s) => onStream(s, e.event));
        // No event tells a guest the host's limit stopped it: the host says when asked.
        if (["done", "cancelled", "error"].includes(e.event?.type)) void api.getHostAgent(boardId).then((r) => setSt((s) => ({ ...s, limited: !!r.limited })), () => {});
      }
    });
    return () => { void off.then((f) => f()); };
  }, [boardId, read]);
  useEffect(() => { log.current?.scrollTo({ top: log.current.scrollHeight }); }, [st.msgs]);
  const send = async () => {
    const q = text.trim();
    if (!q || st.busy) return;
    setSt(sent);
    try {
      // A refusal that says "still answering" right after a done is a moment's lag on the host: waited out here, panel busy.
      for (let tries = 0; ; tries++) {
        try { await api.askHostAgent(boardId, q); break; }
        catch (e) { if (tries >= 5 || !/still answering/i.test(plainError(e))) throw e; await new Promise((r) => setTimeout(r, 1000)); }
      }
      setText("");
      // A turn that fails before it starts says nothing on the stream: ask the host after a moment.
      window.setTimeout(() => void read(), 6000);
    } catch (e) {
      setSt((s) => refused(s, plainError(e)));
      void read(); // "still answering" should leave the box waiting, not free
    }
  };
  return (
    <div data-host-ask className="fixed bottom-4 right-4 z-40 flex h-[26.25rem] w-[23.75rem] max-w-[calc(100vw-2rem)] flex-col rounded-lg border border-[var(--color-border)] bg-[var(--color-bg)] shadow-xl">
      <div className="flex items-center justify-between border-b border-[var(--color-border)] px-3 py-2 text-sm">
        <span className="font-medium" title={`The agent on ${host}, on the host's models. The host's limits apply to you.`}>Ask the host's agent</span>
        <button type="button" aria-label="Close" onClick={onClose} className="mz-tap -my-1 -mr-1 flex items-center justify-center rounded p-1 text-[var(--color-text-muted)] hover:text-[var(--color-text)]"><X size={14} /></button>
      </div>
      <div ref={log} className="flex-1 space-y-2 overflow-y-auto px-3 py-2 text-[0.8125rem]">
        {st.msgs.length === 0 && <p className="text-[var(--color-text-muted)]">The host's chat for the board. Your question goes to their agent, on their models; everyone sees it. Yours is “Ask my agent”.</p>}
        {st.msgs.filter((m) => m.text || m.tool).map((m) => (
          <div key={m.id} data-host-msg={m.role}>
            <div className="text-2xs text-[var(--color-text-muted)]">{m.who}</div>
            <div className="whitespace-pre-wrap">{m.text}{m.tool && <span className="text-[var(--color-text-muted)]"> Using {m.tool}…</span>}</div>
          </div>
        ))}
        {st.busy && <div className="text-2xs text-[var(--color-text-muted)]" data-host-busy>The host's agent is answering…</div>}
      </div>
      {st.limited && !st.busy && !st.notice && <p role="status" data-host-limit className="px-3 pb-1 text-xs text-[var(--color-danger-ink,#e5484d)]">{HOST_LIMIT}</p>}
      {st.notice && <p role="alert" data-host-notice className="px-3 pb-1 text-xs text-[var(--color-danger-ink,#e5484d)]">{st.notice}</p>}
      {!st.canEdit && !st.notice && <p className="px-3 pb-1 text-xs text-[var(--color-text-muted)]">The host made you view-only: you can read along but not ask.</p>}
      <form className="flex gap-2 border-t border-[var(--color-border)] p-2" onSubmit={(e) => { e.preventDefault(); void send(); }}>
        <input className={`${INPUT} flex-1`} value={text} onChange={(e) => setText(e.target.value)} placeholder="Ask the host's agent…" maxLength={4000} data-host-text />
        <button type="submit" disabled={st.busy || !text.trim()} data-host-send className={`mz-tap rounded-lg px-3 py-1.5 text-[0.78125rem] font-semibold disabled:opacity-50 ${PRIMARY_ACTION}`}>Send</button>
      </form>
    </div>
  );
}

/** On a joined board's toolbar, in place of Share: whose board it is, and your agent's chat for it. */
export function JoinedBadge({ boardId, joined }: { boardId: string; joined: NonNullable<Board["joined"]> }) {
  const chat = joined.chatId;
  const [ask, dialog] = useConfirmDelete();
  const [err, setErr] = useState("");
  const [asking, setAsking] = useState(false);
  const leave = async () => {
    if (!(await ask({ name: "this board", action: "Leave", detail: "Removes your copy and its link here. The host's board is untouched." }))) return;
    try { await api.deleteBoard(boardId); } catch (e) { setErr(errorText(e)); }
  };
  return (
    <span className="flex max-w-full flex-wrap items-center gap-1 text-xs" data-joined={joined.ended ? "ended" : "live"}>
      <span className={`flex items-center gap-1 rounded p-1.5 ${joined.ended ? "text-[var(--color-text-muted)]" : "text-[var(--color-accent)]"}`}
        title={joined.ended ? "The share has ended: this copy is read-only." : `Joined from ${joined.host} as ${joined.name}`}>
        <Users size={16} />
        <span className="max-w-[10rem] truncate whitespace-nowrap">{joined.ended ? "Share ended · read-only" : `Joined as ${joined.name}`}</span>
      </span>
      {chat && (
        <button type="button" data-joined-ask
          onClick={() => useApp.getState().updateTabLayout((l) => openBeside(l, chatTab(chat)))}
          className="mz-hit whitespace-nowrap rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="Your own agent, on your models: it can draw on this board">
          Ask my agent
        </button>
      )}
      {!joined.ended && (
        <button type="button" data-joined-ask-host onClick={() => setAsking((a) => !a)}
          className="mz-hit whitespace-nowrap rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="Your question goes to the host's agent, on their models. Their limits apply.">
          Ask the host's agent
        </button>
      )}
      {asking && !joined.ended && <HostAskPanel boardId={boardId} host={joined.host} onClose={() => setAsking(false)} />}
      {joined.ended && (
        <button type="button" data-joined-copy onClick={() => void makeEditableCopy(boardId).catch((e) => setErr(errorText(e)))}
          title="A board of your own with this drawing, not linked to the host."
          className="mz-hit whitespace-nowrap rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
          Make an editable copy
        </button>
      )}
      <button type="button" data-joined-leave onClick={() => void leave()} title="Remove this board and forget its link; the host's board is untouched"
        className="mz-hit rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-danger,#e5484d)] hover:text-[var(--color-danger-ink,#e5484d)]">
        Leave
      </button>
      {err && <span className="text-[var(--color-danger-ink,#e5484d)]">{err}</span>}
      {dialog}
    </span>
  );
}

const dollars = (n: number) => `$${n.toFixed(2)}`;
const CAN_ASK = "When a guest asks, the agent goes only by the messages they can see and the zone's prompt. When you ask, it also goes by your files, attachments, earlier tool results and project notes, and guests see that answer too.";

function ShareDialog({ chatId: key, onClose }: { chatId: string; onClose: () => void }) {
  const [share, setShare, reload] = useShare(key);
  const board = boardOf(key);
  // A board's share is its room chat's: once shared, every change goes to that chat's share.
  const chatId = board ? (share?.chatId ?? "") : key;
  const defaultCap = useApp((s) => s.appSettings.shareGuestDailyCapUsd ?? 1);
  const chatTitle = useApp((s) => s.chats.find((c) => c.id === chatId)?.title ?? "this chat");
  const [boardTitle, setBoardTitle] = useState("this board");
  useEffect(() => { if (board) void api.getBoard(board).then((b) => setBoardTitle(b.title)).catch(() => {}); }, [board]);
  const title = board ? boardTitle : chatTitle;
  const [cap, setCap] = useState<string>("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => setCap(String(share?.capUsd ?? defaultCap)), [share?.capUsd, defaultCap]);

  async function run(f: () => Promise<ChatShare | void>) {
    setBusy(true);
    setError(null);
    try {
      const next = await f();
      if (next) setShare(next);
      else reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const capUsd = Number(cap);
  const capOk = cap.trim() !== "" && Number.isFinite(capUsd) && capUsd >= 0;
  // Off the network, a browser window's own address (this computer's) still works; the app window has none.
  const here = currentSession()?.baseUrl;
  const link = share?.active ? (share.public || share.onNetwork || !here ? share.link : `${here}${share.path}`) : null;

  return (
    <Modal onClose={onClose} header={<ModalTitle>Share “{title}”</ModalTitle>} size="dialog" className="w-[28.75rem]">
      <div className="flex flex-col gap-3 px-5 py-4 text-sm" data-share-dialog>
        {!share ? (
          <Loader2 size={16} className="animate-spin" />
        ) : !share.active ? (
          <>
            {board ? (
              <p>
                Invite someone on your network or Tailscale. They open a link, no account, and draw on this board with you live. They can ask the agent in the board's chat.
              </p>
            ) : (
              <p>
                Invite someone on your network or Tailscale. They open a link, no account, and see this chat live. They can ask the agent.
              </p>
            )}
            <p className="text-xs text-[var(--color-text-muted)]">
              Guests see {board ? "this board and its chat" : "this whole chat"}, but nothing else on your computer. While shared, the agent only searches the web{board ? ", draws on this board" : ""} and makes charts. Guests see that it made one, not the chart itself. It gets no files, commands, browser, MCP servers, memories or settings. You pay for the model, up to one daily limit for all guests together.
            </p>
            <p className="text-xs text-[var(--color-text-muted)]" data-share-limits>{CAN_ASK}</p>
            <label className="flex flex-wrap items-center gap-2 text-xs">
              Daily limit for all guests together, $
              <input className={`${INPUT} w-24`} value={cap} onChange={(e) => setCap(e.target.value)} inputMode="decimal" aria-label="Daily limit for all guests together, in dollars" />
            </label>
          </>
        ) : (
          <>
            <div>
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">{share.share && share.share.expiresAt > Date.now()
                ? `Send this link or code. It works until ${new Date(share.share.expiresAt).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "numeric", minute: "2-digit" })}; anyone with it can join.`
                : "This link has run out, so nobody new can join with it. New link makes one for 24 hours. Guests already in stay."}</div>
              <div className="flex items-center gap-2">
                <input readOnly value={link ?? share.path ?? ""} className={`${INPUT} min-w-0 flex-1 font-mono text-xs`} aria-label="Invite link" data-share-link onFocus={(e) => e.target.select()} />
                <button
                  type="button"
                  className={SECONDARY}
                  onClick={() => void navigator.clipboard?.writeText(link ?? share.code ?? "").then(() => setCopied(true))}
                  title="Copy the link"
                >
                  {copied ? <Check size={13} /> : <Copy size={13} />}
                </button>
              </div>
              <div className="mt-1 text-xs">
                Code: <span className="font-mono" data-share-code>{share.code}</span>
              </div>
              {!share.onNetwork && !share.public && (
                <div className="mt-1 text-xs text-[var(--color-text-muted)]">
                  Only your computer can open the link yet. Turn on remote access in{" "}
                  <button type="button" className="mz-hit text-[var(--color-accent)] hover:underline" onClick={() => { onClose(); useApp.getState().setSettingsTab("remote"); useApp.getState().openSettings(); }}>Settings → Phone & remote</button>.
                </div>
              )}
            </div>
            <div className="rounded-md border border-[var(--color-border)] px-3 py-2 text-xs coarse:pb-3 coarse:pt-1" data-share-public={share.public ? "on" : "off"}>
              <label className="flex items-center gap-2 font-medium coarse:min-h-10">
                <input type="checkbox" checked={!!share.public} disabled={busy} onChange={(e) => { const on = e.target.checked; void run(() => api.updateChatShare(chatId, { public: on })); }} />
                Public link, for friends without Tailscale
                {busy && <Loader2 size={12} className="animate-spin" />}
              </label>
              <p className={`mt-1 coarse:mt-0 ${share.public ? "text-amber-500" : "text-[var(--color-text-muted)]"}`}>
                {share.public
                  ? "On: anyone with the link can join from the internet (Tailscale Funnel). It reaches only this share's guest page, and goes off when you stop sharing or quit."
                  : "Off. When on, anyone with the link can join from the internet. Needs Tailscale with Funnel allowed. Guests can bring their own API key."}
              </p>
            </div>
            <div>
              <div className="mb-1 text-xs font-medium">Guests</div>
              {(share.guests ?? []).length === 0 ? (
                <div className="text-xs text-[var(--color-text-muted)]">Nobody has joined yet.</div>
              ) : (
                <ul className="flex flex-col gap-1" data-share-guests>
                  {share.guests!.map((g) => (
                    <li key={g.id} className="flex items-center gap-2 text-xs" data-guest={g.name}>
                      <span className={`h-2 w-2 rounded-full ${g.here ? "bg-[var(--color-success,#3a3)]" : "bg-[var(--color-border)]"}`} title={g.here ? "Here now" : "Away"} />
                      <PersonAvatar id={g.id} icon={g.icon} className="h-5 w-5 rounded" />
                      <span className="flex-1 truncate">{g.name}</span>
                      <span className="text-[var(--color-text-muted)]" title={g.unpriced ? "Some of this guest's use has no price (set one in Settings → Usage), so the limit can't count it" : undefined}>
                        {costText(g.spentUsd, g.unpriced, dollars)} today{g.unpriced ? " · unpriced" : ""}
                      </span>
                      {board && (
                        <button type="button" className="mz-tap flex items-center justify-center rounded p-0.5 hover:text-[var(--color-accent)]" disabled={busy} data-guest-access={g.canEdit === false ? "view" : "edit"}
                          title={g.canEdit === false ? `${g.name} can only watch: let them draw` : `${g.name} can draw: make them view-only`}
                          aria-label={g.canEdit === false ? `Let ${g.name} draw` : `Make ${g.name} view-only`}
                          onClick={() => void run(() => api.setChatGuestAccess(chatId, g.id, g.canEdit === false))}>
                          {g.canEdit === false ? <Eye size={13} /> : <Pencil size={13} />}
                        </button>
                      )}
                      <button type="button" className="mz-tap flex items-center justify-center rounded p-0.5 hover:text-[var(--color-danger-ink)]" title={`Remove ${g.name}: their link stops working`} aria-label={`Remove ${g.name}`}
                        disabled={busy} onClick={() => void run(() => api.removeChatGuest(chatId, g.id))}>
                        <X size={13} />
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
            <label className="flex flex-wrap items-center gap-2 text-xs">
              Daily limit for all guests together, $
              <input className={`${INPUT} w-24`} value={cap} onChange={(e) => setCap(e.target.value)} inputMode="decimal" aria-label="Daily limit for all guests together, in dollars" />
              <button type="button" className={SECONDARY} disabled={busy || !capOk || capUsd === share.capUsd} onClick={() => void run(() => api.updateChatShare(chatId, { capUsd }))}>
                Save
              </button>
            </label>
            <div className={`text-xs ${share.capped ? "text-[var(--color-danger-ink)]" : "text-[var(--color-text-muted)]"}`} data-share-spent>
              Guests have used {costText(share.spentUsd, share.unpriced, dollars)} of {dollars(share.capUsd ?? 0)} today{share.capped ? ": limit reached" : ""}.
            </div>
            <div className="text-xs text-[var(--color-text-muted)]" data-share-limits>{CAN_ASK}</div>
            <More className="-mt-2">What the agent may do here: {[...new Set((share.guestTools ?? []).map((t) => toolLabel(t).toLowerCase()))].join(", ") || "only answer"}. The daily limit counts guests you removed too.</More>
          </>
        )}
        {error && <div className="text-xs text-[var(--color-danger-ink)]">{error}</div>}
      </div>
      <div className="flex justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
        {share?.active ? (
          <>
            <button type="button" className={SECONDARY} disabled={busy} onClick={() => void run(() => api.updateChatShare(chatId, { newCode: true, hours: 24 }))} title="New code: the old link stops for anyone yet to join">
              New link
            </button>
            <button type="button" className={`${SECONDARY} hover:!border-[var(--color-danger)] hover:!text-[var(--color-danger-ink)]`} disabled={busy} onClick={() => void run(() => api.endChatShare(chatId))} data-share-stop>
              Stop sharing
            </button>
          </>
        ) : (
          <>
            <button type="button" onClick={onClose} className={SECONDARY}>Cancel</button>
            <button type="button" disabled={busy || !share || !capOk} className={`mz-tap rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`} onClick={() => void run(() => (board ? api.startBoardShare(board, capUsd) : api.startChatShare(chatId, capUsd)))} data-share-start>
              {board ? "Share this board" : "Share this chat"}
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

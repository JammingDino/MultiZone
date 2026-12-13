/**
 * Live sharing, the host's side (docs/LIVE_SHARING.md): the Share button in a
 * chat's header with who's here, and the Share dialog — the link, the guests
 * with their spend against the cap, remove a guest, stop sharing. A board's
 * share (phase 2) is the same dialog keyed "board:<id>": its share is that of
 * the board's room chat, and guests can be made view-only.
 */
import { useEffect, useState } from "react";
import { Check, Copy, Eye, Loader2, Pencil, Users, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { useConfirmDelete } from "@/components/common/ConfirmDelete";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { currentSession } from "@/lib/remote/transport";
import { boardTab, chatTab, openBeside, openTab } from "@/lib/tabLayout";
import type { Board, ChatShare } from "@/lib/types";

const INPUT =
  "rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]";
const SECONDARY =
  "rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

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

/** The chat's (or board's) share, kept current by the share-presence event. */
export function useShare(chatId: string): [ChatShare | null, (s: ChatShare | null) => void, () => void] {
  const [share, setShare] = useState<ChatShare | null>(null);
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
      className={`flex items-center gap-1 rounded px-1.5 py-0.5 text-xs hover:bg-[var(--color-surface-hover)] ${share?.active ? "text-[var(--color-accent)]" : "text-[var(--color-text-muted)]"}`}
      title={share?.active ? `Shared: ${guests.map((g) => g.name).join(", ") || "nobody here yet"}` : "Share this chat with someone on your network"}
      aria-label={share?.active ? "Sharing: who's here" : "Share chat"}
    >
      <Users size={13} />
      {share?.active ? (
        <span data-share-people className="max-w-[200px] truncate whitespace-nowrap">
          {guests.length === 0 ? "Shared" : guests.map((g) => g.name).join(", ")}
          {typing.length > 0 && <span className="text-[var(--color-text-muted)]"> · {typing.join(", ")} typing…</span>}
        </span>
      ) : (
        <span>Share</span>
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
      {share?.active && <span data-share-people className="max-w-[140px] truncate whitespace-nowrap">{guests.length ? guests.map((g) => g.name).join(", ") : "Shared"}</span>}
    </button>
  );
}

/** Mounted once; shows the dialog for `shareChatId`. */
export function ShareDialogHost() {
  const chatId = useApp((s) => s.shareChatId);
  const openShare = useApp((s) => s.openShare);
  if (chatId === JOIN) return <JoinBoardDialog onClose={() => openShare(null)} />;
  return chatId ? <ShareDialog chatId={chatId} onClose={() => openShare(null)} /> : null;
}

/** `openShare(JOIN)` opens "Join a shared board…" (live sharing phase 4). */
export const JOIN = "join";

/** Join another MultiZone app's shared board by its link: the board opens as a tab synced live with the host. */
function JoinBoardDialog({ onClose }: { onClose: () => void }) {
  const [link, setLink] = useState("");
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
    <Modal onClose={onClose} header={<ModalTitle>Join a shared board</ModalTitle>} size="dialog" className="w-[460px]">
      <form className="flex flex-col gap-3 px-5 py-4 text-sm" onSubmit={(e) => { e.preventDefault(); void join(); }}>
        <p className="text-[var(--color-text-muted)]">Paste the link someone sent you from their MultiZone. You draw on their board live, and your own agent can draw on it too, on your models.</p>
        <label className="flex flex-col gap-1">Share link
          <input autoFocus className={INPUT} value={link} onChange={(e) => setLink(e.target.value)} placeholder="http://100.101.102.103:8765/guest/board#ABCD-EFGH-JKMN" data-join-link />
        </label>
        <label className="flex flex-col gap-1">Your name, as the others see it
          <input className={INPUT} value={name} onChange={(e) => setName(e.target.value)} maxLength={40} data-join-name />
        </label>
        {err && <p role="alert" className="text-[var(--color-danger,#c0392b)]">{err}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className={SECONDARY} onClick={onClose}>Cancel</button>
          <button type="submit" className={`rounded-lg px-3.5 py-1.5 text-[12.5px] font-semibold disabled:opacity-50 ${PRIMARY_ACTION}`} disabled={busy || !link.trim() || !name.trim()} data-join-go>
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

/** On a joined board's toolbar, in place of Share: whose board it is, and your agent's chat for it. */
export function JoinedBadge({ boardId, joined }: { boardId: string; joined: NonNullable<Board["joined"]> }) {
  const chat = joined.chatId;
  const [ask, dialog] = useConfirmDelete();
  const [err, setErr] = useState("");
  const leave = async () => {
    if (!(await ask({ name: "this board", action: "Leave", detail: "Your copy and its link are removed from this app. The host's board is untouched." }))) return;
    try { await api.deleteBoard(boardId); } catch (e) { setErr(errorText(e)); }
  };
  return (
    <span className="flex items-center gap-1 text-xs" data-joined={joined.ended ? "ended" : "live"}>
      <span className={`flex items-center gap-1 rounded p-1.5 ${joined.ended ? "text-[var(--color-text-muted)]" : "text-[var(--color-accent)]"}`}
        title={joined.ended ? "The share has ended: this copy is read-only." : `Joined from ${joined.host} as ${joined.name}`}>
        <Users size={16} />
        <span className="max-w-[160px] truncate whitespace-nowrap">{joined.ended ? "Share ended · read-only" : `Joined as ${joined.name}`}</span>
      </span>
      {chat && (
        <button type="button" data-joined-ask
          onClick={() => useApp.getState().updateTabLayout((l) => openBeside(l, chatTab(chat)))}
          className="rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]"
          title="Your own agent, on your models: it can draw on this board">
          Ask your agent
        </button>
      )}
      {joined.ended && (
        <button type="button" data-joined-copy onClick={() => void makeEditableCopy(boardId).catch((e) => setErr(errorText(e)))}
          title="A board of your own with this drawing: no link to the host. This copy stays as it is."
          className="whitespace-nowrap rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-accent)] hover:text-[var(--color-accent)]">
          Make an editable copy
        </button>
      )}
      <button type="button" data-joined-leave onClick={() => void leave()} title="Remove this board from this app and forget its link; the host is not touched"
        className="rounded border border-[var(--color-border)] px-2 py-1 hover:border-[var(--color-danger,#e5484d)] hover:text-[var(--color-danger,#e5484d)]">
        Leave
      </button>
      {err && <span className="text-[var(--color-danger,#e5484d)]">{err}</span>}
      {dialog}
    </span>
  );
}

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
    <Modal onClose={onClose} header={<ModalTitle>Share “{title}”</ModalTitle>} size="dialog" className="w-[460px]">
      <div className="flex flex-col gap-3 px-5 py-4 text-sm" data-share-dialog>
        {!share ? (
          <Loader2 size={16} className="animate-spin" />
        ) : !share.active ? (
          <>
            {board ? (
              <p>
                Invite someone on your network or Tailscale. They open a link in their browser, no account, and draw on this board with you, live, each
                with their own cursor. Edits made at once are merged, and undo takes back only your own. They can ask the agent in the board's chat.
              </p>
            ) : (
              <p>
                Invite someone on your network or Tailscale. They open a link in their browser, no account, and see this chat live. They can ask the agent;
                everyone sees the answer.
              </p>
            )}
            <p className="text-xs text-[var(--color-text-muted)]">
              Guests see {board ? "this board and its chat" : "this whole chat"}, but nothing else on your computer. While it's shared, the agent here only searches the web and draws charts: no
              files, commands, browser, MCP servers, memories or settings. You pay for the model, up to a daily limit per guest.
            </p>
            <label className="flex items-center gap-2 text-xs">
              Daily limit per guest, $
              <input className={`${INPUT} w-24`} value={cap} onChange={(e) => setCap(e.target.value)} inputMode="decimal" aria-label="Daily limit per guest in dollars" />
            </label>
          </>
        ) : (
          <>
            <div>
              <div className="mb-1 text-xs text-[var(--color-text-muted)]">Send this link (or the code). It works for 24 hours; anyone with it can join.</div>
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
                  This computer isn't on the network yet, so only it can open the link. Turn on remote access in Settings → Phone &amp; remote and pick your
                  network or Tailscale.
                </div>
              )}
            </div>
            <div className="rounded-md border border-[var(--color-border)] px-3 py-2 text-xs" data-share-public={share.public ? "on" : "off"}>
              <label className="flex items-center gap-2 font-medium">
                <input type="checkbox" checked={!!share.public} disabled={busy} onChange={(e) => { const on = e.target.checked; void run(() => api.updateChatShare(chatId, { public: on })); }} />
                Public link, for friends without Tailscale
                {busy && <Loader2 size={12} className="animate-spin" />}
              </label>
              <p className={`mt-1 ${share.public ? "text-amber-500" : "text-[var(--color-text-muted)]"}`}>
                {share.public
                  ? "On: anyone with the link can join from the open internet, through Tailscale Funnel. It reaches only this share's guest page, nothing else on your computer. It goes off when you switch this off, stop sharing, or quit."
                  : "Off. On puts this share on the open internet through Tailscale Funnel: anyone with the link can join, not only people on your network. Needs Tailscale signed in, with Funnel allowed in your tailnet. Guests can bring their own API key."}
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
                      <span className="flex-1 truncate">{g.name}</span>
                      <span className={g.capped ? "text-[var(--color-danger)]" : "text-[var(--color-text-muted)]"} title={g.unpriced ? "Some of this guest's use has no price (set one in Settings → Usage), so the limit can't count it" : undefined}>
                        ${g.spentUsd.toFixed(2)} of ${g.capUsd.toFixed(2)} today{g.capped ? " · limit reached" : ""}{g.unpriced ? " · unpriced" : ""}
                      </span>
                      {board && (
                        <button type="button" className="rounded p-0.5 hover:text-[var(--color-accent)]" disabled={busy} data-guest-access={g.canEdit === false ? "view" : "edit"}
                          title={g.canEdit === false ? `${g.name} can only watch: let them draw` : `${g.name} can draw: make them view-only`}
                          aria-label={g.canEdit === false ? `Let ${g.name} draw` : `Make ${g.name} view-only`}
                          onClick={() => void run(() => api.setChatGuestAccess(chatId, g.id, g.canEdit === false))}>
                          {g.canEdit === false ? <Eye size={13} /> : <Pencil size={13} />}
                        </button>
                      )}
                      <button type="button" className="rounded p-0.5 hover:text-[var(--color-danger)]" title={`Remove ${g.name}: their link stops working`} aria-label={`Remove ${g.name}`}
                        disabled={busy} onClick={() => void run(() => api.removeChatGuest(chatId, g.id))}>
                        <X size={13} />
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
            <label className="flex items-center gap-2 text-xs">
              Daily limit per guest, $
              <input className={`${INPUT} w-24`} value={cap} onChange={(e) => setCap(e.target.value)} inputMode="decimal" aria-label="Daily limit per guest in dollars" />
              <button type="button" className={SECONDARY} disabled={busy || !capOk || capUsd === share.capUsd} onClick={() => void run(() => api.updateChatShare(chatId, { capUsd }))}>
                Save
              </button>
            </label>
            <div className="text-xs text-[var(--color-text-muted)]">The agent here may use: {(share.guestTools ?? []).join(", ").replace(/_/g, " ") || "no tools"}.</div>
          </>
        )}
        {error && <div className="text-xs text-[var(--color-danger)]">{error}</div>}
      </div>
      <div className="flex justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
        {share?.active ? (
          <>
            <button type="button" className={SECONDARY} disabled={busy} onClick={() => void run(() => api.updateChatShare(chatId, { newCode: true }))} title="A new code: the old link stops working for anyone who hasn't joined">
              New link
            </button>
            <button type="button" className={`${SECONDARY} hover:!border-[var(--color-danger)] hover:!text-[var(--color-danger)]`} disabled={busy} onClick={() => void run(() => api.endChatShare(chatId))} data-share-stop>
              Stop sharing
            </button>
          </>
        ) : (
          <>
            <button type="button" onClick={onClose} className={SECONDARY}>Cancel</button>
            <button type="button" disabled={busy || !share || !capOk} className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`} onClick={() => void run(() => (board ? api.startBoardShare(board, capUsd) : api.startChatShare(chatId, capUsd)))} data-share-start>
              {board ? "Share this board" : "Share this chat"}
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

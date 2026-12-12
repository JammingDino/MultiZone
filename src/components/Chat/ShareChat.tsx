/**
 * Live sharing, the host's side (docs/LIVE_SHARING.md): the Share button in a
 * chat's header with who's here, and the Share dialog — the link, the guests
 * with their spend against the cap, remove a guest, stop sharing.
 */
import { useEffect, useState } from "react";
import { Check, Copy, Loader2, Users, X } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";
import { currentSession } from "@/lib/remote/transport";
import type { ChatShare } from "@/lib/types";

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

/** The chat's share, kept current by the share-presence event. */
function useShare(chatId: string): [ChatShare | null, (s: ChatShare | null) => void, () => void] {
  const [share, setShare] = useState<ChatShare | null>(null);
  const reload = () => void api.getChatShare(chatId).then(setShare).catch(() => {});
  useEffect(() => {
    reload();
    let off: (() => void) | undefined;
    let dead = false;
    api.onSharePresence((e) => e.chatId === chatId && reload()).then((u) => (dead ? u() : (off = u)));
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

/** Mounted once; shows the dialog for `shareChatId`. */
export function ShareDialogHost() {
  const chatId = useApp((s) => s.shareChatId);
  const openShare = useApp((s) => s.openShare);
  return chatId ? <ShareDialog chatId={chatId} onClose={() => openShare(null)} /> : null;
}

function ShareDialog({ chatId, onClose }: { chatId: string; onClose: () => void }) {
  const [share, setShare, reload] = useShare(chatId);
  const defaultCap = useApp((s) => s.appSettings.shareGuestDailyCapUsd ?? 1);
  const title = useApp((s) => s.chats.find((c) => c.id === chatId)?.title ?? "this chat");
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
  const link = share?.active ? (share.onNetwork || !here ? share.link : `${here}${share.path}`) : null;

  return (
    <Modal onClose={onClose} header={<ModalTitle>Share “{title}”</ModalTitle>} size="dialog" className="w-[460px]">
      <div className="flex flex-col gap-3 px-5 py-4 text-sm" data-share-dialog>
        {!share ? (
          <Loader2 size={16} className="animate-spin" />
        ) : !share.active ? (
          <>
            <p>
              Invite someone on your network or Tailscale. They open a link in their browser, no account, and see this chat live. They can ask the agent;
              everyone sees the answer.
            </p>
            <p className="text-xs text-[var(--color-text-muted)]">
              Guests see this whole chat, but nothing else on your computer. While it's shared, the agent here only searches the web and draws charts: no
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
              {!share.onNetwork && (
                <div className="mt-1 text-xs text-[var(--color-warning,var(--color-text-muted))]">
                  This computer isn't on the network yet, so only it can open the link. Turn on remote access in Settings → Phone &amp; remote and pick your
                  network or Tailscale.
                </div>
              )}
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
            <button type="button" disabled={busy || !share || !capOk} className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`} onClick={() => void run(() => api.startChatShare(chatId, capUsd))} data-share-start>
              Share this chat
            </button>
          </>
        )}
      </div>
    </Modal>
  );
}

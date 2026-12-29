import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { Loader2, Lock } from "lucide-react";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { useTts } from "@/store/tts";
import { REREAD_ON_OPEN, pruneChatMaps } from "@/lib/chatMaps";
import { deleteChat } from "@/lib/archiveActions";
import { byId } from "@/lib/byId";
import { reportError } from "@/lib/reportError";
import { phoneStandalone } from "@/lib/remote/phone";
import { idleExpired, idleMinutes, isLockedNow, lockRoot, setUnlocked, useChatLocks } from "@/lib/chatLock";
import { isLocalBrowser, isRemote } from "@/lib/remote/transport";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { errorText } from "@/lib/errors";

/**
 * Chat locks in the window (0.20). Passwords go to Rust and a yes or no comes
 * back; nothing here can open a chat on its own — the transcript read is
 * refused by Rust until `unlock_chat` has said yes this session.
 */

/** Said wherever a lock is set: what is encrypted, and when (0.21, `chat_lock/seal.rs`). */
const ENCRYPTION =
  "While locked and closed, its messages, title and files are encrypted on disk and hidden from search.";

const INPUT =
  "w-full rounded-md border border-[var(--color-border)] bg-[var(--color-bg)] px-2.5 py-1.5 text-sm outline-none focus:border-[var(--color-accent)]";
const SECONDARY =
  "rounded border border-[var(--color-border)] px-3 py-1.5 text-xs hover:border-[var(--color-accent)] hover:text-[var(--color-accent)] disabled:opacity-50";

const notEncryptedText = (full: boolean) => full
  ? "There is no room left on this computer's disk, so what's in it can still be read there. Free up some space; MultiZone then encrypts it by itself."
  : "What's in it can still be read on this computer's disk. MultiZone tries again every minute.";

/**
 * Sync with Rust's session state — on start, after a reload, and whenever
 * chats change (a lock closed elsewhere: "Lock now" on another device, the
 * window going to the tray). What Rust no longer has open is closed here too.
 */
export function refreshLockStatus() {
  api
    .chatLockStatus()
    .then((s) => {
      const { unlocked, notEncrypted } = useChatLocks.getState();
      const gone = unlocked.filter((r) => !s.unlocked.includes(r));
      const stuck = Object.keys(s.notEncrypted ?? {}).find((r) => !(r in (notEncrypted ?? {})));
      useChatLocks.setState(s);
      if (stuck) reportError("A locked chat isn't encrypted yet")(notEncryptedText(!!s.notEncrypted?.[stuck]));
      for (const root of gone) dropTranscripts(root);
    })
    .catch(console.error);
}

/**
 * What this page holds of a chat goes as soon as it is shut here: its lock closed, or it was given one on another screen
 * while it was open on this one. So nothing on screen keeps showing it.
 */
function dropShut() {
  const { chats, messagesByChat, replayChatId } = useApp.getState();
  const { unlocked, shut: before } = useChatLocks.getState();
  const shut = new Set(chats.filter((c) => isLockedNow(chats, c.id, unlocked)).map((c) => c.id));
  const ids = new Set([...shut].filter((id) => !before.has(id)));
  if (!ids.size && shut.size === before.size) return;
  useChatLocks.setState({ shut });
  if (!ids.size) return;
  // An answer being read aloud goes on without the page; one of another chat may.
  const { activeMessageId, stop } = useTts.getState();
  if (activeMessageId && !Object.entries(messagesByChat).some(([id, ms]) => !ids.has(id) && ms.some((m) => m.id === activeMessageId))) stop();
  // The run replay covers the whole panel, so no unlock screen takes its place.
  useApp.setState((s) => ({ ...pruneChatMaps(s, ids, REREAD_ON_OPEN), ...(replayChatId && ids.has(replayChatId) ? { replayChatId: null } : {}) }));
}
useApp.subscribe((s, was) => { if (s.chats !== was.chats) dropShut(); });
useChatLocks.subscribe((s, was) => { if (s.unlocked !== was.unlocked) dropShut(); });

/** Shut a lock and its branches on this page. */
export function dropTranscripts(root: string) {
  setUnlocked(root, false);
  void useApp.getState().refreshChats();
}

/** Close a lock ("Lock now", or just after locking) — everywhere it is open. */
export async function closeLock(root: string) {
  await api.relockChat(root);
  dropTranscripts(root);
}

/**
 * Idle relock (0.21). The person's own keyboard, pointer and touch keep this
 * screen's unlocks open; past the idle time they close, here and in Rust, for
 * this screen only. Rust closes them a minute later on its own, for a page
 * that is frozen or gone. A phone whose screen goes off or that leaves the app
 * locks at once — that is its screen lock. Started once, by the chat panel.
 */
let watching = false;
let lastActive = Date.now();
let lastReport = 0;
/** Rust's backstop is a minute behind ours, so this lands well inside it. */
const REPORT_EVERY_MS = 30_000;
/** When any window or tab of this app was last used: an unlock is theirs together, so one left alone doesn't close it for the one in use. */
const ACTIVE = "ui.lockActive";
let lastShared = 0;
const usedAnywhere = () => {
  const now = Date.now();
  lastActive = Math.min(lastActive, now); // the clock was put back: a time still to come would keep every lock open until then
  try { const other = Number(localStorage.getItem(ACTIVE)) || 0; return other > now ? lastActive : Math.max(lastActive, other); } catch { return lastActive; }
};

export function watchIdle() {
  if (watching || typeof window === "undefined") return;
  watching = true;
  const anyOpen = () => useChatLocks.getState().unlocked.length > 0;
  const minutes = () => idleMinutes(useApp.getState().appSettings.chatLockIdleMinutes);
  const active = (e: Event) => {
    // A layout shift under a still mouse fires moves with no movement in them.
    if (e instanceof PointerEvent && e.type === "pointermove" && !e.movementX && !e.movementY) return;
    // The first touch after a sleep comes before the timer: it must not count as never having left.
    if (Date.now() - lastActive > 1000) check();
    lastActive = Date.now();
    if (!anyOpen()) return;
    if (Math.abs(lastActive - lastShared) > 1000) try { localStorage.setItem(ACTIVE, String((lastShared = lastActive))); } catch { /* storage is off */ }
    if (Math.abs(lastActive - lastReport) > REPORT_EVERY_MS) {
      lastReport = lastActive;
      api.chatLockActivity(false).catch(() => {});
    }
  };
  for (const type of ["keydown", "pointerdown", "pointermove", "wheel", "touchstart"]) {
    window.addEventListener(type, active, { capture: true, passive: true });
  }
  // The password was typed just now, maybe in another window.
  useChatLocks.subscribe((s, was) => { if (s.unlocked.length > was.unlocked.length) lastActive = Date.now(); look(); });
  const relock = () => {
    if (!anyOpen()) return;
    for (const root of useChatLocks.getState().unlocked) dropTranscripts(root);
    api.chatLockActivity(true).catch(console.error);
  };
  const check = () => {
    if (idleExpired(usedAnywhere(), Date.now(), minutes())) relock();
  };
  // Often, as a timer stands still in sleep and what was open shows until it goes off; only while something is open.
  let timer: ReturnType<typeof setInterval> | undefined;
  const look = () => { if (anyOpen()) timer ??= setInterval(check, 3_000); else timer = void clearInterval(timer); };
  look();
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") check();
    else if (isRemote() && !isLocalBrowser() && minutes() > 0) relock();
  });
}

const couldNotRead = (n: number) => `${n === 1 ? "One part" : `${n} parts`} of this chat couldn't be decrypted and ${n === 1 ? "is" : "are"} kept as ${n === 1 ? "it is" : "they are"}. Everything else is open.`;

/** The pane: the chat itself, or its unlock screen while it is locked. */
export function LockGate({ chatId, children }: { chatId: string; children: ReactNode }) {
  const chats = useApp((s) => s.chats);
  const unlocked = useChatLocks((s) => s.unlocked);
  const root = lockRoot(chats, chatId);
  const unreadable = useChatLocks((s) => (root && s.unreadable?.[root]) || 0);
  if (!root || unlocked.includes(root)) return (
    <>
      {unreadable > 0 && <div role="status" className="border-b border-[var(--color-border)] px-4 py-2 text-xs text-[var(--color-text-muted)]">{couldNotRead(unreadable)}</div>}
      {children}
    </>
  );
  return <UnlockScreen root={root} chatId={chatId} />;
}

function UnlockScreen({ root, chatId }: { root: string; chatId: string }) {
  const rootChat = useApp((s) => byId(s.chats, root));
  const appPasswordSet = useChatLocks((s) => s.appPasswordSet);
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const perChat = rootChat?.lockKind === "chat";
  const full = useChatLocks((s) => s.notEncrypted?.[root]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!password || busy) return;
    setBusy(true);
    setError(null);
    try {
      if (await api.unlockChat(root, password)) {
        setUnlocked(root, true);
        refreshLockStatus(); // whether anything in it could not be decrypted
        // Lists call a locked chat "Locked chat"; fetch them again for its real title.
        void useApp.getState().refreshChats();
      }
      else setError("Wrong password.");
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
      setPassword("");
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center p-6">
      <form onSubmit={submit} className="flex w-full max-w-xs flex-col items-center gap-3 text-center">
        <Lock size={28} className="text-[var(--color-text-muted)]" />
        <div className="text-sm font-medium">
          {root === chatId ? "This chat is locked" : `Locked with “${rootChat?.title ?? "its parent chat"}”`}
        </div>
        <input
          type="password"
          autoFocus
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          placeholder={perChat ? "This chat's password" : "App password"}
          aria-label="Password"
          className={INPUT}
        />
        {error && <div className="text-xs text-[var(--color-danger-ink)]">{error}</div>}
        <button type="submit" disabled={!password || busy} className={`flex items-center gap-1.5 rounded px-4 py-1.5 text-xs ${PRIMARY_ACTION}`}>
          {busy && <Loader2 size={13} className="animate-spin" />}
          Unlock
        </button>
        <p className="text-xs text-[var(--color-text-muted)]">
          {perChat && appPasswordSet
            ? "Forgot it? The app password opens this chat too."
            : "A forgotten password can't be recovered. Without it this chat can't be opened or deleted."}
          {" "}It locks again when you lock it, after idling, or on restart.
        </p>
        {full !== undefined && <p role="status" className="text-xs text-[var(--color-danger-ink)]">Not encrypted yet. {notEncryptedText(full)}</p>}
      </form>
    </div>
  );
}

/** Said before a lock or a delete that takes the user's own versions of the chat's file along. */
export const keptGoes = (n: number) => `${n === 1 ? "Your edited copy" : `Your ${n} edited copies`} of its file in the Markdown folder will be deleted too.`;

/** "Lock chat…": the app password (creating it the first time) or its own. */
export function LockDialog({ chatId, onClose }: { chatId: string; onClose: () => void }) {
  const appPasswordSet = useChatLocks((s) => s.appPasswordSet);
  const refreshChats = useApp((s) => s.refreshChats);
  // A password is made in the app's own window only (`set_app_lock_password`, the lock route): said here, not after two typings.
  const remote = isRemote(), atComputer = !appPasswordSet && remote;
  const [mode, setMode] = useState<"app" | "chat">("app");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [kept, setKept] = useState(0);
  useEffect(() => void api.keptEdits(chatId, true).then(setKept, () => {}), [chatId]);
  // Typing a password is only needed when one is being made.
  const making = !remote && (mode === "chat" || !appPasswordSet);
  const ready = making ? password.length > 0 && password === confirm : !atComputer;

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      if (mode === "app" && !appPasswordSet) {
        await api.setAppLockPassword(null, password);
        useChatLocks.setState({ appPasswordSet: true });
      }
      await api.lockChat(chatId, mode === "chat" ? password : undefined);
      await closeLock(chatId);
      await refreshChats();
      onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  const choice = (value: "app" | "chat", label: string, off = false) => (
    <label className={`flex items-center gap-2 text-sm ${off ? "text-[var(--color-text-muted)]" : "cursor-pointer"}`}>
      <input type="radio" name="lock-mode" checked={mode === value} disabled={off} onChange={() => setMode(value)} />
      {label}
    </label>
  );

  return (
    <Modal onClose={onClose} header={<ModalTitle>Lock chat</ModalTitle>} size="dialog" className="w-[26.25rem]">
      <form onSubmit={submit}>
        <div className="flex flex-col gap-3 px-5 py-4">
          {atComputer ? (
            <p className="text-sm" data-testid="lock-at-computer">
              Set an app password first: Settings → Data, in the app's window on your computer.
            </p>
          ) : (
            <>
              {choice("app", appPasswordSet ? "Use the app password" : "Create an app password for all locked chats")}
              {choice("chat", "Give this chat its own password", remote)}
              {remote && <p className="-mt-2 pl-6 text-xs text-[var(--color-text-muted)]">Only in the app's window on your computer.</p>}
            </>
          )}
          {making && (
            <>
              <input type="password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)}
                placeholder={mode === "app" ? "New app password" : "Password for this chat"} aria-label="Password" className={INPUT} />
              <input type="password" value={confirm} onChange={(e) => setConfirm(e.target.value)}
                placeholder="Type it again" aria-label="Confirm password" className={INPUT} />
              {confirm.length > 0 && confirm !== password && (
                <div className="text-xs text-[var(--color-danger-ink)]">The two don't match.</div>
              )}
            </>
          )}
          <p className="text-xs text-[var(--color-text-muted)]">
            {ENCRYPTION}
            {phoneStandalone() ? " If your computer has a copy of this chat, it stays readable there." : " If your phone has a copy of this chat, it stays readable there."}
            {mode === "chat"
              ? " Forget it and only the app password (if set before locking) can open this."
              : " Forget the app password and the chat is lost: nobody can decrypt it."}
          </p>
          {kept > 0 && <p className="text-xs text-[var(--color-text)]">{keptGoes(kept)}</p>}
          {error && <div className="text-xs text-[var(--color-danger-ink)]">{error}</div>}
        </div>
        <div className="flex justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
          <button type="button" onClick={onClose} className={SECONDARY}>Cancel</button>
          <button type="submit" disabled={!ready || busy} className={`flex items-center gap-1.5 rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}>
            {busy ? <Loader2 size={13} className="animate-spin" /> : <Lock size={13} />}
            Lock
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** "Remove lock…": the password again, not just an open session. */
export function RemoveLockDialog({ chatId, onClose }: { chatId: string; onClose: () => void }) {
  const refreshChats = useApp((s) => s.refreshChats);
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [gone, setGone] = useState<string | null>(null);
  // A lock comes off in the app's own window only (no route for it): said at once, not after the password.
  const remote = isRemote();

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!password || busy) return;
    setBusy(true);
    setError(null);
    try {
      const unreadable = await api.removeChatLock(chatId, password);
      if (unreadable === null) return setError("Wrong password.");
      setUnlocked(chatId, false);
      await refreshChats();
      if (unreadable) setGone(`The lock is off. ${couldNotRead(unreadable)}`);
      else onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal onClose={onClose} header={<ModalTitle>Remove lock</ModalTitle>} size="dialog" className="w-[23.75rem]">
      <form onSubmit={submit}>
        <div className="flex flex-col gap-3 px-5 py-4">
          {remote ? <p className="text-sm" data-testid="lock-at-computer">A lock can only be removed at the computer, in the app's own window.</p> : gone ? <p role="status" className="text-sm">{gone}</p> : <input type="password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)}
            placeholder="Its password, or the app password" aria-label="Password" className={INPUT} />}
          {error && <div className="text-xs text-[var(--color-danger-ink)]">{error}</div>}
        </div>
        <div className="flex justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
          <button type="button" onClick={onClose} className={SECONDARY}>{gone || remote ? "Close" : "Cancel"}</button>
          {!gone && !remote && <button type="submit" disabled={!password || busy} className={`rounded px-3 py-1.5 text-xs ${PRIMARY_ACTION}`}>
            Remove lock
          </button>}
        </div>
      </form>
    </Modal>
  );
}

/** How many study sets deleting a locked chat asks about, from the refusal that asks. */
export const setsAsked = (err: unknown) => Number(errorText(err).match(/(\d+) study sets? came from this locked chat/)?.[1] ?? 0);

/** Deleting a chat under a closed lock asks for its password first (decided 30 Nov), and what becomes of its study sets.
 *  `sets`: it is open, and only that is left to ask. */
export function DeleteLockedDialog({ chatId, sets: known = 0, onClose }: { chatId: string; sets?: number; onClose: () => void }) {
  const [sets, setSets] = useState(known);
  const [fate, setFate] = useState<"delete" | "keep">();
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const ready = (!!password || known > 0) && (!sets || !!fate);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    setError(null);
    try {
      await deleteChat(chatId, password || undefined, fate);
      onClose();
    } catch (err) {
      const asked = setsAsked(err);
      if (asked) setSets(asked);
      else setError(errorText(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal onClose={onClose} header={<ModalTitle>Delete locked chat</ModalTitle>} size="dialog" className="w-[23.75rem]">
      <form onSubmit={submit}>
        <div className="flex flex-col gap-3 px-5 py-4">
          <p className="text-xs text-[var(--color-text-muted)]">
            {known ? "What this locked chat saved to memory goes too." : "Locked. Enter its password or the app password to delete it and its branches. What it saved to memory goes too."}
          </p>
          {!known && <input type="password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)}
            placeholder="Its password, or the app password" aria-label="Password" className={INPUT} />}
          {sets > 0 && (
            <fieldset className="flex flex-col gap-2 text-sm" data-testid="locked-study-sets">
              <legend className="mb-2">{sets === 1 ? "A study set came from this chat." : `${sets} study sets came from this chat.`}</legend>
              {([["delete", sets === 1 ? "Delete it too" : "Delete them too"], ["keep", sets === 1 ? "Keep it. Anyone who opens the app can see it" : "Keep them. Anyone who opens the app can see them"]] as const).map(([v, label]) => (
                <label key={v} className="flex cursor-pointer items-center gap-2">
                  <input type="radio" name="study-sets" checked={fate === v} onChange={() => setFate(v)} />
                  {label}
                </label>
              ))}
            </fieldset>
          )}
          {error && <div className="text-xs text-[var(--color-danger-ink)]">{error}</div>}
        </div>
        <div className="flex justify-end gap-2 border-t border-[var(--color-border)] px-5 py-3">
          <button type="button" onClick={onClose} className={SECONDARY}>Cancel</button>
          <button type="submit" disabled={!ready || busy}
            className="rounded bg-[var(--color-danger)] px-3 py-1.5 text-xs text-white disabled:opacity-50">
            Delete
          </button>
        </div>
      </form>
    </Modal>
  );
}

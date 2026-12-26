import { create } from "zustand";
import type { Chat } from "@/lib/types";

/**
 * Chat locks, window side (0.20). Rust holds the passwords and decides; this is
 * only what the window needs to draw the right thing: which chat's lock covers
 * a chat, and which locks this session has opened.
 */

type LockFields = Pick<Chat, "id" | "parentChatId" | "lockKind">;
const byIdCache = new WeakMap<readonly LockFields[], Map<string, LockFields>>();

/**
 * The chat whose lock covers `id` — itself, or its nearest locked ancestor (a
 * branch or sub-agent is under its parent's lock). Same walk as Rust's
 * `chat_lock::lock_root`, bounded the same way.
 */
export function lockRoot(chats: readonly LockFields[], id: string): string | null {
  // The sidebar asks once per row; a map per call made each render O(chats²)
  // (1 s of 2 opening a chat with 2,000 in the list). The store's array is
  // replaced, never mutated, so one map per array is enough.
  let byId = byIdCache.get(chats);
  if (!byId) byIdCache.set(chats, (byId = new Map(chats.map((c) => [c.id, c]))));
  let cur = byId.get(id);
  for (let i = 0; cur && i < 64; i++) {
    if (cur.lockKind) return cur.id;
    cur = cur.parentChatId ? byId.get(cur.parentChatId) : undefined;
  }
  return null;
}

/** The chats under a lock, by id, for when their list can't be read (a reload with no connection). */
const LOCKED = "ui.locked";
const lockedBefore = (): string[] => { try { return JSON.parse(localStorage.getItem(LOCKED) ?? "[]"); } catch { return []; } };

/** Note which chats of this list are locked; one that isn't in it (another computer's) stays as it was. */
export function rememberLocked(chats: readonly LockFields[]) {
  const here = new Set(chats.map((c) => c.id));
  const all = [...lockedBefore().filter((id) => !here.has(id)), ...chats.filter((c) => lockRoot(chats, c.id)).map((c) => c.id)];
  try { if (all.length) localStorage.setItem(LOCKED, JSON.stringify(all)); else localStorage.removeItem(LOCKED); } catch { /* storage is full or off */ }
}

/** May this chat's words be kept on the device? Not under a lock. */
export function keepable(chats: readonly LockFields[], id: string): boolean {
  if (lockRoot(chats, id)) return false;
  return byIdCache.get(chats)!.has(id) || !lockedBefore().includes(id);
}

interface ChatLocks {
  /** Lock roots opened this session. Rust forgets them on restart; so do we. */
  unlocked: string[];
  appPasswordSet: boolean;
  /** Open lock roots holding values that could not be decrypted, and how many. */
  unreadable?: Record<string, number>;
  /** Closed lock roots that could not be encrypted yet; true when the disk is full. */
  notEncrypted?: Record<string, boolean>;
  /** The chats this page may not show now; a new set only when it changes, so a list of what was found can look again. */
  shut: ReadonlySet<string>;
}

export const useChatLocks = create<ChatLocks>(() => ({ unlocked: [], appPasswordSet: false, shut: new Set() }));

export function setUnlocked(root: string, open: boolean) {
  useChatLocks.setState((s) => ({
    unlocked: open ? [...new Set([...s.unlocked, root])] : s.unlocked.filter((r) => r !== root),
  }));
}

/**
 * Idle relock (0.21): minutes without the person's own keyboard, pointer or
 * touch before every open lock closes again; 0 is never. Read the same way as
 * Rust's `chat_lock::idle_minutes` — anything else is the default.
 */
export const DEFAULT_IDLE_MINUTES = 15;
export const IDLE_CHOICES = [0, 5, 15, 30, 60] as const;

export function idleMinutes(v: unknown): number {
  return typeof v === "number" && Number.isInteger(v) && v >= 0 && v <= 1440 ? v : DEFAULT_IDLE_MINUTES;
}

export function idleExpired(lastActive: number, now: number, minutes: number): boolean {
  return minutes > 0 && now - lastActive >= minutes * 60_000;
}

/** Locked and not opened this session: draw the unlock screen, read nothing. */
export function isLockedNow(chats: readonly LockFields[], id: string, unlocked: readonly string[]): boolean {
  const root = lockRoot(chats, id);
  return root !== null && !unlocked.includes(root);
}

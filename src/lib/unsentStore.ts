/**
 * Messages waiting to be sent ("Will send when connected"), on this device: they were in memory only, so a reload or a
 * phone closing the app lost what the card promised to send. Not kept for a locked chat: that would leave it readable.
 */
const KEY = "ui.unsent";

export function readUnsent<T>(): Record<string, T> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}

/**
 * shortcut: past the storage's few MB (big pictures) they stay in memory only; use the database if that is missed. The
 * message holds its files twice, as sent and as staged (for Edit instead); what is sent is kept first.
 */
export function keepUnsent<T>(all: Record<string, T>, locked: (chatId: string) => boolean) {
  const keep = Object.fromEntries(Object.entries(all).filter(([id]) => !locked(id)));
  const put = (skip?: string) => localStorage.setItem(KEY, JSON.stringify(keep, (k, v) => (k === skip ? undefined : v)));
  try {
    localStorage.removeItem(KEY);
    if (!Object.keys(keep).length) return;
    try { put(); } catch { put("attachments"); }
  } catch { /* storage is off, or full */ }
}

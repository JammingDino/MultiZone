// A phone on its own records, but has no whisper: the audio goes to the paired computer, which transcribes it
// there (docs/NOTEBOOK.md). Direct to the computer's API with the token the phone was given at pairing.
import type { SavedConnection } from "./remote/connections";
import type { Notebook } from "./types";

async function call<T>(c: SavedConnection, method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(`${c.baseUrl}${path}`, {
    method,
    headers: { Authorization: `Bearer ${c.token}`, ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let parsed: unknown = text;
  try { parsed = text ? JSON.parse(text) : undefined; } catch { /* plain text */ }
  if (!res.ok) throw new Error(typeof parsed === "object" && parsed && "error" in parsed ? String((parsed as { error: unknown }).error) : `The computer answered ${res.status}.`);
  return parsed as T;
}

/**
 * Upload a recording (a WAV data URL) as a new recording on the computer: on this board when the computer has it
 * (boards sync), else on a board of its own. Answers the computer's notebook, already transcribing.
 */
export async function sendRecordingToComputer(c: SavedConnection, boardId: string, title: string, src: string): Promise<Notebook> {
  const has = await call(c, "GET", `/api/boards/${encodeURIComponent(boardId)}?pictures=refs`).then(() => true, () => false);
  const nb = await call<Notebook>(c, "POST", "/api/notebooks", { title, new: true, ...(has ? { boardId } : {}) });
  return call<Notebook>(c, "PUT", `/api/notebooks/${nb.id}/audio`, { src, name: "phone-recording.wav" });
}

export const computerNotebook = (c: SavedConnection, id: string) => call<Notebook>(c, "GET", `/api/notebooks/${id}`);

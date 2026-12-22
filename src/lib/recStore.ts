/**
 * A page's recording as it is made, in this browser's own storage (IndexedDB): a reload, a crash or a phone killing the
 * app lost all of it. Written every few seconds, dropped once the recording is handed over.
 */
interface Part { id: string; rate: number; chunks: Float32Array[]; /** the computer its notebook is on: a saved connection's id, or "own"; parts from before 0.23.11 don't say */ on?: string }

/**
 * What to do here with a recording kept for a notebook on computer `on`, when the app is open against `here` and knows the
 * computers `saved`. Only the computer it is on can say its notebook was deleted: another one just never had it. Pairing
 * again gives a computer a new id, so a recording whose computer is no longer known (or never said) is offered where its
 * notebook is found and is otherwise kept.
 */
export const partPlan = (on: string | undefined, here: string, saved: string[]): "ours" | "leave" | "if found" =>
  on === here ? "ours" : on !== undefined && (on === "own" || saved.includes(on)) ? "leave" : "if found";

const asked = <T>(r: IDBRequest<T>) => new Promise<T>((ok, bad) => { r.onsuccess = () => ok(r.result); r.onerror = () => bad(r.error); });
const store = async (mode: IDBTransactionMode) => {
  const open = indexedDB.open("mz-recordings", 1);
  open.onupgradeneeded = () => open.result.createObjectStore("parts", { autoIncrement: true }).createIndex("id", "id");
  return (await asked(open)).transaction("parts", mode).objectStore("parts");
};

export const addPart = async (part: Part) => void (await asked((await store("readwrite")).add(part)));

export async function dropParts(id: string) {
  const s = await store("readwrite");
  for (const key of await asked(s.index("id").getAllKeys(id))) s.delete(key);
}

/** What is still here, by notebook, in the order it was recorded. */
export async function partsLeft(): Promise<Map<string, Omit<Part, "id">>> {
  const left = new Map<string, Omit<Part, "id">>();
  for (const p of (await asked((await store("readonly")).getAll())) as Part[]) {
    const had = left.get(p.id);
    if (had) had.chunks.push(...p.chunks); else left.set(p.id, { rate: p.rate, chunks: [...p.chunks], on: p.on });
  }
  return left;
}

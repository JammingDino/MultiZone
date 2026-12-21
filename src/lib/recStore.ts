/**
 * A page's recording as it is made, in this browser's own storage (IndexedDB): a reload, a crash or a phone killing the
 * app lost all of it. Written every few seconds, dropped once the recording is handed over.
 */
interface Part { id: string; rate: number; chunks: Float32Array[] }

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
export async function partsLeft(): Promise<Map<string, { rate: number; chunks: Float32Array[] }>> {
  const left = new Map<string, { rate: number; chunks: Float32Array[] }>();
  for (const p of (await asked((await store("readonly")).getAll())) as Part[]) {
    const had = left.get(p.id);
    if (had) had.chunks.push(...p.chunks); else left.set(p.id, { rate: p.rate, chunks: [...p.chunks] });
  }
  return left;
}

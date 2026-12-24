import { useEffect, useState } from "react";
import { appCallWords } from "@/lib/tauri";

/** A call's words don't change once made; kept so a turn drawn again doesn't ask again. */
const kept = new Map<string, Promise<string | null>>();

/** The approval card's plain words for a change to the app (Rust `app_words`), for its step's row. Null: not such a call, or none. */
export function useAppWords(call: { id: string; function: { name: string; arguments: string } } | null, chatId: string): string | null {
  const [said, setSaid] = useState<{ id: string; title: string | null } | null>(null);
  const id = call?.function.name === "app_control" ? call.id : null;
  const args = call?.function.arguments ?? "";
  useEffect(() => {
    // Only a whole change has words: a read ("GET") keeps its address, and half-streamed arguments don't parse.
    let method = "GET";
    try { method = String(JSON.parse(args).method ?? "GET").toUpperCase(); } catch { /* still streaming */ }
    if (!id || method === "GET") return;
    let live = true;
    const key = `${chatId} ${id} ${args}`;
    let words = kept.get(key);
    if (!words) kept.set(key, (words = appCallWords(args, chatId).then((w) => (w.whole ? null : w.title), () => { kept.delete(key); return null; })));
    void words.then((title) => live && setSaid({ id, title }));
    return () => { live = false; };
  }, [id, args, chatId]);
  return said && said.id === id ? said.title : null;
}

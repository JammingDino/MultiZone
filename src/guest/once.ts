import { noPage, uuid } from "@/lib/plainHttp";

/** What no answer came to, with the key it went out under. */
const unheard = new Map<string, string>();

/**
 * Sends something the host must not do twice (a join, a message). When no answer comes it goes once more by itself, and a
 * press of the button after that sends the same key too: the host did it the first time, perhaps, and then says what it said.
 */
export async function askOnce(url: string, init: { method: string; headers: Record<string, string>; body: string }): Promise<Response> {
  const what = [init.headers.Authorization, url, init.body].join("\n"), key = unheard.get(what) ?? uuid();
  unheard.set(what, key);
  const ask = () => fetch(url, { ...init, headers: { ...init.headers, "X-Once-Key": key } }).then(noPage);
  const r = await ask().catch(async () => { await new Promise((ok) => setTimeout(ok, 700)); return ask(); });
  if (r.status !== 502 && r.status !== 504) unheard.delete(what); // those two: something in between, answering for the host
  return r;
}

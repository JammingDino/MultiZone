// A guest's event stream read with the token in a header. EventSource can only put it in the address, and a chat's token
// on somebody's board stays out of addresses.

import { noPage } from "../lib/plainHttp.ts";

/** Puts a stream's text together again as it comes: `on` gets each event's name and data. One that can't be read is passed over. */
export function events(on: (name: string, data: any) => void): (text: string) => void {
  let rest = "";
  return (text) => {
    const parts = (rest + text).replace(/\r\n/g, "\n").split("\n\n"); // a proxy may end lines its own way
    rest = parts.pop()!;
    for (const p of parts) {
      let name = "message";
      const data: string[] = [];
      for (const line of p.split("\n")) {
        if (line.startsWith("event:")) name = line.slice(6).trim();
        else if (line.startsWith("data:")) data.push(line.slice(5));
      }
      if (data.length) try { on(name, JSON.parse(data.join("\n"))); } catch (e) { console.error(`guest stream: ${name}`, e); }
    }
  };
}

/** A stream silent for this long is dead (the phone slept, the network changed): the host says something every 5 s (as `QUIET` in joined.rs). */
const QUIET = 30_000;

const wait = (ms: number, stop: AbortSignal) => new Promise<void>((ok) => { const t = setTimeout(ok, ms); stop.addEventListener("abort", () => { clearTimeout(t); ok(); }); });

/** Follows a stream until `stop`, opening it again when it drops. `shut`: the host says this token opens nothing now (401), or
 *  not while it is locked (423). `dropped`: told each time it drops or can't be opened; who takes that asks the host itself. */
export async function follow(url: string, token: string, stop: AbortSignal, on: (name: string, data: any) => void, shut: (status: number) => void, dropped?: () => void, quiet = QUIET) {
  while (!stop.aborted) {
    let open = false;
    const one = new AbortController(), hangUp = () => one.abort();
    stop.addEventListener("abort", hangUp);
    let dead = setTimeout(hangUp, quiet);
    try {
      const r = noPage(await fetch(url, { headers: { Authorization: `Bearer ${token}` }, signal: one.signal }));
      if (r.status === 401 || r.status === 423) return shut(r.status);
      open = r.ok;
      const read = r.ok ? r.body?.getReader() : undefined, text = new TextDecoder(), feed = events(on);
      while (read) {
        const { done, value } = await read.read();
        if (done || stop.aborted) break;
        clearTimeout(dead);
        dead = setTimeout(hangUp, quiet);
        feed(text.decode(value, { stream: true }));
      }
    } catch { /* dropped, silent, or stopped */ } finally {
      clearTimeout(dead);
      stop.removeEventListener("abort", hangUp);
      hangUp();
    }
    if (!stop.aborted) dropped?.();
    await wait(open && !dropped ? 200 : 3000, stop); // one that was open and dropped may have been shut: asked at once
  }
}

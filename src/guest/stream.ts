// A guest's event stream read with the token in a header. EventSource can only put it in the address, and a chat's token
// on somebody's board stays out of addresses.

import { noPage } from "../lib/plainHttp.ts";

/** Puts a stream's text together again as it comes: `on` gets each event's name and data. */
export function events(on: (name: string, data: any) => void): (text: string) => void {
  let rest = "";
  return (text) => {
    const parts = (rest + text).split("\n\n");
    rest = parts.pop()!;
    for (const p of parts) {
      let name = "message", data = "";
      for (const line of p.split("\n")) {
        if (line.startsWith("event:")) name = line.slice(6).trim();
        else if (line.startsWith("data:")) data += line.slice(5);
      }
      if (data) on(name, JSON.parse(data));
    }
  };
}

const wait = (ms: number, stop: AbortSignal) => new Promise<void>((ok) => { const t = setTimeout(ok, ms); stop.addEventListener("abort", () => { clearTimeout(t); ok(); }); });

/** Follows a stream until `stop`, opening it again when it drops. `shut`: the host says this token opens nothing now (401), or
 *  not while it is locked (423). `dropped`: told each time it drops or can't be opened; who takes that asks the host itself. */
export async function follow(url: string, token: string, stop: AbortSignal, on: (name: string, data: any) => void, shut: (status: number) => void, dropped?: () => void) {
  while (!stop.aborted) {
    let open = false;
    try {
      const r = noPage(await fetch(url, { headers: { Authorization: `Bearer ${token}` }, signal: stop }));
      if (r.status === 401 || r.status === 423) return shut(r.status);
      open = r.ok;
      const read = r.ok ? r.body?.getReader() : undefined, text = new TextDecoder(), feed = events(on);
      while (read) {
        const { done, value } = await read.read();
        if (done || stop.aborted) break;
        feed(text.decode(value, { stream: true }));
      }
    } catch { /* dropped, or stopped */ }
    if (!stop.aborted) dropped?.();
    await wait(open && !dropped ? 200 : 3000, stop); // one that was open and dropped may have been shut: asked at once
  }
}

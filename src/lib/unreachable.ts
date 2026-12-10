/**
 * "Can't reach it", said plainly (0.21). Pure, so `scripts/unreachable.test.mjs`
 * imports it directly.
 *
 * Two different things go missing out and about, and they need different words:
 * the MODEL (the backend's HTTP call to the provider failed: its text names the
 * URL) and the COMPUTER (a paired phone's own fetch to the desktop failed: a
 * bare "Failed to fetch" / "Load failed", and the message never arrived).
 */

export interface Unreachable {
  kind: "model" | "computer";
  /** The provider's host, for kind "model". */
  host: string | null;
  /** The host is in Tailscale's 100.64.0.0/10 (or a *.ts.net name). */
  tailscale: boolean;
  /** kind "model": the answer had started and the stream dropped part-way, so the model WAS reachable. */
  cutOff?: true;
}

/** 100.64.0.0/10 is 100.64.x.x through 100.127.x.x. */
export function isTailscaleHost(host: string): boolean {
  const m = /^100\.(\d{1,3})\.\d{1,3}\.\d{1,3}$/.exec(host);
  if (m) return Number(m[1]) >= 64 && Number(m[1]) <= 127;
  return /\.ts\.net$/i.test(host);
}

/** The backend's wording for a provider it could not reach (error.rs, client.rs). */
const MODEL_DOWN = /couldn't connect to (\S+?):? |timed out waiting for (\S+)|error sending request for url \(([^)]+)\)|connection (refused|reset|closed)|the connection to .{1,80} dropped|error decoding response body/i;
/** What a browser's fetch throws when the network is gone. */
const FETCH_DOWN = /failed to fetch|load failed|networkerror|network request failed|the internet connection appears to be offline/i;

/** The backend's words for a stream that died after it began (messages/mod.rs). */
const CUT_OFF = /dropped (part-way|mid-response)/i;

export function classifyUnreachable(e: unknown): Unreachable | null {
  const raw = e instanceof Error ? e.message : typeof e === "string" ? e : String(e);
  if (CUT_OFF.test(raw)) return { kind: "model", host: null, tailscale: false, cutOff: true };
  const m = MODEL_DOWN.exec(raw);
  if (m) {
    const url = m[1] ?? m[2] ?? m[3] ?? "";
    let host: string | null = null;
    try { host = new URL(url).hostname || null; } catch { /* no URL in the text */ }
    return { kind: "model", host, tailscale: !!host && isTailscaleHost(host) };
  }
  if (FETCH_DOWN.test(raw)) return { kind: "computer", host: null, tailscale: false };
  return null;
}

export function unreachableText(u: Unreachable): { headline: string; hint: string } {
  if (u.kind === "computer") {
    return {
      headline: "Can't reach your computer",
      hint: "It may be asleep, or Tailscale or Wi-Fi may be off. Your message is kept and sends when it's back.",
    };
  }
  if (u.cutOff) {
    return { headline: "The answer was cut off.", hint: "What arrived is kept above. Tap Continue to pick it up from there." };
  }
  const at = u.host ? ` at ${u.host}` : "";
  return {
    headline: `Can't reach your model${at}${u.tailscale ? ". Is Tailscale on?" : "."}`,
    hint: "Your message is saved. It retries when the network is back, or tap Retry.",
  };
}

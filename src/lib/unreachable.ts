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
  /** kind "model": the provider's name in the app, when the address in the error is one of them. */
  name?: string;
  /** kind "model": it runs on this computer or a network of the user's own. */
  local?: boolean;
  /** kind "model": the network answered in the service's place, with a web page or (over https) its own certificate. */
  instead?: "page" | "certificate";
}

type Known = { name: string; baseUrl: string };
let known: Known[] = [];
/** The store's providers, so a failed address can be called by its name. */
export const knowProviders = (providers: Known[]) => { known = providers; };

function isLocalHost(host: string): boolean {
  return isTailscaleHost(host) || /^(localhost|\[(::1?|f[cd][0-9a-f]{2}:.*|fe[89ab][0-9a-f]:.*)\]|0\.0\.0\.0|127\.|10\.|192\.168\.|169\.254\.|172\.(1[6-9]|2\d|3[01])\.)|\.(local|localhost|lan|internal|home\.arpa)$|^[^.\[]+$/i.test(host);
}

/** An address on this computer or a network of the user's own: the same answer as Rust's `is_private_host`. */
export function isLocalAddress(url: string | undefined): boolean {
  if (!/^https?:\/\//i.test(url ?? "")) return false;
  try { return isLocalHost(new URL(url!).hostname.replace(/\.$/, "")); } catch { return false; }
}

/** The provider an address belongs to: the longest base URL it starts under, none if two names tie. */
function providerAt(url: URL): string | undefined {
  let best: string[] = [], longest = -1;
  for (const p of known) {
    let base: URL;
    try { base = new URL(p.baseUrl); } catch { continue; }
    const path = base.pathname.replace(/\/+$/, "");
    if (base.host !== url.host || !`${url.pathname}/`.startsWith(`${path}/`)) continue;
    if (path.length > longest) { longest = path.length; best = [p.name]; }
    else if (path.length === longest) best.push(p.name);
  }
  return new Set(best).size === 1 ? best[0] : undefined;
}

/** 100.64.0.0/10 is 100.64.x.x through 100.127.x.x. */
export function isTailscaleHost(host: string): boolean {
  const m = /^100\.(\d{1,3})\.\d{1,3}\.\d{1,3}$/.exec(host);
  if (m) return Number(m[1]) >= 64 && Number(m[1]) <= 127;
  return /\.ts\.net$/i.test(host);
}

/** The backend's wording for a provider it could not reach (error.rs, client.rs). */
const MODEL_DOWN = /(https?:\S+) didn't answer: a web page came back|couldn't connect to (\S+?):? |timed out waiting for (\S+)|error sending request for url \(([^)]+)\)|connection (refused|reset|closed)|the connection to .{1,80} dropped|error decoding response body/i;
/** What a browser's fetch throws when the network is gone. */
const FETCH_DOWN = /failed to fetch|load failed|networkerror|network request failed|the internet connection appears to be offline/i;

/** The backend's words for a stream that died after it began (messages/mod.rs). */
const CUT_OFF = /dropped (part-way|mid-response)/i;

export function classifyUnreachable(e: unknown): Unreachable | null {
  const raw = e instanceof Error ? e.message : typeof e === "string" ? e : String(e);
  if (CUT_OFF.test(raw)) return { kind: "model", host: null, tailscale: false, cutOff: true };
  const m = MODEL_DOWN.exec(raw);
  if (m) {
    const url = m[1] ?? m[2] ?? m[3] ?? m[4] ?? "";
    const instead = m[1] ? "page" : /certificate/i.test(raw) ? "certificate" : undefined;
    let at: URL | null = null;
    // A sentence may follow the address: "…/completions: why" or "…/completions.".
    try { at = new URL(url.replace(/[:.,;]+$/, "")); } catch { /* no URL in the text */ }
    const host = at?.hostname || null;
    const name = at ? providerAt(at) : undefined;
    return { kind: "model", host, tailscale: !!host && isTailscaleHost(host), ...(host && { local: isLocalHost(host) }), ...(name && { name }), ...(instead && { instead }) };
  }
  if (FETCH_DOWN.test(raw)) return { kind: "computer", host: null, tailscale: false };
  return null;
}

/**
 * An answer whose reply was lost on the way back may still have arrived. Before saying it wasn't sent, ask the computer
 * whether it still `waits`; if that can't be reached either, the first failure stands.
 */
export async function unlessArrived<T>(sent: Promise<T>, waits: () => Promise<boolean>): Promise<T | undefined> {
  try {
    return await sent;
  } catch (e) {
    if (classifyUnreachable(e)?.kind !== "computer" || (await waits().catch(() => true))) throw e;
  }
}

/**
 * For a delete, which does no harm twice: the first `ask` may have been done, only its answer lost, and a link that dropped is
 * often back in a moment. So it is asked again before it is said to have failed; the second finds it gone, or does it.
 */
export async function askedAgain<T>(ask: () => Promise<T>, pauses = [1000, 3000]): Promise<T> {
  const from = Date.now();
  for (const ms of pauses) {
    // A dead link that says nothing took its minutes already: not twice more.
    try { return await ask(); } catch (e) { if (classifyUnreachable(e)?.kind !== "computer" || Date.now() - from > 10_000) throw e; }
    await new Promise((r) => setTimeout(r, ms));
  }
  return ask();
}

/** When a study card was last graded, as told by the grades this page gave. */
const heard = new Map<string, number>();

/**
 * Grades a study card. When every reply is lost the card is `read` again: a grade other than the last one heard of, from
 * about now, is this one. A minute is let go for a phone's clock.
 */
export async function gradeArrived<C extends { id: string; lastReviewedAt: number | null }>(id: string, sent: Promise<C>, read: () => Promise<C | undefined>): Promise<C> {
  const from = Date.now() - 60_000;
  let saved: C | undefined;
  const card = (await unlessArrived(sent, async () => {
    saved = await read();
    const at = saved?.lastReviewedAt ?? 0;
    return at < from || at === heard.get(id);
  })) ?? saved!;
  if (card.lastReviewedAt) heard.set(id, card.lastReviewedAt);
  return card;
}

/** MultiZone gone, as a browser tab on the computer it runs on says it (the banner, the held message, toasts). */
export const OWN_AWAY = { headline: "MultiZone isn't answering", hint: "It may have been closed. Start it again and it opens a new tab." };
let own = false;
/** This page is such a tab (the transport says so as it starts). */
export function onThisComputer(yes = true): void {
  own = yes;
}
export const isOnThisComputer = (): boolean => own;

/** What to do on a network that shows its own page until someone signs in. */
export const SIGN_IN = "On a hotel, train or café network, open a browser and sign in to it first.";

export function unreachableText(u: Unreachable): { headline: string; hint: string } {
  if (u.kind === "computer") {
    if (own) return { headline: OWN_AWAY.headline, hint: `${OWN_AWAY.hint} Your message sends when it's back.` };
    return {
      headline: "Can't reach your computer",
      hint: "It may be asleep, or Tailscale or Wi-Fi may be off. Your message sends when it's back.",
    };
  }
  if (u.cutOff) {
    return { headline: "The answer was cut off.", hint: "What arrived is kept above. Press Continue to pick it up from there." };
  }
  const who = u.name ?? (u.host ? `your model at ${u.host}` : "your model");
  if (u.instead && !u.local) {
    return {
      headline: u.instead === "page" ? `${who.charAt(0).toUpperCase()}${who.slice(1)} didn't answer: a web page came back instead.` : `Can't reach ${who}.`,
      hint: `${SIGN_IN} Your message is saved: press Retry after that.`,
    };
  }
  if (u.instead === "page") return { headline: `A web page came back instead of an answer from ${who}.`, hint: "Something else may be running at that address. Your message is saved: press Retry when it is right." };
  const ask = u.tailscale ? " Is Tailscale on?" : u.name && u.local ? " Is the server running?" : "";
  return {
    headline: `Can't reach ${who}.${ask}`,
    hint: u.local === false
      ? "Check your internet connection. Your message is saved and retries when you're back online, or press Retry."
      : u.local
        // The headline has already asked about a named server.
        ? u.name && !u.tailscale ? "Your message is saved: press Retry when it is." : "Check the server is running. Your message is saved: press Retry when it is."
        : "Your message is saved. It retries when the network is back, or press Retry.",
  };
}

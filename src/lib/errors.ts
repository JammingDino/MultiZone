/**
 * Turn any thrown value into something a user can read.
 *
 * Errors reach the UI as whatever the backend's `AppError` printed — "io error:
 * The system cannot find the file specified. (os error 2)", "database error:
 * … UNIQUE constraint failed: providers.name" — or as a provider's raw JSON.
 * This is the one place that reads them. Known causes get a plain headline and
 * the thing to do about it; a message that is already plain English (plenty of
 * the backend's own are) passes through; anything else gets a generic headline.
 * The raw text is always kept, because it is what goes in a bug report.
 *
 * Pure, with one pure import, so `scripts/errors.test.mjs` can import it directly.
 */

import { classifyUnreachable, isOnThisComputer, OWN_AWAY, SIGN_IN } from "./unreachable.ts";

export type ErrorAction = "settings" | "retry" | null;

export interface FriendlyError {
  headline: string;
  hint: string;
  action: ErrorAction;
  /** The original text, for "Show details". */
  raw: string;
}

type Fallback = Omit<FriendlyError, "raw">;

const GENERIC: Fallback = {
  headline: "Something went wrong",
  hint: "If it keeps happening, the details are what to report.",
  action: null,
};

/** The text of any thrown value: an Error, a Tauri command's string, anything. */
export function rawError(e: unknown): string {
  let s: string;
  if (typeof e === "string") s = e;
  else if (e instanceof Error) s = e.message;
  else if (e && typeof e === "object" && "message" in e) s = String((e as { message: unknown }).message);
  else s = String(e);
  return s.replace(/^Error: /, "").trim();
}

/** `AppError`'s Display prefixes (src-tauri/src/error.rs). */
const PREFIX = /^(database error|migration error|http error|io error|json error|base64 error|image error|not found|invalid input|provider error): /i;

/** Marks of text written for a developer, not a user. */
const JARGON = /[{}[\]<>]|::|os error|\(code: |panicked|backtrace|0x[0-9a-f]{4,}|[0-9a-f]{8}-[0-9a-f]{4}-|\bstd(out|in|err)\b|json-rpc|\bsse\b/i;

/** A headline after a colon: "Couldn't save: the disk is full". A name keeps its capital. */
export const midLine = (headline: string) => (/^(Windows|MultiZone|[A-Z]{2,})\b/.test(headline) ? headline : headline.charAt(0).toLowerCase() + headline.slice(1));

const rule = (headline: string, hint: string, action: ErrorAction = null): Fallback => ({ headline, hint, action });

/**
 * An error a model provider returned: `AppError::Provider`'s prefix, or a
 * provider's own error code. Only these get the key, quota and model readings
 * of a bare 401/403/404/429; an MCP server's, a web page's or a connector's
 * status keeps its own words.
 */
const FROM_PROVIDER = /^provider error: |invalid_api_key|insufficient_quota|model_not_found|rate_limit_exceeded/;

/** The app's own words about the user's own server, which has no room for a request (messages/mod.rs `no_room`) or never finished loading (llm/client.rs): what is wrong, then what to do about it there. */
const OWN_SERVER = /^(?:provider error: )?(.+ has room for \d+ tokens and this needs about \d+|The server is still loading the model after ten minutes)\. (.+)$/;

function classify(s: string, body: string): Fallback | null {
  const own = OWN_SERVER.exec(body);
  if (own) return rule(own[1], own[2], "retry");
  // Our own words (error.rs `no_web_page`): who was asked, by name where it is a provider.
  const page = /^(?:[a-z0-9 ]+ error: )?(.+?) didn't answer: a web page came back/i.exec(body);
  if (page) {
    // An MCP server is named by its host alone.
    const at = classifyUnreachable(/^(localhost|[^\s:/]+\.[^\s:/]+)$/i.test(page[1]) ? body.replace(page[1], `http://${page[1]}`) : body);
    return rule(`${at?.name ?? at?.host ?? page[1]} didn't answer: a web page came back instead`, at?.local ? "Something else may be running at that address." : `${SIGN_IN} Otherwise check the address.`, "retry");
  }
  if (FROM_PROVIDER.test(s)) {
    const known = classifyProvider(s);
    if (known) return known;
  }
  return classifyRest(s, body);
}

function classifyProvider(s: string): Fallback | null {
  // Before the rate limit: some providers call a request that is too big one of those, and waiting doesn't help it.
  if (/\b413 (payload|content|request)|request_too_large|request (entity )?too large|payload too large|content too large/.test(s))
    return rule("The request is too large", "Shorten your message, remove a file or picture, or start a new chat.");
  // Credentials and quota — the provider errors people hit most.
  if (/\b401\b|unauthorized|invalid_api_key|invalid api key|incorrect api key/.test(s))
    return rule("The provider rejected your API key", "Check the key for this provider in Settings → Connections.", "settings");
  if (/\b429\b|rate limit|rate_limit|insufficient_quota|quota/.test(s))
    return rule("Rate limited or out of quota", "The provider is asking you to slow down, or the account is out of credit. Wait a moment and try again.", "retry");
  if (/model_not_found|model .{0,80}(not found|does not exist)|\b404\b/.test(s))
    return rule("That model isn't available on this provider", "The model name may be wrong, or the provider may not serve it. Check it in Settings.", "settings");
  if (/\b403\b|forbidden/.test(s))
    return rule("The provider refused the request", "The key may lack access to this model, or the account may be restricted.", "settings");
  return null;
}

function classifyRest(s: string, body: string): Fallback | null {
  if (/context length|context_length|context size|too many tokens|maximum context/.test(s))
    return rule("The conversation is too long for this model", "Start a new chat, or switch to a model that can hold more.", "settings");

  // Windows file-system errors, by OS error code.
  if (/os error (2|3)\)|cannot find the (file|path)|no such file|folder does not exist/.test(s))
    return rule("The file or folder couldn't be found", "It may have been moved, renamed or deleted.");
  if (/os error 5\)|access is denied/.test(s))
    return rule("Windows denied access", "The file may be read-only, open in another program, or in a folder MultiZone can't write to.");
  if (/clipboard|(read|write) permission denied/.test(s))
    return rule("The clipboard is blocked here", "Use the keyboard instead, or allow it in the browser's settings.");
  if (/permission (denied|denial)/.test(s))
    return rule("MultiZone isn't allowed to use that place", "Pick another folder, or give it access in the system's settings.");
  if (/os error (32|33)\)|being used by another process/.test(s))
    return rule("The file is open in another program", "Close it there and try again.", "retry");
  if (/os error 112\)|not enough space|no space left|disk is full/.test(s))
    return rule("The disk is full", "Free up some space and try again.", "retry");
  if (/os error 123\)|syntax is incorrect/.test(s))
    return rule("That name isn't valid on Windows", "File names can't contain \\ / : * ? \" < > |.");

  // The local database.
  if (/unique constraint/.test(s))
    return rule("Something with that name already exists", "Pick a different name.");
  if (/foreign key constraint/.test(s))
    return rule("Something this depends on no longer exists", "It may have been deleted. Close and reopen the panel, then try again.");
  if (/database is locked|database is busy/.test(s))
    return rule("The database is busy", "Try again in a moment.", "retry");

  // Reaching a server.
  if (/connection refused|os error 10061|dns|timed out|timeout|unreachable|error sending request|tcp connect|network|failed to fetch|^load failed/.test(s)) {
    const at = classifyUnreachable(body);
    // The page's own fetch: a phone or browser that can't get to the computer it drives.
    if (at?.kind === "computer" && /^(typeerror: )?(failed to fetch|load failed|networkerror)/.test(s))
      return isOnThisComputer()
        ? rule(OWN_AWAY.headline, OWN_AWAY.hint, "retry")
        : rule("Can't reach your computer", "It may be asleep, or your connection may be down. Try again when it's back.", "retry");
    return rule(
      at?.name ? `Couldn't connect to ${at.name}` : "Couldn't connect",
      at?.instead && !at.local
        ? SIGN_IN
        : at?.local === false
        ? "Check your internet connection, and the provider's address."
        : at?.local
          ? "Check the server is running, and the address."
          : "Check the address and your connection. If it's a server on your own computer or network, make sure it's running.",
      "retry",
    );
  }
  if (/no provider|no default model|zone has no provider/.test(s))
    return rule("No model is picked", "Pick a provider and model in Settings.", "settings");
  if (/\b50[0-4]\b|overloaded|bad gateway|service unavailable/.test(s))
    return rule("The server had an error", "This is on their end. Trying again usually works.", "retry");

  if (/^json error|expected value at line|invalid type: |eof while parsing/.test(s))
    return rule("That data couldn't be read", "The file or response may be damaged, or from a version of MultiZone that doesn't match this one.");

  // "not found: chat 3f2a…" — the thing is named, the id is noise.
  const missing = /^not found: ([a-z][a-z ]*?) \S{6,}$/i.exec(body);
  if (missing) return rule(`That ${missing[1].toLowerCase()} no longer exists`, "It may have been deleted.");

  return null;
}

/**
 * Read an error. `fallback` is used when nothing is recognised and the text
 * itself is not fit to show — callers with more context (a failed chat turn)
 * can say more than "something went wrong".
 */
export function friendlyError(e: unknown, fallback: Fallback = GENERIC): FriendlyError {
  const raw = rawError(e);
  const known = classify(raw.toLowerCase(), raw);
  if (known) return { ...known, raw };

  const plain = raw.replace(PREFIX, "").trim();
  if (plain && plain.length <= 240 && !JARGON.test(plain)) {
    return { headline: plain.charAt(0).toUpperCase() + plain.slice(1), hint: "", action: null, raw };
  }
  return { ...fallback, raw };
}

/** The message inside a provider's raw reply, for a line about a failure told outside its own chat. */
export const providerSaid = (raw: string): string | undefined => /"message"\s*:\s*"((?:[^"\\]|\\.)*)"/.exec(raw)?.[1];

/** Does `t` carry a provider's reply as it came, rather than words written for the user? */
export const isReply = (t: string): boolean => /\{\s*"|^provider error: /i.test(t);

/** What to say of a reply nothing else recognises: the message inside it, where it has one. */
export const saidFallback = (raw: string): Fallback | undefined => {
  const said = providerSaid(raw);
  return said ? rule(`The provider said “${said}”`, "") : undefined;
};

/** `t` for a one-line place: a provider's raw reply in the app's words, anything else as it is. */
export const replyWords = (t: string): string => (isReply(t) ? friendlyError(t, saidFallback(t)).headline : PREFIX.test(t) ? plainError(t) : t);

/**
 * The error's own words without `AppError`'s prefix, as a sentence, however
 * long: for messages the backend wrote for the user that may list several
 * things ("Added, but not indexed: a.pdf: …; b.pdf: …"), which `errorText`
 * would swap for "Something went wrong" past 240 characters.
 */
export function plainError(e: unknown): string {
  const t = rawError(e).replace(PREFIX, "").trim();
  if (/database or disk is full/i.test(t)) return "The disk is full. Free up some space."; // SQLite's own words mean nothing to a user
  if (/^(typeerror: )?(failed to fetch|load failed|networkerror)/i.test(t)) return isOnThisComputer() ? `${OWN_AWAY.headline}.` : "Can't reach your computer."; // nor do a browser's
  return t.charAt(0).toUpperCase() + t.slice(1) + (/[.!?]$/.test(t) ? "" : ".");
}

/** Just the words, as a sentence, for places that show one line or build one. */
export function errorText(e: unknown): string {
  const f = friendlyError(e);
  const end = (t: string) => (/[.!?]$/.test(t) ? t : `${t}.`);
  return f.hint ? `${end(f.headline)} ${f.hint}` : end(f.headline);
}

/** The guests' daily limit (share.rs `cap_message`): the words are the guest's too. */
export const isGuestsLimit = (message: string) => message.includes("for all its guests together");

/**
 * What a failed answer's card says and offers. `lane` is the side answer it is about, none for the chat's own;
 * `shared` is false once the chat is known not to be.
 */
export function failedAnswer(message: string, fallback: Fallback, lane?: string, shared?: boolean, kept?: boolean): FriendlyError {
  const f = friendlyError(message, fallback);
  const limit = isGuestsLimit(message);
  const stopped = shared === false;
  const button = kept ? "Resume" : "Retry";
  // What a zone says to another's `ask_zone` belongs to the answer that asked: there is nothing to restart by itself.
  if (lane?.includes("~")) return { ...f, hint: limit ? `${stopped ? "Sharing has stopped. Retry" : "Raise it under Share, then retry"} the answer that asked for this one.` : f.hint, action: f.action === "retry" ? null : f.action };
  if (!limit) return f;
  const hint = stopped
    ? `Sharing has stopped, so there is no limit now. ${button} still answers the guest, with only the tools guests get.`
    : `Raise it under Share, then press ${button} to go on from here.`;
  return { ...f, hint, action: "retry" };
}

/** What a schedule's row says after "Last ran …". One stopped at a spending limit ran fine: its words start "Paused:". */
export const lastRunProblem = (error: string): string =>
  `${error.startsWith("Paused:") ? "" : "failed: "}${friendlyError(error).headline.replace(/^failed:\s*/i, "")}`;

/**
 * How a Tauri command call becomes an HTTP request (0.17.1).
 *
 * Split out of `transport.ts` so it can be tested without a browser: everything
 * here is a pure function of a command name and its arguments, and everything
 * that needs `fetch`, `localStorage` or a live desktop is next door.
 *
 * The whole mapping is three rules and two exceptions. That ratio is the point
 * — a per-command table of argument placements would be a second copy of the
 * API's shape, maintained by hand, and the drift test exists because the first
 * copy already rotted once.
 *
 * Nothing here imports anything, deliberately: it is what lets the test suite
 * run these functions directly under `node --test`.
 */

/** One command's route, as the generated map states it. */
export interface RouteBinding {
  method: string;
  path: string;
  /** The route answers `{ [unwrap]: value }` where the command returns the
   *  value itself. Declared in `COVERAGE`; see `unwrapValue`. */
  unwrap?: string;
}

/** Commands whose route answers with a stream rather than a value. */
export const STREAMING: ReadonlySet<string> = new Set(["send_message", "regenerate_response", "resume_run"]);

/**
 * Fill `:param` placeholders from the call's own arguments.
 *
 * `:messageId` and friends match an argument of the same name. `:id` is the
 * ambiguous one — the app calls the same thing `id` in one command and `chatId`
 * in the next — so it also accepts the singular of the collection it follows:
 * `/api/chats/:id` takes `chatId`, `/api/plans/:id` takes `planId`.
 *
 * The specific name is tried *first*, and that order is load-bearing.
 * `cancel_pending_message({ chatId, id })` sends the chat as `chatId` and the
 * queued message as plain `id`, against `/api/chats/:id/queue/:messageId` — a
 * rule that grabbed `id` for `:id` would build a URL naming the message as the
 * chat, and then fail on the parameter it had just eaten the argument for.
 *
 * A miss throws here rather than sending a request to a URL with a literal
 * `:id` in it.
 *
 * Returns the arguments that were *not* consumed, which is what goes on to the
 * query string or the body.
 */
export function fillPath(
  template: string,
  args: Record<string, unknown>,
  command = "",
): { path: string; rest: Record<string, unknown> } {
  const rest: Record<string, unknown> = { ...args };
  const segments = template.split("/");

  const path = segments
    .map((segment, i) => {
      if (!segment.startsWith(":")) return segment;
      const param = segment.slice(1);
      const candidates =
        param === "id" ? [singularId(segments[i - 1]), "id"] : [param];
      for (const key of candidates) {
        if (key && rest[key] !== undefined && rest[key] !== null) {
          const value = String(rest[key]);
          delete rest[key];
          return encodeURIComponent(value);
        }
      }
      throw new Error(
        `${command || template} needs ${candidates
          .filter(Boolean)
          .join(" or ")} to build ${template}`,
      );
    })
    .join("/");

  return { path, rest };
}

/** `chats` → `chatId`, `plans` → `planId`, `memories` → `memoryId`,
 *  `staged-edits` → `stagedEditId`. */
export function singularId(collection: string | undefined): string | null {
  if (!collection || collection.startsWith(":")) return null;
  const word = collection.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());
  const singular = word.endsWith("ies")
    ? `${word.slice(0, -3)}y`
    : word.endsWith("s")
      ? word.slice(0, -1)
      : word;
  return `${singular}Id`;
}

/**
 * The handful of commands whose argument names are not the route's parameter
 * names. Each one is a rename or an added flag, and each says why.
 */
export const ARGUMENT_OVERRIDES: Record<
  string,
  (args: Record<string, unknown>) => Record<string, unknown>
> = {
  // The route's parameter is `q`, because it is a URL somebody types.
  search_messages: ({ query, ...rest }) => ({ q: query, ...rest }),
  list_memories: ({ query, ...rest }) => ({ q: query, ...rest }),
  recall_memories: ({ query, ...rest }) => ({ q: query, ...rest }),
  // Revoke and forget share `DELETE /api/devices/:id`; the flag is what picks
  // the stronger one, and it is not an argument the command takes.
  forget_paired_device: (rest) => ({ ...rest, forget: "true" }),
};

/**
 * Commands whose one argument is the route's whole body: `upsert_zone({ zone })`
 * is `POST /api/zones` with the zone itself, not `{ zone: … }`. Sent as the
 * envelope, every one failed with "missing field `name`" from a browser or a
 * phone (0.21). A list, not a rule about object-valued arguments: `values` on
 * render and `value` on settings are read by name, and a rule broke the first.
 */
export const BODY_IS_ARGUMENT: Record<string, string> = {
  upsert_provider: "provider",
  upsert_zone: "zone",
  upsert_project: "project",
  upsert_tag: "tag",
  upsert_skill: "skill",
  upsert_memory: "memory",
  upsert_mcp_server: "server",
  upsert_saved_run: "run",
  upsert_scheduled_run: "run",
  upsert_trigger: "trigger",
  create_goal: "goal",
  estimate_goal: "plan",
  create_goal_template: "template",
  upsert_library_entry: "entry",
  install_connector: "input",
  import_connectors: "input",
  patch_setting: "patch",
};

/** Everything the caller passed that the path did not consume, after any
 *  rename. */
export function leftoverArgs(
  command: string,
  rest: Record<string, unknown>,
): Record<string, unknown> {
  const override = ARGUMENT_OVERRIDES[command];
  return override ? override(rest) : rest;
}

export function appendQuery(url: URL, args: Record<string, unknown>) {
  for (const [key, value] of Object.entries(args)) {
    // A null argument means "unset", which is what leaving the parameter out
    // says. Sending `limit=null` would be a string the server has to reject.
    if (value === undefined || value === null) continue;
    url.searchParams.set(key, typeof value === "string" ? value : JSON.stringify(value));
  }
}

/** The loopback listener's port (`remote::local::PREFERRED_PORT`). */
export const LOOPBACK_UI_PORT = "8766";

/**
 * A tab the desktop app opened on itself: it holds the one-time link or the
 * session, or (F5 after the app restarted, the session dropped) it was one and
 * still sits on a loopback address. A page from any other address pairs.
 */
export function isLocalTab(p: { tauri: boolean; link: boolean; stored: boolean; was: boolean; host: string }): boolean {
  return !p.tauri && (p.link || p.stored || (p.was && /^(127\.0\.0\.1|localhost|\[::1\])$/.test(p.host)));
}

/**
 * A plain browser that loaded the UI from the desktop's network address
 * (`apiServeUi`, 0.21): outside the shell, not the desktop's own signed-in tab,
 * not the loopback listener and not a dev server. It pairs with its own origin.
 */
export function isBrowserRemote(p: {
  tauri: boolean;
  local: boolean;
  dev: boolean;
  protocol: string;
  port: string;
}): boolean {
  return !p.tauri && !p.local && !p.dev && /^https?:$/.test(p.protocol) && p.port !== LOOPBACK_UI_PORT;
}

/** What a browser calls itself when it pairs: "Chrome on 192.168.1.20", or
 *  just "Chrome" when the desktop could not say where the request came from. */
export function browserDeviceName(userAgent: string, address?: string | null): string {
  const browser = /Edg(A|iOS)?\//.test(userAgent)
    ? "Edge"
    : /OP(R|T|iOS)\//.test(userAgent)
      ? "Opera"
      : /(Firefox|FxiOS)\//.test(userAgent)
        ? "Firefox"
        : /(Chrom(e|ium)|CriOS)\//.test(userAgent)
          ? "Chrome"
          : /Safari\//.test(userAgent)
            ? "Safari"
            : "Browser";
  return address ? `${browser} on ${address}` : browser;
}

/** `192.168.1.5`, `192.168.1.5:8765` and `http://192.168.1.5:8765/` all mean
 *  the same thing to a person typing an address, so they mean it here too. */
export function normalizeBaseUrl(input: string): string {
  let s = input.trim();
  if (!s) throw new Error("type the computer's address");
  if (!/^https?:\/\//i.test(s)) s = `http://${s}`;
  const url = new URL(s);
  // An https address (the web app over Tailscale, `https://<name>.ts.net`) is on 443, which a URL leaves out.
  // So is a typed ":80" (a proxy in front of the computer), which has to stay in what is kept: this is read again from it.
  if (!url.port && url.protocol === "http:") return `http://${url.hostname}:${/^http:\/\/[^/?#]*:80(?:[/?#]|$)/i.test(s) ? 80 : 8765}`;
  return `${url.protocol}//${url.host}`;
}

/**
 * Parse a `multizone://pair?host=…&port=…&code=…` link (or QR payload).
 *
 * The code is optional as of 0.17.4: while the desktop is armed and waiting,
 * no code exists yet, and the link is still worth scanning because it carries
 * the address — which is the part people actually get wrong. A link with no
 * `host` is not one of ours and comes back null, because a QR scanner points at
 * whatever is in front of it.
 */
export function parsePairingLink(
  link: string,
): { baseUrl: string; code: string | null } | null {
  try {
    const url = new URL(link.trim());
    if (url.protocol !== "multizone:") return null;
    const host = url.searchParams.get("host");
    if (!host) return null;
    const port = url.searchParams.get("port") || "8765";
    return { baseUrl: normalizeBaseUrl(`${host}:${port}`), code: url.searchParams.get("code") };
  } catch {
    return null;
  }
}

/** Whether a computer on version `has` is from before `than`. Unknown counts as not. */
export const olderVersion = (has: string | undefined, than: string): boolean =>
  !!has && has.localeCompare(than, undefined, { numeric: true }) < 0;

/**
 * Turn a failed response into the message a Tauri command would have thrown, so
 * every `catch (e) { e.message }` in the app keeps working unchanged.
 */
export function errorMessage(body: unknown, status: number): string {
  if (body && typeof body === "object" && "error" in body) {
    const said = String((body as { error: unknown }).error);
    // A computer on an older version than this phone or page: it has no such route yet.
    if (said === "no such route" || said === "method not allowed") return "Your computer needs a newer MultiZone for this. Update it there.";
    return said;
  }
  // Not a whole web page: what a proxy in front of the computer answers when it can't reach it.
  if (typeof body === "string" && body.trim() && !/^\s*</.test(body)) return body;
  if (status === 401) return "This device is no longer paired with your computer. Pair it again in Settings → Phone & remote.";
  return `Your computer answered ${status}.`;
}

const LISTS = /^\/api\/(zones|zone-library|providers|projects|tags|skills|mcp|runs|plans|checkpoints)\b/;
/** Of one chat: its name, place, tags and settings, and its messages changed or taken out. Not one being sent: that arrives as a stream. */
const OF_CHAT = /^\/api\/chats\/:id\/(title|project|tags|zone$|models|perspective|spend-limit|smart|subagents|plan-|rolling-context|knowledge|compact|messages\/|participant-messages|restore-to|rewind)/;

/** What a command changed, if it is something other windows and phones keep a copy of (`useAppData` reads it again). */
export function changesList(b: RouteBinding | undefined, args: Record<string, unknown> = {}): { method: string; path: string } | null {
  if (!b || b.method === "GET") return null;
  if (OF_CHAT.test(b.path)) return { method: b.method, path: fillPath(b.path, args).path };
  return LISTS.test(b.path) ? { method: b.method, path: b.path } : null;
}

/** Build the request one command becomes. Exported whole so a test can assert
 *  the URL and body a call produces without a server to send it to. */
export function buildRequest(
  binding: RouteBinding,
  command: string,
  args: Record<string, unknown>,
  baseUrl: string,
): { method: string; url: string; body?: string } {
  const { path, rest } = fillPath(binding.path, args, command);
  const leftovers = leftoverArgs(command, rest);
  const method = binding.method.toUpperCase();
  const url = new URL(baseUrl + path);

  if (method === "GET") {
    appendQuery(url, leftovers);
    return { method, url: url.toString() };
  }
  if (method === "DELETE") {
    // Both, on purpose. Some DELETE handlers read a query flag and some read a
    // JSON body, and which is which is a detail of a Rust signature this file
    // has no business tracking. Populating both costs a few bytes on a LAN and
    // removes a table that would need updating from the other side of the app.
    // A password never goes in a URL, where proxies and logs keep it.
    const { password: _password, ...query } = leftovers;
    appendQuery(url, query);
    return { method, url: url.toString(), body: JSON.stringify(leftovers) };
  }
  const whole = BODY_IS_ARGUMENT[command];
  const body = whole ? leftovers[whole] : leftovers;
  return { method, url: url.toString(), body: JSON.stringify(body) };
}

/**
 * Take the value back out of a one-key envelope.
 *
 * Some routes answer `{"key":…,"value":…}` where the command returns the value
 * itself — good for a person reading the API by hand, wrong for a drop-in
 * `invoke`. Which routes, and under which key, is declared in `COVERAGE` and
 * generated into the map, so this is a lookup rather than a list of special
 * cases; a Rust test fails the build if a handler wraps something and does not
 * say so.
 *
 * Worth the paragraph because of what it cost. `get_setting` was unwrapped by
 * nobody until 0.17.5: `JSON.parse` was handed `[object Object]`, threw, and
 * the store fell back to defaults — then wrote those defaults back over the
 * desktop's saved settings the next time anything changed. A shape mismatch in
 * one route erased appearance, dictation and every smaller preference.
 */
export function unwrapValue(binding: RouteBinding, parsed: unknown): unknown {
  const key = binding.unwrap;
  if (!key || parsed === null || typeof parsed !== "object") return parsed;
  // `in` rather than a truthiness check: `{"value": null}` means the setting is
  // unset, and that is a real answer the caller has to be allowed to see.
  return key in (parsed as Record<string, unknown>)
    ? (parsed as Record<string, unknown>)[key]
    : parsed;
}

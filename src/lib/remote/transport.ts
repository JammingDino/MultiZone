/**
 * The remote transport (0.17.1) — the same app, driven over HTTP instead of IPC.
 *
 * The frontend has exactly one seam. Every backend call in the React app goes
 * through `src/lib/tauri.ts`, which is `invoke` for commands and `listen` for
 * events, with a short list of window-chrome exceptions. Implement those two
 * functions against HTTP + SSE and the existing app *is* the remote client: the
 * port is a transport, not a rewrite.
 *
 * Three things make that a small file rather than a large one:
 *
 * - **The route map is generated**, from the same `COVERAGE` table the Rust
 *   drift test enforces. There is no hand-written list of 145 commands here to
 *   fall out of step with the app.
 * - **Argument placement is a rule, not a table.** Path parameters are filled
 *   by name from the call's own arguments; what is left goes to the query
 *   string or the body depending on the method. That rule, and the two commands
 *   that need an exception to it, live in `mapping.ts` — pure functions, so the
 *   part most likely to be subtly wrong is the part with tests.
 * - **Events are one stream.** `GET /api/events` carries every event a window
 *   would have received, so `listen` is a filter over a subscription rather
 *   than a per-event endpoint.
 *
 * What this deliberately does not do is work offline. If the desktop cannot be
 * reached, calls fail and say so. A cache that answered while the machine at
 * home was asleep would be a second copy of the store, which is the thing this
 * whole design exists to avoid.
 */

import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { clearDrafts } from "@/lib/drafts";
import { dropStaged } from "@/lib/stagedFiles";
import { clearUnsent } from "@/lib/unsentStore";
import { clearIfRevoked } from "@/lib/revoked";
import { setWordsOwner } from "@/lib/wordsOwner";
import { emit as tauriEmit, listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import { GUI_ONLY, ROUTE_MAP } from "./routeMap.generated";
import {
  buildRequest,
  changesList,
  errorMessage,
  olderVersion,
  isBrowserRemote,
  isLocalTab,
  normalizeBaseUrl,
  parsePairingLink,
  STREAMING,
  unwrapValue,
} from "./mapping";
import { noPage } from "../plainHttp";
import { onThisComputer } from "../unreachable";
import { readWithin, STALL_MS } from "./stall";
import { phoneStandalone } from "./phone";
import {
  activate,
  activeConnection,
  deactivate,
  forgetConnection,
  hostOf,
  saveConnection,
  setConnectionMac,
  setConnectionName,
} from "./connections";

export { normalizeBaseUrl, parsePairingLink };
export * from "./connections";

// ─── The session ─────────────────────────────────────────────────────────────

/** The desktop this client is currently talking to. */
export interface RemoteSession {
  /** e.g. `http://192.168.1.5:8765` — no trailing slash. */
  baseUrl: string;
  /** The per-device token pairing minted. Never the desktop's static token. */
  token: string;
  deviceId: string;
  /** What the desktop calls this device, for the "connected to" line. */
  deviceName: string;
}

let session: RemoteSession | null = null;

// ─── This machine's browser (0.21) ───────────────────────────────────────────
//
// "Open MultiZone in your browser" is this same transport pointed at a loopback
// listener the desktop app starts for it (see `src-tauri/src/remote/local.rs`).
// The tab is opened with a one-time code in the fragment, which is traded here
// for a session token that lives only as long as the app process; the code is
// wiped from the address bar before anything else runs.

const LOCAL_KEY = "multizone.local.session";
const LOCAL_TAB_KEY = "multizone.local.tab";

/**
 * GUI-only commands the desktop serves to a browser on the same machine: they
 * are GUI-only because a *remote* device cannot see a dialog or an Explorer
 * window open on the desktop, and the person at this tab can. The server's
 * `remote::local::invoke` is the gate; this only decides where to send them.
 */
const LOCAL_OK = new Set([
  "allow_preview",
  "dialog_open",
  "dialog_save",
  "open_path",
  "reveal_path",
  "read_output_file",
  "report_layout",
  "save_pdf_attachment",
  "upload_attachment",
  "get_attachment_images",
  "write_export_file",
  "write_export_bytes",
  "add_project_sources",
  "scan_claude_code",
  "changes_waiting",
]);

function loginParams(): URLSearchParams | null {
  if (typeof location === "undefined") return null;
  const params = new URLSearchParams(location.hash.slice(1));
  return params.has("mzlogin") ? params : null;
}

function wasLocalTab(): boolean {
  try {
    return localStorage.getItem(LOCAL_TAB_KEY) !== null;
  } catch {
    return false;
  }
}

function storedLocal(): { baseUrl: string; token: string } | null {
  try {
    const raw = localStorage.getItem(LOCAL_KEY);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

/** A page outside the Tauri shell that the desktop signed in (or is signing in). */
const localBrowser =
  typeof window !== "undefined" &&
  isLocalTab({
    tauri: "__TAURI_INTERNALS__" in window,
    link: loginParams() !== null,
    stored: storedLocal() !== null,
    was: wasLocalTab(),
    host: location.hostname,
  });

if (localBrowser) onThisComputer();

/** A plain browser that loaded the UI from the desktop's network address: a
 *  remote like a phone, paired the same way, with its own origin as the desktop. */
const browserRemote =
  typeof window !== "undefined" &&
  isBrowserRemote({
    tauri: "__TAURI_INTERNALS__" in window,
    local: localBrowser,
    dev: import.meta.env.DEV,
    protocol: location.protocol,
    port: location.port,
  });

/** The desktop's address when this page is a browser remote, else null. */
export function browserRemoteOrigin(): string | null {
  return browserRemote ? location.origin : null;
}

/** True when this page is a browser tab the desktop app opened on itself. */
export function isLocalBrowser(): boolean {
  return localBrowser;
}

/** False in a browser on another device (the web app, a phone): a native file
 *  or folder picker would open on the computer's screen, so it is hidden there. */
export function onComputer(): boolean {
  return !isRemote() || localBrowser;
}

let localEnded = false;

let unpaired = false;

/** The desktop stopped knowing this device (revoked) since it last paired: the
 *  pairing screen says so rather than appearing for no reason. */
export function wasUnpaired(): boolean {
  return unpaired;
}

/** The app quit or restarted since this tab signed in: its session is gone. */
export function localSessionEnded(): boolean {
  return localEnded;
}

async function signInLocal(): Promise<void> {
  const params = loginParams();
  if (params) {
    // Only a dev build's UI lives on another origin (Vite's) and needs the
    // API's address; a release build never takes one from a URL, or a crafted
    // link could point the app at somebody else's server.
    const api = params.get("api");
    const baseUrl =
      import.meta.env.DEV && api && /^http:\/\/(127\.0\.0\.1|localhost):\d+$/.test(api)
        ? api
        : location.origin;
    history.replaceState(null, "", location.pathname + location.search);
    try {
      const res = await fetch(`${baseUrl}/api/local/login`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code: params.get("mzlogin") }),
      });
      const body = await readBody(res);
      if (!res.ok) throw new Error(errorMessage(body, res.status));
      localStorage.setItem(LOCAL_KEY, JSON.stringify({ baseUrl, token: (body as { token: string }).token }));
    } catch (e) {
      console.error("browser sign-in failed", e);
    }
  }
  const saved = storedLocal();
  // Outlives the session, and holds nothing of it: see isLocalTab.
  if (saved) try { localStorage.setItem(LOCAL_TAB_KEY, "1"); } catch {}
  session = saved
    ? { baseUrl: saved.baseUrl, token: saved.token, deviceId: "local", deviceName: "This computer" }
    : null;
  localEnded = session === null;
  if (session) ensureEventStream();
  announceConnection();
}

function endLocal() {
  try {
    localStorage.removeItem(LOCAL_KEY);
  } catch {}
  session = null;
  localEnded = true;
  announceConnection();
}

/**
 * Enough of the shell's internals that `@tauri-apps/api` and its plugins load
 * and fail politely in a plain browser, instead of throwing on first use the
 * way `getCurrentWindow()` does without them. Commands go to the transport;
 * the dialog plugin is answered by native dialogs on the desktop; every other
 * plugin call (window chrome, notifications, the updater) is refused, and
 * those callers already treat a refusal as "not available here".
 */
if (localBrowser || browserRemote) {
  (window as any).__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    plugins: { path: { sep: "\\", delimiter: ";" } },
    transformCallback: () => 0,
    unregisterCallback: () => {},
    convertFileSrc: () => {
      throw new Error("no local file URLs in the browser");
    },
    invoke: async (cmd: string, args: Record<string, any> = {}) => {
      if (cmd === "plugin:dialog|open") return invoke("dialog_open", args.options ?? {});
      if (cmd === "plugin:dialog|save") return invoke("dialog_save", args.options ?? {});
      if (cmd === "plugin:app|version") return appVersion();
      if (cmd.startsWith("plugin:")) throw new Error(`${cmd} is not available in the browser`);
      return invoke(cmd, args);
    },
  };
}

/** What the computer at this address says of itself, before any pairing. */
export async function aboutComputer(baseUrl: string): Promise<{ version?: string; machine?: string; clientAddress?: string | null }> {
  return ((await heard(`${baseUrl}/api/health`)).body ?? {}) as { version?: string; machine?: string; clientAddress?: string | null };
}

const newEnough = new Set<string>(); // told once is enough: a delete should not wait for the network twice each time
/** An older computer drops what it doesn't know of a request without a word: ask before offering something that rides on it. */
export async function computerOlderThan(version: string): Promise<boolean> {
  if (!session || localBrowser) return false;
  const { baseUrl } = session, key = `${baseUrl} ${version}`;
  if (newEnough.has(key)) return false;
  const has = (await aboutComputer(baseUrl).catch(() => ({ version: undefined }))).version;
  if (olderVersion(has, version)) return true;
  if (has) newEnough.add(key);
  return false;
}

async function appVersion(): Promise<string> {
  if (localReady) await localReady;
  return (await aboutComputer(session?.baseUrl ?? location.origin)).version ?? "";
}

setWordsOwner(() => (localBrowser ? undefined : session?.deviceId));

// A phone on its own keeps its saved computers but talks to its own backend.
if (!localBrowser && !phoneStandalone()) session = fromSaved();

/**
 * The active saved connection, as a session.
 *
 * The tokens live in `connections.ts` — a list, since 0.17.4 — and this is
 * whichever one the transport is pointed at. Storage is `localStorage` on the
 * app's own origin, which on a packaged mobile shell is inside the app's
 * private data directory. That is not the platform keystore, and the difference
 * matters on a rooted or unlocked device: noted here rather than quietly,
 * because it is the one place this implementation is weaker than the design it
 * came from.
 */
function fromSaved(): RemoteSession | null {
  const active = activeConnection();
  if (!active) return null;
  return {
    baseUrl: active.baseUrl,
    token: active.token,
    deviceId: active.id,
    deviceName: active.deviceName,
  };
}

/** True when this window is a remote for a desktop rather than the desktop. */
export function isRemote(): boolean {
  // A local browser tab counts from the start, signed in yet or not: it has
  // no shell of its own to fall back to.
  return session !== null || localBrowser;
}

/**
 * True when this build can *only* be a remote — a phone or tablet, where there
 * is no local backend to fall back to.
 *
 * User-agent sniffing, rather than a platform plugin, because the question is
 * not really "what OS is this" — it is "is there a desktop behind this window",
 * and on every current build those coincide. The `?remote=1` escape hatch is
 * how this gets developed: a desktop browser pointed at a real instance is the
 * design's own suggested way to test the transport, and it needs to see the
 * pairing screen to get one.
 */
export function isRemoteShell(): boolean {
  if (typeof navigator === "undefined") return false;
  if (browserRemoteOrigin()) return true;
  if (typeof location !== "undefined" && new URLSearchParams(location.search).has("remote")) {
    return true;
  }
  try {
    if (localStorage.getItem("multizone.forceRemote") === "1") return true;
  } catch {}
  return /Android|iPhone|iPad|iPod/i.test(navigator.userAgent);
}

/** A phone or another computer's browser that has not been paired: the pairing screen, and nothing behind it to ask. */
export const needsPairing = () => isRemoteShell() && !isRemote() && !phoneStandalone();

export function currentSession(): RemoteSession | null {
  return session;
}

/**
 * Point the transport at a saved computer, or at none.
 *
 * Everything mid-flight belongs to the desktop we were talking to a moment ago,
 * so the event stream is torn down either way.
 */
export function useConnection(id: string | null) {
  if (id === null) deactivate();
  else if (!activate(id)) return;
  session = fromSaved();
  forgetAll(); // another computer's answers
  closeEventStream();
  if (session) ensureEventStream();
  // Forced rather than left to `setConnectionState`, which is a no-op when the
  // string has not changed — switching between two unreachable computers must
  // still redraw the screen that names them.
  setConnectionState(session ? "connecting" : "offline");
  announceConnection();
}

/** Back to the list of computers, keeping every token. */
export function disconnect() {
  useConnection(null);
}

/**
 * Give up waiting and try again now.
 *
 * The reconnect loop backs off to thirty seconds, which is right for a desktop
 * that is asleep and wrong for somebody who has just woken it and is holding
 * the phone. This is the button that means "I know something changed".
 */
export function retryNow() {
  if (!session) return;
  closeEventStream();
  ensureEventStream();
}

/**
 * Reconnect on the two signals that mean "the situation just changed".
 *
 * A phone spends most of its life with the screen off, and the backoff is
 * measured from the last failure, not from the moment somebody picked it up.
 * Without this, unlocking the phone showed a stale screen and a spinner until a
 * timer that had been running while it was in a pocket happened to come round
 * — which is exactly the "sits there reconnecting for ages" the retry button
 * was added to work around. It should not need a button.
 */
if (typeof window !== "undefined") {
  // A screen that was off left the stream half-open: the phone was frozen, the socket still reads "live" and the events
  // from the gap are gone. Coming back after a few seconds hidden drops the old socket and opens a fresh one, whose
  // "live" makes the app catch up (App.tsx -> resyncAfterReconnect).
  let hiddenAt = 0;
  const wake = () => {
    if (document.visibilityState === "hidden") { hiddenAt = Date.now(); return; }
    if (!session) return;
    const away = hiddenAt && Date.now() - hiddenAt > 3000;
    hiddenAt = 0;
    if (connectionState === "live" && !away) return;
    retryNow();
  };
  window.addEventListener("online", wake);
  document.addEventListener("visibilitychange", wake);
}

// ─── Pairing ─────────────────────────────────────────────────────────────────

export interface PairResult {
  token: string;
  deviceId: string;
  deviceName: string;
  mac?: string | null;
}

/**
 * Ask a waiting desktop to show a pairing code for this device (0.17.4).
 *
 * Unauthenticated, and safe because it cannot make a code appear on its own:
 * the desktop has to have been armed by somebody standing in front of it. A
 * refusal comes back as the sentence explaining that, which is the one thing
 * the person holding the phone can act on.
 */
export async function requestPairingCode(opts: {
  baseUrl: string;
  name: string;
  platform: string;
}): Promise<{ expiresAt: number }> {
  const baseUrl = normalizeBaseUrl(opts.baseUrl);
  const { res, body } = await heard(`${baseUrl}/api/pair/request`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: opts.name, platform: opts.platform }),
  });
  if (!res.ok) throw new Error(errorMessage(body, res.status));
  return body as { expiresAt: number };
}

/** This page's part of a pairing's once key. */
let pairing: string | undefined;

/**
 * Redeem a code for this device's own token, and remember the desktop.
 *
 * One of the two calls in this file that does not need a session, for the
 * obvious reason.
 */
export async function pair(opts: {
  baseUrl: string;
  code: string;
  name: string;
  platform: string;
}): Promise<RemoteSession> {
  const baseUrl = normalizeBaseUrl(opts.baseUrl);
  // A code works once. When the answer is lost it is asked again under the same key (typed again, too), and the computer says
  // what it said; an older one says the code is used up.
  const ask = () => heard(`${baseUrl}/api/pair`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Once-Key": `${(pairing ??= crypto.randomUUID())}-${opts.code}` },
    body: JSON.stringify({ code: opts.code, name: opts.name, platform: opts.platform }),
  });
  const { res, body } = await ask().catch(async () => { await sleep(700); return ask(); });
  if (!res.ok) throw new Error(errorMessage(body, res.status));
  const grant = body as PairResult;
  unpaired = false;

  saveConnection({
    id: grant.deviceId,
    baseUrl,
    token: grant.token,
    deviceName: grant.deviceName,
    label: hostOf(baseUrl),
    mac: grant.mac ?? undefined,
  });
  session = fromSaved();
  closeEventStream();
  ensureEventStream();
  return session!;
}

/** Keep the computer's MAC current on the phone, for "Wake computer". Best effort. */
async function refreshMac() {
  if (!session) return;
  try {
    const { body } = await heard(`${session.baseUrl}/api/health`, { headers: { Authorization: `Bearer ${session.token}` } });
    const mac = (body as { mac?: string | null }).mac;
    if (mac) setConnectionMac(session.deviceId, mac);
  } catch {}
}

/** Sign this browser out: revoke its own device token (only that one) on the
 *  computer, forget it here, and go back to the pairing screen. */
export async function signOutThisBrowser(): Promise<void> {
  if (!session) throw new Error("not connected to a computer");
  const { res, body } = await heard(`${session.baseUrl}/api/devices/${session.deviceId}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${session.token}` },
  });
  if (!res.ok && res.status !== 401) throw new Error(errorMessage(body, res.status));
  // What was typed here and not sent or saved is as private as the chats.
  clearDrafts();
  clearUnsent();
  dropStaged(() => true);
  forgetConnection(session.deviceId);
  location.reload(); // to the pairing screen, on a fresh page
}

/** Rename this device on the desktop it is paired with. */
export async function renameThisDevice(name: string): Promise<void> {
  if (!session) throw new Error("not connected to a computer");
  const { res, body } = await heard(`${session.baseUrl}/api/devices/${session.deviceId}`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${session.token}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify({ name }),
  });
  if (!res.ok) throw new Error(errorMessage(body, res.status));
  setConnectionName(session.deviceId, name);
  session = fromSaved();
}

/** What the message routes take (`MESSAGE_BODY` in api/mod.rs). */
const MOST_SENT = 256 * 2 ** 20;

// ─── invoke ──────────────────────────────────────────────────────────────────

/** How often each command was sent, for the speed report (lib/idleUse.ts). */
export const asked = new Map<string, number>();

/** Reads sent before the app was there to ask for them (`boot.ts`), each handed over once. */
const ahead = new Map<string, Promise<unknown>>();
const askedAs = (command: string, args: Record<string, any>) => command + JSON.stringify(args);

/** Sends a read now; the first `invoke` of the same thing in the next few seconds gets this answer. */
export function readAhead(command: string, args: Record<string, any> = {}) {
  const key = askedAs(command, args), answer = send(command, args);
  answer.catch(() => ahead.delete(key)); // asked again instead: a locked chat refused at launch may be unlocked by then
  ahead.set(key, answer);
  setTimeout(() => ahead.delete(key), 5000); // past that it may be out of date
}

/**
 * Call a backend command — over IPC on the desktop, over HTTP on a remote.
 *
 * A drop-in for `@tauri-apps/api/core`'s `invoke`, which is what lets
 * `src/lib/tauri.ts` change two import lines and nothing else.
 */
export function invoke<T>(command: string, args: Record<string, any> = {}): Promise<T> {
  asked.set(command, (asked.get(command) ?? 0) + 1);
  if (ahead.size) {
    const key = askedAs(command, args), answer = ahead.get(key);
    if (answer) { ahead.delete(key); return answer as Promise<T>; }
  }
  return send<T>(command, args);
}

/**
 * The larger answers read lately, by address, with the computer's mark for each. Asked for again (each time a phone is picked
 * up or finds its link), one that hasn't changed is answered with "the same": a list of chats and a long chat were sent whole.
 */
const answers = new Map<string, { tag: string; text: string }>();
const KEPT_CHARS = 16_000_000;
function keepAnswer(url: string, tag: string | null, text: string) {
  answers.delete(url);
  if (!tag || text.length < 1000 || text.length > KEPT_CHARS / 2) return;
  answers.set(url, { tag, text });
  let all = 0;
  for (const a of answers.values()) all += a.text.length;
  for (const [u, a] of answers) { if (all <= KEPT_CHARS) break; answers.delete(u); all -= a.text.length; }
}
/** Lets go of the answers about these chats: they are under a lock. */
export function forgetAnswers(gone: (chatId: string) => boolean) {
  for (const u of [...answers.keys()]) { const id = /\/api\/chats\/([^/?]+)/.exec(u)?.[1]; if (id && gone(decodeURIComponent(id))) answers.delete(u); }
}

function forgetAll() {
  ahead.clear();
  answers.clear();
  unheard.clear();
}

/** This window, as [`tellOthers`] signs with. */
export const THIS_WINDOW = Math.random().toString(36).slice(2);

/**
 * A change made in the computer's own window goes over IPC, where the server that tells phones, browser tabs and other
 * windows of every other change doesn't see it. Without this they keep the old copy, and an editor open there saves it back.
 */
function tellOthers(command: string, args: Record<string, any>) {
  const to = changesList(ROUTE_MAP[command], args);
  if (to) void tauriEmit("app-data-changed", { ...to, from: THIS_WINDOW }).catch(() => {});
}

/** What makes, adds or starts something each time it is asked for; so does saving an item that has no id yet. */
const MAKES = /^(create_|copy_|branch_chat$|import_(chat|dpo)|install_connector$|add_(flowchart|notebook_entry|pdf_pages|project_)|schedule_reminder$|start_research$|fire_trigger$|run_(scheduled_now|reminder_automation)$)/;
const makes = (command: string, args: Record<string, any>) => MAKES.test(command) || (command.startsWith("upsert_") && !Object.values(args).some((v) => v?.id));
/** Changes the page makes without anyone asking for one, or that make nothing. */
const QUIET = /^(patch|set)_|cursor|presence|activity/;
/** The last of each kind no answer came to, with its key: pressed again it is the same one, which the computer may have made. */
const unheard = new Map<string, { what: string; key: string }>();

let leaving = false;
globalThis.addEventListener?.("pagehide", () => { leaving = true; });
globalThis.addEventListener?.("pageshow", () => { leaving = false; });

async function send<T>(command: string, args: Record<string, any>): Promise<T> {
  if (localReady) await localReady;
  if (!session) {
    // The shim above sends commands back here, so falling through to the
    // shell's `invoke` from a browser would go round in a circle.
    if (localBrowser || browserRemote) throw new Error("This browser tab is no longer signed in to MultiZone.");
    const out = await tauriInvoke<T>(command, args);
    tellOthers(command, args);
    return out;
  }

  if (localBrowser && LOCAL_OK.has(command)) {
    const res = await fetch(`${session.baseUrl}/api/local/invoke`, {
      method: "POST",
      headers: { Authorization: `Bearer ${session.token}`, "Content-Type": "application/json" },
      body: JSON.stringify({ command, args }),
    });
    const parsed = await readBody(res);
    if (!res.ok) throw new Error(errorMessage(parsed, res.status));
    return (parsed as { value: T }).value;
  }

  const guiOnly = GUI_ONLY[command];
  if (guiOnly && localBrowser) {
    console.warn(`${command}: ${guiOnly}`);
    throw new Error("That only works in the app window: open it from the tray icon.");
  }
  if (guiOnly) {
    // A better answer than a 404: the reason is already written down, and it is
    // always "this needs the machine the app is running on".
    console.warn(`${command}: ${guiOnly}`);
    throw new Error("That only works on the computer itself.");
  }

  const binding = ROUTE_MAP[command];
  if (!binding) {
    throw new Error(`That can't be used from here. Use it on the computer (${command}).`);
  }
  const { method, url, body } = buildRequest(binding, command, args, session.baseUrl);

  // Refused here: the computer hangs up on a body over its limit, which looks like a lost connection and would be tried for ever.
  if (STREAMING.has(command) && typeof body === "string" && body.length > MOST_SENT) {
    throw new Error(`This is too large to send: ${Math.ceil(body.length / 2 ** 20)} MB with its files, and ${MOST_SENT / 2 ** 20} MB is the most. Take a file out, or send them in parts.`);
  }

  // A send into a dead network would otherwise sit "sending" for the platform's
  // minute-long TCP timeout. Only turn-starting commands are deadlined: they
  // answer as soon as the run is spawned, where other commands may legitimately wait.
  const controller = new AbortController();
  let deadline: ReturnType<typeof setTimeout> | undefined;
  // Pictures ride in the body: a slow link must not cut an upload that is arriving, which then sends twice when the held
  // message is retried.
  const wait = () => { clearTimeout(deadline); deadline = setTimeout(() => controller.abort(), CONNECT_TIMEOUT_MS + underway(body)); };
  if (STREAMING.has(command)) wait();
  const had = method === "GET" ? answers.get(url) : undefined;
  let res: Response, text = "";
  const { token, baseUrl } = session;
  const ask = (signal: AbortSignal, moved: () => void) => sent(url, {
    method,
    headers: {
      Authorization: `Bearer ${token}`,
      ...(had && { "If-None-Match": had.tag }),
      ...(once && { "X-Once-Key": once }),
      ...(body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    body,
    cache: "no-store", // a browser holds a second read of an address back, up to 20 s, behind a first that hangs on a dead link
    signal,
    // A page that is going drops what it asked, unless told to keep it; browsers keep up to 64 KB.
    keepalive: leaving && typeof body === "string" && body.length < 20_000,
  }, moved).then(noPage);
  // The computer does a change once for each key, so one whose answer was lost can be asked again. A turn is held and sent
  // again by the outbox.
  const what = makes(command, args) ? `${url}\n${String(body)}` : null, before = unheard.get(command);
  const once = method === "GET" ? null : what && before?.what === what ? before.key : crypto.randomUUID();
  if (what) unheard.set(command, { what, key: once! });
  try {
    if (STREAMING.has(command)) res = await ask(controller.signal, wait);
    else ({ res, text } = await onceMore(baseUrl, once, body, ask));
  } catch (e) {
    if (method === "GET") missed = true; // a list that didn't come is read again once the stream is up
    // Worded as the browser words a dead network, which `classifyUnreachable` reads.
    throw controller.signal.aborted ? new TypeError("Failed to fetch") : e;
  } finally {
    clearTimeout(deadline);
  }
  // It answered, so the stream need not sit out the rest of its wait.
  if (connectionState === "offline" && res.status !== 401) retryNow();

  // A turn is driven by the server, not by whoever asked for it: the route
  // spawns the run and streams a copy. The events we care about arrive on
  // /api/events like every other event, so holding this response open until the
  // turn ends would only mean `sendMessage` did not resolve until the model
  // stopped talking.
  const answered = () => {
    if (method === "GET" || res.status === 502 || res.status === 504) return; // those two: something in between, answering for the computer
    if (what) unheard.delete(command);
    else if (!QUIET.test(command)) unheard.clear(); // something else was done since: the next is another
  };
  if (STREAMING.has(command)) {
    answered();
    if (!res.ok) throw new Error(errorMessage(await readBody(res), res.status));
    void res.body?.cancel().catch(() => {});
    return undefined as T;
  }

  const same = had && res.status === 304;
  if (same) text = had.text;
  answered();
  if (method === "GET" && !same) keepAnswer(url, res.ok ? res.headers.get("ETag") : null, text);
  // Text stays text, also when there is none of it (a change of nothing) or it happens to read as JSON.
  const parsed = res.ok && res.headers.get("Content-Type")?.startsWith("text/") ? text : parseBody(text);
  if (!res.ok && !same) throw new Error(errorMessage(parsed, res.status));
  return unwrapValue(binding, parsed) as T;
}


/**
 * A command whose arguments are JSON written out already, a little at a time (a save of a full board's 10 MB): sent as it is.
 * Written out again in one go, as `invoke` must, it held the page for a frame or two. `raw` is the app's command that takes
 * such a body; on a remote, `command`'s route does, with the path filled from `path`.
 */
export async function invokeJson<T>(command: string, raw: string, path: Record<string, unknown>, json: Blob): Promise<T> {
  asked.set(command, (asked.get(command) ?? 0) + 1);
  if (localReady) await localReady;
  if (!session) {
    if (localBrowser || browserRemote) throw new Error("This browser tab is no longer signed in to MultiZone.");
    return tauriInvoke<T>(raw, new Uint8Array(await json.arrayBuffer())); // read off the page's thread
  }
  const binding = ROUTE_MAP[command];
  if (!binding) throw new Error(`That can't be used from here. Use it on the computer (${command}).`);
  const { method, url } = buildRequest(binding, command, path, session.baseUrl);
  const headers = { Authorization: `Bearer ${session.token}`, "Content-Type": "application/json", "X-Once-Key": crypto.randomUUID() };
  const { res, text } = await onceMore(session.baseUrl, headers["X-Once-Key"], json, (signal, moved) => sent(url, { method, headers, body: json, signal }, moved).then(noPage));
  const parsed = parseBody(text);
  if (!res.ok) throw new Error(errorMessage(parsed, res.status));
  return unwrapValue(binding, parsed) as T;
}

/** How long an answer may be awaited, or its words stop coming, before the computer's silence counts. */
const QUIET_MS = 10_000, STOPPED_MS = 20_000;
/** When the event stream last said anything, its keep-alives included. */
let streamHeard = 0;

type Sent = { method: string; headers: Record<string, string>; body?: string | Blob; signal: AbortSignal; cache?: RequestCache; keepalive?: boolean };
const sizeOf = (body?: string | Blob) => (typeof body === "string" ? body.length : body?.size ?? 0);

/**
 * How long a body may still be on its way with no word of it: what was handed over last lies in buffers, where a slow link
 * (20 kB/s) needs this long for it. Measured: the browser counts about 2.4 MB before a slow link has taken them.
 */
const underway = (body?: string | Blob) => Math.min(sizeOf(body), 2_500_000) / 20;

/** `fetch`. For a body larger than those buffers `moved` is told as it goes, which only XMLHttpRequest can say. */
function sent(url: string, init: Sent, moved: () => void): Promise<Response> {
  if (sizeOf(init.body) < 1_000_000) return fetch(url, init);
  return new Promise((ok, no) => {
    const x = new XMLHttpRequest(), type = () => x.getResponseHeader("Content-Type") ?? "";
    const answer = (text: string | null) => ok(new Response(text, { status: x.status, headers: { "Content-Type": type() } }));
    x.open(init.method, url);
    for (const [name, value] of Object.entries(init.headers)) x.setRequestHeader(name, value);
    x.upload.onprogress = moved;
    // A turn's answer is a copy of its events, which end with the turn: nobody reads it.
    x.onreadystatechange = () => { if (x.readyState === 2 && type().startsWith("text/event-stream")) { answer(null); x.abort(); } };
    x.onload = () => answer(x.responseText || null);
    x.onerror = x.onabort = () => no(new TypeError("Failed to fetch"));
    init.signal.addEventListener("abort", () => x.abort());
    x.send(init.body);
  });
}

/** One question for everyone who waits: a page that opens waits for fifty answers, and each asking for itself held up the way back. */
let question: { baseUrl: string; answer: Promise<boolean> } | null = null;

async function stillThere(baseUrl: string): Promise<boolean> {
  if (Date.now() - streamHeard < QUIET_MS) return true;
  if (question?.baseUrl === baseUrl) return question.answer;
  // Twice: a link full of an upload can be slow to answer one question.
  const ask = () => heard(`${baseUrl}/api/health`).then(({ res }) => res.ok, () => false);
  const mine = (question = { baseUrl, answer: ask().then((yes) => yes || ask()) });
  return mine.answer.finally(() => { if (question === mine) question = null; });
}

/**
 * A request and the words of its answer, given up when the computer falls silent, never for being slow. Until the answer
 * starts (a model's work there can take minutes, and so can an upload on a slow link) the computer is asked now and then
 * whether it is there, a large body not before its last progress is long enough ago; once it starts, the words must keep coming.
 * shortcut: a connection that dies while the computer stays reachable still waits for the system to give it up; to end that
 * one too, the computer has to say something while it works.
 */
async function inTouch(baseUrl: string, body: string | Blob | undefined, ask: Ask) {
  const controller = new AbortController();
  let timer: ReturnType<typeof setTimeout>, waiting = true, last = Date.now();
  const left = () => last + QUIET_MS + underway(body) - Date.now();
  const watch = () => {
    timer = setTimeout(async () => {
      const there = left() > 0 || (await stillThere(baseUrl)) || left() > 0;
      if (!waiting) return;
      if (there) watch(); else controller.abort();
    }, left() > 0 ? left() : QUIET_MS);
  };
  watch();
  try {
    const res = await ask(controller.signal, () => { last = Date.now(); });
    waiting = false;
    clearTimeout(timer!);
    return { res, text: await readText(res) };
  } catch (e) {
    // Worded as a browser words a dead network, which `classifyUnreachable` reads.
    throw controller.signal.aborted ? new Gone("Failed to fetch") : e;
  } finally {
    waiting = false;
    clearTimeout(timer!);
  }
}
type Ask = (signal: AbortSignal, moved: () => void) => Promise<Response>;
/** Given up because the computer itself says nothing: asking again at once is no use. */
class Gone extends TypeError {}

/** `inTouch`, and once more if the answer was lost on the way: only a change with a key, to a computer that keeps them. */
async function onceMore(baseUrl: string, once: string | null, body: string | Blob | undefined, ask: Ask) {
  try {
    return await inTouch(baseUrl, body, ask);
  } catch (e) {
    if (!once || e instanceof Gone) throw e;
    await sleep(700);
    // A page from the computer itself knows it keeps them. The phone app may be newer than the computer, so that one has to
    // say which it is: with no word from it, nothing is sent again.
    if (!browserRemote && !localBrowser) {
      const has = (await aboutComputer(baseUrl).catch(() => ({ version: undefined }))).version;
      if (!has || olderVersion(has, "0.23.14")) throw e;
    }
    return inTouch(baseUrl, body, ask);
  }
}

async function readText(res: Response): Promise<string> {
  if (!res.body) return res.text();
  const reader = res.body.getReader(), decoder = new TextDecoder();
  let text = "";
  for (;;) {
    const { done, value } = await readWithin(reader, STOPPED_MS).catch(() => { throw new TypeError("Failed to fetch"); });
    if (done) return text + decoder.decode();
    text += decoder.decode(value, { stream: true });
  }
}

/** One short question and its answer. An address nobody is at says nothing for over a minute: it is given up sooner, in the words of a dead network. */
async function heard(url: string, init: RequestInit = {}): Promise<{ res: Response; body: unknown }> {
  const controller = new AbortController(), deadline = setTimeout(() => controller.abort(), CONNECT_TIMEOUT_MS);
  try {
    const res = noPage(await fetch(url, { ...init, signal: controller.signal }));
    return { res, body: await readBody(res) };
  } catch (e) {
    throw controller.signal.aborted ? new TypeError("Failed to fetch") : e;
  } finally {
    clearTimeout(deadline);
  }
}

async function readBody(res: Response): Promise<unknown> {
  return res.status === 204 ? undefined : parseBody(await res.text());
}

function parseBody(text: string): unknown {
  if (!text) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

// ─── listen ──────────────────────────────────────────────────────────────────

type Handler = (event: { payload: any }) => void;

const handlers = new Map<string, Set<Handler>>();
let streamController: AbortController | null = null;
let streamStarted = false;
/** Goes up each time the stream is torn down: a loop from before then ends, though a new one has started since. Every wake of a phone left one more connection open for good, and each event was handled once for each. */
let streamRun = 0;

/**
 * Subscribe to an app event — over IPC on the desktop, over one SSE stream on a
 * remote.
 *
 * A drop-in for `@tauri-apps/api/event`'s `listen`. The remote side multiplexes:
 * one connection carries every event, and this dispatches by name, because
 * fifteen long-lived HTTP connections from a phone is fifteen chances for a
 * router to reap one.
 */
export function listen<T>(
  event: string,
  handler: (e: { payload: T }) => void,
): Promise<UnlistenFn> {
  if (!session && !localBrowser && !browserRemote) return tauriListen<T>(event, handler);

  const set = handlers.get(event) ?? new Set<Handler>();
  set.add(handler as Handler);
  handlers.set(event, set);
  ensureEventStream();

  return Promise.resolve(() => {
    set.delete(handler as Handler);
    if (set.size === 0) handlers.delete(event);
  });
}

/** Where the connection stands, for the "the desktop is asleep" banner. */
export type ConnectionState = "connecting" | "live" | "offline";

let connectionState: ConnectionState = "connecting";
const connectionWatchers = new Set<(s: ConnectionState) => void>();

/**
 * Whether something may have changed since the page read it with no event heard of it. The stream has no replay, so any
 * connection but the page's first says yes. The first says no when the computer sent nothing since the page began: catching
 * up then read every list a second time, 5 MB of chats with 10,000 of them.
 */
let missed = false;
/** The app has asked, so its listeners are there: an event nobody hears from here on is one nobody wants. */
let caughtUp = false;
/** For the app, each time the stream is up: whether to read everything again. Says yes once. */
export function missedEvents(): boolean {
  const was = missed;
  missed = false;
  caughtUp = true;
  return was;
}

export function onConnectionChange(fn: (s: ConnectionState) => void): () => void {
  connectionWatchers.add(fn);
  fn(connectionState);
  return () => void connectionWatchers.delete(fn);
}

function setConnectionState(next: ConnectionState) {
  if (next === connectionState) return;
  connectionState = next;
  announceConnection();
}

/** Tell every watcher to re-read, whatever the state string says. */
function announceConnection() {
  for (const fn of connectionWatchers) fn(connectionState);
}

export function connection(): ConnectionState {
  return connectionState;
}

function closeEventStream() {
  streamRun++;
  streamController?.abort();
  streamController = null;
  streamStarted = false;
  // Deliberately *not* clearing `handlers` (0.17.5). Until this release it did,
  // which was a quiet disaster: `listen` is called once from a React effect that
  // does not re-run when a connection is retried or switched, so dropping the
  // registrations left the app permanently deaf to a stream it had successfully
  // reconnected. Tapping "Try again" made the phone stop updating for good.
  // Listeners belong to the components that registered them and outlive any one
  // connection; only the socket is torn down here.
  setConnectionState("connecting");
}

/**
 * Hold one connection to `/api/events`, reconnecting when it drops.
 *
 * `fetch` rather than `EventSource` for one reason: `EventSource` cannot set
 * headers, so the token would have to go in the query string — into every proxy
 * log and browser history entry on the way. A per-device token in a URL is a
 * per-device token somebody else can read.
 */
function ensureEventStream() {
  if (streamStarted || !session) return;
  streamStarted = true;
  void runEventStream();
}

/**
 * How long to wait for the desktop to answer before calling it unreachable.
 *
 * A phone on Wi-Fi with no route to the address does not get a refusal, it gets
 * silence, and the platform's own TCP timeout is over a minute. That minute was
 * spent showing "Reconnecting…", which is indistinguishable from a hang. Eight
 * seconds is far longer than any answer on a LAN and short enough that the
 * banner can say something true while the person is still holding the phone.
 */
const CONNECT_TIMEOUT_MS = 8000;

/** The last try found nobody, or the stream broke: the next one asks the way first. */
let lost = false;

/**
 * Whether the computer answers, asked six times at once. A browser keeps up to six connections to it, and after a silence it
 * still gives each new request one of those, dead or not: one at a time they took a try each, and a link long back was found
 * after a minute or more. Asked together they are all used up, and what comes next gets a new one.
 */
async function wayBack(baseUrl: string) {
  const all = new AbortController(), timer = setTimeout(() => all.abort(), CONNECT_TIMEOUT_MS);
  try {
    await Promise.any(Array.from({ length: 6 }, () => fetch(`${baseUrl}/api/health`, { cache: "no-store", signal: all.signal }).then((r) => r.text())));
  } finally {
    clearTimeout(timer);
    all.abort();
  }
}

async function runEventStream() {
  // Backs off on repeated failure — a desktop that is asleep is the expected
  // case, not an error to hammer at. The cap is ten seconds rather than thirty:
  // the common reason a phone is retrying is that its owner is walking towards
  // the machine, and `wake()` above covers the pocket case.
  let delay = 1000;
  const run = streamRun;
  let first = run === 0;

  while (streamStarted && session && run === streamRun) {
    const controller = new AbortController();
    streamController = controller;
    if (!first) missed = true;
    first = false;
    // Only the *connect* is deadlined. Once the headers are in, the stream is
    // meant to stay open for hours with nothing but keep-alives on it.
    let deadline: ReturnType<typeof setTimeout> | undefined;
    try {
      if (lost) await wayBack(session.baseUrl);
      if (!session || run !== streamRun) return;
      deadline = setTimeout(() => controller.abort(), CONNECT_TIMEOUT_MS);
      const res = await fetch(`${session.baseUrl}/api/events`, {
        headers: { Authorization: `Bearer ${session.token}`, Accept: "text/event-stream" },
        cache: "no-store",
        signal: controller.signal,
      });
      clearTimeout(deadline);
      if (res.status === 401) {
        // Revoked, or the desktop's database was replaced. Either way this
        // device is not paired any more, and retrying forever would show a
        // "connecting" spinner for a session that will never come back.
        setConnectionState("offline");
        // Revoked on the desktop, or its database was replaced. Retrying
        // forever would show a spinner for a session that will never come back,
        // and the entry is dead — so drop it and let the user pick another
        // computer or pair again. A browser tab's session ends with the app.
        if (localBrowser) endLocal();
        else if (session) {
          await clearIfRevoked(res, session.deviceId);
          if (controller.signal.aborted) return; // switched computers meanwhile
          forgetConnection(session.deviceId);
          unpaired = true;
        }
        session = null;
        forgetAll();
        streamStarted = false;
        // Said after the session is gone, so the screen re-reads it and pairs again.
        announceConnection();
        return;
      }
      if (!noPage(res).ok || !res.body) throw new Error(`events: ${res.status}`);

      void refreshMac();
      lost = false;
      delay = 1000;
      await consumeEventStream(res.body);
      // Ended politely (the API restarted, a proxy closed it): events are missed all the same, so it is a drop too.
      throw new Error("events: ended");
    } catch {
      // Includes the ordinary case of the connection being closed by a router,
      // a sleeping laptop, or a Wi-Fi handover.
      lost = true;
      if (run === streamRun) setConnectionState("offline");
    } finally {
      clearTimeout(deadline);
    }

    if (!streamStarted || run !== streamRun) return;
    await sleep(delay);
    delay = Math.min(delay * 2, 10_000);
  }
}

/** Parse the SSE framing: `event:` and `data:` lines, blank line ends a frame. */
async function consumeEventStream(body: ReadableStream<Uint8Array>) {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";

  for (;;) {
    const { done, value } = await readWithin(reader, STALL_MS);
    if (done) return;
    streamHeard = Date.now();
    // Something in between may end lines with CRLF; one cut across two reads is joined on the second.
    buffer = (buffer + decoder.decode(value, { stream: true })).replace(/\r\n/g, "\n");

    let split: number;
    while ((split = buffer.indexOf("\n\n")) !== -1) {
      const frame = buffer.slice(0, split);
      buffer = buffer.slice(split + 2);
      dispatchFrame(frame);
    }
  }
}

function dispatchFrame(frame: string) {
  let name = "message";
  const data: string[] = [];
  for (const line of frame.split("\n")) {
    if (line.startsWith("event:")) name = line.slice(6).trim();
    else if (line.startsWith("data:")) data.push(line.slice(5).trimStart());
    // `:` comment lines are the keep-alive, and are meant to be ignored.
  }
  if (data.length === 0) return;

  // "ready" and "lagged" are the stream talking about itself, not app events.
  if (name === "ready") {
    let quiet: unknown;
    try { quiet = JSON.parse(data.join("\n")).quietMs; } catch { /* an older computer */ }
    // By the wall clock, which goes on while a phone sleeps.
    if (typeof quiet !== "number" || quiet <= Date.now() - performance.timeOrigin) missed = true;
    setConnectionState("live");
    return;
  }
  if (name === "lagged") {
    // The client fell behind and events were dropped. Anything cached from
    // before is now suspect, so tell the app to re-read rather than let it
    // carry on believing it saw everything.
    deliver("app-data-changed", { method: "SSE", path: "/api/events" });
    return;
  }

  let payload: unknown;
  try {
    payload = JSON.parse(data.join("\n"));
  } catch {
    payload = data.join("\n");
  }
  deliver(name, payload);
}

function deliver(name: string, payload: unknown) {
  const set = handlers.get(name);
  if (!set && !caughtUp) missed = true;
  if (!set) return;
  for (const handler of set) {
    try {
      handler({ payload });
    } catch (e) {
      // One listener throwing must not take the stream down with it.
      console.error(`remote listener for "${name}" threw`, e);
    }
  }
}

/** After a gap in the stream: goal, study and automation pages and open boards, which only read again when told of a change,
 *  are told of one (an empty goal or board id: whichever). */
export function tellMissed() {
  deliver("goals-changed", { id: "" });
  deliver("study-changed", null);
  deliver("triggers-changed", {});
  deliver("boards-changed", { id: "", deleted: false, source: null });
}

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export type { UnlistenFn };

// Last, so everything the sign-in touches (the event stream, the connection
// watchers) is initialised before it runs.
const localReady: Promise<void> | null = localBrowser ? signInLocal() : null;

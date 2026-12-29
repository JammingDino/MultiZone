/**
 * "Paste anything" (Settings → Connections): work out what a key, a link, a
 * command or a config snippet is for, so the right form opens already filled
 * in. It only reads the text. Nothing is saved, run or sent from here: the
 * user checks the form and confirms, and a command still waits for the MCP
 * approval step.
 *
 * A key is never guessed onto a service: one whose shape belongs to several
 * (a bare "sk-…") comes back as `key`, and the user says whose it is, so it
 * can't be sent to the wrong company.
 *
 * Pure, so `scripts/connect.test.mjs` imports it directly.
 */

/** A server as the MCP form takes it. `env` and `headers` are JSON text. */
export interface McpDraft {
  name: string;
  transport: "stdio" | "sse";
  command: string;
  url: string;
  env: string;
  headers: string;
}

export type Pasted =
  | { kind: "model"; service: string; apiKey: string }
  | { kind: "modelUrl"; url: string; apiKey: string }
  | { kind: "key"; apiKey: string; hint: string }
  | { kind: "connector"; entry: string; field: string; value: string }
  | { kind: "mcp"; servers: McpDraft[] }
  | { kind: "catalog"; json: string }
  | { kind: "google"; client: string }
  | { kind: "search"; url: string }
  | { kind: "url"; url: string }
  | { kind: "board"; link: string }
  | { kind: "unknown"; why: string };

/** Keys that say whose they are. The order matters: longer prefixes first. `service` is a provider preset id. */
const KEYS: [RegExp, string][] = [
  [/^sk-ant-[\w-]{8,}$/, "anthropic"],
  [/^sk-or-[\w-]{8,}$/, "openrouter"],
  [/^sk-(proj|svcacct|admin)-[\w-]{8,}$/, "openai"],
  [/^sk-\w*T3BlbkFJ\w*$/, "openai"],
  [/^AIza[\w-]{30,}$/, "google"],
  [/^gsk_\w{16,}$/, "groq"],
  [/^xai-[\w-]{16,}$/, "xai"],
  [/^nvapi-[\w-]{16,}$/, "nvidia"],
  [/^csk-\w{16,}$/, "cerebras"],
];
/** Keys for a tool in the connector catalog. */
const TOOL_KEYS: [RegExp, string, string][] = [
  [/^(gh[pousr]_\w{16,}|github_pat_\w{16,})$/, "github", "Authorization"],
  [/^tvly-[\w-]{12,}$/, "tavily-search", "TAVILY_API_KEY"],
];
/** The name in front of `NAME=key`, when it settles what the key itself doesn't. */
const NAMES: [RegExp, string][] = [
  [/^ANTHROPIC/, "anthropic"], [/^OPENROUTER/, "openrouter"], [/^OPENAI/, "openai"], [/^(GEMINI|GOOGLE_(API|GENERATIVE))/, "google"],
  [/^DEEPSEEK/, "deepseek"], [/^XAI/, "xai"], [/^GROQ/, "groq"], [/^MISTRAL/, "mistral"], [/^NVIDIA/, "nvidia"],
  [/^TOGETHER/, "together"], [/^CEREBRAS/, "cerebras"], [/^(ZAI|GLM|ZHIPU)/, "zai"], [/^(COHERE|CO_API)/, "cohere"],
];
/** Hosts that are a known model service. */
const HOSTS: [RegExp, string][] = [
  [/(^|\.)openai\.com$/, "openai"], [/(^|\.)anthropic\.com$/, "anthropic"], [/^(generativelanguage\.googleapis|aistudio\.google)\.com$/, "google"],
  [/(^|\.)openrouter\.ai$/, "openrouter"], [/(^|\.)deepseek\.com$/, "deepseek"], [/(^|\.)x\.ai$/, "xai"], [/(^|\.)groq\.com$/, "groq"],
  [/(^|\.)mistral\.ai$/, "mistral"], [/(^|\.)nvidia\.com$/, "nvidia"], [/(^|\.)together\.(xyz|ai)$/, "together"], [/(^|\.)cerebras\.ai$/, "cerebras"],
  [/(^|\.)z\.ai$/, "zai"], [/(^|\.)cohere\.(ai|com)$/, "cohere"],
];

const RUNNERS = /^(npx|npm|pnpm|pnpx|yarn|bunx|bun|node|deno|uvx|uv|pipx|python3?|docker|podman|go|cargo|dotnet|java|ruby|php)(\.exe|\.cmd)?$/i;

/** Split a command the way `mcp::shell_split` does: quotes group, nothing expands. */
export function splitCommand(text: string): string[] {
  const out: string[] = [];
  let cur = "", quote = "", has = false;
  for (const c of text) {
    if (quote) { if (c === quote) quote = ""; else cur += c; }
    else if (c === '"' || c === "'") { quote = c; has = true; }
    else if (/\s/.test(c)) { if (has) out.push(cur); cur = ""; has = false; }
    else { cur += c; has = true; }
  }
  if (has) out.push(cur);
  return out;
}

/** One argument, quoted so `splitCommand` reads it back (claude_import.rs `quote`). */
function quote(part: string): string {
  if (!part) return '""';
  if (!/[\s"']/.test(part)) return part;
  return part.includes('"') ? `'${part}'` : `"${part}"`;
}
const join = (parts: string[]) => parts.map(quote).join(" ");
const jsonOf = (o: Record<string, string>) => (Object.keys(o).length ? JSON.stringify(o) : "");
const strings = (v: unknown): Record<string, string> =>
  v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, String(x ?? "")])) : {};

function parseUrl(s: string): URL | null {
  if (!/^https?:\/\/\S+$/i.test(s)) return null;
  try { return new URL(s); } catch { return null; }
}

/** "https://mcp.linear.app/sse" → "Linear"; a program → its package's name. */
function nameFrom(d: { url?: string; parts?: string[] }): string {
  const title = (s: string) => s.replace(/[-_]+/g, " ").trim().replace(/^\w/, (c) => c.toUpperCase());
  const u = d.url ? parseUrl(d.url) : null;
  if (u) {
    if (/^[\d.]+$|^localhost$|^\[/.test(u.hostname)) return "Local tools";
    const host = u.hostname.split(".").filter((p) => !/^(www|mcp|api|app)$/.test(p));
    return title(host.length > 1 ? host[host.length - 2] : host[0] ?? u.hostname);
  }
  // The package is the first argument that isn't a flag or a word of the runner's own.
  const pack = (d.parts ?? []).slice(1).find((p) => !p.startsWith("-") && !/^(run|exec|dlx|x|tool|start)$/.test(p)) ?? d.parts?.[0] ?? "";
  const bare = pack.replace(/(?<=.)@[^/@]*$/, "").split(/[/\\]/).pop() ?? "";
  const short = bare.replace(/\.(m?js|ts|py|exe|cmd)$/, "").replace(/^(mcp-server-|server-|mcp-)|(-mcp-server|-server|-mcp|_mcp)$/g, "");
  return title(short && short !== "mcp" ? short : bare || "Tools");
}

function draft(d: Partial<McpDraft> & { parts?: string[] }): McpDraft {
  const { parts, ...rest } = d;
  const command = parts ? join(parts) : rest.command ?? "";
  return { transport: rest.url ? "sse" : "stdio", url: "", env: "", headers: "", ...rest, command, name: rest.name?.trim() || nameFrom({ url: rest.url, parts: parts ?? splitCommand(command) }) };
}

/** One entry of an `mcpServers` map, in any of the shapes the clients write. */
function fromConfig(name: string, v: unknown): McpDraft | null {
  if (!v || typeof v !== "object" || Array.isArray(v)) return null;
  const s = v as Record<string, unknown>;
  const url = [s.url, s.serverUrl, s.httpUrl].find((x): x is string => typeof x === "string" && !!parseUrl(x));
  if (url) return draft({ name, url, headers: jsonOf(strings(s.headers)) });
  // OpenCode writes the whole command as a list; everyone else a program and its arguments.
  const command = Array.isArray(s.command) ? s.command.map(String) : typeof s.command === "string" && s.command.trim() ? [s.command.trim()] : null;
  if (!command) return null;
  const args = Array.isArray(s.args) ? s.args.map(String) : [];
  // `"command": "npx -y thing"` with no arguments is a whole command line.
  const parts = command.length === 1 && !args.length ? splitCommand(command[0]) : [...command, ...args];
  return draft({ name, parts, env: jsonOf(strings(s.env ?? s.environment)) });
}

function readJson(text: string): Pasted | null {
  let v: unknown;
  // A snippet copied from the middle of a file: `"github": { … }`, with or without its trailing comma.
  for (const t of [text, `{${text.replace(/,\s*$/, "")}}`]) {
    try { v = JSON.parse(t); break; } catch { /* the next reading */ }
  }
  if (!v || typeof v !== "object") return null;
  const o = v as Record<string, any>;
  const google = o.installed ?? o.web;
  if (google?.client_id) return { kind: "google", client: text };
  const entries = Array.isArray(v) ? v : o.entries;
  if (Array.isArray(entries) ? entries.some((e) => e?.id && e?.transport) : o.id && o.transport && o.name) return { kind: "catalog", json: text };
  const map = o.mcpServers ?? o.mcp?.servers ?? o.servers ?? o.context_servers ?? o.mcp;
  const one = fromConfig(typeof o.name === "string" ? o.name : "", o);
  const servers = map && typeof map === "object"
    ? Object.entries(map).map(([k, x]) => fromConfig(k, x))
    : one ? [one] : Object.entries(o).map(([k, x]) => fromConfig(k, x));
  const good = servers.filter((s): s is McpDraft => !!s);
  return good.length ? { kind: "mcp", servers: good } : null;
}

/** `claude mcp add` (and Codex's, which copies it): name, then a URL or the command after `--`. */
function readMcpAdd(parts: string[]): McpDraft | null {
  const env: Record<string, string> = {}, headers: Record<string, string> = {};
  const words: string[] = [];
  let rest: string[] | null = null;
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i];
    const take = () => parts[++i] ?? "";
    if (p === "--") { rest = parts.slice(i + 1); break; }
    else if (p === "-e" || p === "--env") { const [k, ...x] = take().split("="); if (k) env[k] = x.join("="); }
    else if (p === "-H" || p === "--header") { const h = take(); const at = h.indexOf(":"); if (at > 0) headers[h.slice(0, at).trim()] = h.slice(at + 1).trim(); }
    else if (p === "-t" || p === "--transport" || p === "-s" || p === "--scope") take();
    else if (p === "--url") words.push(take());
    else if (!p.startsWith("-") || words.length > 1) words.push(p);
  }
  const [name, ...after] = words;
  const command = rest ?? after;
  if (!name || !command.length) return null;
  if (parseUrl(command[0])) return draft({ name, url: command[0], headers: jsonOf(headers) });
  return draft({ name, parts: command, env: jsonOf(env) });
}

function readCommand(text: string): McpDraft | null {
  // A prompt sign and line continuations are the page's, not the command's.
  let parts = splitCommand(text.replace(/\\\r?\n/g, " ").replace(/^\s*[$>%]\s+/, ""));
  const env: Record<string, string> = {};
  if (/^(export|env|set)$/.test(parts[0] ?? "")) parts = parts.slice(1);
  while (/^[A-Za-z_]\w*=/.test(parts[0] ?? "") && parts.length > 1) {
    const [k, ...v] = parts.shift()!.split("=");
    env[k] = v.join("=");
  }
  const at = parts.findIndex((p, i) => p === "mcp" && parts[i + 1] === "add");
  if (at > 0) return readMcpAdd(parts.slice(at + 2));
  // An address of a program counts too, but only with something that says it is one.
  const program = parts[0] ?? "";
  const path = /^(\/|~\/|\.\.?\/|[A-Za-z]:\\)/.test(program);
  if (!(RUNNERS.test(program) || path) || (parts.length < 2 && !path)) return null;
  return draft({ parts, env: jsonOf(env) });
}

const LOCAL = /^(localhost|127(\.\d+){3}|\[::1\]|0\.0\.0\.0|10(\.\d+){3}|192\.168(\.\d+){2}|172\.(1[6-9]|2\d|3[01])(\.\d+){2}|.*\.local|.*\.ts\.net)$/i;
/** Ports the usual local model servers sit on. */
const MODEL_PORTS = /^(11434|1234|8000|1337|5001|4891)$/;

function readUrl(u: URL, text: string): Pasted {
  const at = u.pathname.replace(/\/+$/, "");
  if (/\/(mcp|sse)(\/|$)/.test(at) || /^mcp\./.test(u.hostname)) return { kind: "mcp", servers: [draft({ url: text })] };
  if (/\/guest\/board$/.test(at)) return { kind: "board", link: text };
  const service = HOSTS.find(([r]) => r.test(u.hostname))?.[1];
  if (service) return { kind: "model", service, apiKey: "" };
  if (/searx/i.test(u.hostname + at)) return { kind: "search", url: `${u.origin}${at}` };
  if (/\/v1$/.test(at) || /\/v1\/(models|chat\/completions)$/.test(at)) return { kind: "modelUrl", url: `${u.origin}${at.replace(/\/(models|chat\/completions)$/, "")}`, apiKey: "" };
  if (LOCAL.test(u.hostname) && MODEL_PORTS.test(u.port) && !at) return { kind: "modelUrl", url: `${u.origin}/v1`, apiKey: "" };
  return { kind: "url", url: text };
}

function readKey(key: string, name: string): Pasted | null {
  const tool = TOOL_KEYS.find(([r]) => r.test(key));
  if (tool) return { kind: "connector", entry: tool[1], field: tool[2], value: key };
  // What the key says about itself beats the name in front of it.
  const service = KEYS.find(([r]) => r.test(key))?.[1] ?? NAMES.find(([r]) => r.test(name.toUpperCase()))?.[1];
  if (service) return { kind: "model", service, apiKey: key };
  // Long, no spaces, letters and digits: a key, but nobody's in particular.
  if (/^[\w.+/=:-]{20,}$/.test(key) && /\d/.test(key) && /[a-z]/i.test(key)) return { kind: "key", apiKey: key, hint: name };
  return null;
}

/** What the pasted text is. Null for an empty box. */
export function recognise(input: string): Pasted | null {
  // A fenced snippet from a README, and the quotes or "Bearer " a key is often copied with.
  const text = input.trim().replace(/^```\w*\s*\n?|\n?```$/g, "").trim();
  if (!text) return null;
  if (/^[[{"]/.test(text)) {
    const found = readJson(text);
    if (found) return found;
    if (/^[[{]/.test(text)) return { kind: "unknown", why: "This looks like a config, but a bracket or quote is missing. Copy the whole block." };
  }
  const bare = text.replace(/^Bearer\s+/i, "").replace(/^(["'])(.*)\1$/, "$2");
  const url = parseUrl(bare);
  if (url) return readUrl(url, bare);
  const named = /^(?:export\s+|set\s+|\$env:)?([A-Za-z_]\w*)\s*[=:]\s*["']?([^\s"']+)["']?;?$/.exec(text);
  const key = named ? readKey(named[2], named[1]) : readKey(bare, "");
  if (key) return key;
  const command = readCommand(text);
  if (command) return { kind: "mcp", servers: [command] };
  if (/^[\w.-]+(:\d+)(\/\S*)?$/.test(bare)) return readUrl(new URL(`http://${bare}`), `http://${bare}`);
  return { kind: "unknown", why: "Not recognised. Try an API key, a web address, a config block or a command." };
}

/** What broke, and the one thing to do about it. */
export interface Problem {
  text: string;
  fix: string;
}

/**
 * A failed connection in plain words. Every kind of connection comes through
 * here, so "401" never reaches the page; the raw text stays behind Details.
 * `noKey`: it was asked without a key, so a refusal wants one rather than another.
 */
export function problemOf(raw: string, noKey = false): Problem {
  const s = raw.toLowerCase();
  const p = (text: string, fix: string): Problem => ({ text, fix });
  if (/keychain/.test(s)) return p("macOS didn't let MultiZone read its saved password", "Open Settings → Secrets, press Ask again and choose Always Allow.");
  if (/search\.formats/.test(s)) return p("It refused a search", "Add json to search.formats in its settings.yml, then check again.");
  if (/authenticationfailed|invalid credentials|login failed|authentication failed/.test(s)) return p("It didn't accept that password", "Use an app password from your mail account's security page, not your normal one.");
  if (/\b401\b|\b403\b|unauthori[sz]ed|forbidden|invalid_api_key|api key|bad credentials/.test(s)) return noKey ? p("It wants a key", "Paste the key this service gave you.") : p("It didn't accept the key", "Paste a new key, and check it is for this service.");
  if (/waiting for (the user|you|your)|not approved|approve/.test(s)) return p("It is waiting for your approval", "Check the command, then approve it.");
  if (/(command|program|executable|file).{0,40}not found|no such file|cannot find the (file|path)|os error 2\b|failed to (spawn|start|launch)|not on (your )?path/.test(s)) {
    const program = /\b(npx|node|uvx|uv|docker|python3?|bunx|deno)\b/.exec(s)?.[1];
    const from: Record<string, string> = { npx: "Node.js from nodejs.org", node: "Node.js from nodejs.org", uvx: "uv from docs.astral.sh/uv", uv: "uv from docs.astral.sh/uv", docker: "Docker", python: "Python", python3: "Python", bunx: "Bun", deno: "Deno" };
    return p(program ? `${program} isn't installed on this computer` : "The program it starts isn't on this computer", program ? `Install ${from[program]}, then try again.` : "Check the command, or install the program.");
  }
  if (/\b404\b|not found/.test(s)) return p("Nothing it knows is at that address", "Check the address. Model servers usually end in /v1, MCP servers in /mcp.");
  // Something picked up, so "nothing answered" would be untrue: another program, or a page where the service should be.
  if (/web page came back/.test(s)) return p("Something answered with a web page, not this service", "Check the address. On a hotel or café network, sign in to it in a browser first.");
  if (/invalid http|invalid status|invalid header/.test(s)) return p("Something answered, but not the right kind of server", "Check the address.");
  if (/connection closed before message completed/.test(s)) return p("Something there hung up without answering", "Check the address, and that the right program is running there.");
  if (/connection refused|error sending request|tcp connect|could not be reached|couldn't reach|didn't answer|unreachable|dns|failed to fetch|os error (61|111|10061)/.test(s)) return p("Nothing answered at that address", "Check the address, and that the server is running.");
  if (/timed out|timeout|took too long/.test(s)) return p("It took too long to answer", "Try again. The first start of a new program can be slow.");
  if (/closed|exited|broken pipe|unexpected eof/.test(s)) return p("It started, then stopped", "It may need a key or a folder. Check its setup guide.");
  if (/\b429\b|rate limit|quota/.test(s)) return p("It is asking you to slow down", "Wait a minute and try again, or check the account's credit.");
  if (/\b5\d\d\b/.test(s)) return p("The service is having trouble", "That is on their side. Try again later.");
  if (/expected value|json error|error decoding|not a searxng/.test(s)) return p("Something answered, but not the right kind of server", "Check the address.");
  return p("It didn't connect", "Try again. Details says what came back.");
}

/**
 * An address typed without its `http://`: http for this computer and what is on its network (an IP address, a bare name, `.local`
 * and the like), https for a site, with a port too: a key must not go over the internet in the clear.
 */
export function withScheme(address: string): string {
  const a = address.trim();
  if (!a || /^[a-z][\w+.-]*:\/\//i.test(a)) return a;
  const near = /^(\[[\da-f:.]+\]|[\d.]+|[^./:]+|[^/:]+\.(local|lan|home|internal|home\.arpa))(?=[:/]|$)/i.test(a);
  return `${near ? "http" : "https"}://${a}`;
}

/** `http://localhost:11434/v1/` and `http://127.0.0.1:11434/v1` are one place. */
export function samePlace(a: string, b: string): boolean {
  const norm = (s: string) => s.trim().toLowerCase().replace(/\/\/(localhost|\[::1\]|0\.0\.0\.0)(?=[:/]|$)/, "//127.0.0.1").replace(/\/+$/, "").replace(/\/v1$/, "");
  return norm(a) === norm(b);
}

/** A web search that came back with something to read. */
export const searchFound = (tool: string, result: { results?: unknown } | null | undefined) =>
  tool === "smart_search" && Array.isArray(result?.results) && result.results.length > 0;

/**
 * A tool call that failed because something isn't connected: what to say, and
 * where Connections should open. Null for every other failure. `servers` are
 * the MCP servers as they are now, so a tool that failed for its own reasons
 * on a working server is left alone.
 */
export function missingConnection(
  tool: string,
  result: { error?: unknown; for_the_user?: unknown; results?: unknown } | null | undefined,
  servers: { id: string; name: string; state: string; pending: boolean }[],
): { text: string; button: string; target: "google" | "search" | `server:${string}` } | null {
  if (!result || typeof result !== "object") return null;
  const error = typeof result.error === "string" ? result.error : "";
  if (/^(gmail|calendar)_/.test(tool) && /google (isn't|is not) (connected|set up)|reconnect|connect (it|google) (again|in)/i.test(error)) {
    return { text: `${tool.startsWith("gmail") ? "Gmail" : "Calendar"} isn't connected.`, button: "Connect", target: "google" };
  }
  if (tool === "smart_search" && typeof result.for_the_user === "string" && result.for_the_user.includes("SearXNG")) {
    // Only show the bar when search brought no results at all (fallback answers keep note/for_the_user for the model).
    if (searchFound(tool, result)) return null;
    return { text: "The free search engines are refusing just now.", button: "Use your own", target: "search" };
  }
  const short = /^mcp__([0-9a-f]+)__/.exec(tool)?.[1];
  const server = error && short ? servers.find((s) => s.id.replace(/-/g, "").startsWith(short)) : undefined;
  if (server?.pending) return { text: `${server.name} is waiting for your approval.`, button: "Review", target: `server:${server.id}` };
  if (server?.state === "error") return { text: `${server.name} isn't connected.`, button: "Fix", target: `server:${server.id}` };
  return null;
}

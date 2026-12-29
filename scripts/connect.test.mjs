import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { serverPrefix, toolsOn, withTools, zonesWith } from "../src/lib/zoneTools.ts";
import { missingConnection, searchFound, problemOf, recognise, samePlace, splitCommand, withScheme } from "../src/lib/connect.ts";

const k = (t) => recognise(t);
const server = (t) => { const r = k(t); assert.equal(r.kind, "mcp", JSON.stringify(r)); return r.servers[0]; };

test("a key that says whose it is picks its service", () => {
  for (const [key, service] of [
    ["sk-ant-api03-abcdefgh12345678", "anthropic"], ["sk-or-v1-0123456789abcdef", "openrouter"], ["sk-proj-abc123def456ghi", "openai"],
    ["AIza" + "Sy0123456789abcdefghijklmnopqrstuv", "google"], ["gsk_0123456789abcdefghij", "groq"], ["xai-0123456789abcdefghij", "xai"], ["nvapi-0123456789abcdefghij", "nvidia"],
  ]) assert.deepEqual(k(`  ${key}\n`), { kind: "model", service, apiKey: key });
  assert.equal(k("Bearer sk-ant-api03-abcdefgh12345678").apiKey, "sk-ant-api03-abcdefgh12345678");
});

test("a key several services use is never guessed onto one", () => {
  const key = "sk-0123456789abcdef0123456789abcdef";
  assert.deepEqual(k(key), { kind: "key", apiKey: key, hint: "" });
  assert.deepEqual(k(`SOME_SERVICE_KEY=${key}`), { kind: "key", apiKey: key, hint: "SOME_SERVICE_KEY" });
  // Its name settles it.
  assert.deepEqual(k(`export DEEPSEEK_API_KEY="${key}"`), { kind: "model", service: "deepseek", apiKey: key });
  // The key's own shape beats a wrong name.
  assert.equal(k("OPENAI_API_KEY=sk-ant-api03-abcdefgh12345678").service, "anthropic");
});

test("a tool's key opens that tool, not a model service", () => {
  assert.deepEqual(k("ghp_0123456789abcdefghijABCDEFGHIJ"), { kind: "connector", entry: "github", field: "Authorization", value: "ghp_0123456789abcdefghijABCDEFGHIJ" });
  assert.equal(k("TAVILY_API_KEY=tvly-dev-0123456789ab").entry, "tavily-search");
});

test("config blocks from the usual apps", () => {
  const claude = { mcpServers: { files: { command: "npx", args: ["-y", "@scope/server-files", "/My Files"], env: { KEY: "v" } }, web: { type: "http", url: "https://x.dev/mcp", headers: { Authorization: "Bearer t" } } } };
  const r = k("```json\n" + JSON.stringify(claude, null, 2) + "\n```");
  assert.deepEqual(r.servers.map((s) => [s.name, s.transport]), [["files", "stdio"], ["web", "sse"]]);
  assert.equal(r.servers[0].command, 'npx -y @scope/server-files "/My Files"');
  assert.deepEqual(splitCommand(r.servers[0].command), ["npx", "-y", "@scope/server-files", "/My Files"]);
  assert.equal(r.servers[0].env, '{"KEY":"v"}');
  assert.equal(r.servers[1].headers, '{"Authorization":"Bearer t"}');
  assert.equal(server('{"servers":{"a":{"command":"uvx","args":["mcp-server-git"]}}}').name, "a"); // VS Code
  assert.equal(server('{"mcp":{"b":{"type":"local","command":["npx","-y","b"],"environment":{"X":"1"}}}}').env, '{"X":"1"}'); // OpenCode
  assert.equal(server('"github": {"command":"docker","args":["run","-i","gh"]},').name, "github"); // out of the middle of a file
  assert.equal(server('{"command":"npx","args":["-y","@modelcontextprotocol/server-filesystem","."]}').name, "Filesystem");
  assert.equal(k('{"mcpServers":{"a":{"command":"npx"').kind, "unknown");
});

test("commands, with their variables and claude mcp add", () => {
  const s = server("$ API_KEY=abc npx -y @acme/notes-mcp@latest --root '/a b'");
  assert.deepEqual([s.name, s.transport, s.env, s.command], ["Notes", "stdio", '{"API_KEY":"abc"}', 'npx -y @acme/notes-mcp@latest --root "/a b"']);
  const a = server('claude mcp add --transport http linear https://mcp.linear.app/mcp --header "Authorization: Bearer t"');
  assert.deepEqual([a.name, a.url, a.headers], ["linear", "https://mcp.linear.app/mcp", '{"Authorization":"Bearer t"}']);
  const b = server("claude mcp add notes -e KEY=v -- npx -y notes-mcp");
  assert.deepEqual([b.name, b.command, b.env], ["notes", "npx -y notes-mcp", '{"KEY":"v"}']);
  // A pasted command is only ever a draft: nothing here marks it approved.
  assert.deepEqual(Object.keys(s).sort(), ["command", "env", "headers", "name", "transport", "url"]);
});

test("links", () => {
  assert.equal(server("https://mcp.linear.app/sse").name, "Linear");
  assert.deepEqual(k("http://localhost:11434"), { kind: "modelUrl", url: "http://localhost:11434/v1", apiKey: "" });
  assert.deepEqual(k("localhost:1234"), { kind: "modelUrl", url: "http://localhost:1234/v1", apiKey: "" });
  assert.equal(k("https://host.example/v1/chat/completions").url, "https://host.example/v1");
  assert.equal(k("https://openrouter.ai/keys").service, "openrouter");
  assert.equal(k("https://searx.example.org/").kind, "search");
  assert.equal(k("https://example.com/thing").kind, "url");
  // A look-alike host is not the service.
  assert.equal(k("https://api.openai.com.evil.example/v1").kind, "modelUrl");
  assert.equal(k("https://notopenai.com/").kind, "url");
});

test("other files people are given", () => {
  assert.equal(k('{"installed":{"client_id":"1.apps.googleusercontent.com","client_secret":"s"}}').kind, "google");
  assert.equal(k('{"entries":[{"id":"a","name":"A","transport":"sse","url":"https://a.dev/mcp"}]}').kind, "catalog");
  assert.equal(k(""), null);
  assert.equal(k("hello there").kind, "unknown");
});

test("a failure reads as words and a fix, never a code", () => {
  for (const raw of ["provider error: models endpoint 401 Unauthorized: {\"error\":1}", "MCP server returned HTTP 403 Forbidden", "http error: error sending request for url (http://127.0.0.1:1/v1/models)",
    "failed to start `npx`: No such file or directory (os error 2)", "models endpoint 404 Not Found: x", "IMAP: a1 NO [AUTHENTICATIONFAILED] Invalid credentials", "SearXNG: HTTP 403: add json to search.formats in the server's settings.yml", "???"]) {
    const p = problemOf(raw);
    assert.ok(p.text && p.fix, raw);
    assert.doesNotMatch(p.text + p.fix, /\b\d{3}\b|os error|[{}]/, raw);
  }
  assert.match(problemOf("failed to start `npx`: No such file or directory (os error 2)").fix, /Node\.js/);
  assert.match(problemOf("IMAP: a1 NO [AUTHENTICATIONFAILED] Invalid credentials").fix, /app password/);
  assert.equal(problemOf("models endpoint 401 Unauthorized: x", true).text, "It wants a key");
  assert.equal(problemOf("models endpoint 401 Unauthorized: x").text, "It didn't accept the key");
  assert.equal(problemOf("connection refused", true).text, problemOf("connection refused").text);
});

test("something that did answer is never called silence", () => {
  const url = "http error: error sending request for url (http://127.0.0.1:22/v1/models): ";
  for (const raw of [
    "127.0.0.1 didn't answer: a web page came back instead. On a hotel, train or café network, open a browser.",
    url + "invalid HTTP version parsed",
    url + "connection closed before message completed",
  ]) assert.match(problemOf(raw).text, /^Something /, raw);
  assert.equal(problemOf("http error: couldn't connect to http://127.0.0.1:9/v1/models: Connection refused (os error 61)").text, "Nothing answered at that address");
});

test("localhost and 127.0.0.1 are one place", () => {
  assert.ok(samePlace("http://localhost:11434/v1/", "http://127.0.0.1:11434/v1"));
  assert.ok(!samePlace("http://localhost:11434/v1", "http://localhost:1234/v1"));
});

test("a failed tool points at Connections only when the connection is why", () => {
  const id = "0123abcd-1111-2222-3333-444455556666";
  const at = (state, pending = false) => [{ id, name: "Notes", state, pending }];
  const google = { error: "Google isn't connected. The user can connect it in Settings → Connections." };
  assert.deepEqual(missingConnection("gmail_search", google, []), { text: "Gmail isn't connected.", button: "Connect", target: "google" });
  assert.equal(missingConnection("gmail_search", { error: "No message has that id." }, []), null);
  assert.equal(missingConnection("read", google, []), null, "another tool quoting it is not a Gmail failure");
  assert.equal(missingConnection("mcp__0123abcd__add", { error: "boom" }, at("error")).target, `server:${id}`);
  assert.equal(missingConnection("mcp__0123abcd__add", { error: "boom" }, at("disconnected", true)).button, "Review");
  assert.equal(missingConnection("mcp__0123abcd__add", { error: "no such note" }, at("connected")), null);
  assert.equal(missingConnection("mcp__0123abcd__add", { ok: true }, at("error")), null);
  assert.equal(missingConnection("smart_search", { error: "x", for_the_user: "adding a SearXNG address" }, []).target, "search");
  assert.equal(missingConnection("smart_search", { results: [], for_the_user: "adding a SearXNG address" }, []).target, "search");
  assert.equal(missingConnection("smart_search", { results: [{ url: "https://en.wikipedia.org/wiki/X" }], web_search: "unavailable", for_the_user: "adding a SearXNG address" }, []), null);
  // One answer can search in several runs with words between them: what one of them found counts for all.
  assert.ok(searchFound("smart_search", { results: [{}] }) && !searchFound("smart_search", { results: [] }) && !searchFound("smart_search", null) && !searchFound("smart_fetch", { results: [{}] }));
  assert.match(readFileSync(new URL("../src/components/Message/Message.tsx", import.meta.url), "utf8"), /<ActivityRail[^/]*turn=\{turn\}/);
});

test("giving a server's tools to a zone adds and takes only those", () => {
  const ids = ["mcp__0123abcd__a", "mcp__0123abcd__b"];
  const on = withTools('["read","mcp__0123abcd__a"]', ids, true);
  assert.equal(on, '["read","mcp__0123abcd__a","mcp__0123abcd__b"]');
  assert.equal(toolsOn(on, ids), "all");
  assert.equal(toolsOn('["mcp__0123abcd__a"]', ids), "some");
  const zones = [{ toolsEnabled: on }, { toolsEnabled: '["mcp__ffffffff__a","plan"]' }, { toolsEnabled: "" }];
  assert.deepEqual(zonesWith(zones, "0123abcd-1111-2222-3333-444455556666"), [zones[0]]);
  assert.equal(withTools(on, ids, false), '["read"]');
  assert.equal(withTools("not json", ids, false), "[]");
  assert.ok(ids[0].startsWith(serverPrefix("0123abcd-1111-2222-3333-444455556666")));
});

test("an address typed without http:// gets the right one", () => {
  for (const [typed, full] of [
    ["localhost:11434/v1", "http://localhost:11434/v1"], ["192.168.1.3/v1", "http://192.168.1.3/v1"], ["my-pc:8000", "http://my-pc:8000"], [" [::1]:1234 ", "http://[::1]:1234"],
    ["api.example.com/v1", "https://api.example.com/v1"], ["api.example.com:8443/v1", "https://api.example.com:8443/v1"], ["nas.local:11434", "http://nas.local:11434"], ["http://127.0.0.1:8809", "http://127.0.0.1:8809"], ["cli://claude", "cli://claude"], ["", ""],
  ]) assert.equal(withScheme(typed), full);
});

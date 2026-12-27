// The rule that turns a command call into an HTTP request.
//
// This is the part of the remote transport most likely to be subtly wrong, and
// the part where being wrong is quietest: a path parameter filled from the
// wrong argument produces a valid-looking URL for the wrong chat. So it is pure
// functions in `src/lib/remote/mapping.ts`, imported here directly (node strips
// the types), and checked two ways — the rule against hand-written cases, and
// the rule against *every* route in the generated map.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  buildRequest,
  changesList,
  BODY_IS_ARGUMENT,
  errorMessage,
  fillPath,
  leftoverArgs,
  normalizeBaseUrl,
  olderVersion,
  parsePairingLink,
  isBrowserRemote,
  isLocalTab,
  browserDeviceName,
  singularId,
  unwrapValue,
} from "../src/lib/remote/mapping.ts";
import { ROUTE_MAP, GUI_ONLY } from "../src/lib/remote/routeMap.generated.ts";

const BASE = "http://192.168.1.5:8765";

/** What the transport does before calling `buildRequest`: look the command up. */
function request(command, args) {
  const binding = ROUTE_MAP[command];
  assert.ok(binding, `${command} is not in the route map`);
  return buildRequest(binding, command, args, BASE);
}

// ─── The naming rule ─────────────────────────────────────────────────────────

test("a named parameter is filled from the argument of the same name", () => {
  const { path, rest } = fillPath("/api/chats/:id/tags/:tagId", {
    chatId: "c1",
    tagId: "t1",
    enabled: true,
  });
  assert.equal(path, "/api/chats/c1/tags/t1");
  assert.deepEqual(rest, { enabled: true });
});

// The ambiguity worth having a rule for: the app calls the same value `id` in
// one command and `chatId` in the next, and both must reach `/api/chats/:id`.
test(":id accepts either `id` or the collection's singular", () => {
  assert.equal(fillPath("/api/chats/:id/zone", { id: "c1" }).path, "/api/chats/c1/zone");
  assert.equal(fillPath("/api/chats/:id/zone", { chatId: "c1" }).path, "/api/chats/c1/zone");
  assert.equal(fillPath("/api/plans/:id/approve", { planId: "p1" }).path, "/api/plans/p1/approve");
});

test("singularisation handles the shapes the API actually uses", () => {
  assert.equal(singularId("chats"), "chatId");
  assert.equal(singularId("memories"), "memoryId");
  assert.equal(singularId("staged-edits"), "stagedEditId");
  assert.equal(singularId("mcp"), "mcpId");
});

// The failure that must be loud: a request to a literal `/api/chats/:id/zone`
// would 404 in a way that reads like the desktop being broken.
test("a missing path argument throws instead of sending `:id` as a value", () => {
  assert.throws(
    () => fillPath("/api/chats/:id/zone", { zoneId: "z1" }, "set_chat_zone"),
    /set_chat_zone needs chatId or id/,
  );
});

test("path values are encoded, so an id with a slash cannot forge a path", () => {
  const { path } = fillPath("/api/chats/:id", { id: "a/../b" });
  assert.equal(path, "/api/chats/a%2F..%2Fb");
});

// ─── Method decides where the leftovers go ───────────────────────────────────

test("a GET puts what is left in the query string", () => {
  const req = request("list_session_events", { chatId: "c1", limit: 30 });
  assert.equal(req.method, "GET");
  assert.equal(req.url, `${BASE}/api/chats/c1/events?limit=30`);
  assert.equal(req.body, undefined);
});

test("a null argument is left out rather than sent as the string 'null'", () => {
  const req = request("list_session_events", { chatId: "c1", limit: null });
  assert.equal(req.url, `${BASE}/api/chats/c1/events`);
  assert.equal(request("list_session_events", { chatId: "c1", limit: null, kind: "cancelled" }).url, `${BASE}/api/chats/c1/events?kind=cancelled`);
});

test("a POST puts what is left in the body", () => {
  const req = request("set_chat_zone", { id: "c1", zoneId: "z1" });
  assert.equal(req.method, "POST");
  assert.equal(req.url, `${BASE}/api/chats/c1/zone`);
  assert.deepEqual(JSON.parse(req.body), { zoneId: "z1" });
});

// The upserts take their struct as the body, not `{ zone: {...} }` (0.21).
test("a command whose argument is the body sends the object itself", () => {
  const req = buildRequest({ method: "POST", path: "/api/providers" }, "upsert_provider", { provider: { name: "A", baseUrl: "http://x" } }, "http://h:8765");
  assert.deepEqual(JSON.parse(req.body), { name: "A", baseUrl: "http://x" });
});

// …and only those: render reads `values` by name, so a rule about one
// object-valued argument sent it an unnamed map and every blank came out empty.
test("any other one-object body keeps its name", () => {
  const req = buildRequest({ method: "POST", path: "/api/runs/:id/render" }, "render_saved_run", { id: "r1", values: { version: "2.1" } }, "http://h:8765");
  assert.deepEqual(JSON.parse(req.body), { values: { version: "2.1" } });
  const set = buildRequest({ method: "PUT", path: "/api/settings/:key" }, "set_setting", { key: "k", value: { a: 1 } }, "http://h:8765");
  assert.deepEqual(JSON.parse(set.body), { value: { a: 1 } });
});

test("each body-is-argument command is called with exactly that one argument, besides its path's", () => {
  const src = readFileSync(new URL("../src/lib/tauri.ts", import.meta.url), "utf8");
  for (const [command, arg] of Object.entries(BODY_IS_ARGUMENT)) {
    const m = src.match(new RegExp(`"${command}",\\s*\\{([^}]*)\\}`));
    assert.ok(m, `${command} is called from tauri.ts`);
    const inPath = (a) => ROUTE_MAP[command].path.split("/").includes(`:${a}`);
    assert.deepEqual(m[1].split(",").map((s) => s.trim()).filter((a) => a && !inPath(a)), [arg], command);
  }
});

test("a settings patch sends only the fields, at the row's path", () => {
  const req = request("patch_setting", { key: "app_settings", patch: { autoTitle: false } });
  assert.equal(req.method, "PATCH");
  assert.equal(req.url, `${BASE}/api/settings/app_settings`);
  assert.deepEqual(JSON.parse(req.body), { autoTitle: false });
});

// Some DELETE handlers read a query flag and some read a JSON body. Sending
// both is what lets this file not know which.
test("a DELETE sends its leftovers as both query and body", () => {
  const req = request("delete_project", { id: "p1", deleteChats: true });
  assert.equal(req.method, "DELETE");
  assert.equal(req.url, `${BASE}/api/projects/p1?deleteChats=true`);
  assert.deepEqual(JSON.parse(req.body), { deleteChats: true });
});

test("a DELETE's password goes in the body only, never the URL", () => {
  const req = request("delete_chat", { id: "c1", password: "hunter2" });
  assert.equal(req.url, `${BASE}/api/chats/c1`);
  assert.deepEqual(JSON.parse(req.body), { password: "hunter2" });
});

// ─── The two exceptions ──────────────────────────────────────────────────────

test("search renames its argument to the query parameter the route reads", () => {
  const req = request("search_messages", { query: "hello world" });
  assert.equal(req.url, `${BASE}/api/search?q=hello+world`);
});

test("forget adds the flag that distinguishes it from revoke on a shared route", () => {
  const revoke = request("revoke_paired_device", { id: "d1" });
  const forget = request("forget_paired_device", { id: "d1" });
  assert.equal(revoke.url, `${BASE}/api/devices/d1`);
  assert.equal(forget.url, `${BASE}/api/devices/d1?forget=true`);
  assert.notEqual(revoke.url, forget.url, "the weaker action must not stand in for the stronger");
});

test("a command the app calls but the map does not know is caught here", () => {
  assert.equal(ROUTE_MAP["not_a_command"], undefined);
});

// ─── The rule against the whole map ──────────────────────────────────────────

/**
 * The argument names each command is actually called with, read out of
 * `src/lib/tauri.ts`.
 *
 * Reading the real call sites rather than a list written for this test is the
 * whole point: it is the app's own bindings that have to survive the rule, and
 * a hand-written list would be a third copy of the API's shape.
 */
function callSiteArguments() {
  const source = readFileSync("src/lib/tauri.ts", "utf8");
  const calls = new Map();
  // `invoke<T>("command", { a, b: x, c })` — the object literal, one level deep.
  const pattern = /invoke<[^>]*>\(\s*"([a-z_0-9]+)"\s*(?:,\s*\{([^{}]*)\})?\s*\)/g;
  for (const [, command, argsSrc = ""] of source.matchAll(pattern)) {
    // Split on commas and take the key half of each entry, rather than one
    // regex over the whole literal: `{ chatId, tagId }` and
    // `{ chatId, force: force ?? false }` are both ordinary here, and a single
    // pattern that handles both tends to quietly match only the first key —
    // which makes this sweep pass by finding nothing.
    const keys = argsSrc
      .split(",")
      .map((entry) => entry.split(":")[0].trim())
      .filter((key) => /^[A-Za-z_$][\w$]*$/.test(key));
    calls.set(command, keys);
  }
  return calls;
}

test("the call sites are found, so the sweep below is not vacuous", () => {
  const calls = callSiteArguments();
  assert.ok(calls.size > 100, `only ${calls.size} invoke call sites parsed`);
  assert.deepEqual(calls.get("set_chat_zone"), ["id", "zoneId"]);
});

/**
 * The sweep this file exists for.
 *
 * Every command the app calls, run through the same rule the transport uses. A
 * command whose arguments cannot fill its route's parameters is one that works
 * on the desktop and throws on a phone — and would otherwise be found by
 * somebody tapping the wrong screen a release later.
 */
test("every command the app calls can build its own route", () => {
  const calls = callSiteArguments();
  const broken = [];

  for (const [command, keys] of calls) {
    if (GUI_ONLY[command]) continue;
    const binding = ROUTE_MAP[command];
    if (!binding) {
      broken.push(`${command}: called by the app, but neither routed nor GUI-only`);
      continue;
    }
    // Stand-in values: the rule only looks at which names are present.
    const args = Object.fromEntries(keys.map((k) => [k, "x"]));
    try {
      const { rest } = fillPath(binding.path, args, command);
      leftoverArgs(command, rest);
    } catch (e) {
      broken.push(`${command}: ${e.message}`);
    }
  }

  assert.deepEqual(broken, [], `commands that cannot be called remotely:\n${broken.join("\n")}`);
});

// ─── Addresses and links ─────────────────────────────────────────────────────

test("an address is accepted in the forms a person types it", () => {
  assert.equal(normalizeBaseUrl("192.168.1.5"), "http://192.168.1.5:8765");
  assert.equal(normalizeBaseUrl("192.168.1.5:9000"), "http://192.168.1.5:9000");
  assert.equal(normalizeBaseUrl(" http://192.168.1.5:8765/ "), "http://192.168.1.5:8765");
  assert.throws(() => normalizeBaseUrl("   "), /address/);
  // A typed port 80 is meant, also when the kept address is read again; it became 8765.
  for (const typed of ["http://mz.lan:80", "mz.lan:80/", normalizeBaseUrl("mz.lan:80")]) assert.equal(normalizeBaseUrl(typed), "http://mz.lan:80");
  assert.equal(normalizeBaseUrl("[fe80::80]"), "http://[fe80::80]:8765");
  // The web app over Tailscale HTTPS: 443, not the API's port.
  assert.equal(normalizeBaseUrl("https://mac.tail1.ts.net"), "https://mac.tail1.ts.net");
  assert.equal(normalizeBaseUrl("https://mac.tail1.ts.net/"), "https://mac.tail1.ts.net");
});

test("a pairing link carries the desktop and the code", () => {
  assert.deepEqual(parsePairingLink("multizone://pair?host=192.168.1.5&port=8765&code=042317"), {
    baseUrl: "http://192.168.1.5:8765",
    code: "042317",
  });
});

// A QR scanner points at whatever is in front of it. Anything that is not one
// of our links has to come back null rather than half-parsed into an address
// the phone then tries to pair with.
// A link with only an address is the armed case: the desktop is waiting and no
// code exists yet, so scanning it still saves typing the IP.
test("a link with no code carries the address alone", () => {
  assert.deepEqual(parsePairingLink("multizone://pair?host=192.168.1.5&port=8765"), {
    baseUrl: "http://192.168.1.5:8765",
    code: null,
  });
});

// A QR scanner points at whatever is in front of it. Anything that is not one
// of our links has to come back null rather than half-parsed into an address
// the phone then tries to pair with.
test("anything that is not a pairing link is refused", () => {
  assert.equal(parsePairingLink("https://example.com/?code=1"), null);
  assert.equal(parsePairingLink("multizone://pair?code=042317"), null, "no host");
  assert.equal(parsePairingLink("not a url"), null);
});

test("an error reads the way a Tauri command's would", () => {
  assert.equal(errorMessage({ error: "no chat abc" }, 404), "no chat abc");
  assert.match(errorMessage(undefined, 401), /no longer paired/);
  for (const [error, status] of [["no such route", 404], ["method not allowed", 405]])
    assert.match(errorMessage({ error }, status), /needs a newer MultiZone/, "a computer on an older version");
  assert.equal(errorMessage(undefined, 500), "Your computer answered 500.");
  assert.equal(errorMessage("<html><h1>502 Bad Gateway</h1></html>", 502), "Your computer answered 502.");
});

// ─── unwrapValue ─────────────────────────────────────────────────────────────
//
// The bug this exists to prevent, stated as tests. `GET /api/settings/:key`
// answers `{"key":"app_settings","value":"{…}"}` where the command returns the
// string; until 0.17.5 the transport passed the envelope through, `JSON.parse`
// threw on it, and the store silently fell back to defaults — and then wrote
// those defaults over the desktop's real settings.

test("an annotated route hands back the value, not the envelope", () => {
  const binding = { method: "GET", path: "/api/settings/:key", unwrap: "value" };
  assert.equal(unwrapValue(binding, { key: "theme", value: '{"mode":"dark"}' }), '{"mode":"dark"}');
});

test("an unset setting unwraps to null rather than to the envelope", () => {
  // `{"value": null}` is a real answer — the row does not exist — and has to be
  // distinguishable from "this route does not wrap anything".
  const binding = { method: "GET", path: "/api/settings/:key", unwrap: "value" };
  assert.equal(unwrapValue(binding, { key: "theme", value: null }), null);
});

test("a route with no annotation is passed through untouched", () => {
  const body = { id: "c1", title: "hello" };
  assert.equal(unwrapValue({ method: "GET", path: "/api/chats/:id" }, body), body);
});

test("an answer that is not an object survives an annotation", () => {
  // Defensive: a route that changes shape should not turn its answer into
  // `undefined` on the way through.
  const binding = { method: "POST", path: "/api/mirror", unwrap: "mirrored" };
  assert.equal(unwrapValue(binding, 7), 7);
  assert.equal(unwrapValue(binding, null), null);
  assert.deepEqual(unwrapValue(binding, { other: 1 }), { other: 1 });
});

test("a plain browser on the network address is a browser remote, and nothing else is", () => {
  const page = { tauri: false, local: false, dev: false, protocol: "http:", port: "8765" };
  assert.equal(isBrowserRemote(page), true);
  assert.equal(isBrowserRemote({ ...page, port: "" }), true, "port 80");
  assert.equal(isBrowserRemote({ ...page, tauri: true }), false, "the app window or the phone shell");
  assert.equal(isBrowserRemote({ ...page, local: true }), false, "the desktop's own signed-in tab");
  assert.equal(isBrowserRemote({ ...page, port: "8766" }), false, "the loopback listener");
  assert.equal(isBrowserRemote({ ...page, dev: true }), false, "a Vite dev server");
  assert.equal(isBrowserRemote({ ...page, protocol: "file:" }), false);
});

test("a browser names itself by browser and address", () => {
  const chrome = "Mozilla/5.0 (Macintosh) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
  assert.equal(browserDeviceName(chrome, "192.168.1.20"), "Chrome on 192.168.1.20");
  assert.equal(browserDeviceName(chrome), "Chrome");
  assert.equal(browserDeviceName(chrome + " Edg/130.0"), "Edge");
  assert.equal(browserDeviceName("Mozilla/5.0 (Macintosh) Gecko/20100101 Firefox/131.0"), "Firefox");
  assert.equal(browserDeviceName("Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15"), "Safari");
  assert.equal(browserDeviceName("curl/8", null), "Browser");
  const iphone = (own) => `Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) ${own} Mobile/15E148 Safari/604.1`;
  assert.deepEqual(["CriOS/130.0", "FxiOS/131.0", "EdgiOS/130.0", "Version/18.0"].map((o) => browserDeviceName(iphone(o))), ["Chrome", "Firefox", "Edge", "Safari"]);
  assert.equal(browserDeviceName(chrome + " EdgA/130.0"), "Edge");
});

test("a change made in the computer's own window is told to phones and other windows, a look is not (T271)", () => {
  for (const c of ["upsert_zone", "delete_zone", "upsert_project", "upsert_tag", "upsert_skill", "set_skill_enabled", "upsert_provider", "upsert_mcp_server", "delete_mcp_server"])
    assert.ok(changesList(ROUTE_MAP[c]), c);
  for (const c of ["list_zones", "list_projects", "list_mcp_servers", "send_message", "no_such_command"]) assert.equal(changesList(ROUTE_MAP[c]), null, c);
});

test("so is a change to one chat, by its own address: its name, project, tags, zone, limits, and an answer edited (T381)", () => {
  const at = (c, args) => changesList(ROUTE_MAP[c], args)?.path;
  assert.equal(at("rename_chat", { id: "c1", title: "New" }), "/api/chats/c1/title");
  assert.equal(at("update_message", { chatId: "c1", messageId: "m1", text: "x" }), "/api/chats/c1/messages/m1");
  for (const c of ["set_chat_project", "add_chat_tag", "set_chat_tag_context", "set_chat_zone", "set_chat_models", "add_perspective_zone", "set_chat_spend_limit", "set_chat_plan_mode", "delete_messages_from", "rewind_forward"])
    assert.ok(at(c, { chatId: "c1", tagId: "t", messageId: "m" })?.startsWith("/api/chats/c1/"), c);
  assert.ok(changesList(ROUTE_MAP.upsert_saved_run));
  for (const c of ["write_terminal", "browser_input", "cancel_stream", "respond_tool_approval", "unlock_chat"]) assert.equal(changesList(ROUTE_MAP[c], { chatId: "c1" }), null, c);
});

test("a computer older than a feature is told apart, so the page does not offer what it would ignore", () => {
  for (const v of ["0.23.13", "0.23.9", "0.9.99"]) assert.equal(olderVersion(v, "0.23.14"), true, v);
  for (const v of ["0.23.14", "0.23.100", "0.24.0", "1.0.0", "", undefined]) assert.equal(olderVersion(v, "0.23.14"), false, String(v));
});

test("this computer's tab is still one after a restart and F5, and no other page becomes one", () => {
  const tab = { tauri: false, link: false, stored: false, was: true, host: "127.0.0.1" };
  assert.equal(isLocalTab(tab), true);
  assert.equal(isLocalTab({ ...tab, host: "localhost" }), true);
  assert.equal(isLocalTab({ ...tab, host: "192.168.1.20" }), false, "a phone pairs");
  assert.equal(isLocalTab({ ...tab, host: "desk.tail1234.ts.net" }), false);
  assert.equal(isLocalTab({ ...tab, was: false }), false, "never signed in here");
  assert.equal(isLocalTab({ ...tab, tauri: true }), false);
});

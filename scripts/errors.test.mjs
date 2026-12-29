// The error reader in `src/lib/errors.ts`.
//
// What it must never do is show a user "io error: … (os error 2)" or a provider's
// JSON as the headline, and what it must never do the other way is swallow a
// message the backend already wrote in plain English. Both directions are here.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { failedAnswer, friendlyError, lastRunProblem, midLine, rawError, errorText, plainError, replyWords } from "../src/lib/errors.ts";

const headline = (e) => friendlyError(e).headline;

test("backend AppError strings get a plain headline, raw kept", () => {
  const raw = "io error: The system cannot find the file specified. (os error 2)";
  const f = friendlyError(raw);
  assert.equal(f.headline, "The file or folder couldn't be found");
  assert.equal(f.raw, raw);
  assert.equal(headline("io error: Access is denied. (os error 5)"), "Windows denied access");
  assert.doesNotMatch(headline("io error: Permission denied (os error 13)"), /Windows|went wrong/); // a phone or a Mac
  assert.equal(headline("invalid input: folder does not exist: /private/tmp/claude-502/a"), "The file or folder couldn't be found"); // not a server's 502
  assert.equal(headline("io error: The process cannot access the file because it is being used by another process. (os error 32)"), "The file is open in another program");
  assert.equal(
    headline("database error: error returned from database: (code: 2067) UNIQUE constraint failed: providers.name"),
    "Something with that name already exists",
  );
  assert.equal(headline("not found: chat 3f2a9c1e-0000-4000-8000-000000000000"), "That chat no longer exists");
  assert.equal(headline("json error: expected value at line 1 column 1"), "That data couldn't be read");
});

test("provider errors", () => {
  assert.equal(headline('provider error: 401 {"error":{"code":"invalid_api_key"}}'), "The provider rejected your API key");
  assert.equal(headline("provider error: 429 Too Many Requests"), "Rate limited or out of quota");
  assert.equal(friendlyError("http error: error sending request for url (http://localhost:11434/v1/models)").action, "retry");
  assert.equal(headline("provider error: 503 overloaded"), "The server had an error");
});

test("plain messages pass through, minus the category prefix", () => {
  assert.equal(
    headline("invalid input: no speech provider configured — pick one in Settings → Speech"),
    "No speech provider configured — pick one in Settings → Speech",
  );
  assert.equal(headline(new Error("a catalog URL must start with https://")), "A catalog URL must start with https://");
});

test("jargon falls back, and the fallback is the caller's to choose", () => {
  assert.equal(headline("MCP child has no stdout"), "Something went wrong");
  const f = friendlyError('provider error: {"weird":"shape"}', { headline: "The response failed", hint: "x", action: "retry" });
  assert.equal(f.headline, "The response failed");
  assert.equal(f.action, "retry");
});

test("rawError reads every shape a catch sees", () => {
  assert.equal(rawError("plain"), "plain");
  assert.equal(rawError(new Error("boom")), "boom");
  assert.equal(rawError("Error: boom"), "boom");
  assert.equal(rawError({ message: "obj" }), "obj");
  assert.equal(rawError(undefined), "undefined");
  assert.equal(errorText("io error: Access is denied. (os error 5)").startsWith("Windows denied access. "), true);
});

test("plainError keeps a web page's 404 as said, not a missing model", () => {
  const e = "invalid input: couldn't fetch http://x.example/gone: HTTP 404 — page not found.";
  assert.equal(plainError(e), "Couldn't fetch http://x.example/gone: HTTP 404 — page not found.");
  assert.equal(plainError(new Error("invalid input: Added, but not indexed: a.pdf: too large")), "Added, but not indexed: a.pdf: too large.");
});

test("a status code reads as the provider's only when the provider said it", () => {
  assert.equal(headline("provider error: chat/completions 404: model gpt-9 does not exist"), "That model isn't available on this provider");
  assert.equal(headline("provider error: audio/transcriptions 401: unauthorized"), "The provider rejected your API key");
  assert.equal(headline("MCP HTTP 401: bad key — the server's token may have expired"), "MCP HTTP 401: bad key — the server's token may have expired");
  assert.equal(errorText("invalid input: couldn't fetch http://x.example/gone: HTTP 404 — page not found."), "Couldn't fetch http://x.example/gone: HTTP 404 — page not found.");
  assert.equal(headline('{"error":{"code":"invalid_api_key"}}'), "The provider rejected your API key", "a provider's own code still counts");
  const many = "invalid input: Added, but not indexed: " + Array.from({ length: 5 }, (_, i) => `book${i}.pdf: too much text to index (3.1 MB of text; the limit is 2 MB)`).join("; ");
  assert.equal(errorText(many), "Something went wrong. " + friendlyError(many).hint, "errorText gives up on a long list…");
  assert.ok(plainError(many).startsWith("Added, but not indexed: book0.pdf"), "…which plainError keeps");
});

test("a full disk is said plainly, not in the database's words", () => {
  const e = "error returned from database: (code: 13) database or disk is full";
  assert.equal(plainError(e), "The disk is full. Free up some space.");
  assert.equal(plainError(new TypeError("Failed to fetch")), "Can't reach your computer.", "a board that couldn't be saved said \"Failed to fetch\"");
  assert.equal(headline(e), "The disk is full");
});

test("the guests' limit card offers only what can work", () => {
  const limit = "This shared chat has reached today's limit of $1.00 for all its guests together, so the agent can't answer you until tomorrow. You can still read along, and the host can raise the limit.";
  const fallback = { headline: "The response failed", hint: "", action: "retry" };
  const card = (message, lane, shared) => failedAnswer(message, fallback, lane, shared);
  assert.equal(card(limit, undefined, true).action, "retry");
  assert.match(card(limit, undefined, undefined).hint, /go on from here/, "not known yet reads as shared");
  assert.match(card(limit, "z1", true).hint, /Retry to go on from here/);
  for (const lane of [undefined, "z1"]) {
    assert.equal(card(limit, lane, false).action, "retry", "sharing stopped");
    assert.match(card(limit, lane, false).hint, /Sharing has stopped.*still answers the guest, with only the tools guests get/);
  }
  for (const shared of [true, false]) assert.equal(card(limit, "z1~z2.c", shared).action, null, "it belongs to the answer that asked");
  assert.doesNotMatch(card(limit, "z1~z2.c", false).hint, /Raise/);
  assert.equal(card("{oops}", undefined, false).action, "retry", "any other failure is as it was");
});

test("a schedule stopped at a spending limit is not said to have failed", () => {
  const why = 'Paused: reached the daily spending limit of $1.00 of "Night check", which it counts towards.';
  assert.equal(lastRunProblem(why), why);
  assert.match(lastRunProblem("boom"), /^failed: /);
  assert.equal(lastRunProblem("Failed: the model gave no answer in 5 minutes"), "failed: the model gave no answer in 5 minutes");
});

test("a refused clipboard is not a folder, and a name keeps its capital after a colon", () => {
  assert.equal(headline("Failed to execute 'writeText' on 'Clipboard': Write permission denied."), "The clipboard is blocked here");
  assert.equal(headline("Write permission denied."), "The clipboard is blocked here");
  assert.equal(midLine(headline("io error: Permission denied (os error 13)")), "MultiZone isn't allowed to use that place");
  assert.equal(midLine("The disk is full"), "the disk is full");
  assert.equal(midLine("HTTP 401: invalid api key"), "HTTP 401: invalid api key");
});

test("a request too large says what to do, whatever else the provider calls it", () => {
  for (const raw of ["provider error: chat/completions 413 Payload Too Large: {}", 'provider error: messages 413 : {"type":"request_too_large"}',
    'provider error: chat/completions 413 Payload Too Large: {"error":{"message":"Request too large on tokens per minute","code":"rate_limit_exceeded"}}'])
    assert.match(errorText(raw), /too large\. Shorten your message, remove a file or picture, or start a new chat/);
});

test("a one-line place words a provider's reply and leaves the app's own words alone", () => {
  assert.equal(replyWords('step 2: provider error: chat/completions 400 Bad Request: {"error":{"message":"bad tool"}}'), "The provider said “bad tool”");
  assert.equal(replyWords("provider error: chat/completions 401 Unauthorized: {}"), "The provider rejected your API key");
  assert.equal(replyWords("Skipped: the folder [in] was not there"), "Skipped: the folder [in] was not there");
  assert.equal(replyWords("invalid input: unlock the chat first"), "Unlock the chat first.");
});

test("your own server with too little room says how much, and names its setting, not \"start a new chat\" (T464)", () => {
  const f = friendlyError("provider error: qwen3-8b.gguf has room for 2048 tokens and this needs about 8300. Start llama.cpp with a larger --ctx-size, shorten the message, or give the zone fewer tools.");
  assert.equal(f.headline, "qwen3-8b.gguf has room for 2048 tokens and this needs about 8300");
  assert.equal(f.hint, "Start llama.cpp with a larger --ctx-size, shorten the message, or give the zone fewer tools.");
  // Its own words, when how much room it has isn't known.
  assert.equal(friendlyError('provider error: 400: {"error":{"code":400,"message":"request (9000 tokens) exceeds the available context size (8192 tokens), try increasing it"}}').headline, "The conversation is too long for this model");
});

test("a server that never finishes loading its model says so, and what to look at (T467)", () => {
  const rust = readFileSync(new URL("../src-tauri/src/llm/client.rs", import.meta.url), "utf8");
  const said = /const STILL_LOADING: &str = "([^"]+)"/.exec(rust)[1];
  const f = friendlyError(`provider error: ${said}`);
  assert.equal(`${f.headline}. ${f.hint}`, said);
  assert.equal(f.action, "retry");
});

test("a web page from a server of one's own speaks of no hotel", () => {
  const said = (whom) => errorText(`${whom} didn't answer: a web page came back instead. On a hotel, train or café network, open a browser and sign in to it first.`);
  for (const local of ["http://localhost:1234/v1", "http://100.101.2.3:8000/v1/chat/completions", "http://box.lan/v1", "127.0.0.1", "mini.tail1234.ts.net"]) assert.doesNotMatch(said(local), /hotel/, local);
  for (const far of ["https://api.example.com/v1", "mcp.example.com", "Google", "The download"]) assert.match(said(far), /hotel/, far);
});

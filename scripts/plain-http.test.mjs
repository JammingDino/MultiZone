import test from "node:test";
import assert from "node:assert/strict";
import { noPage, uuid } from "../src/lib/plainHttp.ts";

test("ids made without the browser's own maker are valid and differ", () => {
  const all = Array.from({ length: 2000 }, uuid);
  for (const id of all) assert.match(id, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.equal(new Set(all).size, all.length);
});

test("a network's sign-in page is no answer, said with 200 or 511; a gateway's error page is its own", () => {
  const page = (status) => new Response("<h1>Sign in</h1>", { status, headers: { "Content-Type": "text/html" } });
  for (const status of [200, 511]) assert.throws(() => noPage(page(status)), /Failed to fetch/, `${status}`);
  for (const status of [404, 502, 503]) assert.equal(noPage(page(status)).status, status);
});

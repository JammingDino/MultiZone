// A large dropped text file is referenced by its path, not inlined (0.19.3 backlog).
import test from "node:test";
import assert from "node:assert/strict";
import { INLINE_LIMIT_BYTES, placeLarge, referenceable, referenceNote } from "../src/lib/largeDrop.ts";

const big = (name) => ({ name, size: INLINE_LIMIT_BYTES + 1 });

test("a large file with a known path is referenced by it", () => {
  const f = big("app.log");
  assert.deepEqual(referenceable([f], [{ path: "/var/log/app.log", isDir: false }]), [{ file: f, path: "/var/log/app.log" }]);
  assert.deepEqual(referenceable([f], [{ path: "C:\\logs\\app.log", isDir: false }]).map((r) => r.path), ["C:\\logs\\app.log"]);
});

test("no path, a folder of the same name, or two candidates: inlined as before", () => {
  const f = big("app.log");
  assert.deepEqual(referenceable([f], []), []);
  assert.deepEqual(referenceable([f], [{ path: "/x/app.log", isDir: true }]), []);
  assert.deepEqual(referenceable([f], [{ path: "/a/app.log", isDir: false }, { path: "/b/app.log", isDir: false }]), []);
});

test("the note names the path and the size, and points at the read tool", () => {
  const n = referenceNote("/var/log/app.log", 40 * 1024 * 1024);
  assert.match(n, /\/var\/log\/app\.log/);
  assert.match(n, /40\.0 MB/);
  assert.match(n, /read tool/);
  assert.match(referenceNote("/a", 300 * 1024), /300 KB/);
});

test("a large file whose grant fails is inlined, not lost", async () => {
  const [a, b] = [big("a.log"), big("b.log")];
  const paths = [{ path: "/x/a.log", isDir: false }, { path: "/x/b.log", isDir: false }];
  const out = await placeLarge([a, b], paths, async (p) => p === "/x/a.log");
  assert.deepEqual(out.referenced, [{ file: a, path: "/x/a.log" }]);
  assert.deepEqual(out.inline, [b]);
});

// What src/boot.ts asks for before the app is there: each answer is handed over once, and it asks exactly as lib/tauri.ts does.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;

test("an early read answers the first call and no later one, failures included", async (ctx) => {
  ctx.mock.timers.enable({ apis: ["setTimeout"] }); // or the run waits five seconds for each
  const { outputFiles } = await build({ entryPoints: [root + "src/lib/remote/transport.ts"], bundle: true, write: false, format: "esm", define: { "import.meta.env.DEV": "false" } });
  let n = 0;
  const listen = () => {};
  globalThis.localStorage = { getItem: () => null };
  globalThis.location = { hash: "", search: "", protocol: "tauri:", port: "", origin: "tauri://localhost" };
  globalThis.document = { addEventListener: listen, visibilityState: "visible" };
  globalThis.window = { addEventListener: listen, __TAURI_INTERNALS__: { invoke: async (c, a) => { n++; if (c === "bad") throw new Error("no"); return `${c} ${a.key ?? ""} ${n}`; } } };
  const t = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].contents).toString("base64"));
  t.readAhead("get_setting", { key: "ui" });
  assert.equal(await t.invoke("get_setting", { key: "theme" }), "get_setting theme 2"); // another question is its own call
  assert.equal(await t.invoke("get_setting", { key: "ui" }), "get_setting ui 1");
  assert.equal(await t.invoke("get_setting", { key: "ui" }), "get_setting ui 3");
  t.readAhead("bad");
  await assert.rejects(t.invoke("bad"), /no/);
  t.invoke("bad").catch(() => {});
  assert.equal(n, 5);
  t.readAhead("bad");
  await new Promise((r) => setImmediate(r));
  t.invoke("bad").catch(() => {});
  assert.equal(n, 7); // it had failed before anyone asked: asked afresh, not handed the old failure
});

test("boot.ts asks as lib/tauri.ts does, or the app would ask twice", () => {
  const boot = readFileSync(root + "src/boot.ts", "utf8"), api = readFileSync(root + "src/lib/tauri.ts", "utf8");
  const lists = [...boot.matchAll(/of \[([^\]]+)\]/g)].map((m) => [...m[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]));
  assert.equal(lists.length, 3);
  for (const c of lists[0]) assert.match(api, new RegExp(`"${c}"\\)`), c);
  for (const c of lists[2]) assert.match(api, new RegExp(`"${c}", \\{ chatId \\}\\)`), c);
  assert.match(api, /"get_setting", \{ key \}\)/);
  // The store asks for every zone, those of one chat too.
  assert.match(boot, /readAhead\("list_zones", \{ all: true \}\)/);
  assert.match(api, /"list_zones", \{ all \}\)/);
  assert.match(readFileSync(root + "src/store/app.ts", "utf8"), /every = await api\.listZones\(true\)/);
});

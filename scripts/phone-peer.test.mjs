// The computer the phone syncs with (src/lib/remote/phone.ts): the backend hears at once when it is saved or forgotten.
import test, { after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "vite";

const kept = new Map(), saved = [], heard = { addEventListener() {} };
const localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k) };
const invoke = async (cmd, { key, value } = {}) => { if (cmd === "set_setting" && key === "sync_peer") saved.push(value && JSON.parse(value).token); return cmd === "get_setting" ? "standalone" : null; };
Object.assign(globalThis, { window: { __TAURI_INTERNALS__: { invoke }, ...heard }, document: heard, localStorage, location: { search: "" } });
Object.defineProperty(globalThis, "navigator", { value: { userAgent: "Android" }, configurable: true });
const vite = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", logLevel: "error", optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const list = await vite.ssrLoadModule("/src/lib/remote/connections.ts"), phone = await vite.ssrLoadModule("/src/lib/remote/phone.ts");
const told = async (f) => { saved.length = 0; f(); await new Promise((ok) => setTimeout(ok, 20)); return [...saved]; };
const computer = (n) => ({ id: "id" + n, baseUrl: `http://192.168.1.${n}:1`, token: "made-up-" + n, deviceName: "phone", label: "computer " + n });

test("a computer that is saved, changed for another or forgotten is so for the phone's sync at once", async () => {
  await phone.syncPhoneMode();
  assert.deepEqual(saved, [""], "none at the start");
  assert.deepEqual(await told(() => list.saveConnection(computer(1))), ["made-up-1"]);
  assert.deepEqual(await told(() => list.saveConnection(computer(2))), ["made-up-2"]);
  assert.deepEqual(await told(() => list.setConnectionName("id2", "my phone")), [], "a new name is nothing to the sync");
  assert.deepEqual(await told(() => { list.forgetConnection("id1"); list.forgetConnection("id2"); }), [""], "all forgotten");
});

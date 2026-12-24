import test from "node:test";
import assert from "node:assert/strict";
import { apiApplier } from "../src/lib/applyApi.ts";

const setup = (refuse) => {
  const h = { set: { apiEnabled: true, apiPort: 8765, apiToken: "t", apiLan: false, apiBindAddress: "", apiDiscovery: true, other: 1 }, running: null };
  h.apply = apiApplier({
    now: () => h.set, save: async (s) => { h.set = { ...h.set, ...s }; }, token: async () => "new",
    run: async (s) => { h.running = null; if (refuse(s)) throw new Error("address in use"); await null; if (s.apiEnabled) h.running = s; },
  });
  return h;
};

test("a refused network address leaves the API on, as it was", async () => {
  const h = setup((s) => s.apiLan);
  await assert.rejects(h.apply({ apiLan: true, apiEnabled: true }), /in use/);
  assert.deepEqual([h.set.apiEnabled, h.set.apiLan, h.running?.apiPort, h.running?.apiLan], [true, false, 8765, false]);
});

test("one that was off stays off when it can't start", async () => {
  const h = setup(() => true);
  h.set.apiEnabled = false;
  await assert.rejects(h.apply({ apiEnabled: true }));
  assert.deepEqual([h.set.apiEnabled, h.running], [false, null]);
});

test("a new token is made when asked for, and two quick changes are both kept", async () => {
  const h = setup(() => false);
  await Promise.all([h.apply({ apiToken: "" }), h.apply({ apiLan: true }), h.apply({ apiDiscovery: false })]);
  assert.deepEqual([h.set.apiToken, h.set.apiLan, h.set.apiDiscovery, h.running.apiLan, h.set.other], ["new", true, false, true, 1]);
});

// A form left open never writes old values over a newer change, nor drops what was typed (T164).
import test from "node:test";
import assert from "node:assert/strict";
import { keepInStep, meetStored, rebase, toSave } from "../src/lib/rebase.ts";

const was = { id: "a", name: "Scans", prompt: "File it", enabled: true, config: { path: "/in", globs: ["*.pdf"] }, steps: [] };

test("fields not touched in the form take what is stored now", () => {
  const now = { ...was, enabled: false, prompt: "File it by year" };
  assert.deepEqual(rebase(was, { ...was }, now), now);
  assert.deepEqual(rebase(was, { ...was, name: "My scans" }, now), { ...now, name: "My scans" });
});

test("what was typed stays, inside the config too, and where both changed the same field", () => {
  const mine = { ...was, config: { ...was.config, path: "/typed" }, password: "typed" };
  const now = { ...was, config: { globs: ["*.pdf", "*.png"], path: "/theirs", recursive: true } };
  assert.deepEqual(rebase(was, mine, now), { ...was, password: "typed", config: { path: "/typed", globs: ["*.pdf", "*.png"], recursive: true } });
});

test("a zone's tool settings, an object kept as text, are told apart by field too (T271)", () => {
  const text = (o, n) => JSON.stringify(o, null, n);
  const old = { toolConfig: text({ a: 1, list: ["x", "y"] }) };
  const now = { toolConfig: text({ a: 1, list: ["x"] }) };
  assert.equal(rebase(old, { toolConfig: text({ list: ["x", "y"], a: 1 }, 2) }, now).toolConfig, now.toolConfig, "only written out otherwise: nothing of the form's");
  assert.deepEqual(JSON.parse(rebase(old, { toolConfig: text({ a: 2, list: ["x", "y"] }, 2) }, now).toolConfig), { a: 2, list: ["x"] });
  assert.equal(rebase(old, { toolConfig: "{ half" }, now).toolConfig, "{ half", "being typed: left alone");
});

test("a field emptied in the form stays empty", () => {
  assert.equal(rebase({ zoneId: "z", n: 1 }, { zoneId: null, n: 1 }, { zoneId: "z", n: 2 }).zoneId, null);
});

test("an editor that saves itself takes in a change made elsewhere, and keeps what is typed", async () => {
  const s = keepInStep(), db = { id: "z", name: "Coder", prompt: "Old", updatedAt: 1 };
  let form = { name: "Coder", prompt: "Old" };
  const write = async (p) => { Object.assign(db, p, { updatedAt: db.updatedAt + 1 }); return { ...db }; };
  const read = () => { const f = s.arrived({ ...db }, () => form); if (f) form = { name: f.name, prompt: f.prompt }; return !!f; };
  assert.equal(read(), true, "opened");
  assert.equal(await s.save("z", form, () => assert.fail("nothing to save")), false, "an editor only opened writes nothing, and says so");
  form = { ...form, name: "Coder 2" };
  assert.equal(await s.save("z", form, write), true);
  assert.equal(read(), false, "its own save is not news");
  Object.assign(db, { prompt: "New", updatedAt: 9 }); // an agent
  form = { ...form, name: "Coder 3" }; // typed, not saved yet
  assert.equal(read(), true);
  assert.deepEqual(form, { name: "Coder 3", prompt: "New" });
  await s.save("z", form, write);
  assert.deepEqual([db.name, db.prompt], ["Coder 3", "New"]);
});

test("a save that failed is tried again, one under way does not hide going back, and another item's last edit goes", async () => {
  const s = keepInStep(), sent = [];
  s.arrived({ id: "a", updatedAt: 1, name: "A" }, () => ({ name: "A" }));
  await assert.rejects(s.save("a", { name: "B" }, async () => { throw new Error("offline"); }));
  const ok = async (p) => { sent.push(p.name); return { id: "a", updatedAt: 2 + sent.length }; };
  const first = s.save("a", { name: "B" }, ok), back = s.save("a", { name: "A" }, ok);
  await Promise.all([first, back]);
  s.arrived({ id: "b", updatedAt: 1, name: "Bee" }, () => ({ name: "A" }));
  await s.save("a", { name: "A!" }, ok);
  assert.deepEqual(sent, ["B", "A", "A!"]);
});

test("an item deleted elsewhere: the form keeps what was typed and holds the first Save back", () => {
  const form = { draft: { ...was, prompt: "Typed" }, was };
  const first = meetStored(form, undefined);
  assert.equal(first.news, true);
  assert.deepEqual(first.form, { ...form, gone: true });
  assert.equal(meetStored(first.form, undefined).news, false, "Save as new goes through");
  assert.deepEqual(toSave({ ...first.form, draft: { ...first.form.draft, updatedAt: 3 } }), { ...was, prompt: "Typed", id: undefined, updatedAt: undefined }, "a new one, which no version of the old one can refuse");
  const back = meetStored(first.form, was); // there again
  assert.deepEqual([back.news, back.form.gone, back.form.draft.prompt], [true, undefined, "Typed"]);
});

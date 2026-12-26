// A form left open never writes old values over a newer change, nor drops what was typed (T164).
import test from "node:test";
import assert from "node:assert/strict";
import { keepInStep, keepKeys, landed, meetStored, openEdit, rebase, toSave, setupWrite, maker, madeAfterAll } from "../src/lib/rebase.ts";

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
  const makes = first.form.makes;
  assert.deepEqual(first.form, { ...form, gone: true, makes });
  assert.equal(meetStored(first.form, undefined).news, false, "Save as new goes through");
  assert.deepEqual(toSave({ ...first.form, draft: { ...first.form.draft, updatedAt: 3 } }), { ...was, prompt: "Typed", id: makes, updatedAt: undefined }, "a new one, which no version of the old one can refuse");
  const back = meetStored(first.form, was); // there again
  assert.deepEqual([back.news, back.form.gone, back.form.draft.prompt], [true, undefined, "Typed"]);
});

/** A zone as the app keeps it: a save that names an older version than what is stored is refused. */
function server(first) {
  const db = { now: { ...first, updatedAt: 1 }, saves: 0 };
  const change = (p) => { db.now = { ...db.now, ...p, updatedAt: db.now.updatedAt + 1 }; return { ...db.now }; };
  const write = async (p, readAt) => {
    if (readAt !== undefined && readAt !== db.now?.updatedAt) throw new Error("stale: this zone was changed meanwhile");
    db.saves++;
    return change(p);
  };
  return { db, change, write, read: async () => db.now && { ...db.now } };
}

test("an editor back from no connection saves on top of what was changed meanwhile, not over it (T274)", async () => {
  const s = keepInStep(), { db, change, write, read } = server({ id: "z", name: "Coder", prompt: "Old", tools: '["a","b"]' });
  let form = { name: "Coder", prompt: "Old", tools: '["a","b"]' };
  const news = () => { const f = s.arrived({ ...db.now }, () => form); if (f) form = { name: f.name, prompt: f.prompt, tools: f.tools }; return !!f; };
  news();
  change({ prompt: "An agent's", tools: '[ "a" ]' }); // not heard of here
  form = { ...form, name: "Mine" };
  assert.equal(await s.save("z", form, write, read), true);
  assert.deepEqual([db.now.name, db.now.prompt, db.now.tools], ["Mine", "An agent's", '[ "a" ]']);
  form = { ...form, name: "Mine 2" }; // typed before the change got here: refused and put on top again
  await s.save("z", form, write, read);
  assert.deepEqual([db.now.name, db.now.prompt], ["Mine 2", "An agent's"]);
  assert.equal(news(), true, "and then the form takes the change in");
  assert.deepEqual(form, { name: "Mine 2", prompt: "An agent's", tools: '[ "a" ]' });
  form = { ...form, prompt: "Better" };
  await s.save("z", form, write, () => assert.fail("up to date: goes through the first time"));
  assert.equal(news(), false);
  form = { ...form, prompt: "Best" };
  await s.save("z", form, write, () => assert.fail("its own save is no change made elsewhere"));
  assert.equal(db.saves, 4);
});

test("the last edit of an item just left goes on top too, and one of a deleted item doesn't bring it back (T274)", async () => {
  const s = keepInStep(), { db, change, write, read } = server({ id: "z", name: "Coder", prompt: "Old" });
  const form = { name: "Mine", prompt: "Old" };
  s.arrived({ ...db.now }, () => form);
  change({ prompt: "An agent's" });
  s.arrived({ id: "other", name: "O", prompt: "", updatedAt: 7 }, () => form);
  await s.save("z", form, write, read);
  assert.deepEqual([db.now.name, db.now.prompt], ["Mine", "An agent's"]);
  s.arrived({ ...db.now }, () => form);
  db.now = undefined;
  await assert.rejects(s.save("z", { ...form, prompt: "More" }, write, read), /stale/);
  assert.equal(db.now, undefined);
});

test("a key typed in a provider's form is saved with the address it was typed for, and the form says so (T275)", async () => {
  let kept = 0;
  const s = keepInStep(keepKeys(["apiKey"], ["baseUrl"], () => kept++));
  const { db, change, write, read } = server({ id: "p", name: "Mine", baseUrl: "https://a", apiKey: "k1", defaultModel: "m1" });
  let form = { name: "Mine", baseUrl: "https://a", apiKey: "k1", defaultModel: "m1" };
  s.arrived({ ...db.now }, () => form);
  change({ defaultModel: "m2" }); // not heard of here
  form = { ...form, apiKey: "k2" };
  await s.save("p", form, write, read);
  assert.deepEqual([db.now.apiKey, db.now.defaultModel, kept], ["k2", "m2", 0], "both kept: nothing to say");
  form = { ...form, ...s.arrived({ ...db.now }, () => form) };
  change({ baseUrl: "https://b", name: "Theirs" });
  form = { ...form, apiKey: "k3" };
  await s.save("p", form, write, read);
  assert.deepEqual([db.now.apiKey, db.now.baseUrl, db.now.name, kept], ["k3", "https://a", "Theirs", 1]);
  form = { ...form, ...s.arrived({ ...db.now }, () => form) };
  const news = s.arrived(change({ baseUrl: "https://c", apiKey: "k4" }), () => form);
  assert.deepEqual([news.baseUrl, news.apiKey, kept], ["https://c", "k4", 1], "no key typed here: taken in");
});

test("first-run setup doesn't undo a provider changed elsewhere (T285)", async () => {
  const row = { id: "p", name: "Mine", baseUrl: "https://a", apiKey: "k1", defaultModel: null, updatedAt: 1 };
  let db = { ...row, apiKey: "k2", defaultModel: "m2", updatedAt: 2 }; // another window, since setup opened
  const api = { list: async () => [db], write: async (p, at) => { if (at !== undefined) assert.equal(at, db.updatedAt); return (db = { ...db, ...p, updatedAt: db.updatedAt + 1 }); } };
  const was = { name: row.name, baseUrl: row.baseUrl, apiKey: row.apiKey, defaultModel: null };
  await setupWrite(api, "p", was, { ...was });
  assert.deepEqual([db.apiKey, db.defaultModel], ["k2", "m2"]);
  await setupWrite(api, "p", db, { ...was, apiKey: "k3", defaultModel: "m2" });
  assert.deepEqual([db.apiKey, db.defaultModel], ["k3", "m2"]);
  await setupWrite(api, null, null, { ...was, name: "New" });
  assert.equal(db.name, "New");
});

test("a form left for another item comes back with its words, and with what was changed meanwhile", () => {
  const a = { id: "a", name: "A", prompt: "pa" }, b = { id: "b", name: "B", prompt: "pb" };
  const typed = { draft: { ...a, prompt: "typed" }, was: a };
  const onB = openEdit(typed, [], b, b);
  assert.deepEqual([onB.form.draft, onB.aside], [b, [typed]]);
  const back = openEdit(onB.form, onB.aside, { ...a, name: "A2" }, { ...a, name: "A2" });
  assert.deepEqual([back.form.draft, back.form.changed, back.aside], [{ ...a, name: "A2", prompt: "typed" }, true, []]);
  assert.equal(openEdit(typed, [], a, a), null);
});

test("a new one half typed is kept by how it was started", () => {
  const blank = { name: "", kind: "folder" }, mail = { name: "", kind: "mail" };
  const typed = { draft: { ...blank, name: "half" }, was: blank };
  const other = openEdit(typed, [], mail, mail);
  assert.deepEqual([other.form.draft, other.aside], [mail, [typed]]);
  assert.equal(openEdit(other.form, other.aside, { ...blank }, { ...blank }).form, typed);
});

test("words typed while a new item is being made go to it, and a second try does not make another", async () => {
  let form = { name: "A", note: "one" }, refuse = false;
  const sent = [], make = maker();
  const write = async (f, id) => { sent.push([id, f.note]); if (sent.length === 1) form = { ...form, note: "one two" }; if (refuse && sent.length > 1) throw new Error("no"); return { id: "x" }; };
  refuse = true;
  await assert.rejects(make(() => form, write));
  refuse = false;
  assert.deepEqual(await make(() => form, write), { id: "x" });
  const id = sent[0][0];
  assert.ok(id);
  assert.deepEqual(sent, [[id, "one"], [id, "one two"], [id, "one two"]]);
  await make(() => form, write);
  assert.notEqual(sent.at(-1)[0], id, "made: the next is another");
});

// The answer to a save was lost, not the save, and the form was typed in before it was read again (T333).
test("a save that landed unheard: what was put back since stays put back, and what others changed is taken in", async () => {
  for (const heard of ["by the list", "by the next save"]) {
    const s = keepInStep(), { db, change, write, read } = server({ id: "z", name: "Coder", prompt: "Old", tools: '{"a":1,"b":1}' });
    let form = { name: "Coder", prompt: "Old", tools: '{"a":1,"b":1}' };
    const news = () => { const f = s.arrived({ ...db.now }, () => form); if (f) form = { name: f.name, prompt: f.prompt, tools: f.tools }; };
    const unheard = async (p, at) => { await write({ ...p, prompt: p.prompt.trim() }, at); throw new TypeError("Failed to fetch"); };
    news();
    form = { ...form, prompt: "New ", tools: '{"a":2,"b":1}' };
    await assert.rejects(s.save("z", form, unheard, read));
    assert.equal(db.now.prompt, "New");
    change({ name: "Theirs", tools: '{"a":2,"b":5}' }); // an agent, after it
    form = { ...form, prompt: "Old", tools: '{"a":1,"b":1}' };
    if (heard === "by the list") news();
    assert.equal(await s.save("z", form, write, read), true, "there is something to save, though the form is as it was opened");
    assert.deepEqual([db.now.name, db.now.prompt, JSON.parse(db.now.tools)], ["Theirs", "Old", { a: 1, b: 5 }], heard);
    news();
    assert.equal(form.prompt, "Old");
    assert.equal(await s.save("z", form, () => assert.fail("nothing new")), false);
  }
});

test("a save that never arrived changes nothing: another's change is taken in as ever", async () => {
  const s = keepInStep(), { db, change, write, read } = server({ id: "z", name: "Coder", prompt: "Old" });
  s.arrived({ ...db.now }, () => assert.fail());
  await assert.rejects(s.save("z", { name: "Coder", prompt: "New" }, async () => { throw new TypeError("Failed to fetch"); }, read));
  change({ prompt: "An agent's" });
  await s.save("z", { name: "Mine", prompt: "Old" }, write, read);
  assert.deepEqual([db.now.name, db.now.prompt], ["Mine", "An agent's"]);
  assert.deepEqual(landed({ a: 1, b: 1 }, { a: 2, b: 2 }, { a: 1, b: 3 }), { a: 1, b: 1 });
});

test("a form with a Save button whose save landed unheard: put back stays, nobody else is blamed, and a new item is made once", () => {
  const sent = { ...was, prompt: "New", updatedAt: 1 }, opened = { ...was, updatedAt: 1 }, tried = [sent];
  const put = meetStored({ draft: opened, was: opened, tried }, { ...sent, updatedAt: 2 });
  assert.equal(put.news, false);
  assert.deepEqual(put.form.draft, { ...was, updatedAt: 2 }, "goes on top of its own save");
  const theirs = meetStored({ draft: opened, was: opened, tried }, { ...sent, name: "Theirs", updatedAt: 3 });
  assert.deepEqual([theirs.news, theirs.form.draft.prompt, theirs.form.draft.name], [true, was.prompt, "Theirs"]);

  const blank = { name: "" }, { form } = openEdit(null, [], blank, blank), id = toSave(form).id;
  assert.ok(id);
  assert.equal(toSave({ ...form, draft: { name: "typed on" } }).id, id);
  assert.notEqual(toSave(openEdit(null, [], blank, blank).form).id, id);
  // It is in the list after all, and opened from there: the form left aside never writes over it.
  const item = { id, name: "A" }, next = openEdit({ ...form, draft: { name: "A" } }, [], item, item);
  assert.notEqual(toSave(next.aside[0]).id, id);
});

test("a new item made though no answer came: nothing is left to create, or the form goes on as its own (T343)", async () => {
  const sent = { name: "A", note: "one" }, now = { id: "m", name: "A", note: "one", on: true };
  const form = { draft: sent, was: { name: "", note: "" }, makes: "m", tried: [sent] };
  assert.equal(madeAfterAll(form, now), null);
  const typedOn = madeAfterAll({ ...form, draft: { ...sent, note: "one two" } }, { ...now, name: "Renamed since" });
  assert.deepEqual(typedOn.draft, { id: "m", name: "Renamed since", note: "one two", on: true });
  assert.equal(toSave(typedOn).id, "m", "saved onto the one that was made");
  // The id of a try that failed before the form was closed.
  const ids = [];
  await maker("kept")(() => sent, async (_, id) => { ids.push(id); return { id }; });
  assert.deepEqual(ids, ["kept"]);
});

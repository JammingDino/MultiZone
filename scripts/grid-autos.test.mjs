// Automations on a board (The Grid, step 8): the nodes read left to right from the automation, the arrows are their order,
// a run colours them, and nothing of the automation goes out in a picture or the board's text. The server's half (guests,
// joined apps, agents) is in src-tauri's remote/share.rs and api/routes.rs tests.
import test from "node:test";
import assert from "node:assert/strict";
import { autoAnchor, followNode, autoLayout, autoLines, autoNodes, autoSize, autoStates, pictureItems } from "../src/lib/gridCards.ts";
import { cleanItems, eraseAt, itemsText } from "../src/lib/board.ts";

const t = { kind: "folder", config: { path: "/scans", globs: ["*.pdf"] }, prompt: "Summarise {{name}}", zoneId: "z1",
  steps: [{ type: "approval", message: "Send it?" }, { type: "run", zoneId: "z2", prompt: "Tweet it", if: { type: "contains", text: "news" } }] };

test("an automation's nodes read left to right: what sets it off, the run, the tick, the check, the step", () => {
  const n = autoNodes(t);
  assert.deepEqual(n.map((x) => x.key), ["on", "s1", "s2", "if3", "s3"]);
  assert.deepEqual(n.map((x) => x.kind), ["on", "run", "ok", "if", "run"]);
  assert.equal(n[0].body, "/scans · *.pdf");
  assert.equal(n[4].zoneId, "z2");
  assert.match(n[3].body, /contains "news"/);
  const f = { x: 100, y: 50, w: autoSize(n.length)[0], h: 440 }, b = autoLayout(f, n);
  for (let i = 1; i < b.length; i++) assert.ok(b[i].x > b[i - 1].x + b[i - 1].w, "each to the right of the one before");
  assert.ok(b.at(-1).x + b.at(-1).w < f.x + f.w - 100, "inside the frame, with room for + Step");
  const moved = autoLayout({ ...f, np: { s2: [10, 20] } }, n);
  assert.deepEqual([moved[2].x, moved[2].y], [110, 70], "a node moved by hand stays where it was put");
  assert.deepEqual(autoLines(b).map((l) => l.into), ["s1", "s2", "if3", "s3"], "an arrow into each node after the first");
});

test("a run colours the nodes: working, done, failed, waiting for a tick, a check that skipped its step", () => {
  const n = autoNodes(t);
  assert.equal(autoStates(n, null).s1.state, "idle");
  const run = (steps) => ({ id: "r", source: "a new file", status: "running", steps });
  let s = autoStates(n, run([{ type: "run", status: "done", chatId: "c1" }, { type: "approval", status: "waiting", message: "Send it?" }]));
  assert.deepEqual([s.on.state, s.s1.state, s.s1.chat, s.s2.state, s.s3.state], ["done", "done", "c1", "waiting", "idle"]);
  s = autoStates(n, run([{ type: "run", status: "done" }, { type: "approval", status: "approved" }, { type: "run", status: "skipped", condition: { type: "contains", result: false } }]));
  assert.deepEqual([s.if3.state, s.s3.state], ["skipped", "skipped"]);
  s = autoStates(n, run([{ type: "run", status: "running", chatId: "c2" }]));
  assert.equal(s.s1.state, "working");
  s = autoStates(n, run([{ type: "run", status: "done" }, { type: "approval", status: "approved" }, { type: "run", status: "failed", error: "boom", condition: { result: true } }]));
  assert.deepEqual([s.if3.state, s.s3.state, s.s3.word], ["done", "failed", "Failed: boom"]);
});

test("an automation frame is kept, isn't rubbed out, and never goes out in a picture or the board's text", () => {
  const it = { t: "auto", trigger: "secret-trigger", x: 0, y: 0, w: 900, h: 440, np: { s1: [1, 2] } };
  assert.equal(cleanItems([it]).length, 1);
  assert.equal(cleanItems([{ ...it, np: [1] }]).length, 0, "np is an object of places");
  assert.equal(eraseAt([it], 450, 220, 50).length, 1);
  const pic = JSON.stringify(pictureItems([it])), text = itemsText([it]);
  assert.ok(!pic.includes("secret") && !pic.includes("auto"), pic);
  assert.ok(text.includes("automation frame") && !text.includes("secret"), text);
});

test("an arrow that starts from a node follows it when the node is dragged", () => {
  const f = { x: 100, y: 50, w: 1000, h: 440 };
  assert.deepEqual(autoAnchor(f, { x: 600, y: 170, w: 200, h: 100 }), [0.6, 0.5], "the middle of the lower edge, as fractions of the frame");
  const items = [{ t: "shape", a: "F", ap: "s1", af: [0, 0] }, { t: "shape", a: "F", ap: "s2", af: [0, 0] }, { t: "shape", a: "G", ap: "s1", af: [0, 0] }, { t: "text" }];
  const out = followNode(items, "F", "s1", [0.5, 0.5]);
  assert.deepEqual(out.map((x) => x.af), [[0.5, 0.5], [0, 0], [0, 0], undefined], "only the arrows from that node of that frame");
});

import { withNodeText } from "../src/lib/gridCards.ts";
test("editing a step on a phone changes only that step: step 1 is the prompt and zone, a tick its message, a run its prompt and zone", () => {
  const n = autoNodes(t);
  const first = withNodeText(t, n.find((x) => x.key === "s1"), "New", "z9");
  assert.deepEqual([first.prompt, first.zoneId, first.steps], ["New", "z9", t.steps]);
  const tick = withNodeText(t, n.find((x) => x.kind === "ok"), "Sure?", "");
  assert.equal(tick.steps[0].message, "Sure?"); assert.equal(tick.prompt, t.prompt); assert.equal(tick.steps[1], t.steps[1]);
  const last = withNodeText(t, n.find((x) => x.key === "s3"), "Post", "");
  assert.deepEqual([last.steps[1].prompt, last.steps[1].zoneId, last.steps[1].if], ["Post", null, t.steps[1].if]);
});

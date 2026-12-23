import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { patchTrellis, TRELLIS } from "./trellis-patch.ts";

const read = (p) => readFileSync(new URL(`../node_modules/@danfessler/trellis/${p}`, import.meta.url), "utf8");

// A failure here means Trellis was updated: check it still hides tabs and reveals the picked one the way trellis-patch.ts says.
test("the installed Trellis is the one the app's changes were written for", () => {
  assert.equal(JSON.parse(read("package.json")).version, TRELLIS);
  const out = patchTrellis(read("dist/index.js"));
  // Nothing else may hide a surface in the way every element inside inherits.
  assert.deepEqual(out.match(/set(Style|Attr)\([\w.]*shell, "(visibility|inert)"/g), ['setStyle(shell, "visibility"', 'setAttr(shell, "inert"']);
  assert.throws(() => patchTrellis(out), /is not the/);
});

test("the build puts the changes in, and the stylesheet skips what they mark", () => {
  const at = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8");
  assert.match(at("vite.config.ts"), /patchTrellis\(/);
  assert.match(at("src/styles.css"), /\[data-behind\] > \[data-trellis-part="content"\][^{]*\{\s*content-visibility: hidden/);
});

// The two lines of maths Maximize runs on, taken out of the changed Trellis as the app gets it.
const zoom = (() => {
  const out = patchTrellis(read("dist/index.js"));
  const from = out.indexOf("var mzHeld"), to = out.indexOf("var RectSpring");
  return new Function(`${out.slice(from, to)}; return { mzSpring, mzHeld, mzOnce };`)();
})();

test("maximizing moves the same at any screen rate, never overshoots, and turns round without a jump", () => {
  const run = (hz, ms, from = [0, 0], target = 1) => {
    let [s, v] = from, top = 0;
    for (let i = 0; i < Math.round((hz * ms) / 1000); i++) { [s, v] = zoom.mzSpring(s, v, target, 1 / hz); top = Math.max(top, s); }
    return { s, v, top };
  };
  for (const ms of [50, 100, 200]) assert.ok(Math.abs(run(60, ms).s - run(240, ms).s) < 1e-9, `${ms} ms`);
  assert.ok(run(240, 150).s > 0.9, "nearly there in 150 ms");
  assert.ok(run(240, 400).s > 0.999 && run(240, 1000).top <= 1);
  const half = run(240, 60), back = zoom.mzSpring(half.s, half.v, 0, 1 / 240);
  assert.ok(back[0] > half.s && back[0] - half.s < 0.05, "it carries on a hair, then turns");
  assert.ok(run(240, 600, [half.s, half.v], 0).s < 1e-3);
});

test("what is laid out once, held at its larger size, or laid out as it goes while a pane is maximized", () => {
  const how = (tab) => (zoom.mzHeld.test(tab) ? "held" : zoom.mzOnce.test(tab) ? "once" : "live");
  for (const [tab, want] of [["chat:1", "once"], ["@home", "once"], ["/a/b.md", "once"], ["C:\\a\\b.md", "once"], ["board:1", "held"], ["@ws:terminals", "held"], ["@ws:browser", "held"],
    ["@ws:files", "live"], ["@sidebar", "live"], ["@settings", "live"], ["goal:1", "live"], ["plan:1", "live"], ["study:x", "live"]]) assert.equal(how(tab), want, tab);
});

test("a chat and the start page take the caret in their message box when they open, not in the first button", () => {
  const out = patchTrellis(read("dist/index.js"));
  const from = out.indexOf("  function moveFocusInto(viewId"), body = out.slice(from, out.indexOf("  function selectAndFocus", from));
  // `off`: the first control is hidden, so it doesn't take the focus.
  const opened = (id, has, { touch = false, inside = false, off = false } = {}) => {
    const document = { activeElement: "it" }, el = (name, takes = true) => ({ name, focus() { if (takes) document.activeElement = this; } });
    const content = { isConnected: true, contains: (e) => inside && e === "it", querySelectorAll: (q) => (q.startsWith("textarea[data-composer]") ? (has ? [el("message box")] : []) : off === "all" ? [el("first control", false)] : [el("first control", !off), el("second control")]) };
    const tabs = new Map([[id, { el: el("its tab") }]]);
    new Function("focusedView", "records", "panelDoms", "panelOfView", "doc", "matchMedia", "document", "lifetime", `${body}; moveFocusInto(focusedView);`)(id, new Map([[id, { content }]]), new Map([["p", { tabs }]]), () => ({ id: "p" }), {}, () => ({ matches: touch }), document, { frame: (f) => f() });
    return document.activeElement.name ?? null;
  };
  assert.equal(opened("@home", true), "message box");
  assert.equal(opened("chat:1", true), "message box");
  assert.equal(opened("chat:1", true, { touch: true }), "first control"); // by touch the keyboard stays down
  assert.equal(opened("chat:1", false), "first control");
  assert.equal(opened("board:1", true), "first control"); // a chat card's box doesn't take the board's keys
  assert.equal(opened("chat:1", true, { inside: true }), null); // the caret is in it already: it stays there
  assert.equal(opened("@ws:files", false, { off: true }), "second control");
  assert.equal(opened("@ws:plan", false, { off: "all" }), "its tab"); // nothing in it takes the focus: never the page itself
  assert.match(readFileSync(new URL("../src/components/Chat/HomeScreen.tsx", import.meta.url), "utf8"), /<textarea\s+ref=\{taRef\}\s+data-composer/);
});

// Ctrl+Shift+T (T349): a closed tab comes back where it was, several presses going further back.
import test from "node:test";
import assert from "node:assert/strict";
import { closedBy, pushClosed, reopenLast, reopened } from "../src/lib/closedTabs.ts";
import { allGroups, chatTab, closeTab, ensureHome, floatTab, focusGroup, initialLayout, moveTab, navigate, openTab } from "../src/lib/tabLayout.ts";

const [a, b, c, d] = ["a", "b", "c", "d"].map(chatTab);
const any = () => true;
const shape = (l) => JSON.stringify([l.root, l.floating ?? []], (k, v) => (k === "active" || k === "id" ? undefined : k === "sizes" ? v.map((x) => Math.round(x * 100)) : v));
/** A window that closes tabs as the store does. */
function win(l) {
  let closed = [];
  return {
    get l() { return l; }, set l(x) { l = x; }, get closed() { return closed; },
    close(tab) { const next = ensureHome(closeTab(l, tab)); closed = pushClosed(closed, { tabs: closedBy(l, next), was: l, after: next }); l = next; },
    back(may = any) { const r = reopenLast(closed, l, may); if (r) { l = r.layout; closed = r.rest; } return !!r; },
  };
}
const three = () => [a, b, c].reduce((l, t) => openTab(l, t), initialLayout());

test("a tab goes back between the ones it was between, and in front", () => {
  const w = win(three()), was = shape(w.l);
  w.close(b); w.back();
  assert.equal(shape(w.l), was);
  assert.equal(allGroups(w.l)[0].active, b);
  assert.equal(w.back(), false, "nothing left");
});

test("several presses go further back, through panes closed one after the other, to the very same layout", () => {
  let l = three();
  l = moveTab(l, b, allGroups(l)[0].id, "right");
  l = moveTab(l, c, allGroups(l)[1].id, "bottom");
  l = moveTab(l, d, allGroups(l)[0].id, "left");
  const w = win(l), was = shape(l);
  for (const t of [c, a, d, b]) w.close(t);
  assert.deepEqual(allGroups(w.l).map((g) => g.tabs), [["@home"]], "only the new-chat screen is left");
  for (let i = 0; i < 4; i++) assert.ok(w.back());
  assert.equal(shape(w.l), was);
});

test("a pane goes back beside its neighbour when other things moved since", () => {
  let l = three();
  l = moveTab(l, c, allGroups(l)[0].id, "right");
  const w = win(l);
  w.close(c);
  w.l = moveTab(w.l, d, allGroups(w.l)[0].id, "left");
  w.back();
  assert.deepEqual(allGroups(w.l).map((g) => g.tabs), [[d], [a, b], [c]]);
  // Its neighbour is gone too: a tab like any other.
  const v = win(l);
  v.close(c); v.l = openTab(initialLayout(), d); v.back();
  assert.deepEqual(allGroups(v.l).map((g) => g.tabs), [[d, c]]);
});

test("what was opened in the empty window stays when the closed pane comes back", () => {
  const w = win(openTab(initialLayout(), a));
  w.close(a);
  w.l = navigate(w.l, b, "tab");
  w.back();
  assert.deepEqual(allGroups(w.l).flatMap((g) => g.tabs).sort(), [a, b]);
});

test("a floating window comes back floating, where it was", () => {
  const rect = { x: 0.1, y: 0.2, w: 0.3, h: 0.4 };
  const w = win(floatTab(three(), b, rect));
  w.close(b); w.back();
  assert.deepEqual(w.l.floating.map((f) => [f.group.tabs, f.rect]), [[[b], rect]]);
});

test("a chat deleted or locked since is passed over for the one before it, and one already open is not opened twice", () => {
  const w = win(three());
  w.close(a); w.close(b);
  assert.ok(w.back((t) => t !== b));
  assert.deepEqual(allGroups(w.l)[0].tabs, [a, c]);
  const v = win(three());
  v.close(a); v.l = openTab(v.l, a);
  assert.equal(v.back(), false);
  assert.equal(reopened(v.l, { tabs: [b], was: v.l, after: v.l }, any), v.l);
});

test("the next chat in the same tab, a panel or the new-chat screen is no closed tab", () => {
  const l = three();
  assert.deepEqual(closedBy(l, navigate(l, d, "here")), []);
  const side = openTab(l, "@ws:files");
  assert.deepEqual(closedBy(side, closeTab(side, "@ws:files")), []);
  assert.deepEqual(closedBy(l, focusGroup(l, "x")), []);
});

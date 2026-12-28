/**
 * Small changes to Trellis (the tiles), made as the app is built: node_modules is never edited, so they survive `npm ci`.
 *
 * 1. A tab behind another. Trellis sets `visibility: hidden` and `inert` on it. Every element inside inherits both, so
 *    switching tabs restyled the whole of the chat being left and the whole of the one coming in. `data-behind` marks it
 *    instead and src/styles.css skips its contents (`content-visibility: hidden`): not drawn, not focusable, not found by
 *    find in page, not read out, not clickable. Web views without that (Safari before 18) keep Trellis's way.
 * 2. Scrolling the picked tab into view measured the strip in the middle of the switch, which made the page lay itself
 *    out an extra time. It now measures after the frame with the new tab is drawn.
 * 3. Panes feel (20 Dec):
 *    - Smallest pane: Trellis lets a pane shrink to 80 px wide and a tab bar plus 28 px tall, a sliver nothing fits in.
 *      `--mz-pane-min-w` / `--mz-pane-min-h` (set by Tiles from the interface size) replace both.
 *    - Drop zones: the line between two panes took a drop within 4 px of it. Now 8 (the window's edge stays 8).
 *    - Dead zone: a finger or a pen wobbles more than a mouse, so a press on a tab turns into a drag after 10 / 8 px
 *      instead of 6.
 *    - Reordering tabs measured the strip once, before the press picked the tab, and the picked tab is wider in a
 *      narrow pane (styles.css), so tabs overlapped and the drop could land back where it started. Measured each move,
 *      where layout has them (offsetLeft: the slide this sets is a transform, and may be mid-transition).
 *    - Escape while dragging a divider puts it back (a tab drag already had this).
 *    - A drop that opens a pane beside another says so ("Open beside"), as a drop into a tab bar says "Add as tab".
 * 4. Maximize (22 Dec). Trellis moves a camera over all the panes: the text in every one was scaled, so it changed size on
 *    the first frame, the neighbours swelled, and the last pixels took 0.7 s or more. Now the panes beside it stay where
 *    they are and fade, and only the chosen one grows from its own place and goes back to it. Its contents are never
 *    scaled and wrap once, at the width they will end up. A chat and the start page mark their column of text
 *    (`data-mz-column`): its left edge glides from where it was to where it will be, and the height follows the pane, so
 *    the composer stays at its foot. A file wraps once too, from its top left
 *    corner (`mzOnce`). A board, the terminals and the browser keep their larger size until they are back (`mzHeld`), so
 *    none is drawn small in a big pane or told a new size every frame. The other panels are light: laid out as they go.
 *    `mzZoom.s` is how far it is, 0 to 1, on a spring solved for
 *    the time passed (the same at 60 and 240 Hz), so a second press turns it round where it is.
 *    A floating window can be maximized the same way (`mzFull`); Trellis only did it for docked panes.
 * 5. The caret (23 Dec). Opening a tab focused the first control in it, which on the start page is a button above the
 *    message box: what you typed after New chat went nowhere until a space pressed that button. A chat and the start page
 *    now take the caret in their message box. Not by touch: the on-screen keyboard would come up with every chat you open.
 *    A chat waiting for an approval has no box: its card takes it. Ctrl+Tab goes into the tab it picks (T264).
 *    A review marks what hears its keys (`data-keys`): its first control is Stop, and Space there ended it.
 * 6. The side columns (T259). Trellis gives every pane a share of its row, so the sidebar shrank and grew with the window.
 *    `--mz-sides` (set by Tiles: the sidebar's width, the workspace's, both in rem, and the rem in px) makes every row
 *    with a side column in it go by `sideRow` in src/lib/sideWidths.ts, on every frame of a resize. While a divider
 *    moves the panes are shares again, from what is on screen; a side column that is not at that divider can't be pushed
 *    (`mzHold`). Let go, a side column that ended at another width keeps that one, and the document says so (`mzSides`).
 *    A double-click on a side column's divider gives its usual width. Without the token, all as Trellis has it.
 * 7. A pane's menu (T264): a letter jumps to an item, as in the app's own menus, a shortcut pressed in it does not act on the
 *    panes behind it, Left only leaves a submenu, and leaving one goes back to the row that opened it.
 * 8. The pane in front (T264). After Ctrl+W the next one closed another pane's tab: the focus was on a tab, and Trellis took
 *    the first pane, the sidebar, for the one in front. It follows the focus now, and a pane that closes hands over to a chat.
 * 9. Half (26 Dec). A tab dropped on a pane's edge, where the row went that way already, took an equal share of the whole
 *    row, so the pane it was dropped on kept more than the new one had (550 to 340 px). It takes half of that pane now
 *    (`mzHalf`), and the rest of the row stays as it is. On the line between two panes it still takes from all of them,
 *    and so does a section dropped beside a chat, or a chat beside a side column: those have widths of their own.
 * 10. Panes that glide (T395): a split, the sidebar put away, a pane closed. The text in the panes beside it was wrapped again at
 *    every width on the way, so lines hopped up and down for a third of a second. A chat, the start page and a file wrap once,
 *    at the width they will end up (`mzGlide`), with the column's left edge gliding, as in 4.
 *
 * Each `from` must be in Trellis exactly once, or the build and scripts/trellis-patch.test.mjs fail: when Trellis moves,
 * read what changed there before updating these.
 */
export const TRELLIS = "0.3.0";

const EDITS: [from: string, to: string][] = [
  [
    `      setStyle(record.shell, "visibility", "hidden");\n      setAttr(record.shell, "inert", "");`,
    `      mzBehind(record.shell, true);`,
  ],
  [`    setStyle(shell, "visibility", selected && !concealed ? "" : "hidden");\n`, ``],
  [`    setAttr(shell, "inert", selected && !concealed ? null : "");`, `    mzBehind(shell, !(selected && !concealed));`],
  [
    `  function revealTab(list, tab) {\n`,
    `  function mzBehind(shell, behind) {
    if (mzSkips ??= !!globalThis.CSS?.supports?.("content-visibility", "hidden")) {
      if (behind && !shell.hasAttribute("data-behind")) mzUnfocus(shell);
      setAttr(shell, "data-behind", behind ? "" : null);
      setAttr(shell, "aria-hidden", behind ? "true" : null);
    } else {
      setStyle(shell, "visibility", behind ? "hidden" : "");
      setAttr(shell, "inert", behind ? "" : null);
    }
  }
  let mzSkips;
  // After the frame: by then the tab coming in usually has the focus already. Otherwise typing must not go on in the one behind.
  function mzUnfocus(shell) {
    requestAnimationFrame(() => setTimeout(() => {
      if (shell.hasAttribute("data-behind") && shell.contains(document.activeElement)) document.activeElement.blur();
    }));
  }
  function revealTab(list, tab) {
    requestAnimationFrame(() => setTimeout(() => tab.isConnected && tab.hasAttribute("data-selected") && mzRevealTab(list, tab)));
  }
  function mzRevealTab(list, tab) {\n`,
  ],
  // 3. Panes feel.
  [`  let tabbarHeight = 34;\n`, `  let tabbarHeight = 34;\n  let mzMin = { w: PANEL_MIN.w, h: 28 };\n  let mzSides = null, mzRem = 16, mzHold = null, mzWas = null;\n`],
  [
    `    if (Number.isFinite(t)) tabbarHeight = t;\n`,
    `    if (Number.isFinite(t)) tabbarHeight = t;
    const mw = parseFloat(style.getPropertyValue("--mz-pane-min-w")), mh = parseFloat(style.getPropertyValue("--mz-pane-min-h"));
    mzMin = { w: Number.isFinite(mw) ? mw : PANEL_MIN.w, h: Number.isFinite(mh) ? mh : 28 };
    const [sidebar, workspace, rem] = style.getPropertyValue("--mz-sides").trim().split(" ").map(Number);
    mzSides = sidebar > 0 && workspace > 0 && rem > 0 ? { sidebar, workspace } : null;
    if (mzSides) mzRem = rem;\n`,
  ],
  [`axis === "x" ? PANEL_MIN.w : tabbarHeight + 28) + gap`, `axis === "x" ? mzHold?.get(node.id) ?? mzMin.w : tabbarHeight + mzMin.h) + gap,
      mzRule: mzSides && !mzHold ? sideRule(mzSides, mzRem, gap) : null`],
  [`var MIN_SEAM_HIT_WIDTH = 8;`, `var MIN_SEAM_HIT_WIDTH = 16;`],
  // The window's edge keeps Trellis's 8 px: more and it takes the top of every top tab bar, where a tab drop belongs.
  [`        Math.max(host.inset() * 2, MIN_SEAM_HIT_WIDTH)\n`, `        Math.max(host.inset() * 2, 8)\n`],
  [
    `      if (Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < THRESHOLD) return;`,
    `      if (Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < (e.pointerType === "touch" ? 10 : e.pointerType === "pen" ? 8 : THRESHOLD)) return;`,
  ],
  [
    `    const sort = d.tabSort;\n    sort.started = true;\n`,
    `    const sort = d.tabSort;
    for (const item of sort.items) {
      const op = item.el.offsetParent;
      item.x = (op ? op.getBoundingClientRect().left + op.clientLeft - op.scrollLeft : 0) + item.el.offsetLeft;
      item.width = item.el.offsetWidth;
    }
    const grabbed = sort.items.find((item) => item.id === d.pendingTab);
    if (grabbed && !sort.started) sort.grab = Math.max(0, Math.min(grabbed.width, d.start.x - grabbed.x));
    sort.started = true;\n`,
  ],
  [`      el.removeEventListener("pointermove", move);\n`, `      window.removeEventListener("keydown", esc, true);\n      el.removeEventListener("pointermove", move);\n`],
  [
    `    el.addEventListener("pointermove", move);\n    el.addEventListener("pointerup", up);\n`,
    `    const esc = (ev) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      mzHold = null;
      doc = origin;
      up();
      entries = layoutRects(doc.root, layoutMetrics());
      render();
    };
    window.addEventListener("keydown", esc, true);
    el.addEventListener("pointermove", move);\n    el.addEventListener("pointerup", up);\n`,
  ],
  [`    d.dropLabel = "";\n    const setSlotFrom`, `    d.dropLabel = next?.kind === "dock" ? "Open beside" : "";\n    const setSlotFrom`],
  // 6. The side columns.
  [`// src/model/tree.ts\n`, `import { SIDE_DEFAULT, sideKinds, sideRow, sideRule } from "@/lib/sideWidths";\nimport { typeahead } from "@/lib/keyboard";\n// src/model/tree.ts\n`],
  [
    `  const mins = node.children.map((c) => metrics.min(c, node.axis));\n`,
    `  const mins = node.children.map((c) => metrics.min(c, node.axis));
  const rule = node.axis === "x" && metrics.mzRule;
  if (rule) sideKinds(node.children).forEach((k, i) => { if (k === "sidebar") mins[i] = Math.max(mins[i], rule.least); });\n`,
  ],
  [
    `  const extents = distribute(natural[along], node.weights, mins);\n`,
    `  const extents = rule && sideRow(natural[along], node.weights, mins, node.children, rule, distribute) || distribute(natural[along], node.weights, mins);\n`,
  ],
  [
    `  function beginDivider(e, el) {\n`,
    `  /** The width in px of each kind of side column, row by row. */
  function mzWidths() {
    const out = new Map(), width = layoutMetrics().width;
    for (const { node } of entries.values()) if (node.kind === "split" && node.axis === "x") sideKinds(node.children).forEach((k, i) => {
      const e = entries.get(node.children[i].id), key = node.id + " " + k;
      if (k) out.set(key, { kind: k, w: (out.get(key)?.w ?? 0) + e.rect.w * width / e.scale });
    });
    return out;
  }
  const mzShown = (n) => n.kind === "split" ? { ...n, weights: entries.get(n.id)?.node.weights ?? n.weights, children: n.children.map(mzShown) } : n.kind === "stage" && n.child ? { ...n, child: mzShown(n.child) } : n;
  /** Panes are about to be resized by hand: shares again, of what is on screen. */
  function mzGrip(splitId, index) {
    if (!mzSides || !doc.root) return;
    const width = layoutMetrics().width, hold = new Map();
    for (const { node } of entries.values()) if (node.kind === "split" && node.axis === "x") sideKinds(node.children).forEach((k, i) => {
      const e = entries.get(node.children[i].id);
      if (k && splitId && !(node.id === splitId && (i === index || i === index + 1))) hold.set(node.children[i].id, e.rect.w * width / e.scale - gap - 1e-6);
    });
    mzWas = mzWidths();
    doc = { ...doc, root: mzShown(doc.root) };
    mzHold = hold;
  }
  /** Done: a side column that is another width now keeps it. True when what is on screen still has to settle. */
  function mzLetGo() {
    if (!mzHold) return false;
    entries = layoutRects(doc.root, layoutMetrics());
    for (const [key, { kind, w }] of mzWidths()) if (Math.abs(w - (mzWas.get(key)?.w ?? w)) > 0.5) mzSides = { ...mzSides, [kind]: Math.round((w - gap) / mzRem * 1e3) / 1e3 };
    mzHold = null;
    const width = layoutMetrics().width, next = layoutRects(doc.root, layoutMetrics());
    return [...next].some(([id, e]) => Math.abs(e.rect.x - entries.get(id).rect.x) * width > 1 || Math.abs(e.rect.w - entries.get(id).rect.w) * width > 1);
  }
  /** One step from the keyboard, the panes being gripped (\`mzGrip\`) and \`next\` what they become. */
  function mzResized(origin, next, animate) {
    if (next === doc.root) {
      mzHold = null;
      doc = origin;
      return;
    }
    doc = { ...doc, root: next };
    const settle = mzLetGo(), moved = doc;
    doc = origin;
    commit(moved, { animate: animate || settle });
  }
  function beginDivider(e, el) {\n`,
  ],
  [
    `    getDocument,\n    getLayoutRects`,
    `    getDocument,
    mzResize(change) {
      const origin = doc;
      mzGrip();
      mzResized(origin, change(doc.root), true);
    },\n    getLayoutRects`,
  ],
  [
    `    const push = doc.root && dragBoundary(doc.root, layoutMetrics(), splitId, index);
    if (!push) return;\n`,
    `    mzGrip(splitId, index);
    const grip = doc;
    const push = doc.root && dragBoundary(doc.root, layoutMetrics(), splitId, index);
    if (!push) {
      mzHold = null;
      doc = origin;
      return;
    }\n`,
  ],
  [
    `      setAttr(el, "data-active", null);
      gesture = false;
      const next = doc;
      doc = origin;
      commit(next, { animate: false });\n`,
    `      setAttr(el, "data-active", null);
      gesture = false;
      if (doc === grip) {
        doc = origin;
        mzHold = null;
      }
      const settle = mzLetGo();
      const next = doc;
      doc = origin;
      commit(next, { animate: settle });\n`,
  ],
  [
    `    const weights = [...split.weights];
    const pair = weights[index]`,
    `    const kinds = split.axis === "x" && mzSides ? sideKinds(split.children).slice(index, index + 2) : [];
    const kind = kinds[0] !== kinds[1] && (kinds.includes("sidebar") ? "sidebar" : "workspace");
    if (kind) {
      mzSides = { ...mzSides, [kind]: SIDE_DEFAULT[kind] };
      return commit({ ...doc });
    }
    const weights = [...split.weights];
    const pair = weights[index]`,
  ],
  [
    `    const push = dragBoundary(doc.root, layoutMetrics(), split.id, Number(el.dataset.index));
    if (!push) return;\n`,
    `    const origin = doc;
    mzGrip(split.id, Number(el.dataset.index));
    const push = dragBoundary(doc.root, layoutMetrics(), split.id, Number(el.dataset.index));
    if (!push) {
      mzHold = null;
      doc = origin;
      return;
    }\n`,
  ],
  [
    `    if (next !== doc.root) commit({ ...doc, root: next }, { animate: false });\n  }\n  function addResizeHandles`,
    `    mzResized(origin, next, false);\n  }\n  function addResizeHandles`,
  ],
  [`      ...doc,\n      navigation: nav.serialize()\n`, `      ...doc,\n      navigation: mzFloating(mzFull) ? { frame: [mzFull] } : nav.serialize(),\n      mzSides\n`],
  // 9. Half.
  [
    `function applyDockTarget(root, target, incoming, splitId) {
  if (!root) return incoming;\n`,
    `function mzHalved(target, id, edge, onto, incoming) {
  const side = (views) => views.every((v) => /^@(sidebar$|ws:)/.test(v));
  return target.seam && side(onto) === side(incoming) ? { ...target, mzHalf: { id, edge } } : target;
}
function applyDockTarget(root, target, incoming, splitId) {
  if (!root) return incoming;
  if (target.mzHalf && findNode(root, target.mzHalf.id)) return insertBeside(root, target.mzHalf.id, incoming, target.mzHalf.edge, splitId);\n`,
  ],
  [
    `spec: tileDropTarget(d.dropBase, hovered, edge) }`,
    `spec: mzHalved(tileDropTarget(d.dropBase, hovered, edge), hovered, edge, hoveredNode.views, d.lifted.views) }`,
  ],
  [`    return a.spec.id === b.spec.id && a.spec.edge === b.spec.edge &&`, `    return a.spec.id === b.spec.id && a.spec.mzHalf?.id === b.spec.mzHalf?.id && a.spec.edge === b.spec.edge &&`],
  // 5. The caret.
  [
    `    const target = record?.content.querySelector(
      "[autofocus], iframe, input, textarea, select, button, [tabindex]:not([tabindex='-1'])"
    );
    if (target) target.focus({ preventScroll: true });
    else
      panelDoms`,
    `    if (record?.content.contains(document.activeElement)) return; // in it already: typing goes on where it was
    const caret = /^(chat:|@home$)/.test(viewId) && !matchMedia("(pointer: coarse)").matches ? [...record?.content.querySelectorAll("textarea[data-composer], [data-approval-key][tabindex]") ?? []] : [];
    // The first that takes it: a hidden or switched-off one lets it fall on the page.
    for (const target of [...caret, ...record?.content.querySelectorAll("[data-keys]") ?? [], ...record?.content.querySelectorAll("[autofocus], iframe, input, textarea, select, button, [tabindex]:not([tabindex='-1'])") ?? []]) {
      target.focus({ preventScroll: true });
      if (document.activeElement === target) return;
    }
    // Still being drawn: a few frames more, then its tab.
    if (record?.content.isConnected && tries < 12) lifetime.frame(() => moveFocusInto(viewId, tries + 1));
    else
      panelDoms`,
  ],
  [`  function moveFocusInto(viewId) {\n`, `  function moveFocusInto(viewId, tries = 0) {\n`],
  // Ctrl+Tab picked the tab and left the focus in the one it hid.
  [`        selectAndFocus(viewId);\n        return;\n      }`, `        selectAndFocus(viewId);\n        focusView(viewId, true);\n        return;\n      }`],
  // 8. The pane the keys act on is the one the focus is in, also when it is on a tab or a header button.
  [
    `    panelDoms.set(panelId, dom);\n    const d = dom;\n`,
    `    panelDoms.set(panelId, dom);\n    const d = dom;\n    lifetime.listen(el, "focusin", () => { const p = findPanel(d.id); if (p) focusView(p.selected, false); });\n`,
  ],
  [
    `      if (next) panelDoms.get(next.id)?.tabs.get(next.selected)?.el.focus({ preventScroll: true });
      else root.focus({ preventScroll: true });
    }
    return true;`,
    `      const tab = next && panelDoms.get(next.id)?.tabs.get(next.selected)?.el;
      if (!tab) root.focus({ preventScroll: true });
      else if (tabEl?.contains(active)) tab.focus({ preventScroll: true });
      else focusView(next.selected, true);
    }
    return true;`,
  ],
  [
    `panelOfView(doc, lastFocusFallback()) ?? panelsOf(doc.root)[0]`,
    `panelOfView(doc, lastFocusFallback()) ?? panelsOf(doc.root).find((p) => !/^@(sidebar$|ws:)/.test(p.selected)) ?? panelsOf(doc.root)[0]`,
  ],
  // A tab dragged to another pane takes the focus there; the pane it left went on being drawn as the one in front.
  [
    `      focusedPanel = panel?.id ?? focusedPanel;\n`,
    `      if (panel && panel.id !== focusedPanel) {\n        focusedPanel = panel.id;\n        snapshot = null;\n        updateTabs();\n      }\n`,
  ],
  // Two quick clicks on a tab's cross: the first closes it, and the second then lands on the bar. That is not a double-click on the bar.
  [
    `        lifetime.listen(closeButton, "click", (e) => {\n          e.stopPropagation();\n`,
    `        lifetime.listen(closeButton, "click", (e) => {\n          e.stopPropagation();\n          mzClosedAt = performance.now();\n`,
  ],
  [`  function updateTabs() {\n`, `  let mzClosedAt = -1e3;\n  function updateTabs() {\n`],
  [
    `[data-trellis-part=accessory]")) return;\n      if (navigationMode())`,
    `[data-trellis-part=accessory]") || performance.now() - mzClosedAt < 600) return;\n      if (navigationMode())`,
  ],
  // Read out in the order Tab goes: a pane's tabs, then what they show, though that lies elsewhere in the page.
  [`      const reflow = reflowOf(panelId, !!(l || enter), bar);\n`, `      const reflow = reflowOf(panelId, !!(l || enter), bar);\n      setAttr(dom.el, "aria-owns", records.get(panel.selected)?.shell.id ?? null);\n`],
  // 7. A pane's menu goes by the keys the app's own menus do.
  [
    `    const index = items.indexOf(document.activeElement);\n    const move = (to) => {`,
    `    const index = items.indexOf(document.activeElement);
    e.stopPropagation(); // the menu has the keyboard: nothing behind it acts on the same press
    if (e.ctrlKey || e.metaKey) return e.preventDefault();
    const hit = typeahead(e, items, index);
    if (hit !== null) return items[hit].focus();
    const move = (to) => {`,
  ],
  [`      case "ArrowLeft":\n      case "Escape":\n`, `      case "ArrowLeft":\n        if (!this.parent) return;\n      case "Escape":\n`],
  [`      this.submenu?.close(false);\n      this.submenu = new _Menu(this.host);\n`, `      this.mzFrom = button;\n      this.submenu?.close(false);\n      this.submenu = new _Menu(this.host);\n`],
  [`          parent.el?.querySelector("[aria-haspopup]")?.focus();\n`, `          parent.mzFrom?.focus();\n`],
  // 4. Maximize.
  [
    `var RectSpring = class {`,
    `// A file's tab is its path.
var mzHeld = /^(board:|@ws:(terminals|browser)$)/, mzOnce = /^(chat:|@home$|[^\\w@]|\\w:)/;
// Critically damped, so it never overshoots, and exact for any time step.
var MZ_PACE = 28;
function mzSpring(value, velocity, target, dt) {
  const off = value - target, c = velocity + MZ_PACE * off, e = Math.exp(-MZ_PACE * dt);
  return [target + (off + c * dt) * e, (velocity - MZ_PACE * c * dt) * e];
}
var RectSpring = class {`,
  ],
  [`    const { stiffness, damping, maxStep, epsilon } = MOTION.spring;\n`, `    const { maxStep } = MOTION.spring, epsilon = 5e-4;\n`],
  [
    `      this.velocity[key] += ((this.target[key] - this.value[key]) * stiffness - this.velocity[key] * damping) * dt;
      this.value[key] += this.velocity[key] * dt;\n`,
    `      [this.value[key], this.velocity[key]] = mzSpring(this.value[key], this.velocity[key], this.target[key], dt);\n`,
  ],
  [
    `    if (session && !entries.has(session.id)) session = null;\n    retarget();\n`,
    `    if (session && !entries.has(session.id)) session = null;
    const aim = host.camera.target;
    retarget();
    if (host.camera.target !== aim) host.mzStop();\n`,
  ],
  [
    `    framed = id;
    framedLeaves = id ? leafIds(entries.get(id).node) : [];
    retarget();\n`,
    `    const was = framedLeaves, from = rectOf(framed);
    framed = id;
    framedLeaves = id ? leafIds(entries.get(id).node) : [];
    retarget();
    if (changed) host.mzStart(from, rectOf(id), was, framedLeaves);\n`,
  ],
  // A new document that keeps the same pane maximized no longer zooms out and in again.
  [
    `    framed = null;
    framedLeaves = [];
    if (destination && on()) focus(destination);
    else retarget();\n`,
    `    focus(on() ? destination : null, !!destination);\n`,
  ],
  [
    `  function targetRect(panelId) {\n`,
    `  /** Where a pane is at one end of the zoom: 0 in its own place, 1 maximized. */
  function mzEnd(panelId, end) {
    const f = doc.floating.find((x) => x.panel.id === panelId);
    if (f) return end ? mzWhole() : floatScreen(f.rect, f.layer);
    const value = camera.value;
    camera.value = end ? mzZoom.tight : mzZoom.wide;
    const r = mzRect(panelId);
    camera.value = value;
    return r;
  }
  const mzWhole = () => inset({ x: pad(), y: pad(), w: viewport.w - pad() * 2, h: viewport.h - pad() * 2 }, pad());
  const mzFading = () => mzZoom ? Math.max(0, 1 - mzZoom.s * 1.6) : mzFull ? 0 : 1;
  /** One pane (or group) to or from the whole window. Anything else (one maximized pane to another) is still a move of the camera. */
  function mzStart(from, to, was, now) {
    const within = (a, b) => !b.length || a.every((id) => b.includes(id));
    const into = now.length > 0 && within(now, was);
    const ids = into ? now : was;
    if (reduced() || !into && !(was.length && within(was, now)) || !ids.every((id) => lastRects.has(id))) return mzStop();
    const cols = mzZoom?.cols, back = mzZoom && !mzZoom.float && ids.length === mzZoom.ids.size && ids.every((id) => mzZoom.ids.has(id));
    mzZoom = { ids: new Set(ids), wide: into ? from : to, tight: into ? to : from, s: back ? mzZoom.s : into ? 0 : 1, v: back ? mzZoom.v : 0, to: into ? 1 : 0 };
    camera.value = { ...mzZoom.wide };
    camera.velocity = { x: 0, y: 0, w: 0, h: 0 };
    mzColumns(back ? cols : null);
  }
  /** Where each moving pane's column of text is now; where it will be is read once it is laid out there. */
  function mzColumns(kept) {
    mzZoom.cols = kept ?? new Map();
    if (kept) return;
    for (const id of mzZoom.ids) {
      const view = findPanel(id)?.selected, el = records.get(view)?.content.querySelector("[data-mz-column]");
      if (el) mzZoom.cols.set(view, { el, at: mzZoom.to ? [mzLeft(view, el), null] : [null, mzLeft(view, el)] });
    }
  }
  const mzLeft = (view, el) => el.getBoundingClientRect().left - records.get(view).content.getBoundingClientRect().left;
  function mzStop() {
    mzZoom = null;
  }
  /** A floating window to the whole window, or (null) the one that is, back. */
  function mzMaximize(next) {
    const id = next ?? mzFull;
    if (!id) return false;
    if (mzZoom && !mzZoom.float) camera.finish();
    const back = mzZoom?.float === id ? mzZoom : null;
    mzZoom = reduced() ? null : { float: id, ids: new Set([id]), s: back ? back.s : next ? 0 : 1, v: back ? back.v : 0, to: next ? 1 : 0 };
    if (mzZoom) mzColumns(back?.cols);
    mzFull = next;
    mzMark();
    schedule();
    emitChange();
    return true;
  }
  const mzFloating = (id) => doc.floating.some((f) => f.panel.id === id);
  /** The floating window a document says is maximized, if it is one. */
  const mzFramed = (nav2) => nav2?.frame?.find(mzFloating) ?? null;
  function mzMark() {
    for (const [id, dom] of panelDoms) setAttr(dom.el, "data-framed", (mzFull ?? nav.framed) === id ? "" : null);
    events.emit("navigate", mzFull ?? nav.framed);
    invalidate();
  }
  function targetRect(panelId) {
    if (!mzZoom?.ids.has(panelId) || lifted()?.id === panelId) return mzRect(panelId);
    const a = mzEnd(panelId, 0), b = mzEnd(panelId, 1);
    return a && b && lerpRect(a, b, mzZoom.s);
  }
  function mzRect(panelId) {\n`,
  ],
  [`    if (float2) return floatScreen(float2.rect, float2.layer);\n`, `    if (float2) return mzFull === panelId ? mzWhole() : floatScreen(float2.rect, float2.layer);\n`],
  [`  let zooming = false;\n`, `  let zooming = false;\n  let mzZoom = null, mzFull = null, mzGlide = null;\n`],
  [
    `    if (camera.moving && !gesture) {\n`,
    `    if (mzZoom) {
      const z = mzZoom;
      [z.s, z.v] = mzSpring(z.s, z.v, z.to, Math.min(dt, MOTION.spring.maxStep));
      if (!reduced() && Math.abs(z.s - z.to) + Math.abs(z.v) / MZ_PACE > 5e-4) moving2 = true;
      else {
        mzZoom = null;
        if (!z.float) camera.finish();
      }
    } else if (camera.moving && !gesture) {\n`,
  ],
  [`  const moving = () => camera.moving ||`, `  const moving = () => !!mzZoom || camera.moving ||`],
  // Whole pixels while maximizing: the panes that stay put are not laid out again for a fraction of one.
  [`    const round = !moving();\n`, `    if (mzFull && !doc.floating.some((f) => f.panel.id === mzFull)) mzFull = mzZoom = null;\n    const round = !moving() || !!mzZoom;\n`],
  [`    if (lifted()) zOf.set(lifted().id, 3100);\n`, `    if (mzZoom && !mzZoom.float) for (const id of mzZoom.ids) zOf.set(id, 20);\n    setStyle(backdrop, "opacity", mzFull || mzZoom?.float ? String(mzFading()) : "");\n    if (lifted()) zOf.set(lifted().id, 3100);\n`],
  [
    `      const onscreen = inView(r) && r.w > 2 && r.h > 2;\n`,
    `      const beside = mzZoom ? !mzZoom.ids.has(panelId) && (mzZoom.float || zOf.get(panelId) < 1e3) : mzFull && mzFull !== panelId;
      if (beside) opacity *= mzFading();
      const onscreen = inView(r) && r.w > 2 && r.h > 2 && !(beside && !mzZoom);\n`,
  ],
  [`onscreen && !frameOnly ? "" : "none"`, `onscreen && !frameOnly && mzFull !== panelId ? "" : "none"`],
  [`    if (flying || zooming) return "keep";\n`, `    if (flying || zooming) return "keep";
    if (mzZoom) {
      const view = findPanel(panelId)?.selected, hold = mzHeld.test(view);
      const end = mzZoom.ids.has(panelId) && (hold || mzOnce.test(view)) && mzEnd(panelId, hold ? 1 : mzZoom.to);
      return end ? { ...end, y: end.y + bar, h: Math.max(0, end.h - bar), mz: true } : "live";
    }\n`],
  [
    `      transform = \`scale(\${Math.max(body.w / width, body.h / height)})\`;\n`,
    `      column = settleAt?.mz && (mzZoom ?? mzGlide).cols.get(controller.id);
      if (column) height = Math.round(body.h);
      transform = settleAt?.mz ? "" : \`scale(\${Math.max(body.w / width, body.h / height)})\`;\n`,
  ],
  [`    let width, height, transform;\n`, `    let width, height, transform, column;\n`],
  [
    `    setStyle(content, "transform", transform);\n`,
    `    if (column) {
      const { at, el } = column, { s, to } = mzZoom ?? mzGlide;
      at[to] ??= mzLeft(controller.id, el);
      transform = \`translate(\${Math.round(at[0] + (at[1] - at[0]) * s - at[to])}px, 0px)\`;
    }
    setStyle(content, "transform", transform);\n`,
  ],
  [`    const show = !tween.active && !dragActive() && !gesture;\n`, `    const show = !tween.active && !dragActive() && !gesture && !mzZoom && !mzFull;\n`],
  // 10. Panes that glide.
  // Read wherever a glide starts, not only for a new layout: a pane being dragged makes the others glide too (T397).
  [
    `  const tween = new LayoutTween();\n`,
    `  const tween = new LayoutTween(), mzBegin = tween.begin;
  tween.begin = (from, now) => {
    const cols = new Map();
    for (const { selected } of panelsOf(doc.root)) {
      const { shell, content } = records.get(selected) ?? {}, el = mzOnce.test(selected) && content?.querySelector("[data-mz-column]");
      if (el) cols.set(selected, { el, at: [el.getBoundingClientRect().left - shell.getBoundingClientRect().left, null] });
    }
    mzGlide = { cols, to: 1, get s() { return tween.progress; } };
    mzBegin.call(tween, from, now);
  };\n`,
  ],
  [
    `    if (!camera.moving || gesture) return "live";\n`,
    `    if (tween.active && tween.from.has(panelId) && lifted()?.id !== panelId && mzOnce.test(findPanel(panelId)?.selected)) {
      const end = mzRect(panelId);
      if (end) return { ...end, y: end.y + bar, h: Math.max(0, end.h - bar), mz: true };
    }
    if (!camera.moving || gesture) return "live";\n`,
  ],
  // A maximized window is not dragged, as anywhere else; its tabs are still picked.
  [`      if (!panel) return;\n      if (tab) dragger.begin(`, `      if (!panel || mzFull === d.id) return;\n      if (tab) dragger.begin(`],
  [`    raiseIfFloating(viewId);\n    const panel = panelOfView(doc, viewId);\n`, `    raiseIfFloating(viewId);\n    const panel = panelOfView(doc, viewId);\n    if (mzFull && panel && panel.id !== mzFull) mzMaximize(null);\n`],
  [`    if (navigationMode() && region !== "floating")\n`, `    if (navigationMode())\n`],
  [`      if (float2.layer !== "stage") return false;\n`, `      if (float2.layer !== "stage") return mzMaximize(mzFull === panelId ? null : panelId);\n`],
  [`  const framed = () => nav?.framed ?? null;\n`, `  const framed = () => mzFull ?? nav?.framed ?? null;\n`],
  // Ctrl+Enter with the focus on a tab (just clicked) maximizes too; Trellis took it for a plain Enter, which did nothing.
  [`  function tabKeydown(e, panelId) {\n`, `  function tabKeydown(e, panelId) {\n    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) return;\n`],
  [`      framed: nav.framed,\n`, `      framed: mzFull ?? nav.framed,\n`],
  [
    `      for (const [id, dom] of panelDoms) setAttr(dom.el, "data-framed", nav.framed === id ? "" : null);
      events.emit("navigate", nav.framed);
      invalidate();\n`,
    `      mzMark();\n`,
  ],
  [`    fromScreen,\n    toScreen,\n    panelScreen: (world) => inset(toScreen(world), pad()),\n    setGesture`, `    fromScreen,\n    toScreen,\n    mzStart,\n    mzStop,\n    panelScreen: (world) => inset(toScreen(world), pad()),\n    setGesture`],
  [`        return target ? nav.toggle(resolvePanel(target)?.id ?? target) : false;\n`, `        return target ? toggleFrame(resolvePanel(target)?.id ?? target) : false;\n`],
  // Which window is maximized is part of the document, as a maximized pane is: the layout keeps it over a restart.
  // A document handed in is told about once, when what is maximized is in place too.
  [
    `    commit(prepared, { animate: o.animate ?? true });\n    nav.restore(prepared.navigation);\n`,
    `    mzQuiet = true;
    commit(prepared, { animate: o.animate ?? true });
    nav.restore(prepared.navigation);
    if (mzFramed(prepared.navigation) !== mzFull) mzMaximize(mzFramed(prepared.navigation));
    mzQuiet = false;
    emitChange();\n`,
  ],
  [`  function emitChange() {\n`, `  let mzQuiet = false;\n  function emitChange() {\n    if (mzQuiet) return;\n`],
  [`    camera.finish();\n    const first = panelsOf(doc.root)[0]`, `    camera.finish();\n    mzFull = mzFramed(doc.navigation);\n    const first = panelsOf(doc.root)[0]`],
  [`    if (first) setFocus(first.selected, false);\n    render();\n`, `    if (first) setFocus(first.selected, false);\n    render();\n    if (mzFull) mzMark();\n`],
  [`      overview: () => nav.overview(),\n`, `      overview: () => mzFull ? mzMaximize(null) : nav.overview(),\n`],
  [`      get framed() {\n        return nav.framed;\n`, `      get framed() {\n        return mzFull ?? nav.framed;\n`],
  // A tab's title runs the way its name does, so a narrow tab cuts an Arabic or Hebrew name at its end, not its start:
  // the side the ellipsis is on goes by \`direction\`, which the stylesheet's \`unicode-bidi: plaintext\` does not change.
  [`h("span", { "data-trellis-part": "tab-title" })`, `h("span", { "data-trellis-part": "tab-title", dir: "auto" })`],
];

export function patchTrellis(code: string): string {
  for (const [from, to] of EDITS) {
    if (code.split(from).length !== 2) throw new Error(`Trellis is not the ${TRELLIS} that scripts/trellis-patch.ts changes; missing:\n${from}`);
    code = code.replace(from, () => to);
  }
  return code;
}

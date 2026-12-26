// A redraw (zoom, resize) cancels the draw before it: pdf.js refuses two draws
// into one canvas at once, and that refusal must not read as a broken page.
import test from "node:test";
import assert from "node:assert/strict";
import { drawPdfPage } from "../src/lib/pdf.ts";

globalThis.window ??= { devicePixelRatio: 1 };
const busy = new WeakSet();
const fakeDoc = {
  getPage: async () => ({
    getViewport: ({ scale }) => ({ width: 100 * scale, height: 141 * scale }),
    cleanup() {},
    render({ canvasContext }) {
      const canvas = canvasContext.canvas;
      let fail;
      const promise = new Promise((resolve, reject) => {
        fail = reject;
        if (busy.has(canvas)) return reject(new Error("Cannot use the same canvas during multiple render() operations"));
        busy.add(canvas);
        setTimeout(() => { busy.delete(canvas); resolve(); }, 20);
      });
      return { promise, cancel() { busy.delete(canvas); fail(new Error("Rendering cancelled")); } };
    },
  }),
};
// The page is drawn on a canvas of its own and put in whole: `aside` is that one.
let aside;
globalThis.document ??= { createElement: () => aside ?? fakeCanvas() };
const fakeCanvas = () => { const c = { style: {}, width: 0, height: 0 }; c.getContext = () => ({ canvas: c, drawImage() {} }); return c; };

test("an aborted draw resolves quietly and frees the canvas for the next", async () => {
  const canvas = fakeCanvas();
  const first = new AbortController();
  const a = drawPdfPage(fakeDoc, 1, canvas, 300, first.signal);
  await new Promise((r) => setTimeout(r, 5));
  first.abort();
  await drawPdfPage(fakeDoc, 1, canvas, 600, new AbortController().signal);
  await a;
  assert.equal(canvas.width, 600);
});

test("a draw that fails on its own still throws", async () => {
  const canvas = fakeCanvas();
  busy.add((aside = fakeCanvas()));
  await assert.rejects(drawPdfPage(fakeDoc, 1, canvas, 300));
});

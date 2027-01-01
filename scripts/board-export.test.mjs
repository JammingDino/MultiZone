// SVG export carries the paper and a dark board's PDF pages, and a long export can be given up (svgCtx.ts, paint.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const drawn = [];
const canvas = () => {
  const g = { filter: "none", measureText: (t) => ({ width: t.length * 5, fontBoundingBoxAscent: 8 }), drawImage: () => drawn.push({ w: cv.width, h: cv.height, filter: g.filter }) };
  const cv = { width: 0, height: 0, getContext: () => g, toDataURL: () => "data:image/png;base64,made" };
  return cv;
};
globalThis.document = { createElement: canvas };
globalThis.HTMLImageElement = class {};
const root = new URL("..", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { boardSvg, SvgCtx } from "@/components/Board/svgCtx"; export { breather } from "@/components/Board/paint"; export { boardPdf } from "@/components/Board/pdfCtx"`, resolveDir: root, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, external: ["mermaid", "function-plot"], logLevel: "silent",
});
const { boardSvg, boardPdf, SvgCtx, breather } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

const line = { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 100, 100, 0.5] };

test("Background: Paper brings the lines; a transparent one has none", async () => {
  const paths = async (bg, paper) => (await boardSvg([line], bg, "#111111", { unit: "px", scale: 1 }, undefined, 24, paper)).match(/<path/g).length;
  const bare = await paths("#ffffff", "plain");
  for (const paper of ["lined", "grid", "dots"]) {
    assert.equal(await paths("#ffffff", paper), bare + 1, paper);
    assert.equal(await paths(null, paper), bare, paper);
  }
});

test("a filtered picture goes in at its own size, turned; the filter ends with its restore", () => {
  const ctx = new SvgCtx(), img = Object.assign(new HTMLImageElement(), { src: "data:image/png;base64,page", naturalWidth: 900, naturalHeight: 600 });
  ctx.save(); ctx.filter = "invert(1)"; ctx.drawImage(img, 0, 0, 300, 200); ctx.restore();
  assert.deepEqual(drawn.at(-1), { w: 900, h: 600, filter: "invert(1)" });
  assert.match(ctx.out.at(-1), /base64,made/);
  ctx.drawImage(img, 0, 0, 300, 200);
  assert.match(ctx.out.at(-1), /base64,page/, "as it is otherwise");
});

test("an export given up stops at its next turn", async () => {
  const breathe = breather(() => true);
  await breathe(); // under 30 ms in: no turn yet
  await new Promise((ok) => setTimeout(ok, 35));
  await assert.rejects(breathe(), /given up/);
});

test("a cancelled export does no more pages or formulas, however quick the drawing was", async () => {
  const math = { t: "math", c: "ink", x: 0, y: 0, s: "a^2", size: 18 }, units = { unit: "px", scale: 1 };
  await assert.rejects(boardSvg([line, math], null, "#111111", units, undefined, 24, "plain", () => true), /given up/);
  await assert.rejects(boardPdf([{ items: [line], box: [0, 0, 100, 100] }], { paper: "plain", background: "#ffffff", ink: "#111111", units, stop: () => true }), /given up/);
});

import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const out = await build({
  stdin: { contents: `export { formatDuration } from "@/lib/exportTrace"`, resolveDir: root, loader: "ts" },
  bundle: true, write: false, format: "esm", platform: "node", alias: { "@": root + "src" }, jsx: "automatic", logLevel: "error",
});
const { formatDuration } = await import("data:text/javascript;base64," + Buffer.from(out.outputFiles[0].text).toString("base64"));

test("a length just under a whole minute is not 60 seconds", () => {
  assert.equal(formatDuration(119_600), "2m");
  assert.equal(formatDuration(59_970), "1m");
  assert.equal(formatDuration(59_900), "59.9s");
  assert.equal(formatDuration(61_000), "1m 1s");
  assert.equal(formatDuration(3_599_900), "1h 0m");
});

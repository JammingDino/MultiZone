import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const out = await build({
  stdin: { contents: `export { formatDuration, condenseRuns } from "@/lib/exportTrace"`, resolveDir: root, loader: "ts" },
  bundle: true, write: false, format: "esm", platform: "node", alias: { "@": root + "src" }, jsx: "automatic", logLevel: "error",
});
const { formatDuration, condenseRuns } = await import("data:text/javascript;base64," + Buffer.from(out.outputFiles[0].text).toString("base64"));

test("a length just under a whole minute is not 60 seconds", () => {
  assert.equal(formatDuration(119_600), "2m");
  assert.equal(formatDuration(59_970), "1m");
  assert.equal(formatDuration(59_900), "59.9s");
  assert.equal(formatDuration(61_000), "1m 1s");
  assert.equal(formatDuration(3_599_900), "1h 0m");
});

test("a run's tool time is the time its tools took, not each call's wait added up", () => {
  const call = (timestamp, durationMs) => ({ kind: "tool", call: { function: { name: "read" } }, status: "ok", timestamp, durationMs });
  // Five seconds of one after another, then three reads side by side in one.
  const steps = [...[1, 2, 3, 4, 5].map((s) => call(10_000, s * 1000)), ...[1, 1, 1].map((s) => call(20_000, s * 1000)), call(30_000, null)];
  assert.equal(condenseRuns(steps)[0].toolTimeMs, 6000);
});

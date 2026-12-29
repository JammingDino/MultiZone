// The local servers' presets (src/lib/providerPresets.ts) say 127.0.0.1; a provider saved with localhost is still known by name.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { presetForBaseUrl, PROVIDER_PRESETS } from "@/lib/providerPresets";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": src }, define: { "import.meta.env": "{}" }, logLevel: "silent",
  plugins: [{ name: "computer", setup(b) {
    b.onResolve({ filter: /remote\/phone$/ }, () => ({ path: "phone", namespace: "stub" }));
    b.onLoad({ filter: /.*/, namespace: "stub" }, () => ({ contents: "export const phoneStandalone = () => false;" }));
  } }],
});
const { presetForBaseUrl, PROVIDER_PRESETS } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

test("a saved local server is known by either address", () => {
  for (const [id, port] of [["ollama", 11434], ["lmstudio", 1234], ["llamacpp", 8080], ["vllm", 8000]]) {
    assert.equal(PROVIDER_PRESETS.find((p) => p.id === id).baseUrl, `http://127.0.0.1:${port}/v1`);
    for (const host of ["localhost", "127.0.0.1", "LOCALHOST"]) assert.equal(presetForBaseUrl(`http://${host}:${port}/v1/`)?.id, id);
  }
  for (const other of [null, "", "http://localhost:9999/v1", "http://192.168.1.3:11434/v1", "https://localhost:11434/v1"]) assert.equal(presetForBaseUrl(other), null);
  for (const p of PROVIDER_PRESETS) assert.equal(presetForBaseUrl(p.baseUrl)?.id, p.id, "each preset is its own");
});

test("every hosted maker but OpenRouter has a model to start on, and it chats", async () => {
  const { chats } = await import("../src/components/Onboarding/pick.ts");
  for (const p of PROVIDER_PRESETS.filter((p) => p.needsKey && p.id !== "openrouter")) assert.ok(p.suggestedModel && chats(p.suggestedModel), p.id);
});

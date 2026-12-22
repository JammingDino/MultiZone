// First run picks the model itself (2026-12-10): the preset's suggestion when listed,
// else the first model that chats, never an embedder.
import test from "node:test";
import assert from "node:assert/strict";
import { chats, pickModel, pickSeveral, sortFound } from "../src/components/Onboarding/pick.ts";

test("the suggestion wins when the server lists it", () => assert.equal(pickModel(["a", "b"], "b"), "b"));
test("an embedder is skipped", () => assert.equal(pickModel(["nomic-embed-text", "qwen"]), "qwen"));
test("an embedder alone is not picked, so the model step shows; empty is null", () => {
  assert.equal(pickModel(["bge-embed"]), null);
  assert.equal(pickModel([]), null);
});

test("models that only search, rank, listen, speak or draw are not for chat", () => {
  for (const m of ["bge-m3", "BAAI/bge-reranker-v2-m3", "all-minilm:latest", "mxbai-embed-large", "whisper-large-v3", "kokoro-82m", "llama-guard3:8b", "sdxl-turbo"]) assert.equal(chats(m), false, m);
  for (const m of ["llama3.2:latest", "qwen3:8b", "gemma-3-4b-it", "deepseek-r1:14b", "openai/gpt-oss-20b", "mistral-nemo", "llava:7b", "phi4-mini"]) assert.equal(chats(m), true, m);
});

test("what was found: ready servers list only chat models, the rest say what they need", () => {
  const f = (name, models, needsKey = false, kind = "models") => ({ kind, name, url: name, models, needsKey });
  const { ready, stuck } = sortFound([f("Ollama", ["bge-m3", "qwen3:8b"]), f("LM Studio", []), f("Jan", ["bge-m3"]), f("oMLX", [], true), f("SearXNG", [], false, "search")]);
  assert.deepEqual(ready.map((r) => [r.name, r.models]), [["Ollama", ["qwen3:8b"]]]);
  assert.deepEqual(stuck.map((s) => [s.name, s.why]), [["LM Studio", "empty"], ["Jan", "notChat"], ["oMLX", "key"]]);
});

test("side by side: the usual model, then a different one", () => {
  const ref = (providerId, model) => ({ providerId, model });
  const ollama = { id: "o", defaultModel: "qwen3:8b", models: ["bge-m3", "qwen3:8b", "qwen3:4b", "llama3.2"] };
  const lm = { id: "l", defaultModel: "gemma-3", models: ["gemma-3"] };
  const usual = ref("o", "qwen3:8b");
  assert.deepEqual(pickSeveral([], usual, [ollama, lm]), [usual, ref("l", "gemma-3")]);
  // One provider: another maker's model before a smaller one of the same family, never the embedder.
  assert.deepEqual(pickSeveral([], usual, [ollama]), [usual, ref("o", "llama3.2")]);
  // Your own choice stands; a model that is gone is replaced.
  assert.deepEqual(pickSeveral([ref("l", "gemma-3"), ref("o", "llama3.2")], usual, [ollama, lm]), [ref("l", "gemma-3"), ref("o", "llama3.2")]);
  assert.deepEqual(pickSeveral([ref("l", "gemma-3"), ref("o", "gone")], usual, [ollama, lm]), [usual, ref("l", "gemma-3")]);
  // Only one model anywhere.
  assert.deepEqual(pickSeveral([], usual, [{ id: "o", defaultModel: "qwen3:8b", models: ["qwen3:8b", "bge-m3"] }]), [usual]);
  assert.deepEqual(pickSeveral([], null, []), []);
});

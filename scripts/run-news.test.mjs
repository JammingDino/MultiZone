// What the home list, the sidebar and a project's page say about automations: what waits for you, and what failed last.
import test from "node:test";
import assert from "node:assert/strict";
import { runNews, wentOnIn } from "../src/lib/runNews.ts";

const run = (id, triggerId, status, extra = {}) => ({ id, triggerId, triggerName: triggerId, status, firedAt: 1, chatId: null, steps: [], error: null, ...extra });

test("a failed newest run is news, one that has run since is not", () => {
  const news = runNews([
    run("1", "site", "failed", { error: "provider error: 401 invalid_api_key", steps: [{ chatId: "c" }, {}] }),
    run("2", "tides", "done"), run("3", "tides", "failed", { error: "x" }),
    run("4", "mail", "skipped"), run("5", "mail", "failed", { error: "The site didn't answer" }),
    run("8", "sheet", "failed", { error: 'provider error: chat/completions 400 Bad Request: {"error":{"message":"the readings sheet is locked"}}' }),
    run("6", "busy", "running"), run("7", "busy", "failed", { error: "x" }),
  ]);
  assert.deepEqual(news.map((n) => [n.runId, n.what, n.chatId, n.text]), [
    ["1", "failed", "c", "Failed: The provider rejected your API key"],
    ["5", "failed", null, "Failed: The site didn't answer"],
    ["8", "failed", null, "Failed: “the readings sheet is locked”"],
  ]);
});

test("every waiting run is news, with what it asks and the chat it asks in", () => {
  const steps = [{ chatId: "first" }, {}];
  const news = runNews([
    run("1", "notice", "done"),
    run("2", "notice", "waiting", { steps, waiting: [{ step: 1, message: "\nSend it?\n\nLow tide at 6" }] }),
    run("3", "notice", "waiting", { chatId: "own", waiting: [{ step: 1, message: "", cutOff: true }] }),
  ]);
  assert.deepEqual(news.map((n) => [n.runId, n.chatId, n.text]), [["2", "first", "Asks: Send it?"], ["3", "own", "Cut off when MultiZone closed"]]);
});

test("a run's chat points to where it went on: the next step, or the try after it", () => {
  const runs = [run("1", "a", "done", { chatId: "x", steps: [{ chatId: "x" }, {}, { chatId: "y" }] }), run("2", "b", "done", { chatId: "old", steps: [{ chatId: "new" }] })];
  assert.deepEqual(["x", "y", "old", "new", "other"].map((c) => wentOnIn(runs, c)), ["y", null, "new", null, null]);
});

test("an error that says it failed is not told twice", () => {
  const said = (error) => runNews([run("1", "a", "failed", { error })])[0].text;
  assert.equal(said("failed: the model gave no answer"), "Failed: the model gave no answer");
  assert.equal(said("provider error: Failed to load the model"), "Failed to load the model");
});

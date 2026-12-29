import test from "node:test";
import assert from "node:assert/strict";
import { askedAgain, classifyUnreachable, gradeArrived, isTailscaleHost, onThisComputer, OWN_AWAY, unlessArrived, unreachableText } from "../src/lib/unreachable.ts";
import { goneIsDone } from "../src/lib/goneIsDone.ts";

test("Tailscale range is 100.64.0.0/10", () => {
  for (const h of ["100.64.0.1", "100.67.198.76", "100.127.255.254", "mac.tail1234.ts.net"]) assert.ok(isTailscaleHost(h), h);
  for (const h of ["100.63.0.1", "100.128.0.1", "10.0.0.5", "192.168.1.3", "101.67.1.1", "localhost"]) assert.ok(!isTailscaleHost(h), h);
});

test("a refused model names the host and Tailscale", () => {
  const u = classifyUnreachable("http error: couldn't connect to http://100.67.198.76:8000/v1/chat/completions: tcp connect error: Connection refused (os error 61)");
  assert.deepEqual(u, { kind: "model", host: "100.67.198.76", tailscale: true, local: true });
  assert.equal(unreachableText(u).headline, "Can't reach your model at 100.67.198.76. Is Tailscale on?");
});

test("other hosts do not mention Tailscale", () => {
  const u = classifyUnreachable("http error: timed out waiting for http://192.168.1.9:8000/v1/chat/completions");
  assert.equal(u.host, "192.168.1.9");
  assert.equal(unreachableText(u).headline, "Can't reach your model at 192.168.1.9.");
  assert.equal(classifyUnreachable("error sending request for url (http://localhost:8801/v1)").host, "localhost");
});

test("a phone's failed fetch is the computer, not the model", () => {
  for (const m of ["Failed to fetch", "Load failed", new TypeError("NetworkError when attempting to fetch resource.")])
    assert.equal(classifyUnreachable(m)?.kind, "computer");
});

test("an answer whose reply was lost is only called unsent when it still waits", async () => {
  const lost = () => Promise.reject(new TypeError("Failed to fetch"));
  assert.equal(await unlessArrived(lost(), async () => false), undefined);
  await assert.rejects(unlessArrived(lost(), async () => true), /Failed to fetch/);
  await assert.rejects(unlessArrived(lost(), lost), /Failed to fetch/, "still out of reach: nobody can tell");
  await assert.rejects(unlessArrived(Promise.reject(new Error("not found: x")), async () => false), /not found/, "a refusal is an answer");
  assert.match(errorText(new TypeError("Failed to fetch")), /^Can't reach your computer\./);
  assert.match(errorText("provider error: failed to fetch models"), /^Couldn't connect\./);
});

test("ordinary errors are not unreachability", () => {
  assert.equal(classifyUnreachable("provider error: 401 invalid_api_key"), null);
  assert.equal(classifyUnreachable("not found: chat abc"), null);
});

import { createOutbox } from "../src/lib/outbox.ts";

test("retry sends a held message once, even when triggered twice", async () => {
  const sent = [];
  let up = false;
  const box = createOutbox(async (id, m) => { await Promise.resolve(); if (!up) throw new Error("Failed to fetch"); sent.push([id, m]); }, () => {});
  box.hold("c1", "hello");
  await assert.rejects(box.flush("c1"));
  up = true;
  const [a, b] = await Promise.all([box.flush("c1"), box.flush("c1")]);
  assert.deepEqual([a, b], [true, false]);
  assert.equal(await box.flush("c1"), false);
  assert.deepEqual(sent, [["c1", "hello"]]);
});

test("a stream that dropped part-way is a cut-off answer, not an unreachable model", () => {
  for (const m of ["The connection to Coder dropped part-way through its answer (error decoding response body). What had arrived is kept above, but it is unfinished.", "The connection to Coder dropped mid-response"]) {
    const u = classifyUnreachable(m);
    assert.equal(u.cutOff, true);
    assert.equal(unreachableText(u).headline, "The answer was cut off.");
  }
  const before = classifyUnreachable("The connection to Coder dropped before it sent anything (error sending request for url (http://localhost:8801/v1))");
  assert.ok(!before.cutOff, "nothing arrived: the true unreachable case stays");
});

import { knowProviders } from "../src/lib/unreachable.ts";
import { errorText } from "../src/lib/errors.ts";

test("a failed provider is called by its name, with advice for where it runs", () => {
  knowProviders([
    { name: "OpenAI", baseUrl: "https://api.openai.com/v1" },
    { name: "Attic box", baseUrl: "http://192.168.1.9:8000/v1/" },
    { name: "Twin A", baseUrl: "http://localhost:9/v1" },
    { name: "Twin B", baseUrl: "http://localhost:9/v1" },
  ]);
  const say = (url) => unreachableText(classifyUnreachable(`http error: couldn't connect to ${url}: dns error`));
  const cloud = say("https://api.openai.com/v1/chat/completions");
  assert.equal(cloud.headline, "Can't reach OpenAI.");
  assert.match(cloud.hint, /internet/);
  const local = say("http://192.168.1.9:8000/v1/chat/completions");
  assert.equal(local.headline, "Can't reach Attic box. Is the server running?");
  assert.doesNotMatch(local.hint, /internet/);
  assert.equal(say("http://localhost:9/v1/chat/completions").headline, "Can't reach your model at localhost.");
  assert.equal(errorText("http error: couldn't connect to https://api.openai.com/v1/models: dns error"), "Couldn't connect to OpenAI. Check your internet connection, and the provider's address.");
  assert.doesNotMatch(errorText("connection refused"), /Ollama|LM Studio/);
  knowProviders([]);
});

test("a study grade whose replies were all lost counts when the card says so, and an older grade doesn't stand in for it", async () => {
  const lost = () => Promise.reject(new TypeError("Failed to fetch")), now = Date.now(), card = (lastReviewedAt) => ({ id: "c", lastReviewedAt });
  await assert.rejects(gradeArrived("c", lost(), async () => card(null)), /Failed to fetch/);
  await assert.rejects(gradeArrived("c", lost(), async () => card(now - 3_600_000)), /Failed to fetch/, "graded an hour ago");
  await assert.rejects(gradeArrived("c", lost(), async () => undefined), /Failed to fetch/, "the card is gone");
  assert.equal((await gradeArrived("c", lost(), async () => card(now))).lastReviewedAt, now);
  await assert.rejects(gradeArrived("c", lost(), async () => card(now)), /Failed to fetch/, "that is the grade before this one");
  assert.equal((await gradeArrived("c", Promise.resolve(card(now + 5)), lost)).lastReviewedAt, now + 5);
});

test("a delete whose answer was lost is asked again: gone already is done, a refusal is not", async () => {
  const lost = new TypeError("Failed to fetch"), gone = new Error("not found: chat c"), asks = (...answers) => { let n = 0; return { ask: async () => { const a = answers[n++]; if (a instanceof Error) throw a; return a; }, n: () => n }; };
  const back = asks(lost, gone, "never");
  assert.equal(await goneIsDone(askedAgain(back.ask, [0, 0])), undefined);
  assert.equal(back.n(), 2);
  await assert.rejects(goneIsDone(askedAgain(asks(lost, lost, lost, "never").ask, [0, 0])), /Failed to fetch/, "still out of reach");
  const no = asks(new Error("this chat is locked"), "never");
  await assert.rejects(goneIsDone(askedAgain(no.ask, [0, 0])), /locked/);
  assert.equal(no.n(), 1);
  const now = Date.now, slow = asks(lost, "never");
  try { let t = 0; Date.now = () => (t += 20_000); await assert.rejects(askedAgain(slow.ask, [0, 0]), /Failed to fetch/); } finally { Date.now = now; }
  assert.equal(slow.n(), 1, "a link that took its time to fail is not waited for again");
});

test("on the computer MultiZone runs on, the held message and the toasts use the banner's words", () => {
  const gone = classifyUnreachable("Failed to fetch");
  onThisComputer();
  assert.equal(unreachableText(gone).headline, OWN_AWAY.headline);
  assert.ok(unreachableText(gone).hint.startsWith(OWN_AWAY.hint));
  assert.equal(errorText(new TypeError("Failed to fetch")).startsWith(OWN_AWAY.headline), true);
  onThisComputer(false);
  assert.equal(unreachableText(gone).headline, "Can't reach your computer");
});

test("a hotel's sign-in page that answers for the service is said to be one, by the service's name (T470)", () => {
  knowProviders([{ name: "Far", baseUrl: "http://far.test/v1" }, { name: "Attic box", baseUrl: "http://192.168.1.9:8000/v1" }]);
  const said = (whom) => `provider error: ${whom} didn't answer: a web page came back instead. On a hotel, train or café network, open a browser and sign in to it first. Otherwise check the address. Then try again.`;
  const far = classifyUnreachable(said("http://far.test/v1/chat/completions"));
  assert.equal(far?.kind, "model");
  assert.equal(unreachableText(far).headline, "Far didn't answer: a web page came back instead.");
  assert.match(unreachableText(far).hint, /open a browser and sign in to it first.*saved.*Retry/);
  const own = unreachableText(classifyUnreachable(said("http://192.168.1.9:8000/v1/chat/completions")));
  assert.match(own.hint, /address/);
  assert.doesNotMatch(own.hint, /hotel/, "that is no hotel's doing: something else answers there");
  // Over https such a network can only show a certificate that isn't the service's.
  const cert = unreachableText(classifyUnreachable("http error: couldn't connect to https://api.far.test/v1: invalid peer certificate: UnknownIssuer. On a hotel, train or café network, open a browser and sign in to it first"));
  assert.match(cert.headline, /^Can't reach/);
  assert.match(cert.hint, /sign in to it first/);
  assert.equal(errorText(said("http://far.test/v1/models")), "Far didn't answer: a web page came back instead. On a hotel, train or café network, open a browser and sign in to it first. Otherwise check the address.");
  assert.match(errorText(said("Google")), /^Google didn't answer/);
  assert.match(errorText(said("http://cal.test:4040/a?key=1")), /^cal\.test didn't answer/);
  knowProviders([]);
});

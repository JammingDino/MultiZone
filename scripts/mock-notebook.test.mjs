import { test } from "node:test";
import assert from "node:assert/strict";
import { notebookReply, visionReply } from "./mock-provider.mjs";

const sys = { role: "system", content: "You read the number shown on an instrument's display… [notebook-vision]" };
const photo = { role: "user", content: [{ type: "text", text: "What does the display read?" }, { type: "image_url", image_url: { url: "data:image/jpeg;base64,AAAA" } }] };

test("the photo reader answers scripted readings in turn, and nothing without a picture", () => {
  assert.equal(visionReply({ messages: [{ role: "user", content: "hi" }] }), null);
  assert.deepEqual(JSON.parse(visionReply({ messages: [sys, { role: "user", content: "no picture" }] })), { value: null });
  const a = JSON.parse(visionReply({ messages: [sys, photo] })), b = JSON.parse(visionReply({ messages: [sys, photo] }));
  assert.equal(a.unit, "V");
  assert.notEqual(a.value, b.value);
});

test("the write-up mentions the readings", () => {
  const prompt = "You are the meeting notebook's note-taker.\n\nTranscript:\n[0:01] Speaker 1: Starting.\n\nReadings (time into the recording, or the clock time):\n[0:05] Voltage 12.3 V\n[0:09] pH 7.1";
  const s = JSON.parse(notebookReply({ messages: [{ role: "user", content: prompt }] })).summary;
  assert.match(s, /Readings taken: Voltage 12.3 V at 0:05, pH 7.1 at 0:09\./);
});

test("the transcriber says a line per 5 s of the uploaded WAV", async () => {
  const { transcriptFor } = await import("./mock-provider.mjs");
  const wav = Buffer.alloc(44);
  wav.write("RIFF", 0); wav.write("WAVE", 8); wav.write("fmt ", 12); wav.writeUInt32LE(32000, 28); wav.write("data", 36); wav.writeUInt32LE(32000 * 12, 40);
  const t = transcriptFor(Buffer.concat([Buffer.from("--x\r\nContent-Type: audio/wav\r\n\r\n"), wav]));
  assert.deepEqual(t.segments.map((s) => s.start), [0, 5, 10]);
  assert.equal(t.segments[2].end, 12);
});

test("the transcriber labels speakers only when MOCK_SPEAKERS says so", async () => {
  const { transcriptFor } = await import("./mock-provider.mjs");
  const wav = Buffer.alloc(44);
  wav.write("RIFF", 0); wav.write("WAVE", 8); wav.write("fmt ", 12); wav.writeUInt32LE(32000, 28); wav.write("data", 36); wav.writeUInt32LE(32000 * 21, 40);
  const body = Buffer.concat([Buffer.from("--x\r\n\r\n"), wav]);
  assert.deepEqual(transcriptFor(body, "").segments.map((s) => s.speaker), [undefined, undefined, undefined, undefined]);
  assert.deepEqual(transcriptFor(body, "Ann, Bob,Cy").segments.map((s) => s.speaker), ["Ann", "Bob", "Cy", "Ann"]);
});

test("a scripted reading can be a list: several numbers on one display", () => {
  process.env.MOCK_VISION = JSON.stringify([[{ label: "Voltage", value: 12.3, unit: "V" }, { label: "Current", value: 1.5, unit: "A" }]]);
  try {
    const r = JSON.parse(visionReply({ messages: [sys, photo] }));
    assert.deepEqual(r.map((x) => x.unit), ["V", "A"]);
  } finally { delete process.env.MOCK_VISION; }
});

test("the editor's time reads as minutes and seconds", async () => {
  const src = (await import("node:fs")).readFileSync(new URL("../src/components/Board/NotebookPanel.tsx", import.meta.url), "utf8");
  const body = /export const parseClock = \(t: string\): number \| null => \{([\s\S]*?)\n\};/.exec(src)[1].replace(/: string|: number \| null/g, "");
  const parseClock = new Function("t", body);
  assert.equal(parseClock("1:05"), 65000);
  assert.equal(parseClock("1:02:05"), 3725000);
  assert.equal(parseClock("abc"), null);
});

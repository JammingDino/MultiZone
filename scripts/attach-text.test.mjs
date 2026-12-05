// How an attached file's bytes become text (`src/lib/textDecode.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { decodeText, looksBinary } from "../src/lib/textDecode.ts";

const bytes = (...xs) => new Uint8Array(xs.flat());
const ascii = (s) => [...Buffer.from(s, "latin1")];

test("text is read by its mark, else UTF-8, else Windows-1252", () => {
  assert.equal(decodeText(bytes(0xff, 0xfe, [...Buffer.from("café", "utf16le")])), "café");
  assert.equal(decodeText(bytes(0xef, 0xbb, 0xbf, [...Buffer.from("café", "utf8")])), "café");
  assert.equal(decodeText(bytes([...Buffer.from("crème", "utf8")])), "crème");
  assert.equal(decodeText(bytes(ascii("caf\xe9 "), 0x93, ascii("q"), 0x94)), "café “q”", "Latin-1 and curly quotes, not U+FFFD");
});

test("binary still reads as binary", () => {
  const jpegish = new Uint8Array(4096).map((_, i) => (i * 37) % 256);
  assert.ok(looksBinary(decodeText(jpegish)));
  const noNul = new Uint8Array(2000).map((_, i) => 1 + ((i * 13) % 31));
  assert.ok(looksBinary(decodeText(noNul)), "control characters without a NUL");
  assert.ok(!looksBinary(decodeText(bytes(ascii("caf\xe9 cr\xe8me br\xfbl\xe9e\n")))));
});

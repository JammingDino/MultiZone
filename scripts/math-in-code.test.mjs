// Dollars inside code are never touched, whole or half written (src/lib/normalizeMath.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { normalizeMath } from "../src/lib/normalizeMath.ts";

test("code comes through as written: still streaming, in a longer fence, in a list, a quote or double backticks", () => {
  for (const s of [
    "```bash\necho $HOME \\[x\\]",
    "````md\n```sh\n$A\n```\necho $B\n````",
    "1. do\n   ```sh\n   echo $X\n   ```",
    "> ```\n> $X\n> ```",
    "x ``a ` $b`` y",
  ]) assert.equal(normalizeMath(s), s);
  assert.equal(normalizeMath("```sh\n$a\n```\ncosts $5"), "```sh\n$a\n```\ncosts \\$5");
});

test("display maths in a table stays in its cell", () => {
  assert.equal(normalizeMath("| a | $$x$$ |\n|---|---|\n| \\[y\\] | b |"), "| a | $x$ |\n|---|---|\n| $y$ | b |");
});

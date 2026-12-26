// What a table's cells are worth when it is sorted or charted (src/lib/tableValues.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { columnWidths, readColumn, sortRows } from "../src/lib/tableValues.ts";

const sorted = (cells, dir = "asc") => sortRows(cells.map((_, i) => i), cells, dir).map((i) => cells[i]);

test("money, signs, percentages and both decimal marks are numbers", () => {
  assert.deepEqual(readColumn(["$1,240", "-$1,200", "(320)", "NZ$5"]), [1240, -1200, -320, 5]);
  assert.deepEqual(readColumn(["+12%", "\u22125%", "3.5 %"]), [12, -5, 3.5]);
  assert.deepEqual(readColumn(["3,5", "1.234,56", "1,234", "12,34,567", ".5", "1e3", "1 234"]), [3.5, 1234.56, 1234, 1234567, 0.5, 1000, 1234]);
  assert.deepEqual(readColumn(["x1", "", "n/a"]), [null, null, null]);
});

test("sizes in different units compare as sizes; one unit throughout is left as written", () => {
  assert.deepEqual(sorted(["$1.2B", "$300M", "$40K", "$900"]), ["$900", "$40K", "$300M", "$1.2B"]);
  assert.deepEqual(sorted(["4.2GB", "800MB", "512 B"]), ["512 B", "800MB", "4.2GB"]);
  assert.deepEqual(sorted(["1.2s", "120ms", "2 min"]), ["120ms", "1.2s", "2 min"]);
  assert.deepEqual(readColumn(["$3M", "$5M", "$0"]), [3, 5, 0]);
});

test("dates, times, versions and ranges are not numbers, and sort in their own order", () => {
  assert.deepEqual(readColumn(["2024-03-01", "3/4/2024", "10:30", "1.10.2", "5-10"]), [null, null, null, null, null]);
  assert.deepEqual(sorted(["2024-03-01", "2023-12-31", "2024-01-15"]), ["2023-12-31", "2024-01-15", "2024-03-01"]);
  assert.deepEqual(sorted(["1.10.0", "1.9.0"]), ["1.9.0", "1.10.0"]);
});

test("blanks come last both ways, in words as in numbers", () => {
  assert.deepEqual(sorted(["b", "", "a"]), ["a", "b", ""]);
  assert.deepEqual(sorted(["b", "", "a"], "desc"), ["b", "a", ""]);
  assert.deepEqual(sorted(["2", "n/a", "10"], "desc"), ["10", "2", "n/a"]);
});

test("a unit that is any word, and a number past all counting", () => {
  assert.deepEqual(readColumn(["5 constructor", "7 ms", "7e50123"]), [5, 0.007, null]);
});

test("a column is squeezed no narrower than its longest cell, up to 14 characters", () => {
  assert.deepEqual(columnWidths(["Paint", "Notes"], [["Paint 45", ""], ["Paint 1", "Needs a primer first on bare wood"], ["x"]]), [8, 14]);
});

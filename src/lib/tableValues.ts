/** The numbers in a table's cells, for sorting and charting it (DataTable.tsx). */

/**
 * A cell that says "nothing here". Kept apart from "this is not a number",
 * because a column of measurements with two `n/a`s in it is still a column of
 * measurements — counting those against it is what stops it being chartable.
 */
export function isBlankCell(s: string): boolean {
  const t = s.trim().toLowerCase();
  return t === "" || t === "—" || t === "-" || t === "–" || t === "n/a" || t === "null" || t === "none";
}

const POWER: Record<string, number> = { k: 1e3, m: 1e6, b: 1e9, bn: 1e9, g: 1e9, t: 1e12 };
const SECONDS: Record<string, number> = { µs: 1e-6, us: 1e-6, ms: 1e-3, s: 1, sec: 1, min: 60, h: 3600, hr: 3600, hrs: 3600 };

/** How many a unit stands for: "K", "bn", "GB", "ms". 1 for one that says nothing about size, and for a lone "m" (metres?) or a spaced " B" (bytes). */
function scaleOf(unit: string, money: boolean, spaced: boolean): number {
  const bytes = /^([kmgt])i?b(?:it|ps|\/s)?s?$/i.exec(unit);
  if (bytes) return POWER[bytes[1].toLowerCase()];
  if (/^(?:k|bn|t)$/i.test(unit) || (money && /^[mb]$/i.test(unit)) || unit === "M" || (unit === "B" && !spaced)) return POWER[unit.toLowerCase()];
  return Object.hasOwn(SECONDS, unit) ? SECONDS[unit] : 1;
}

/**
 * A cell as a number, if it is one. Models write money, percentages and
 * thousands separators into tables constantly, and a column of "$1,240" that
 * sorts as text puts $99 above $1,240 — which is worse than not sorting.
 * Accounting negatives — "(320)" — are the other common one. A date, a time, a
 * version or a range ("2024-03-01", "10:30", "1.10.2", "5-10") is not a number.
 */
function parseCell(raw: string): { n: number; unit: string; scale: number } | null {
  let s = raw.trim().replace(/\u2212/g, "-");
  if (isBlankCell(s)) return null;
  let sign = 1;
  if (/^\(.*\)$/.test(s)) {
    sign = -1;
    s = s.slice(1, -1);
  }
  const lead = /^([+-]?)\s*((?:[A-Z]{1,3})?[$£€¥₹])?\s*([+-]?)/.exec(s)!;
  if (lead[1] === "-" || lead[3] === "-") sign = -sign;
  s = s.slice(lead[0].length).replace(/[\s_]+(?=\d)/g, "");
  // A decimal comma: "3,5" and "1.234,56". Every other comma groups digits.
  s = /^(?:\d+|\d{1,3}(?:\.\d{3})+),\d{1,2}(?![\d,])/.test(s) ? s.replace(/\./g, "").replace(",", ".") : s.replace(/,(?=\d)/g, "");
  // A bare unit suffix ("120ms", "4.2GB") is a number for sorting purposes.
  const m = /^(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/i.exec(s);
  if (!m || /^[-–/:.]\d/.test(s.slice(m[0].length))) return null;
  const n = Number(m[0]);
  if (!Number.isFinite(n)) return null; // "7e50123": a commit, not a number
  const unit = /^\s*([a-zµ/]*)/i.exec(s.slice(m[0].length))!;
  return { n: sign * n, unit: unit[1], scale: scaleOf(unit[1], !!lead[2], unit[0] !== unit[1]) };
}

/** A column's cells as numbers (null: not one), in one unit: "$1.2B" is above "$300M", and "$3M" beside "$5M" stays 3 and 5. */
export function readColumn(cells: string[]): (number | null)[] {
  const read = cells.map(parseCell);
  const one = new Set(read.filter((r) => r && r.n !== 0).map((r) => r!.unit)).size < 2;
  return read.map((r) => r && (one ? r.n : r.n * r.scale));
}

/** Row numbers `idx` in the order of a column. What is no number comes after those that are, and a blank last, either way up. */
export function sortRows(idx: number[], cells: string[], dir: "asc" | "desc"): number[] {
  const values = readColumn(cells);
  const sign = dir === "asc" ? 1 : -1;
  const rank = (i: number) => (values[i] !== null ? 0 : isBlankCell(cells[i]) ? 2 : 1);
  return [...idx].sort((a, b) =>
    rank(a) - rank(b) || (values[a] !== null ? (values[a] - values[b]!) * sign : cells[a].localeCompare(cells[b], undefined, { numeric: true }) * sign));
}

/**
 * How narrow each column may be squeezed, in characters: its longest cell, up to 14. Without it a wide table on a phone
 * is squeezed to a word a line, five lines a row, before it starts to scroll sideways.
 */
export function columnWidths(headers: string[], rows: string[][]): number[] {
  return headers.map((h, i) => Math.min(14, rows.reduce((n, r) => Math.max(n, (r[i] ?? "").trim().length), h.trim().length)));
}

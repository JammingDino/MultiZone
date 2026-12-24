type Source = { source?: string } | undefined;
const parse = (text: string, say: (v: number, source: string) => unknown) =>
  JSON.parse(text, ((_k: string, v: unknown, at: Source) => (typeof v === "number" && at?.source ? say(v, at.source) : v)) as (k: string, v: unknown) => unknown);

/** JSON for showing: an id too long for a number ("1234567890123456789") keeps every digit, as text, instead of being rounded. */
export const readJson = (text: string): any => parse(text, (v, source) => (Number.isInteger(v) && !Number.isSafeInteger(v) && /^-?\d+$/.test(source) ? source : v));

/** JSON laid out over lines, each number as it was written ("1.0", a long id). Not JSON: as it came. */
export function prettyJson(text: string): string {
  const raw = (JSON as { rawJSON?: (s: string) => unknown }).rawJSON;
  try {
    return JSON.stringify(parse(text, (v, source) => (raw && String(v) !== source ? raw(source) : v)), null, 2);
  } catch {
    return text;
  }
}

/** What a zone or a pack's item says, whole, for reading before it goes in (`LongText`). Import-free, so `node --test` loads it directly. */

/** One text of an item, whole: a zone's instructions, a skill's file, a step's prompt. */
export interface ItemText { name: string; text: string }

/** Is all of `text` in the line `said`, which has its spaces and line ends run together? */
export const isWhole = (text: string, said: string): boolean => text.trim().length <= said.length && said.includes(text.trim().replace(/\s+/g, " "));

/** The first `most` characters of `texts`, names counted: what is drawn at once. */
export function firstOf(texts: ItemText[], most: number): ItemText[] {
  const out: ItemText[] = [];
  for (const { name, text } of texts) {
    most -= name.length;
    if (most <= 0) break;
    const half = /[\ud800-\udbff]/.test(text[most - 1] ?? "") ? 1 : 0; // never half a character
    out.push({ name, text: text.length > most ? text.slice(0, most - half) : text });
    most -= text.length;
  }
  return out;
}

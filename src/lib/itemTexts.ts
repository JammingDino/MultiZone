/** What a zone or a pack's item says, whole, for reading before it goes in (`LongText`). Import-free, so `node --test` loads it directly. */

/** One text of an item, whole: a zone's instructions, a skill's file, a step's prompt. */
export interface ItemText { name: string; text: string }

/** Is all of `text` in the line `said`, which has its spaces and line ends run together? */
export const isWhole = (text: string, said: string): boolean => text.trim().length <= said.length && said.includes(text.trim().replace(/\s+/g, " "));

/** A library zone's, as `packs::texts` gives a pack's. */
export function zoneTexts({ systemPrompt, toolConfig }: { systemPrompt: string | null; toolConfig: string }): ItemText[] {
  let told: unknown;
  try { told = JSON.parse(toolConfig || "{}")?.tool_descriptions; } catch { /* it isn't used either */ }
  return [{ name: "Instructions", text: systemPrompt ?? "" }, ...Object.entries(told ?? {}).map(([tool, t]) => ({ name: `What it is told about ${tool}`, text: String(t) }))]
    .filter((t) => t.text.trim());
}

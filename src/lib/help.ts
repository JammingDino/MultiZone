import helpMd from "@/help/help.md?raw";

/** One topic of the in-app help. The same markdown (`src/help/help.md`) is bundled in the binary for `GET /api/help`. */
export interface HelpTopic { id: string; title: string; body: string }

export const HELP_TOPICS: HelpTopic[] = helpMd
  .split(/\n## /)
  .map((t) => t.replace(/^## /, ""))
  .filter((t) => t.trim())
  .map((t) => {
    const [title, ...rest] = t.split("\n");
    return { id: title.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, ""), title: title.trim(), body: rest.join("\n").trim() };
  });

/** Topics holding every word of `query` in their title or text, those with it in the title first; all of them when it is empty. */
export function searchHelp(query: string, topics: HelpTopic[] = HELP_TOPICS): HelpTopic[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const has = (s: string) => words.every((w) => s.toLowerCase().includes(w));
  return topics.filter((t) => has(`${t.title} ${t.body}`)).sort((a, b) => Number(has(b.title)) - Number(has(a.title)));
}

/** `topic` from the sentence that says most of `query` on, cut at the words looked for: every second piece is one of them. */
export function helpLine(topic: HelpTopic, query: string): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean), held = (s: string) => words.filter((w) => s.toLowerCase().includes(w)).length;
  const said = topic.body.replace(/\*\*/g, "").split(/(?<=[.!?])\s+/), at = said.reduce((a, s, i) => (held(s) > held(said[a]) ? i : a), 0);
  return said.slice(at).join(" ").split(new RegExp(`(${words.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "gi"));
}

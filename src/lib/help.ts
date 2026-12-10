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

/** Topics holding every word of `query` in their title or text; all of them when it is empty. */
export function searchHelp(query: string, topics: HelpTopic[] = HELP_TOPICS): HelpTopic[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return topics.filter((t) => words.every((w) => `${t.title} ${t.body}`.toLowerCase().includes(w)));
}

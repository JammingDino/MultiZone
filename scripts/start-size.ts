// What a phone fetches before its first screen: the start-up script, src/main.tsx's and all they import at once, gzipped as
// the app sends them. A build that grows it past the budget fails: an import that was meant to be `part()` or `later()` is
// the usual cause (src/lib/part.tsx). Meant to grow? Raise the number. (T475: 920 kB before, 711 kB after.)
import { gzipSync } from "node:zlib";

export const START_BUDGET = 740_000;

export interface Chunk { type: string; code?: string; imports?: string[]; moduleIds?: string[] }

export function startSize(bundle: Record<string, Chunk>): number {
  const seen = new Set<string>(), add = (name: string) => {
    if (seen.has(name)) return;
    seen.add(name);
    bundle[name]?.imports?.forEach(add);
  };
  for (const [name, c] of Object.entries(bundle)) if (c.moduleIds?.some((id) => /\/src\/(boot\.ts|main\.tsx)$/.test(id))) add(name);
  return Array.from(seen).reduce((n, name) => n + gzipSync(bundle[name]?.code ?? "").length, 0);
}

export const startBudget = () => ({
  name: "start-budget",
  generateBundle(this: { error(message: string): never }, _: unknown, bundle: Record<string, Chunk>) {
    const size = startSize(bundle), kb = (n: number) => `${Math.round(n / 1000)} kB`;
    if (size > START_BUDGET) this.error(`The scripts before the first screen are ${kb(size)} gzipped, over the ${kb(START_BUDGET)} budget (scripts/start-size.ts).`);
    console.log(`start-up scripts: ${kb(size)} of ${kb(START_BUDGET)} gzipped`);
  },
});

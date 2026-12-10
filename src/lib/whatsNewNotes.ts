// docs/release-notes/<version>.md, embedded at build time by Vite (one lazy chunk per file).
const notes = import.meta.glob("../../docs/release-notes/*.md", { query: "?raw", import: "default" }) as Record<
  string,
  () => Promise<string>
>;

export const hasReleaseNotes = (v: string) => `../../docs/release-notes/${v}.md` in notes;

export async function loadReleaseNotes(v: string): Promise<string | null> {
  const load = notes[`../../docs/release-notes/${v}.md`];
  return load ? load().catch(() => null) : null;
}

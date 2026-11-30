/**
 * HTML and SVG cheat sheets.
 *
 * Such a sheet is stored as a Markdown body that is one ```html or ```svg
 * fence (study.rs `framed_sheet`), so it is a cheat sheet everywhere a sheet
 * goes. Here the fence is found again and turned into a frame document.
 *
 * The frame is the safety, not the content: it is shown with `sandbox` and no
 * `allow-scripts` or `allow-same-origin`, and the document carries a CSP that
 * loads nothing from anywhere — no scripts, no network, no fonts or images
 * but data: ones. A second CSP the content brings can only narrow that. Meta
 * tags are taken out so a refresh cannot navigate the frame away.
 */

export type SheetFrame = { format: "html" | "svg"; source: string };

export const SHEET_CSP =
  "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'";

/** The sheet's HTML/SVG if its whole body is one such fence; null for a Markdown sheet. */
export function sheetFrame(body: string): SheetFrame | null {
  const m = /^(`{3,})(html|svg)[ \t]*\n([\s\S]*?)\n\1[ \t]*$/.exec(body.trim());
  // The opening fence must be longer than any run of backticks inside, or the
  // "fence" is two blocks with Markdown between them.
  if (!m || new RegExp(`\`{${m[1].length},}`).test(m[3])) return null;
  return { format: m[2] as SheetFrame["format"], source: m[3] };
}

/** Until nothing changes, so `<me<meta>ta …>` does not reassemble into one. */
function stripMeta(s: string): string {
  for (let prev = ""; prev !== s; ) [prev, s] = [s, s.replace(/<meta\b[^>]*>?/gi, "")];
  return s;
}

/** A colour from the theme, kept to the characters a colour is written with. */
const colour = (c: string, fallback: string) => c.replace(/[^#\w\s(),.%-]/g, "").trim() || fallback;

/** The frame's whole document: the CSP first, the theme's colours, then the sheet. */
export function frameDoc(source: string, theme: { bg: string; text: string }): string {
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${SHEET_CSP}"><style>html,body{margin:0}body{padding:12px 16px;background:${colour(theme.bg, "#fff")};color:${colour(theme.text, "#111")};font:13px/1.5 system-ui,sans-serif}svg{max-width:100%;height:auto}</style></head><body>${stripMeta(source)}</body></html>`;
}

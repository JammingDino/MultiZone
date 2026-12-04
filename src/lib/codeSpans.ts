/**
 * Split one-line text on Markdown backticks: `[plain, code, plain, …]`, so odd
 * indexes are code. Plan titles and step names arrive as "Add `remove` to the
 * store" and showed their backticks raw (4 Dec plan-mode run). An unpaired
 * backtick leaves the text as it is rather than turning the rest into code.
 */
export function codeSpans(text: string): string[] {
  // A run of backticks is one delimiter: "``x``" is code, not two empty spans around plain text.
  const parts = text.split(/`+/);
  return parts.length % 2 === 1 ? parts : [text];
}

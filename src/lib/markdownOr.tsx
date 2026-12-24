import ReactMarkdown, { type Options } from "react-markdown";

/** Markdown drawn, or its text as written where the parser gives up (quotes thousands deep, which a guest can ask a model for): thrown, it took the whole window with it. */
export function markdownOr(text: string, options: Options) {
  try { return ReactMarkdown(options); } catch { return <p className="whitespace-pre-wrap [overflow-wrap:anywhere]">{text}</p>; }
}

import { useState } from "react";
import { Copy, Check } from "lucide-react";
import SyntaxHighlighter from "react-syntax-highlighter/dist/esm/prism-async-light";
import "./codeTokens.css";
import { codeLanguage } from "@/lib/codeLanguage";
import { useSettledValue } from "@/lib/useSettledValue";
import { CHROME_QUIET } from "@/lib/chrome";
import "@/lib/plainHttp"; // a guest's page has no boot.ts

/** A block of code with its language, its colours and a copy button. No store, so a guest's page can use it. */
export function RawCode({ language, code }: { language: string; code: string }) {
  const [copied, setCopied] = useState(false);
  // A long block being written gets its colours when it stops: colouring all of it again at every step froze the window.
  const growing = useSettledValue(code, 1000) !== code && code.length > 20_000;

  async function onCopy() {
    if (!(await navigator.clipboard.writeText(code).then(() => true, () => false))) return;
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <div className="mz-code my-2 overflow-hidden rounded-md border border-[var(--color-border)] bg-[var(--color-panel)] text-sm">
      <div className="flex items-center justify-between border-b border-[var(--color-border)] px-3 py-1 text-xs text-[var(--color-text-muted)]">
        <span>{language || "code"}</span>
        <button
          onClick={onCopy}
          className={`flex items-center gap-1 rounded px-1.5 py-0.5 ${CHROME_QUIET}`}
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
          {copied ? "copied" : "copy"}
        </button>
      </div>
      <SyntaxHighlighter
        language={growing ? "text" : codeLanguage(language) || "text"}
        // Classes, not an inline style per token: a long chat's code was thousands of style objects (codeTokens.css).
        useInlineStyles={false}
        className="mz-hl"
        customStyle={{
          margin: 0,
          padding: "0.75rem",
          fontSize: "0.8125rem",
        }}
        codeTagProps={{
          style: { background: "transparent", fontFamily: "ui-monospace, 'Cascadia Code', 'JetBrains Mono', Menlo, Consolas, monospace" },
        }}
      >
        {code}
      </SyntaxHighlighter>
    </div>
  );
}

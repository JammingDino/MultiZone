import { useState } from "react";
import { Copy, Check } from "lucide-react";
import SyntaxHighlighter from "react-syntax-highlighter/dist/esm/prism-async-light";
import "./codeTokens.css";
import { CHROME_QUIET } from "@/lib/chrome";

/** Copies text. A page on a plain http address, as a shared chat's is on the network, has no `navigator.clipboard`. */
async function copyText(text: string): Promise<boolean> {
  if (navigator.clipboard) return navigator.clipboard.writeText(text).then(() => true, () => false);
  const box = document.createElement("textarea");
  box.value = text;
  box.style.position = "fixed";
  box.style.opacity = "0";
  document.body.append(box);
  box.select();
  const ok = document.execCommand("copy");
  box.remove();
  return ok;
}

/** A block of code with its language, its colours and a copy button. No store, so a guest's page can use it. */
export function RawCode({ language, code }: { language: string; code: string }) {
  const [copied, setCopied] = useState(false);

  async function onCopy() {
    if (!(await copyText(code))) return;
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
        language={language || "text"}
        // Classes, not an inline style per token: a long chat's code was thousands of style objects (codeTokens.css).
        useInlineStyles={false}
        className="mz-hl"
        customStyle={{
          margin: 0,
          background: "transparent",
          padding: "0.75rem",
          fontSize: "13px",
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

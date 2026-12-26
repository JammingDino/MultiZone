// The app's Markdown for a guest's page: the same parser, code blocks, maths and styles, without what needs the app
// (charts, "ask about this", opening files). What it draws was written by strangers and by a model they can steer, so
// nothing in it is fetched: a picture is a link to it, and only web and mail links work. Raw HTML is never rendered.
import { memo, useCallback, useEffect, useMemo, useState } from "react";
import type { Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import { ScrollTable } from "@/components/Renderers/ScrollTable";
import { RawCode } from "@/components/Renderers/RawCode";
import { codeOf, splitMarkdownBlocks } from "@/lib/markdownBlocks";
import { markdownOr } from "@/lib/markdownOr";
import { normalizeMath } from "@/lib/normalizeMath";
import { safeUrl } from "./safeUrl";

const link = (href: string | undefined, children: React.ReactNode) =>
  href ? <a href={href} {...(href.startsWith("#") ? {} : { target: "_blank", rel: "noopener noreferrer nofollow" })}>{children}</a> : <>{children}</>;

/** A formula (`rehypeKatexHtml`, as the app draws it). This page's policy refuses a style written in HTML, so each is
 *  parsed under another name and then set through the element's own style, which the policy allows. */
function Formula({ html, className }: { html: string; className: string }) {
  const put = useCallback((el: HTMLSpanElement | null) => {
    if (!el) return;
    el.innerHTML = math!.stylesLater(html);
    for (const e of el.querySelectorAll<HTMLElement>("[data-css]")) e.style.cssText = e.dataset.css!;
  }, [html]);
  return <span className={className} ref={put} />;
}

const COMPONENTS: Components = {
  ["mz-math" as "span"]: Formula as unknown as Components["span"],
  code: ({ node: _, className, children, ...rest }) => {
    const language = /language-(\S+)/.exec(className ?? "")?.[1];
    if (language === "math") return <code>{children}</code>; // a formula whose renderer has not arrived
    return language ? <RawCode language={language} code={codeOf(children)} /> : <code {...rest}>{children}</code>;
  },
  a: ({ href, children }) => link(href, children),
  img: ({ src, alt }) => link(typeof src === "string" ? src : undefined, alt || "Picture"),
  table: ({ node: _, ...props }) => <ScrollTable className="my-3" {...props} />,
};

const REMARK = [remarkGfm, remarkMath];
const HAS_MATH = /\$[^$\n]+\$|\$\$|\\\(|\\\[/;
let math: typeof import("@/lib/markdownMath") | null = null;

/** KaTeX is larger than the rest of the page together: fetched for the first formula, which shows as its source until then. */
function useMath(text: string) {
  const [, loaded] = useState(0);
  const need = HAS_MATH.test(text);
  useEffect(() => {
    if (need && !math) void Promise.all([import("@/lib/markdownMath"), import("katex/dist/katex.min.css")]).then(([m]) => { math = m; loaded(1); }, () => {});
  }, [need]);
  return need ? math : null;
}

const Block = memo(function Block({ text, part }: { text: string; part: string }) {
  const m = useMath(text);
  return (
    <div className={`markdown markdown-part ${part}`}>
      {markdownOr(text, { children: normalizeMath(m ? m.ownMacros(text) : text), remarkPlugins: REMARK, rehypePlugins: m ? [m.rehypeKatexHtml as never] : [], components: COMPONENTS, urlTransform: safeUrl })}
    </div>
  );
});

/** Finished blocks are parsed once; only the last is parsed again as an answer streams in. */
export function GuestMarkdown({ source }: { source: string }) {
  const { settled, tail } = useMemo(() => splitMarkdownBlocks(source), [source]);
  const blocks = [...settled, tail];
  return (
    <div className="markdown-stream">
      {blocks.map((t, i) => <Block key={i} text={t} part={`${i === 0 ? "markdown-first" : ""} ${i === blocks.length - 1 ? "markdown-last" : ""}`} />)}
    </div>
  );
}

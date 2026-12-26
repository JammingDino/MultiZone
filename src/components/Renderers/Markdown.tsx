import { rehypeBarePaths } from "@/lib/scripts";
import { createContext, useContext, useLayoutEffect, useMemo, useRef, type ReactElement } from "react";
import { ScrollTable } from "./ScrollTable";
import { markdownOr } from "@/lib/markdownOr";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import { motionStep } from "@/lib/streamTick";
import { fadeSteps, rehypeReveal, type RevealUnit } from "@/lib/streamReveal";
import { defaultUrlTransform, type Components } from "react-markdown";
import { CodeBlock } from "./CodeBlock";
import { MarkdownTable } from "./DataTable";
import type { Citation } from "@/lib/citations";
import { citationPlugin } from "@/lib/remarkCitations";
import { ownMacros, rehypeKatexHtml } from "@/lib/markdownMath";
import { normalizeMath } from "@/lib/normalizeMath";
import { codeOf, plainWords, splitMarkdownBlocks } from "@/lib/markdownBlocks";
import { textOf } from "@/lib/grouping";
import type { Message } from "@/lib/types";
import { openPath } from "@/lib/tauri";
import { openSource } from "@/lib/openSource";
import { localPicture } from "@/lib/localPicture";
import { reportError } from "@/lib/reportError";
import { whenAway } from "@/lib/appActivity";
import { StillWriting } from "@/lib/useSettledValue";
import { mayLoad, showOnce, usePictureRules, webSite } from "@/lib/webPictures";
import { useApp } from "@/store/app";
import { HeldBack } from "./WebPicture";

/** http(s) links can't navigate inside the Tauri webview — route them through
 *  the OS default browser. Every other link in the app: lib/linkClicks.ts. */
function isExternal(href: unknown): href is string {
  return typeof href === "string" && /^https?:\/\//i.test(href);
}

/**
 * False in a chat a guest has written in: an answer there may say what a stranger asked it to, and a picture from
 * another site tells that site this computer's address the moment it is drawn. It is a link instead.
 */
export const RemotePictures = createContext(true);

function Picture({ src, alt, ...rest }: React.ImgHTMLAttributes<HTMLImageElement>) {
  const remote = useContext(RemotePictures);
  const rules = usePictureRules();
  // A file here can't be drawn from the page, and an answer's word is not enough to read it: a link the reader presses.
  const file = src ? localPicture(src) : null;
  if (file)
    return <button type="button" title={file} onClick={() => openSource(file)} className="text-[var(--color-accent)] underline coarse:min-h-11">{alt || file.split(/[\\/]/).pop()} (picture file)</button>;
  if (!remote && src && !/^(data|blob):/i.test(src))
    return <a href={src} target="_blank" rel="noopener noreferrer" onClick={(e) => { if (isExternal(src)) { e.preventDefault(); openPath(src).catch(reportError("Couldn't open it")); } }}>{alt || "Picture"}</a>;
  if (src && !mayLoad(src)) {
    const site = webSite(src)!;
    const ask = rules.mode === "ask";
    return (
      <HeldBack
        what={`Picture from ${site}${alt ? `: ${alt.slice(0, 80)}` : ""}`}
        onShow={ask ? () => showOnce(src) : undefined}
        onAlways={ask ? () => void useApp.getState().setAppSettings((now) => ({ webPictureSites: [...new Set([...now.webPictureSites, site])] })) : undefined}
      />
    );
  }
  return <img src={src} alt={alt} {...rest} />;
}

/** A formula (`rehypeKatexHtml`). The object is kept: React writes the HTML again for each new one, at every word that streams in. */
function Formula({ html, className }: { html: string; className: string }) {
  const inner = useMemo(() => ({ __html: html }), [html]);
  return <span className={className} dangerouslySetInnerHTML={inner} />;
}

// Defined at module level so the reference is stable across renders.
// An inline object literal here would cause ReactMarkdown to unmount/remount
// all code blocks (including MermaidBlock) on every parent re-render.
const MD_COMPONENTS: Components = {
  code(props) {
    const { children, className, ...rest } = props as any;
    const match = /language-(\S+)/.exec(className || "");
    if (!match) {
      return <code {...rest}>{children}</code>;
    }
    return (
      <CodeBlock
        language={match[1]}
        code={codeOf(children)}
      />
    );
  },
  a(props) {
    const { href } = props as { href?: string };
    return (
      <a
        {...props}
        target="_blank"
        rel="noopener noreferrer"
        onClick={(e) => {
          if (isExternal(href)) {
            e.preventDefault();
            openPath(href).catch(reportError("Couldn't open it"));
          }
        }}
      />
    );
  },
  // Sortable, filterable, copyable, and one click from being a chart (0.16.x).
  // Falls back to the plain table for anything that is not the shape GFM
  // produces.
  table: MarkdownTable,
  img: ({ node: _, ...props }) => <Picture {...props} />,
  // Their bullets and bar stand on the side the words start from (paragraphs: styles.css).
  ul: ({ node: _, ...props }) => <ul dir="auto" {...props} />,
  ol: ({ node: _, ...props }) => <ol dir="auto" {...props} />,
  blockquote: ({ node: _, ...props }) => <blockquote dir="auto" {...props} />,
  ["mz-math" as "span"]: Formula as unknown as Components["span"],
};

/**
 * The same set with an inert table, for markdown that is chrome rather than
 * conversation (`plainTables`).
 *
 * A table in an answer is data the model produced and the reader may want to
 * reorder or chart. A table in release notes is prose in columns: there is
 * nothing to sort it by, "chart this" has nothing to chart, and "ask about
 * this" would offer to paste the changelog into the composer. The toolbar is
 * not merely useless there, it is a set of wrong suggestions.
 *
 * Also module-level, for the same remount reason as `MD_COMPONENTS`.
 */
const MD_COMPONENTS_PLAIN_TABLES: Components = {
  ...MD_COMPONENTS,
  table: ({ node: _, ...props }) => <ScrollTable className="my-2" {...props} />,
};

const REMARK_PLUGINS = [remarkGfm, remarkMath];

/**
 * Parsed answers, so coming back to a chat draws it without parsing it again. React elements are plain data and can be
 * drawn any number of times; the same text always parses to the same ones. Least recently used go first.
 */
const parsed = new Map<string, ReactElement>();
let parsedChars = 0;
const PARSED_MAX = 600_000; // the latest 16 answers of the 12 chats kept read, at 3,000 characters each: an older chat is read again anyway
whenAway(() => { parsed.clear(); parsedChars = 0; }); // tens of MB of elements, worth one parse on the way back

function parseOnce(text: string, plainTables: boolean, passing = false): ReactElement {
  const key = (plainTables ? "p" : "m") + text;
  let el = parsed.get(key);
  if (el) parsed.delete(key); // put back below, as the latest used
  else {
    el = parse(text, REMARK_PLUGINS, [rehypeKatexHtml, rehypeBarePaths], plainTables);
    if (passing) return el;
    parsedChars += key.length;
  }
  parsed.set(key, el);
  for (const old of parsed.keys()) {
    if (parsedChars <= PARSED_MAX || old === key) break;
    parsed.delete(old);
    parsedChars -= old.length;
  }
  return el;
}

/**
 * Parses a chat's latest answers ahead of drawing them, one per task so a click is never kept waiting behind it: the
 * sidebar starts this while the mouse button is going down, and the click then draws from the cache. Same split and
 * same text as `StreamingMarkdown` (answers with citations take another path and are not parsed here).
 */
export function warmMarkdown(messages: Message[], latest = 16): void {
  const texts = messages.filter((m) => m.role === "assistant").slice(-latest).reverse().map(textOf).filter((t) => t.trim());
  const next = () => {
    const text = texts.shift();
    if (text === undefined) return;
    const { settled, tail } = splitMarkdownBlocks(text);
    for (const g of [...settled, tail]) parseOnce(normalizeMath(ownMacros(g)), false);
    setTimeout(next);
  };
  setTimeout(next);
}

/** react-markdown as the plain function it is (no hooks), so its answer can be kept. */
const parse = (text: string, remarkPlugins: unknown[], rehypePlugins: unknown[], plainTables: boolean) =>
  markdownOr(text, {
    children: text,
    remarkPlugins: remarkPlugins as never,
    rehypePlugins: rehypePlugins as never,
    components: plainTables ? MD_COMPONENTS_PLAIN_TABLES : MD_COMPONENTS,
    // `file://` and `C:\` pictures would be emptied as unknown schemes before `Picture` could offer them as files.
    urlTransform: (url, key) => (key === "src" && localPicture(url) ? url : defaultUrlTransform(url)),
  });

/**
 * A paragraph of plain words still being written: what the parser would make of it, without parsing it, and the new words
 * added to the text that is there. Given the whole text again the browser would shape and break every line of it anew.
 */
function Words({ text }: { text: string }) {
  const p = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    const was = p.current!.firstChild as Text | null;
    if (was && text.startsWith(was.data)) was.appendData(text.slice(was.data.length));
    else p.current!.textContent = text;
  }, [text]);
  return <p ref={p} />;
}

/** A streaming group's reveal animation — see lib/streamReveal.ts. */
export type Reveal = { unit: RevealUnit; animation: string; ms: number };

export function Markdown({
  source,
  citations,
  part,
  className = "",
  fontSize,
  plainTables = false,
  reveal,
  passing = false,
}: {
  source: string;
  citations?: Citation[];
  /** One group of a document split across several renderers (StreamingMarkdown):
   *  the first/last-child margin reset belongs to the document, not the group. */
  part?: true | "first" | "last";
  /** Extra classes on the wrapper — for markdown rendered outside the thread. */
  className?: string;
  /** Overrides the message font size. Markdown shown in a panel rather than in
   *  the conversation (release notes, say) is chrome, and should be sized like
   *  the chrome around it rather than tracking the reader's message size. */
  fontSize?: string;
  /** Render tables as plain tables — see `MD_COMPONENTS_PLAIN_TABLES`. Set for
   *  the same markdown that sets `fontSize`: chrome, not conversation. */
  plainTables?: boolean;
  /** Animate text as it appears: set only while this group is still streaming. */
  reveal?: Reveal;
  /** Still being written: the next words make another text of it, so this one is not worth keeping parsed. */
  passing?: boolean;
}) {
  // Normalize \[…\] / \(…\) and inline $$…$$ into the delimiter forms remark-math
  // renders correctly, so display equations become centered blocks instead of
  // being squeezed inline. Memoized so streaming re-renders don't repeat the work.
  // Reveal spans exist only while streaming, and citations belong to one message: only plain text is worth keeping.
  // Letters that grow do it each from its own place, so there a whole word is not one.
  const unit = reveal?.unit === "adaptive" && reveal.animation === "grow" ? "char" : reveal?.unit;
  const seen = useRef(new Map<string, boolean>());
  const body = useMemo(() => {
    if (!unit) seen.current.clear();
    const text = normalizeMath(ownMacros(source));
    if (!unit && !citations?.length) return passing && plainWords(text) ? <Words text={text} /> : parseOnce(text, plainTables, passing);
    return parse(
      text,
      citations?.length ? [...REMARK_PLUGINS, citationPlugin(citations)] : REMARK_PLUGINS,
      unit ? [rehypeKatexHtml, rehypeBarePaths, [rehypeReveal, { unit, seen: seen.current, whole: /\s$/.test(source) }]] : [rehypeKatexHtml, rehypeBarePaths],
      plainTables,
    );
  }, [source, citations, unit, plainTables]); // not `passing`: the same text once it is done needs no other parse

  // File citation markers carry `data-source-path` (see remarkCitations). They
  // are rendered deep inside remark's output, so the click is delegated from
  // the container rather than threaded through a component override.
  function onClick(e: React.MouseEvent<HTMLDivElement>) {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-source-path]");
    const path = el?.dataset.sourcePath;
    if (!path) return;
    e.preventDefault();
    openSource(path);
  }

  return (
    <StillWriting.Provider value={passing}>
    <div
      className={`${part ? `markdown markdown-part${part === true ? "" : ` markdown-${part}`}` : "markdown"}${className ? ` ${className}` : ""}`}
      style={{
        fontSize: fontSize ?? "var(--font-size-message, 14px)",
        ...(reveal ? { ["--mz-tok-ms" as string]: `${reveal.ms}ms`, ["--mz-tok-ease" as string]: fadeSteps(reveal.ms, motionStep()) } : {}),
      }}
      data-reveal={reveal?.animation}
      onClick={onClick}
    >
      {body}
    </div>
    </StillWriting.Provider>
  );
}

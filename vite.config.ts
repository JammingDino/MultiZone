import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { viteStaticCopy } from "vite-plugin-static-copy";
import path from "path";
import { patchTrellis } from "./scripts/trellis-patch";
import { cssBuckets } from "./scripts/css-buckets";
import { startBudget } from "./scripts/start-size";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  // Served as it is in dev, so the plugin below sees it there too.
  optimizeDeps: { exclude: ["@danfessler/trellis"] },
  plugins: [
    {
      name: "trellis-patch",
      transform: (code: string, id: string) => (id.split("?")[0].endsWith("/@danfessler/trellis/dist/index.js") ? { code: patchTrellis(code), map: null } : undefined),
    },
    {
      // micromark-extension-math imports KaTeX for an HTML output nobody here uses: without this the bare import stays, and
      // a shared chat's guest page loads all of KaTeX with no maths on it.
      name: "katex-only-where-used",
      transform: (code: string, id: string) => (id.split("?")[0].endsWith("/katex/dist/katex.mjs") ? { code, map: null, moduleSideEffects: false } : undefined),
    },
    {
      // Every web view we run in reads woff2; the same fonts again as woff and ttf were 0.8 MB nobody loads.
      name: "katex-woff2-only",
      enforce: "pre" as const,
      transform: (code: string, id: string) => (id.split("?")[0].endsWith("/katex/dist/katex.min.css") ? { code: code.replace(/,url\([^)]*\) format\("(?:woff|truetype)"\)/g, ""), map: null } : undefined),
    },
    {
      // react-dom/server is two renderers; export only writes static markup, and the streaming one was as big again.
      name: "react-dom-server-legacy-only",
      enforce: "pre" as const,
      transform: (code: string, id: string) => (id.split("?")[0].endsWith("/react-dom/server.browser.js") ? { code: code.replace(/s = require\([^)]*\)/g, "s = {}"), map: null } : undefined),
    },
    react(),
    tailwindcss(),
    startBudget(),
    viteStaticCopy({
      targets: [
        {
          src: "node_modules/pdfjs-dist/build/pdf.worker.min.mjs",
          dest: ".",
        },
      ],
    }),
  ],
  css: { postcss: { plugins: [cssBuckets] } },
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  clearScreen: false,
  build: {
    // The app's own entry is ~1.7 MB; mermaid, which used to set this at 3.5 MB,
    // now loads per diagram type in chunks well under it. Just above the entry,
    // so a genuinely new oversized chunk still warns.
    chunkSizeWarningLimit: 2000,
    rollupOptions: {
      // The app, and the guest pages of a shared board and chat (docs/LIVE_SHARING.md), which the API serves at /guest/board and /guest.
      input: { main: path.resolve(__dirname, "index.html"), guestBoard: path.resolve(__dirname, "guest-board.html"), guestChat: path.resolve(__dirname, "guest-chat.html") },
      output: {
        // Split heavy vendor libraries into their own chunks so the main
        // bundle stays well under the chunk-size warning threshold and these
        // rarely-changing deps cache independently.
        //
        // katex is a shared leaf: both the markdown/content ecosystem (via
        // rehype-katex) and mermaid depend on it. Isolating it in its own
        // chunk that everyone imports one-way keeps the dependency graph
        // acyclic: it imports "content" (the hast/unist web rehype-katex
        // uses), which never imports it back. markdown + syntax highlighting
        // are coupled enough to share the "content" chunk.
        manualChunks(id: string) {
          // Vite's own loader goes where the first importer is put: in "content", src/boot.ts waited for all of it.
          if (id.includes("vite/preload-helper")) return "load";
          if (!id.includes("node_modules")) return;
          // pdfjs and mermaid are not listed: both are dynamic imports now
          // (lib/pdf.ts, MermaidBlock.tsx), loaded on the first PDF or diagram.
          // A manual chunk for either pulled the modules mermaid shares with
          // the app into that chunk, and with them the whole 2.9 MB into the
          // startup preload list.
          // rehype-katex too: from "content" it would bring KaTeX to a guest's page that has no maths on it.
          if (id.includes("/katex/") || id.includes("/rehype-katex/")) return "katex";
          // Prism grammars load per language (PrismAsyncLight). Matching them
          // below as "refractor" would fold all ~300 back into the startup chunk.
          if (id.includes("/refractor/lang/") || id.includes("/async-languages/")) return;
          if (
            id.includes("react-markdown") ||
            id.includes("remark") ||
            id.includes("rehype") ||
            id.includes("micromark") ||
            id.includes("mdast") ||
            id.includes("hast") ||
            id.includes("unist") ||
            id.includes("unified") ||
            id.includes("react-syntax-highlighter") ||
            id.includes("refractor") ||
            id.includes("highlight.js") ||
            id.includes("lowlight") ||
            id.includes("prismjs")
          )
            return "content";
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));

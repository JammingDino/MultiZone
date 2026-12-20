// Builds a design prototype (src/prototypes/<name>/index.html) into one self-contained HTML file, for a review page.
// The prototype uses the app's own components and styles, so the design that is chosen is already the code.
//   node scripts/build-prototype.mjs board-add /path/to/out.html
import { build } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const [name, out] = process.argv.slice(2);
if (!name || !out) { console.error("usage: build-prototype.mjs <name> <out.html>"); process.exit(2); }
const repo = path.resolve(import.meta.dirname, ".."), root = path.join(repo, "src/prototypes", name);
const dist = mkdtempSync(path.join(tmpdir(), "mz-proto-"));
try {
  // Built from the repo root, so Tailwind scans the app's components too, not just the prototype's folder.
  await build({
    configFile: false, root: repo, base: "./", logLevel: "warn",
    plugins: [react(), tailwindcss()],
    resolve: { alias: { "@": path.join(repo, "src") } },
    build: { outDir: dist, emptyOutDir: true, minify: process.env.MZ_PROTO_DEBUG ? false : "esbuild", // MZ_PROTO_DEBUG=1 for readable stacks
            assetsInlineLimit: 1e9, cssCodeSplit: false, modulePreload: false, rollupOptions: { input: path.join(root, "index.html"), output: { inlineDynamicImports: true } } },
  });
  const files = readdirSync(path.join(dist, "assets")), read = (ext) => files.filter((f) => f.endsWith(ext)).map((f) => readFileSync(path.join(dist, "assets", f), "utf8")).join("\n");
  const title = readFileSync(path.join(root, "index.html"), "utf8").match(/<title>(.*?)<\/title>/)?.[1] ?? name;
  // The artifact page wraps this in its own <html>/<head>, so only what goes inside <body> is written.
  // U+FFFD written as its escape: a library holds it literally (in strings and patterns), and the artifact upload refuses it.
  const js = read(".js").replace(/<\/script/gi, "<\\/script").replaceAll("\uFFFD", "\\uFFFD");
  writeFileSync(out, `<title>${title}</title>\n<style>${read(".css")}</style>\n<div id="root"></div>\n<script type="module">${js}</script>\n`);
  console.log(`${out}: ${(statSync(out).size / 1024).toFixed(0)} KB`);
} finally { rmSync(dist, { recursive: true, force: true }); }

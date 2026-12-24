// Printing (and so "Save as PDF"): a page's own print() does nothing in the Mac's window or the phone app, so there the page
// is handed to this device's shell, whole; on the phone it is laid out for paper-sized pages.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const ANDROID = "Mozilla/5.0 (Linux; Android 15; SM-S921B; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/131.0.0.0 Mobile Safari/537.36";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)";
const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/** The module as a window with this user agent loads it, in the app's shell or a browser. `paired`: a phone on its computer. */
async function load(entry, { ua, shell = true, paired = false, refuse }) {
  const calls = [];
  const store = paired ? {
    "multizone.phoneMode": "computer", "multizone.remote.activeConnection": '"d"',
    "multizone.remote.connections": JSON.stringify([{ id: "d", baseUrl: "http://pc:8765", token: "t", deviceName: "Phone", label: "pc", lastUsedAt: 1 }]),
  } : {};
  const listen = () => {};
  Object.defineProperty(globalThis, "navigator", { value: { userAgent: ua, platform: "", language: "en" }, configurable: true });
  globalThis.localStorage = { getItem: (k) => store[k] ?? null, setItem: listen, removeItem: listen };
  globalThis.location = { hash: "", search: "", protocol: "http:", port: "", origin: "http://tauri.localhost", pathname: "/" };
  globalThis.document = { compatMode: "CSS1Compat", addEventListener: listen, visibilityState: "visible", hasFocus: () => true, documentElement: { classList: { contains: () => false }, style: {}, toggleAttribute: listen } };
  globalThis.window = globalThis;
  globalThis.addEventListener = listen;
  globalThis.matchMedia = () => ({ matches: false, addEventListener: listen });
  globalThis.MessageChannel = class { port1 = {}; port2 = { postMessage: listen }; }; // React's: a real one keeps the test running for ever
  globalThis.isTauri = shell;
  if (shell) globalThis.__TAURI_INTERNALS__ = { invoke: async (cmd, args) => { calls.push([cmd, args]); if (refuse) throw refuse; } };
  else delete globalThis.__TAURI_INTERNALS__;
  globalThis.fetch = async () => { throw new Error("nothing here is asked of a computer"); };
  const { outputFiles } = await build({
    stdin: { contents: entry, resolveDir: root, loader: "ts" }, bundle: true, write: false, format: "esm", conditions: ["worker"], loader: { ".css": "empty" },
    alias: { "@": root + "src" }, define: { "import.meta.env.DEV": "false", "process.env.NODE_ENV": '"production"' }, external: ["mermaid", "function-plot"], logLevel: "silent",
  });
  // Its own copy each time: what a module reads as it loads (the shell, the pairing) is what differs here.
  return { m: await import("data:text/javascript;base64," + Buffer.from(`${outputFiles[0].text}\n// ${Math.random()}`).toString("base64")), calls };
}

test("who can print a page itself", async () => {
  for (const [where, works] of [
    [{ ua: WINDOWS }, true], [{ ua: MAC }, false], [{ ua: ANDROID }, false], [{ ua: ANDROID, paired: true }, false],
    [{ ua: MAC, shell: false }, true], [{ ua: ANDROID, shell: false }, true], // a browser tab, the computer's or a phone's
  ]) {
    const { m } = await load(`export { pagePrintWorks } from "@/lib/tauri"; export { isRemote } from "@/lib/remote/transport"`, where);
    assert.equal(m.isRemote(), !!where.paired);
    assert.equal(m.pagePrintWorks(), works, JSON.stringify(where));
  }
});

const DATA = {
  chat: { id: "c", title: "Tides & moons", createdAt: 0 }, subchats: [], events: [], zonesById: {}, tagNames: [], zoneName: null, zoneModel: null, projectName: null,
  messages: [{ id: "m", chatId: "c", role: "user", content: JSON.stringify([{ type: "text", text: "# Why two tides?" }]), createdAt: 1 }],
};
const CHAT = `export { exportChatPdf } from "@/lib/export"`;
const THEME = { mode: "light", accent: "#2f80ed", fontFamily: null };

test("a phone hands the chat to its own print screen, in pages, paired or not", async () => {
  for (const paired of [false, true]) {
    const { m, calls } = await load(CHAT, { ua: ANDROID, paired });
    await m.exportChatPdf(DATA, THEME);
    const printed = calls.filter(([c]) => c === "print_html");
    assert.equal(printed.length, 1);
    const { html, title } = printed[0][1];
    assert.equal(title, "Tides & moons");
    assert.match(html, /Why two tides\?/);
    assert.match(html, /@page \{ margin: 12mm;[\s\S]*<\/head>/);
    assert.doesNotMatch(html, /<script|<link/);
  }
});

test("a chart, a formula and Arabic in an answer print as in the chat, and each answer's footnotes are its own", async () => {
  const { m } = await load(`export { buildChatPrintHtml } from "@/lib/export"`, { ua: WINDOWS });
  globalThis.document.styleSheets = [];
  const answer = (id) => ({ id, chatId: "c", role: "assistant", createdAt: 2, content: JSON.stringify([{ type: "text", text:
    'Rain[^1] is $\\frac{1}{2}$\n\n```chart\n{"type":"line","labels":["Mon","Tue"],"series":[{"name":"mm","values":[1,5]}]}\n```\n\n- نقطة\n\n```js\nlet x = "$1$"\n```\n\n[^1]: Counted.' }]) });
  const html = await m.buildChatPrintHtml({ ...DATA, messages: [...DATA.messages, answer("a"), answer("b")] }, THEME);
  assert.equal(html.match(/<div class="chart"><svg/g).length, 2);
  assert.equal(html.match(/<span class="katex">/g).length, 2);
  assert.doesNotMatch(html, /language-chart|\$\\frac/);
  assert.match(html, /<ul dir="auto">/);
  assert.match(html, /<pre><code class="language-js">let x = &quot;\$1\$&quot;/);
  const notes = [...html.matchAll(/<li id="([^"]+)"/g)].map((x) => x[1]);
  assert.equal(new Set(notes).size, 2, notes.join());
});

test("a phone that cannot print says so to the caller", async () => {
  const { m } = await load(CHAT, { ua: ANDROID, refuse: "this phone has no printing, so it cannot make a PDF" });
  await assert.rejects(m.exportChatPdf(DATA, THEME), (e) => /no printing/.test(String(e)));
});

test("a sheet carries its maths fonts, and only those are fetched", async () => {
  const { m } = await load(`export { inlineFonts } from "@/lib/printPage"`, { ua: ANDROID });
  const asked = [];
  const out = await m.inlineFonts(
    `@font-face{font-family:K;src:url(/a/K.woff2) format("woff2"),url(/a/K.woff) format("woff")}.x{background:url("bg.png")}@font-face{src:url('K2.woff2')}.y{src:url(/a/K.woff2)}`,
    async (u) => (asked.push(u), `data:font/woff2;base64,${btoa(u)}`),
  );
  assert.deepEqual(asked, ["/a/K.woff2", "K2.woff2"]);
  assert.equal(out.match(/data:font/g).length, 3);
  assert.ok(out.includes('url("bg.png")') && !/url\([^)]*K2?\.woff2/.test(out));
});

test("the Android side answers what Rust calls", () => {
  const kt = readFileSync(root + "src-tauri/gen/android/app/src/main/java/com/multizone/desktop/PrintPlugin.kt", "utf8");
  const rs = readFileSync(root + "src-tauri/src/preview.rs", "utf8"), mobile = readFileSync(root + "src-tauri/src/mobile.rs", "utf8");
  assert.ok(rs.includes('"PrintPlugin"') && rs.includes('"print"') && mobile.includes("crate::preview::plugin()"));
  assert.ok(/fun print\(invoke: Invoke\)/.test(kt) && kt.includes("javaScriptEnabled = false"));
});

test("a chat too long for one PDF page is cut into even ones, each one a reader can open", async () => {
  const { m } = await load(`export { pageCss } from "@/lib/export";`, { ua: WINDOWS });
  const tall = (px) => Number(/820px (\d+)px/.exec(m.pageCss(px))[1]);
  assert.equal(tall(5000), 5002);
  assert.doesNotMatch(m.pageCss(5000), /break-/);
  for (const px of [19_199, 21_000, 104_000]) {
    assert.ok(tall(px) <= 19_200, `${px}`);
    assert.match(m.pageCss(px), /break-inside: avoid/);
    assert.ok(tall(px) * Math.ceil(px / (19_200 * 0.95)) >= px);
  }
});

test("the window loads a file by the link it is given, and has none for one it can't open", async () => {
  const { m } = await load(`export { previewUrl } from "@/lib/tauri";`, { ua: MAC });
  const asked = [];
  let link = "tok/site/my%20report.html";
  Object.assign(globalThis.__TAURI_INTERNALS__, { convertFileSrc: (p, s) => `${s}://localhost/${encodeURIComponent(p)}`, invoke: async (cmd, args) => { asked.push([cmd, args]); return link; } });
  assert.equal(await m.previewUrl("/p/site/my report.html", "/p"), "mzfile://localhost/tok/site/my%20report.html");
  assert.deepEqual(asked, [["allow_preview", { path: "/p/site/my report.html", project: "/p" }]]);
  link = null;
  assert.equal(await m.previewUrl("/p/gone.html"), null);
});

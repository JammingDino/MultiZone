// Settings search (0.21): the index is read from the tabs, so it cannot drift
// from them; the matcher finds a setting by its name, its words or its options.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { OUTPUT, generate } from "./gen-settings-index.mjs";
import { SETTINGS_INDEX } from "../src/lib/settingsIndex.generated.ts";
import { detailScore, fuzzyMatch, groupByTab, headingMatch, markRuns, namedScore, scoreSetting, searchSettings, wordPrefixAt } from "../src/lib/settingsSearch.ts";

test("the checked-in settings index matches the Settings tabs", () => {
  assert.equal(readFileSync(OUTPUT, "utf8"), generate(), `${OUTPUT} is stale — run: node scripts/gen-settings-index.mjs`);
});

test("the index reaches sections in other files, nested components and Advanced", () => {
  const find = (tab, heading) => SETTINGS_INDEX.find((e) => e.tab === tab && e.heading === heading);
  assert.ok(find("chat", "Clicking a chat"));
  assert.ok(find("remote", "Pair a device"), "RemoteAccess.tsx, rendered by RemoteTab");
  assert.equal(find("appearance", "Font and text size")?.advanced, true);
  assert.equal(find("appearance", "Theme")?.advanced, undefined);
  assert.ok(find("chat", "Clicking a chat").keywords.includes("Opens a new tab"), "option labels are keywords");
  assert.ok(!SETTINGS_INDEX.some((e) => e.heading === "Install"), "a heading about a dynamic name is left out");
});

test("the words people search for reach their section (audit 0.23.2)", () => {
  const top = (q) => searchSettings(SETTINGS_INDEX, q)[0]?.entry.heading;
  assert.equal(top("font size"), "Font and text size");
  assert.equal(top("idle"), "Chat locks");
  // replyGuard (0.23.3) had no switch in Settings until bug sweep 5.
  assert.equal(top("looping reply"), "When a step goes wrong");
  // A page's own word for a thing comes before a page that only mentions it.
  for (const q of ["schedule", "schedules", "scheduled"]) assert.equal(top(q), "Automations", q);
  assert.equal(top("compete"), "Sub-agents");
  assert.equal(top("tray"), "The window");
  assert.equal(top("drawing"), "Pen");
});

test("fuzzyMatch is a subsequence match that prefers word starts", () => {
  assert.deepEqual(fuzzyMatch("nwc", "New chat")?.indices, [0, 2, 4]);
  assert.equal(fuzzyMatch("xyz", "New chat"), null);
  assert.ok(fuzzyMatch("chat", "New chat").score < fuzzyMatch("chat", "Show / hide the sidebar in a chat").score);
});

test("wordPrefixAt only matches at the start of a word", () => {
  assert.equal(wordPrefixAt("tab", "Opens a new tab"), 12);
  assert.equal(wordPrefixAt("ab", "Opens a new tab"), -1);
  assert.equal(wordPrefixAt("NEW", "Opens a new tab"), 8);
});

const INDEX = [
  { tab: "chat", tabLabel: "Chat", heading: "Clicking a chat", description: "In the sidebar and search.", keywords: ["Opens a new tab", "Replaces the current tab"] },
  { tab: "chat", tabLabel: "Chat", heading: "Send key", description: "", keywords: ["Enter", "Ctrl+Enter"] },
  { tab: "appearance", tabLabel: "Appearance", heading: "Typography", description: "", keywords: ["Font"], advanced: true },
];

test("a heading matches loosely, other words by word prefix", () => {
  assert.equal(searchSettings(INDEX, "clk")[0].entry.heading, "Clicking a chat");
  const hit = searchSettings(INDEX, "new tab")[0];
  assert.equal(hit.entry.heading, "Clicking a chat");
  assert.equal(hit.detail, "Opens a new tab");
  assert.deepEqual(hit.detailMarks, [8, 9, 10, 12, 13, 14]);
  assert.equal(searchSettings(INDEX, "font")[0].entry.heading, "Typography");
  assert.deepEqual(searchSettings(INDEX, "  "), []);
  assert.deepEqual(searchSettings(INDEX, "zzz"), []);
});

test("a heading match has to read like an abbreviation, not letters strewn across it", () => {
  assert.deepEqual(headingMatch("chat", "Clicking a chat")?.indices, [11, 12, 13, 14], "not the leftmost c");
  assert.ok(headingMatch("lgt dark", "Light or dark"));
  assert.equal(headingMatch("tray", "Typography"), null);
  assert.equal(headingMatch("font", "File checkpoints"), null);
  // The command palette's rows and their second lines go by it too.
  assert.equal(headingMatch("compost", "Record a meeting: transcript with speakers, decisions and to-dos on a board"), null);
  for (const [q, label] of [["nwc", "New chat"], ["zonlib", "Zone library"], ["gpt5", "gpt-5.6"]]) assert.ok(headingMatch(q, label), q);
  assert.equal(scoreSetting(INDEX[2], "font") !== null, true, "found by keyword instead");
});

test("a long detail line is cut to show its mark", () => {
  const long = { tab: "x", tabLabel: "X", heading: "Thing", description: "word ".repeat(20) + "needle at the end", keywords: [] };
  const hit = searchSettings([long], "needle")[0];
  assert.ok(hit.detail.startsWith("…"));
  assert.equal(hit.detail.slice(hit.detailMarks[0], hit.detailMarks[0] + 6), "needle");
});

test("a heading hit outranks a keyword hit", () => {
  const hits = searchSettings(INDEX, "enter");
  assert.equal(hits.length, 1);
  assert.equal(hits[0].entry.heading, "Send key");
  const both = searchSettings([...INDEX, { tab: "voice", tabLabel: "Dictation", heading: "Enter to send", description: "", keywords: [] }], "enter");
  assert.equal(both[0].entry.heading, "Enter to send");
});

test("hits group by tab, best tab first, and marks become runs", () => {
  const groups = groupByTab(searchSettings(INDEX, "t"));
  assert.ok(groups.length >= 2);
  assert.deepEqual(new Set(groups.map((g) => g.tab)).size, groups.length);
  assert.deepEqual(markRuns("Send key", [0, 1, 5]), [
    { text: "Se", hit: true },
    { text: "nd ", hit: false },
    { text: "k", hit: true },
    { text: "ey", hit: false },
  ]);
});

test("words the labels no longer show still find their setting (R7)", () => {
  const has = (q, heading) => searchSettings(SETTINGS_INDEX, q).some((h) => h.entry.heading === heading);
  assert.ok(has("searxng", "Web search"));
  assert.ok(has("palm", "One finger"));
  assert.ok(has("telemetry", "Privacy"));
  assert.ok(has("catch up", "Automations"));
  assert.ok(has("winner", "Sub-agents"));
  assert.ok(has("funnel", "Live sharing"));
  assert.ok(has("cat -n", "Reading files"));
});

test("old names still find their section after the rewording", () => {
  const finds = (q, tab) => searchSettings(SETTINGS_INDEX, q).some((h) => h.entry.tab === tab);
  for (const [q, tab] of [
    ["max task length", "agents"], ["session token limit", "agents"], ["silent provider", "agents"], ["connector catalog", "mcp"],
    ["fast ink", "boards"], ["no zoom pad", "boards"], ["stop mirroring", "data"], ["replace the entire input field", "voice"],
  ]) assert.ok(finds(q, tab), `"${q}" finds nothing under ${tab}`);
});

// A "Settings → Page → Section" written anywhere a person or a model reads it must exist.
const root = new URL("../", import.meta.url);
const read = (f) => readFileSync(new URL(f, root), "utf8");
const under = (dir, ext) => readdirSync(new URL(dir, root), { recursive: true }).filter((f) => ext.test(f)).map((f) => `${dir}/${f}`);
const GUIDES = ["README.md", ..."TRIGGERS GOALS SANDBOX LIVE_SHARING NOTEBOOK PRIVACY WEB_APP GOOGLE PACKS CONNECTIVITY PHONE_STANDALONE RELEASE_TESTS TEST_CHECKLIST".split(" ").map((n) => `docs/${n}.md`)];
const TEXTS = [...GUIDES, ...under("src", /\.(tsx?|md)$/).filter((f) => !f.endsWith(".generated.ts")), ...under("src-tauri/src", /\.rs$/)];
const PAGES = Object.fromEntries([...read("src/components/Settings/SettingsModal.tsx").match(/const TAB_LABELS[^{]*\{([^}]*)\}/)[1].matchAll(/(\w+): "([^"]+)"/g)].map((m) => [m[2], m[1]]));
const ARROW = String.raw`(?:\s*(?:→|▸|›|->)\s*| > )`; // a bare ">" is a type, not a path

const startsWithName = (text, names) => names.find((n) => text.startsWith(n) && !/^\w/.test(text.slice(n.length)));

test("every Settings path in the app and the guides exists", () => {
  const wrong = [];
  for (const file of TEXTS) {
    read(file).replaceAll("&amp;", "&").split("\n").forEach((own, i, lines) => {
      const line = `${own} ${lines[i + 1]?.trimStart() ?? ""}`; // a path may wrap
      if (/^\s*(\/\/|\/\*|\*(?!\*)|\{\/\*)/.test(line) && !file.endsWith(".md")) return; // comments
      for (const m of line.matchAll(new RegExp(`Settings\\*{0,2}${ARROW}\\*{0,2}`, "g"))) {
        if (m.index >= own.length) continue;
        let rest = line.slice(m.index + m[0].length);
        if (/^[$<{(…]/.test(rest) || line.slice(0, m.index).endsWith("Windows ")) continue; // built from the real names, or Windows' own Settings
        const page = startsWithName(rest, Object.keys(PAGES));
        const at = `${file}:${i + 1}: ${line.slice(m.index, m.index + 70)}`;
        if (!page) { wrong.push(at); continue; }
        const next = rest.slice(page.length).match(new RegExp(`^\\*{0,2}${ARROW}\\*{0,2}(?=[A-Z])`)); // "→ add one" is an action
        if (!next) continue;
        rest = rest.slice(page.length + next[0].length);
        const headings = SETTINGS_INDEX.filter((e) => e.tab === PAGES[page]).flatMap((e) => [e.heading, e.heading.replace(/ \(.*\)$/, "")]);
        if (headings.length && !startsWithName(rest, headings)) wrong.push(at);
      }
    });
  }
  assert.deepEqual(wrong, []);
});

test("the palette puts a board's exact name before a chat that begins with it, and New goal and New chat before part of a name", () => {
  const board = (q, name) => namedScore(q, `Open board: ${name}`, name);
  assert.ok(board("board 1041", "Board 1041") < namedScore("board 1041", "Board 1041 · shared board"));
  assert.ok(namedScore("goal", "New goal…") < board("goal", "Goals") && namedScore("chat", "New chat") < board("chat", "Chat ideas"));
  assert.ok(board("goals", "Goals") < namedScore("goals", "Goals for the year"));
  assert.equal(board("xyz", "Plans"), null);
});

test("in the palette a word typed whole comes before its letters scattered over another row (T495)", () => {
  const chat = namedScore("peas", "How to store the dried peas from the shed");
  assert.ok(chat < detailScore("peas", "Paste a share link to draw on someone's board live"));
  assert.ok(chat < namedScore("peas", "Help: The agent's browser"));
  assert.ok(namedScore("compete", "Help: Compete") < namedScore("compete", "Compare the shed roof"));
  assert.ok(namedScore("nwc", "New chat") < namedScore("nwc", "New chat in Everyday")); // letters alone still find it, the shortest first
  // A setting of that name, and what does the thing, stay first.
  const setting = (q, heading) => headingMatch(q, heading).score + 4.5;
  assert.ok(setting("appearance", "Appearance") < namedScore("appearance", "Change the appearance of a map"));
  assert.ok(namedScore("notebook", "New notebook") < namedScore("notebook", "Ideas for the notebook"));
  assert.ok(detailScore("gpt5", "gpt-5 mini") !== null); // letters over a model's name still find its zone
});

test("an accent stored as one character or two matches both ways, and the marks stay on their letters", () => {
  const one = "Caf\u00e9 notes", two = "Cafe\u0301 notes";
  for (const q of ["caf\u00e9 n", "cafe\u0301 n"]) for (const t of [one, two]) assert.ok(headingMatch(q, t) && fuzzyMatch(q, t), `${q} / ${t}`);
  const hit = (q, t) => markRuns(t, headingMatch(q, t).indices).filter((r) => r.hit).map((r) => r.text);
  assert.deepEqual(hit("notes", two), ["notes"]);
  assert.deepEqual(hit("caf\u00e9", two), ["Cafe\u0301"]);
  assert.equal(wordPrefixAt("notes", two), two.indexOf("notes"));
  assert.ok(namedScore("caf\u00e9", "Open board: " + two, two) !== null);
});

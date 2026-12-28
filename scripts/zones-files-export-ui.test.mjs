// Zones, files, exports and the home page (T308). Source checks where the code is a component:
// the behaviour itself was checked in a browser, old code against new.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { seriesColor } from "../src/lib/chart.ts";
import { safeColour } from "../src/lib/color.ts";
import { closeFence, fileSlug, yamlValue } from "../src/lib/exportText.ts";
import { indentGuides } from "../src/lib/indentGuides.ts";
import { groupMessages } from "../src/lib/grouping.ts";
import { parse } from "../src/lib/zoneGuestSandbox.ts";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const form = src("components/Zones/ZoneForm.tsx");
const library = src("components/Zones/ZoneLibrary.tsx");

test("tool settings typed as text reach the zone only once they read as settings", () => {
  for (const half of ['{"read_only": tr', "null", "5", "[1]", "{"]) assert.equal(parse(half), null, half);
  assert.deepEqual(parse('{"read_only": true}'), { read_only: true });
  assert.match(form, /setRawText\(e\.target\.value\); if \(parseToolConfig\(e\.target\.value\)\) takeToolConfig\(e\.target\.value\);/);
  assert.match(form, /rawOpen && rawBad && \(\s*<p role="status"/);
});

test("an editor whose name was cleared gets it back, or nothing else typed there would be saved", () => {
  assert.match(form, /if \(zone && !name\.trim\(\)\) setName\(zone\.name\)/);
  const projects = src("components/Projects/ProjectsPanel.tsx");
  assert.match(projects, /if \(project && !name\.trim\(\)\) setName\(project\.name\)/);
  assert.match(projects, /if \(tag && !name\.trim\(\)\) setName\(tag\.name\)/);
  assert.match(src("components/Settings/tabs/SkillsTab.tsx"), /if \(skill && !name\.trim\(\)\) setName\(skill\.name\)/);
});

test("a new zone being filled in is not reset when the providers are read again, and a slow model list is dropped", () => {
  assert.match(form, /\}, \[zone\?\.id, zone\?\.updatedAt\]\);/);
  assert.match(form, /\.then\(\(list\) => \{ if \(live\) \{ setModels\(list\)/);
});

test("written instructions are not replaced without asking, by a template or by the library", () => {
  assert.match(form, /await askTemplate\([\s\S]{0,200}\)\)\) return;\s*setSystemPrompt\(tpl\.prompt\)/);
  assert.match(library, /await ask\(\{ name: z\.name, action: "Update"[\s\S]{0,200}\)\)\) return;/);
  assert.match(library, /await updateFromLibrary\(z, e\)/); // what it keeps: change-zone.test.mjs
});

const viewer = src("components/Workspace/FileViewer.tsx");

test("indent guides: a blank run takes the shallower side, and a long one is quick", () => {
  assert.equal(indentGuides("a\n    b\n\n\n  c\n\n"), "\n│ │ \n│ \n│ \n│ \n\n");
  const from = process.cpuUsage(); // work done, not time passed: a busy Mac waits without working
  indentGuides("a" + "\n".repeat(200_000) + "b");
  const used = process.cpuUsage(from);
  assert.ok((used.user + used.system) / 1000 < 1000);
});

test("the file editor: Tab keeps undo and works on Windows line ends, and reading again reloads a preview", () => {
  assert.match(viewer, /execCommand\("insertText", false, " "\.repeat\(INDENT\)\)/);
  assert.match(viewer, /\.then\(asTyped\)/);
  assert.match(viewer, /setVersion\(\(v\) => v \+ 1\);\s*load\(\);/);
});

test("a PDF page far from the view gives its memory back", () => {
  assert.match(viewer, /if \(!near\) \{ canvas\.width = canvas\.height = 0; drawn\.current = false; return; \}/);
});

test("a colour put into a chart or an export is a colour and nothing else", () => {
  for (const c of ["#4f9cf9", "#abc", "tomato", "rgb(1, 2, 3)", "hsl(120 50% 40% / .5)"]) assert.equal(safeColour(c), c);
  for (const c of ['red" x="1', "red;top:0", "a<b", "url(//x)", "", null]) assert.equal(safeColour(c), null);
  const theme = { mode: "dark", accent: "#111111" };
  assert.equal(seriesColor(theme, 0, "tomato"), "tomato");
  assert.equal(seriesColor(theme, 0, 'red" x="1'), "#111111");
  assert.match(src("lib/export.ts"), /const accent = safeColour\(theme\.accent\)[\s\S]{0,300}accentColor: safeColour\(z\.accentColor\)/);
});

test("exported text: names in any script, tags with a comma, an answer stopped inside a code block", () => {
  assert.equal(fileSlug("  Release notes: v2! ", "chat"), "release-notes-v2");
  assert.equal(fileSlug("東京の天気", "chat"), "東京の天気");
  assert.equal(fileSlug("???", "chat"), "chat");
  assert.equal(yamlValue("Trip plan"), "Trip plan");
  for (const v of ["a, b", "two\nlines", "- x", "true", "2026", " x", "x "]) assert.equal(yamlValue(v), JSON.stringify(v));
  assert.equal(closeFence("a\n```js\nlet x"), "a\n```js\nlet x\n```");
  assert.equal(closeFence("````\n```\n"), "````\n```\n\n````");
  for (const whole of ["```js\nx\n```", "plain", "~~~\n```\n~~~", "```one line```"]) assert.equal(closeFence(whole), whole);
});

test("exported steps: 119.7 s is two minutes, and a terminal step names the terminal only", () => {
  const trace = src("lib/exportTrace.ts");
  assert.match(trace, /const total = Math\.round\(ms \/ 1000\);[^\n]*\n\s*const mins = Math\.floor\(total \/ 60\);\s*const secs = total % 60;/);
  assert.match(trace, /if \(!desc\.subject && !name\.startsWith\("terminal_"\)\) desc\.subject = genericSubject\(args\);/);
});

test("the context pane is one chat's own, and its token limit follows what is stored", () => {
  assert.match(src("components/Workspace/WorkspacePanel.tsx"), /<ContextPanel key=\{chatId\}/);
  assert.match(src("components/Workspace/CompactControls.tsx"), /key=\{own\}[^\n]*\n\s*type="number"/);
});

test("a chat that could not be started leaves no empty project or chat, and one on a deleted zone waits for another", () => {
  const home = src("components/Chat/HomeScreen.tsx");
  assert.equal(home.match(/made\.unshift\(\(\) => api\.deleteProject\(project\.id, false\)\);/g)?.length, 2);
  assert.match(home, /made\.unshift\(\(\) => api\.deleteChat\(chat\.id\)\);/);
  // Once the message is going the chat is kept, and it is opened beside the request, not ahead of it (T444); tags go on first.
  assert.match(home, /await Promise\.all\(\[\.\.\.currentTagIds\][^\n]*\n[^\n]*\n[^\n]*await skillParts\([^\n]*\n[^\n]*\n\s*made\.length = 0;[\s\S]*api\.sendMessage\(chat\.id, parts\)[\s\S]*await refreshChats\(\);\s*if \(!movedOn\(\)\) await setActiveChat\(chat\.id\);\s*\} catch/);
  // "New chat" pressed while the message is leaving: that box starts with what was staged since, in the box and the stored draft at once, and is left alone (T456, T462).
  assert.match(home, /own = leaving\.current \? besides\(staged, text\) : staged;\s*setText\(own\);\s*if \(leaving\.current\) \{\s*setHomeScreenDraft\(own\);[^\n]*\s*tray\.clear\(\);/);
  assert.match(home, /if \(!movedOn\(\)\) \{\s*setText\(""\);\s*setHomeScreenDraft\(""\);\s*setResearchArmed\(false\);\s*tray\.clear\(\);\s*setPendingPaths\(\[\]\);/);
  // Not sent after all: its words, files and folders come back beside what is in the box by then (T458).
  assert.match(home, /if \(movedOn\(\)\) \{[^}]*\[typed, useApp\.getState\(\)\.homeScreenDraft\][\s\S]*?\[\.\.\.currentPending, \.\.\.now\][\s\S]*?\[\.\.\.currentPendingPaths, /);
  assert.match(home, /!zoneGone && !multizoneSelectedButUnavailable\)/);
  assert.match(home, /\} finally \{[^}]*\n\s*setSending\(false\);\s*\}/, "Send comes back also when the chat was sent and couldn't be opened");
});

test("projects: an icon drawn slowly stays with its project, and what couldn't be done is told", () => {
  const p = src("components/Projects/ProjectsPanel.tsx");
  assert.match(p, /await api\.drawProjectIcon\(project\.id\);/);
  assert.doesNotMatch(p, /setIcon\(drawn/);
  assert.match(p, /<KnowledgeSection key=\{project\.id\}/);
  for (const f of ["clearAll()", "removeDoc(d.id, d.path)", "onDelete()"]) assert.ok(p.includes(`void ${f}.catch(reportError(`), f);
  assert.match(src("components/CommandPalette.tsx"), /setSkillEnabled\(sk\.id, !sk\.enabled\)\.then\(s\.refreshSkills\)\.catch\(reportError\(/);
  assert.doesNotMatch(src("components/Chat/Tiles.tsx"), /catch\((console\.warn|warn)\)/);
});

test("home: Space presses the focused row, and an estimate for words that are gone is dropped", () => {
  assert.match(src("components/Home/HomeList.tsx"), /e\.key\.length === 1 && e\.key !== " "/);
  assert.match(src("components/Home/StartBox.tsx"), /live && setGuess\(capWarning/);
});

test("a run of thousands of steps is grouped without searching every step for each result", () => {
  const msgs = [{ id: "u", role: "user", content: '[{"type":"text","text":"q"}]', createdAt: 1, zoneId: null }];
  // Two calls with one id: the first result goes to the first of them.
  const call = (i, id) => msgs.push({ id: "a" + i, role: "assistant", content: "[]", createdAt: 2, zoneId: null, toolCalls: JSON.stringify([{ id, callType: "function", function: { name: "x", arguments: "{}" } }]) });
  const answer = (i, id) => msgs.push({ id: "t" + i, role: "tool", toolCallId: id, content: "[]", createdAt: 2, zoneId: null });
  call(1, "same"); call(2, "same"); answer(1, "same"); answer(2, "same"); answer(3, "nobody");
  const steps = groupMessages(msgs)[1].blocks.map((b) => b.step.toolResult?.id);
  assert.deepEqual(steps, ["t1", "t2"]);
  assert.doesNotMatch(src("lib/grouping.ts"), /for \(const block of blocks\)/);
});

test("reading aloud: a pause loses no sentence, refused sound is told, and an answer that ended out of sight closes the player", () => {
  const tts = src("store/tts.ts");
  assert.match(tts, /if \(e\?\.name === "AbortError"\) return;\s*fail\(token/);
  assert.match(tts, /speechSynthesis\.cancel\(\);\s*speechSynthesis\.resume\(\);/);
  assert.match(tts, /audio\.onerror = \(\) => fail\(token/);
  const thread = src("components/Chat/MessageThread.tsx");
  assert.match(thread, /if \(streaming\) \{\s*if \(!autoSpeak \|\| !ttsConfigured\) return;/);
  assert.match(thread, /if \(tts\.activeMessageId === autoSpokenIdRef\.current\) tts\.finishStreaming\(autoSpeak && ttsConfigured\);/);
});

test("a background effect keeps a colour that has no red, green or blue in it", () => {
  const effect = src("components/BackgroundEffect.tsx");
  assert.match(effect, /const c = normalizeHex\(hex\) \?\? "#4f9cf9";/);
  assert.doesNotMatch(effect, /16\) \|\| \d/);
});

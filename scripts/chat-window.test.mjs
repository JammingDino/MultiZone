import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// The chat's boxes have no DOM here: these hold the shape of fixes shown in a real window (T303).
const src = (p) => readFileSync(new URL(`../src/components/${p}`, import.meta.url), "utf8");
const input = src("Chat/InputBar.tsx"), home = src("Chat/HomeScreen.tsx"), edit = src("Chat/EditComposer.tsx"), mic = src("Chat/useDictation.tsx");

test("a second Enter while the first is still being got ready sends nothing", () => {
  assert.match(input, /if \(pressRef\.current \|\| sending \|\| disabled\) return;/);
  assert.match(input, /const onSend = [^\n]*press\(/);
  assert.match(input, /const onQueue = [^\n]*press\(/);
  assert.match(home, /if \(!canSend \|\| startingRef\.current\) return;/);
});

test("no box sends or saves while a file is still being read", () => {
  assert.match(input, /if \(tray\.reading\) return;/);
  assert.match(home, /!tray\.reading &&/);
  assert.match(edit, /\|\| tray\.reading\) return;/);
});

test("a message that comes back brings the dictated words", () => {
  assert.match(input, /const savedText = sourceText;/);
  assert.match(home, /if \(dictated !== null\) setText\(dictated\);/);
});

test("a dropped file is read with the settings of now", () => {
  assert.match(input, /addFiles: \(files\) => trayRef\.current\.addFiles\(files\)/);
});

test("a held message that could not be sent stays on its chip only", () => {
  assert.doesNotMatch(input.slice(input.indexOf("async function sendHeld"), input.indexOf("function onPaste")), /setText/);
});

test("a recording belongs to the box that started it", () => {
  assert.match(mic, /mine !== null && mine === voiceSessionId/);
  assert.match(mic, /now\.voiceSessionId !== mineRef\.current\) return null;/);
  assert.match(mic, /hold && !heldRef\.current\)\) await cancelDictationAction\(\)/);
});

test("the slash menu takes only its own box's keys, and a question none meant for a message", () => {
  assert.match(src("Chat/SlashMenu.tsx"), /function onKey[\s\S]{0,300}parentElement\?\.contains\(ev\.target\)\)\) return;/);
  assert.match(src("Message/StepBlock.tsx"), /if \(quiet \|\| isTyping\(document\.activeElement\)\) return;\s+\(draftOf\(chatId\)\.trim\(\)/);
});

test("an approval card is new for each call, and files dropped on it wait for the box", () => {
  const panel = src("Chat/ChatPanel.tsx");
  assert.match(panel, /key=\{`\$\{pa\.zoneId \?\? ""\} \$\{pa\.name\} \$\{pa\.arguments\}`\}/);
  assert.doesNotMatch(panel, /inputRef\.current\?\.addFiles/);
});

test("an edit half made is still there when its turn is drawn again", () => {
  assert.equal(src("Message/Message.tsx").match(/useKept\("edit", false\)/g)?.length, 2);
  assert.match(src("Message/Message.tsx"), /useKept\(`edit:\$\{cardId\}`, false\)/, "each zone's answer in a turn has its own");
  assert.match(edit, /useState\(\(\) => edits\.get\(box\) \?\? initialText\)/);
});

test("closing a chat stops only its own reading aloud", () => {
  assert.match(src("Chat/MessageThread.tsx"), /streamingByChat\[c\]\?\.messageId === speaking[^\n]*stop\(\);/);
});

test("Enter in a question's empty box answers nothing, and a step says whether it is open or failed", () => {
  const step = src("Message/StepBlock.tsx");
  assert.match(step, /if \(e\.key !== "Enter" \|\| !hasCurrent\) return;/);
  assert.equal(step.match(/aria-expanded=\{open\}/g)?.length, 2);
  assert.match(step, /aria-label="Failed"/);
});

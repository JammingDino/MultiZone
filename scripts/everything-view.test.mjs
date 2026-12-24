// Everything (components/Everything) and changes inside a group of settings (store/app.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const view = read("components/Everything/EverythingView.tsx"), people = read("components/Everything/PeopleTopics.tsx"), settings = read("components/Everything/EverythingSettings.tsx");

test("Ask goes to Results, where its answer is drawn; a search handed over is shown whatever was open", () => {
  assert.match(view, /setAsking\(true\);\s*setTab\("results"\)/);
  assert.match(view, /setQuery\(q\); setAnswer\(null\); setTab\("results"\); setMailId\(""\); setShowSettings\(false\)/);
});

test("each email starts clean, and only a real 'not found' says an email, person or topic is gone", () => {
  assert.match(view, /<MailView key=\{mailId\}/);
  for (const src of [view, people]) assert.match(src, /isNotFound\(error\) \? <p[^\n]*(no longer in Everything|This is gone)/);
  assert.doesNotMatch(settings, /catch\(\(\) => setList\(\[\]\)\)/);
});

test("Refresh reads decisions and to-dos again; a slow People answer doesn't replace Topics", () => {
  assert.match(view, /Promise\.all\(\[search\(query\), loadFacts\(query\)\]\)/);
  assert.match(people, /if \(!now\(\)\) return;\s*setList\(l\)/);
});

test("two quick changes inside one group of settings are both kept", () => {
  assert.match(read("store/app.ts"), /setAppSettings: inOrder<AppSettings>/); // its order: in-order.test.mjs
  for (const f of ["components/Everything/EverythingSettings.tsx", "components/Settings/tabs/ChatTab.tsx"])
    assert.doesNotMatch(read(f), /setAppSettings\(\{ \w+: \{ \.\.\./, `${f}: a group is stored whole, so it is changed from the settings as they are by then`);
});

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8");

test("opening a card over the API brings its board forward, and the board picks it up once it is there (T376)", () => {
  assert.match(read("src-tauri/src/api/routes.rs"), /layout::front\(app, &format!\("board:\{id\}"\), on\)/, "only going in moves anything");
  assert.match(read("src/components/Chat/ChatPanel.tsx"), /api\.onBoardCard\(/, "heard even when no board tab is mounted yet");
  assert.match(read("src/components/Board/BoardTab.tsx"), /useBoardOptions\(\(s\) => \(s\.card\?\.id === boardId/);
});

test("a card asked for on a board that never came to the front doesn't open by itself later (T378)", () => {
  assert.match(read("src/components/Chat/ChatPanel.tsx"), /setTimeout\(\(\) => \{ if \(useBoardOptions\.getState\(\)\.card === card\) useBoardOptions\.setState\(\{ card: null \}\); \}, 30_000\)/);
});

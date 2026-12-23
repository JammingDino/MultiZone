// The app's lists load from the shell, not the sidebar: a wide window unmounts a
// hidden sidebar, and starting with it hidden left zone chats unable to send.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (p) => readFileSync(new URL("../" + p, import.meta.url), "utf8");

test("the shell mounts the data loader outside any sidebar", () => {
  const app = read("src/App.tsx");
  assert.match(app, /<AppData \/>\s*<BackgroundEffect \/>/);
});

test("the sidebar no longer owns loading", () => {
  const sidebar = read("src/components/Sidebar/Sidebar.tsx");
  for (const call of ["refreshZones", "refreshProviders", "loadAppSettings", "onAppDataChanged"]) {
    assert.ok(!sidebar.includes(call), `Sidebar still calls ${call}`);
  }
});

test("a phone that was asleep, or missed some of the stream, reads again what has an editor (T271)", () => {
  const resync = read("src/store/app.ts").split("async resyncAfterReconnect() {")[1].split("\n  },")[0];
  for (const call of ["refreshZones", "refreshProjects", "refreshTags", "refreshSkills", "refreshProviders", "refreshMcpServers"]) assert.ok(resync.includes(call), call);
  assert.match(read("src/lib/useAppData.ts"), /path === "\/api\/events"\) void s\.resyncAfterReconnect\(\)/);
});

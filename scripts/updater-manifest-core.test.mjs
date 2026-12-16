import test from "node:test";
import assert from "node:assert/strict";
import { buildManifest } from "./updater-manifest-core.mjs";

const all = [
  { name: "MultiZone-1.2.3.apk", id: 1 },
  { name: "MultiZone_1.2.3_aarch64.dmg", id: 2 },
  { name: "MultiZone_1.2.3_x64-setup.exe", id: 3 },
  { name: "MultiZone_1.2.3_x64-setup.exe.sig", id: 4 },
  { name: "MultiZone_aarch64.app.tar.gz", id: 5 },
  { name: "MultiZone_aarch64.app.tar.gz.sig", id: 6 },
];
const build = (assets) => buildManifest({ version: "1.2.3", pubDate: "now", assets, repo: "acme/mz", readText: async (a) => `SIG${a.id}\n` });

test("each platform gets its own bundle, by the token-authenticated address, with that bundle's signature", async () => {
  const win = { signature: "SIG4", url: "https://api.github.com/repos/acme/mz/releases/assets/3" };
  const mac = { signature: "SIG6", url: "https://api.github.com/repos/acme/mz/releases/assets/5" };
  assert.deepEqual(await build(all), {
    version: "1.2.3", notes: "", pub_date: "now",
    platforms: { "windows-x86_64": win, "windows-x86_64-nsis": win, "darwin-aarch64": mac, "darwin-aarch64-app": mac },
  });
});

test("a missing bundle or signature fails the release instead of ending updates on that platform", async () => {
  for (const id of [3, 4, 5, 6]) await assert.rejects(build(all.filter((a) => a.id !== id)), /windows-x86_64|darwin-aarch64/);
});

// Write the manifest the in-app updater reads, from what a release's builds uploaded, to a stable path in the repo.
//
// The bundler's own `latest.json` is not used, for three reasons:
//
//   1. Its place. `github.com/<owner>/<repo>/releases/latest/download/...` is a browser redirect that a PAT cannot
//      authenticate, so on a private repository the updater gets a 404. `raw.githubusercontent.com` honours a bearer
//      token, but only for a committed file: hence `updater/latest.json`, a path that never changes.
//   2. The URLs inside it have the same problem. The API's asset endpoint takes a token, but is keyed by an asset id
//      that only exists once the file is uploaded, which is why this runs after the builds. The updater sends
//      `Accept: application/octet-stream`, which makes that endpoint return the bytes.
//   3. The platforms build side by side, and each would read, add to and replace the same file: two that finish
//      together could drop one.

import { writeFile, mkdir } from "node:fs/promises";
import { dirname } from "node:path";
import { buildManifest } from "./updater-manifest-core.mjs";

const repo = process.env.GITHUB_REPOSITORY;
const releaseId = process.env.RELEASE_ID; // by id: a draft can't be looked up by its tag
const version = process.env.RELEASE_VERSION;
const token = process.env.GITHUB_TOKEN;
const outPath = process.env.MANIFEST_PATH ?? "updater/latest.json";

if (!repo || !releaseId || !version || !token) {
  throw new Error("GITHUB_REPOSITORY, RELEASE_ID, RELEASE_VERSION and GITHUB_TOKEN are all required");
}

const api = (path) =>
  `https://api.github.com/repos/${repo}${path}`;

const gh = async (url, accept = "application/vnd.github+json") => {
  const res = await fetch(url, {
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: accept,
      "X-GitHub-Api-Version": "2022-11-28",
      "User-Agent": "multizone-release",
    },
  });
  if (!res.ok) {
    throw new Error(`${res.status} ${res.statusText} for ${url}`);
  }
  return res;
};

const assets = await (await gh(api(`/releases/${releaseId}/assets?per_page=100`))).json();
const manifest = await buildManifest({
  version,
  pubDate: new Date().toISOString(),
  assets,
  repo,
  readText: async (a) => (await gh(a.url, "application/octet-stream")).text(),
});

await mkdir(dirname(outPath), { recursive: true });
await writeFile(outPath, `${JSON.stringify(manifest, null, 2)}\n`);
for (const [platform, { url }] of Object.entries(manifest.platforms)) console.log(`${platform}: ${url}`);
console.log(`wrote ${outPath} for ${version}`);

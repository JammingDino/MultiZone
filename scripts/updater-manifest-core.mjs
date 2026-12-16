// The pure half of the updater manifest, so it can be tested: it only runs for real against a
// release, where a mistake means every existing install stops updating and nobody finds out.

/** What each platform's updater downloads, by the name its build uploads. Keys are the ones the updater looks for. */
const BUNDLES = [
  { keys: ["windows-x86_64", "windows-x86_64-nsis"], file: /_x64-setup\.exe$/ },
  { keys: ["darwin-aarch64", "darwin-aarch64-app"], file: /_aarch64\.app\.tar\.gz$/ },
];

/**
 * The manifest for a release whose builds have all been uploaded. Throws if a platform's bundle or signature is
 * missing: a manifest without it would quietly end updates there.
 *
 * URLs are the API's asset endpoint, which accepts a bearer token; `browser_download_url` does not.
 *
 * @param assets    the release's assets, each `{ name, id }`
 * @param readText  (asset) => Promise<string>, for the `.sig` files
 */
export async function buildManifest({ version, pubDate, assets, repo, readText }) {
  if (!version || !repo) throw new Error("version and repo are required");
  const platforms = {};
  for (const { keys, file } of BUNDLES) {
    const found = assets.filter((a) => file.test(a.name));
    if (found.length !== 1) throw new Error(`${keys[0]}: expected one bundle in the release, found ${found.length}`);
    const sig = assets.find((a) => a.name === `${found[0].name}.sig`);
    const signature = sig && (await readText(sig)).trim();
    if (!signature) throw new Error(`${keys[0]}: ${found[0].name} has no signature — was the build run without the signing key?`);
    for (const key of keys) platforms[key] = { signature, url: `https://api.github.com/repos/${repo}/releases/assets/${found[0].id}` };
  }
  return { version, notes: "", pub_date: pubDate, platforms };
}

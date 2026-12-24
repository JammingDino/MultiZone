import { errorText } from "./errors.ts";

/**
 * Turn the plugin's error into something that names a cause.
 *
 * The raw message for every non-200 is "Could not fetch a valid release JSON
 * from the remote", which covers three unrelated situations: there are no
 * releases yet, the release has no `latest.json` (the build ran without the
 * signing key), or the manifest is there but not readable. All three look identical to the client — it just
 * gets a 404 — so the honest thing is to say so and list them rather than
 * imply the server returned something malformed.
 */
export function explainUpdate(error: unknown, downloading = false): string {
  // Without its addresses: a file's number can hold a 403, and "provider's address" is no one's here.
  const raw = (error instanceof Error ? error.message : String(error)).replace(/https?:\/\/[^\s)]+/g, "");
  if (/not available in the browser/i.test(raw)) return "A browser can't update MultiZone. Check from the app window.";
  // Requests go without credentials first, then once with the built-in token.
  // A 401/403 after both means GitHub refused us — not something the user did,
  // and not something retrying will fix, so say what actually has to happen.
  if (/\b40[13]\b|unauthorized|forbidden|bad credentials/i.test(raw)) {
    return (
      "GitHub refused to give MultiZone the update. Trying again won't help: " +
      "download the newest version from the MultiZone page on GitHub and install it."
    );
  }
  // During the download the manifest was already read, so a 404 is the
  // installer it named — gone because the release was rebuilt after the
  // manifest was written (0.18.1). Saying "no manifest" there sent the
  // search the wrong way.
  if (downloading && /\b404\b|not found/i.test(raw)) {
    return (
      "The update couldn't be downloaded: it was changed after it came out. " +
      "Try again later."
    );
  }
  if (/valid release JSON|\b404\b|not found/i.test(raw)) {
    return (
      "No update was found where MultiZone looks for one. It may still be on its " +
      "way out: try again later."
    );
  }
  if (/network|dns|connect|timed? ?out|unreachable|sending request|decoding response/i.test(raw)) {
    return "Couldn't reach GitHub. Check your connection and try again.";
  }
  if (/signature|verif/i.test(raw)) {
    return "The update isn't signed by MultiZone, so it was not installed. Your version is unchanged. Try again later.";
  }
  return errorText(raw);
}

// Auto-update against GitHub Releases (1.0).
//
// The release workflow publishes the NSIS installer and, with
// `createUpdaterArtifacts` on, a signed `latest.json` manifest beside it. The
// workflow then rewrites that manifest to point at asset URLs and commits it to `updater/latest.json`,
// which is the stable path the plugin polls (see
// `scripts/write-updater-manifest.mjs` for why it has to work that way).
//
// The plugin compares the manifest's version to the running one and verifies
// the bundle's signature against the public key baked into `tauri.conf.json`
// before anything is written to disk. An unsigned or tampered artifact fails
// the check rather than installing. The repository is public, so requests go
// without credentials first; only when GitHub says "not visible" does the app
// retry once with its built-in read token (see `updater_access.rs`).
//
// Kept as a hook (not a store slice) because update state is entirely local to
// whatever is displaying it and never needs to survive a remount.

import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { errorText } from "@/lib/errors";
import { relaunch } from "@tauri-apps/plugin-process";

/** The Authorization value to retry with, or null when GitHub did not say "not visible". */
const retryAuthorization = (urls: string[]) =>
  invoke<string | null>("updater_retry_authorization", { urls }).catch(() => null);

export type UpdateStage =
  | "idle"
  | "checking"
  | "available"
  | "none"
  | "downloading"
  | "ready"
  | "error";

export interface UpdaterState {
  stage: UpdateStage;
  /** Version offered by the manifest, once known. */
  version: string | null;
  /** Release notes from the manifest, if the release body carried any. */
  notes: string | null;
  /** 0–100 while downloading, null when the server sends no content-length. */
  progress: number | null;
  error: string | null;
}

const INITIAL: UpdaterState = {
  stage: "idle",
  version: null,
  notes: null,
  progress: null,
  error: null,
};

export function useUpdater() {
  const [state, setState] = useState<UpdaterState>(INITIAL);
  // The resolved `Update` handle has to survive between the check and the
  // install; it is not serializable, so it lives in a ref rather than state.
  const updateRef = useRef<Update | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const set = useCallback((patch: Partial<UpdaterState>) => {
    if (mounted.current) setState((s) => ({ ...s, ...patch }));
  }, []);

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
  const explain = (raw: string, downloading = false): string => {
    if (/not available in the browser/i.test(raw)) return "A browser can't update MultiZone. Check from the app window.";
    // Requests go without credentials first, then once with the built-in token.
    // A 401/403 after both means GitHub refused us — not something the user did,
    // and not something retrying will fix, so say what actually has to happen.
    if (/401|403|unauthorized|forbidden|bad credentials/i.test(raw)) {
      return (
        "GitHub refused to give MultiZone the update. Trying again won't help: " +
        "download the newest version from the MultiZone page on GitHub and install it."
      );
    }
    // During the download the manifest was already read, so a 404 is the
    // installer it named — gone because the release was rebuilt after the
    // manifest was written (0.18.1). Saying "no manifest" there sent the
    // search the wrong way.
    if (downloading && /404|not found/i.test(raw)) {
      return (
        "The update couldn't be downloaded: it was changed after it came out. " +
        "Try again later."
      );
    }
    if (/valid release JSON|404|not found/i.test(raw)) {
      return (
        "No update was found where MultiZone looks for one. It may still be on its " +
        "way out: try again later."
      );
    }
    if (/network|dns|connect|timed? ?out|unreachable/i.test(raw)) {
      return "Couldn't reach GitHub. Check your connection and try again.";
    }
    if (/signature|verif/i.test(raw)) {
      return "The update isn't signed by MultiZone, so it was not installed. Your version is unchanged. Try again later.";
    }
    return errorText(raw);
  };

  /**
   * Ask the manifest whether a newer version exists.
   *
   * `silent` suppresses the error state: a startup check that fails because the
   * machine is offline, or behind a proxy that blocks GitHub, is not something
   * to interrupt the user about — they never asked. A check they clicked does
   * report its failure, because silence there reads as a broken button.
   */
  const checkForUpdate = useCallback(
    async (silent = false) => {
      if (!silent) set({ stage: "checking", error: null });
      try {
        const endpoint = "https://raw.githubusercontent.com/JammingDino/MultiZone2/main/updater/latest.json";
        const update = await check().catch(async (e) => {
          const auth = await retryAuthorization([endpoint]);
          if (!auth) throw e;
          return check({ headers: { Authorization: auth } });
        });
        updateRef.current = update;
        if (update) {
          set({
            stage: "available",
            version: update.version,
            notes: update.body ?? null,
            error: null,
          });
        } else if (!silent) {
          set({ stage: "none", version: null, notes: null, error: null });
        }
      } catch (e) {
        if (silent) return;
        set({ stage: "error", error: explain(e instanceof Error ? e.message : String(e)) });
      }
    },
    [set],
  );

  /** Download the offered bundle and install it, reporting progress as it goes. */
  const downloadAndInstall = useCallback(async () => {
    const update = updateRef.current;
    if (!update) return;
    set({ stage: "downloading", progress: null, error: null });
    try {
      let total = 0;
      let received = 0;
      const onEvent = (event: DownloadEvent) => {
        switch (event.event) {
          case "Started":
            total = event.data.contentLength ?? 0;
            received = 0;
            set({ progress: total > 0 ? 0 : null });
            break;
          case "Progress":
            received += event.data.chunkLength;
            if (total > 0) {
              set({ progress: Math.min(100, Math.round((received / total) * 100)) });
            }
            break;
          case "Finished":
            set({ progress: 100 });
            break;
        }
      };
      try {
        await update.downloadAndInstall(onEvent);
      } catch (e) {
        const platforms = (update.rawJson as { platforms?: Record<string, { url?: string }> }).platforms ?? {};
        const urls = Object.values(platforms).map((p) => p.url ?? "");
        const auth = urls.length ? await retryAuthorization(urls) : null;
        if (!auth) throw e;
        await update.downloadAndInstall(onEvent, { headers: { Authorization: auth } });
      }
      set({ stage: "ready" });
    } catch (e) {
      set({ stage: "error", error: explain(e instanceof Error ? e.message : String(e), true) });
    }
  }, [set]);

  /**
   * Restart into the installed version. Deliberately never automatic — the app
   * holds unsent composer text and in-flight turns, and pulling the process out
   * from under a running agent to save the user one click is a bad trade.
   */
  const restart = useCallback(async () => {
    set({ error: null });
    try {
      await relaunch();
    } catch (e) {
      // Still "ready": the update is installed, so Restart must stay on offer. "error" would say it didn't finish.
      set({ error: errorText(e) });
    }
  }, [set]);

  return { ...state, checkForUpdate, downloadAndInstall, restart };
}

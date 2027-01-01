import { save } from "@tauri-apps/plugin-dialog";
import { invoke, isTauri } from "@tauri-apps/api/core";

/**
 * Save text to a user-chosen location.
 *
 * Every export used to go straight to the browser download dir via an anchor
 * click, giving the user no say in where the file landed. In the Tauri shell we
 * show a native save dialog instead; the anchor path stays as the fallback for
 * a plain browser (dev server) where the dialog plugin is unavailable.
 *
 * Returns false when the user cancelled the dialog, true when a file was written.
 * Throws when it could not be: the caller shows it (`reportError`), or the
 * user is left with an empty file and no word why.
 */
export async function saveTextFile(
  defaultName: string,
  contents: string,
  filters?: { name: string; extensions: string[] }[],
): Promise<boolean> {
  let path: string | null;
  try {
    path = await save({ defaultPath: defaultName, filters });
  } catch (e) {
    if (isTauri()) throw e; // the app's own window, where a download goes nowhere
    // Not running in the Tauri shell (e.g. plain browser dev server).
    downloadFallback(defaultName, contents);
    return true;
  }
  if (!path) return false; // user cancelled
  // Backend write: the fs plugin's scope rejects arbitrary dialog-chosen paths.
  // Errors propagate so a failed export surfaces instead of silently becoming
  // a download to some other directory.
  await invoke("write_export_file", { path, contents });
  return true;
}

/** Save bytes (a PNG or PDF) to a user-chosen location; false when cancelled. */
export async function saveBytesFile(defaultName: string, bytes: Uint8Array, filters?: { name: string; extensions: string[] }[]): Promise<boolean> {
  let path: string | null;
  try { path = await save({ defaultPath: defaultName, filters }); } catch (e) {
    if (isTauri()) throw e;
    const url = URL.createObjectURL(new Blob([bytes as BlobPart]));
    const a = document.createElement("a"); a.href = url; a.download = defaultName; document.body.appendChild(a); a.click(); a.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1500);
    return true;
  }
  if (!path) return false;
  let bin = ""; // made only now: a browser or a cancel never needs the text
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  await invoke("write_export_bytes", { path, b64: btoa(bin) });
  return true;
}

function downloadFallback(name: string, contents: string) {
  const blob = new Blob([contents], { type: "text/plain" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
}

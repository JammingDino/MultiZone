/**
 * The phone on its own (0.24, docs/PHONE_STANDALONE.md).
 *
 * The phone app carries its own backend now: chat, the web, memory, knowledge,
 * plans and research, with API-key providers stored on the phone. "Connect to
 * my computer" is a switch, and the remote mode behind it is the same paired
 * transport as before. Standalone is the default.
 *
 * The mode is read synchronously at load (the transport decides where every
 * call goes before React mounts), so it lives in localStorage; the phone's own
 * `phone_mode` setting mirrors it so an agent can change it over the phone's
 * HTTP API (`PUT /api/settings/phone_mode` "standalone" | "computer"), which
 * takes effect at the next start.
 */

export type PhoneMode = "standalone" | "computer";

const MODE_KEY = "multizone.phoneMode";
import { activeConnection, listConnections, onConnections } from "./connections";

/** The setting the phone's backend keeps, for the HTTP API. */
export const PHONE_MODE_SETTING = "phone_mode";

// Read before the transport installs its stand-in shell internals for a
// browser, so a phone's browser pointed at a computer is never taken for the app.
const tauriShell = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function forced(): boolean {
  try {
    return (
      new URLSearchParams(location.search).has("phone") || localStorage.getItem("multizone.forcePhone") === "1"
    );
  } catch {
    return false;
  }
}

/**
 * The packaged phone app: the Tauri shell on Android or iOS. `?phone=1` (or
 * `localStorage["multizone.forcePhone"] = "1"`) takes the phone's paths in a
 * desktop browser, which is how they are developed through Vite.
 */
export function isPhoneApp(): boolean {
  if (typeof navigator === "undefined") return false;
  return forced() || (tauriShell && /Android|iPhone|iPad|iPod/i.test(navigator.userAgent));
}

export function phoneMode(): PhoneMode {
  try {
    return localStorage.getItem(MODE_KEY) === "computer" ? "computer" : "standalone";
  } catch {
    return "standalone";
  }
}

/** The phone app, working on its own rather than as a remote. */
export function phoneStandalone(): boolean {
  return isPhoneApp() && phoneMode() === "standalone";
}

export function storePhoneMode(mode: PhoneMode) {
  try {
    localStorage.setItem(MODE_KEY, mode);
  } catch {}
}

// The phone's own backend, never the computer's: in remote mode the transport
// sends `invoke` to the computer, and this setting is the phone's.
async function localSetting(cmd: "get_setting" | "set_setting" | "sync_now", args: Record<string, string>) {
  if (!tauriShell) return null;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string | null>(cmd, args);
}

/** Wake-on-LAN from this phone's own backend (the computer is the thing that is off). */
export async function wakeComputer(mac: string) {
  if (!tauriShell) throw new Error("Waking a computer needs the phone app.");
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("wake_computer", { mac });
}

/** Flip "Connect to my computer". The window reloads onto the other backend;
 *  a saved computer stays saved, so switching back reconnects in one tap. */
export async function setPhoneMode(mode: PhoneMode) {
  storePhoneMode(mode);
  await localSetting("set_setting", { key: PHONE_MODE_SETTING, value: mode }).catch(() => {});
  location.reload();
}

let peerSaved: string | undefined;
let saving: Promise<unknown> = Promise.resolve();
/** The phone's backend syncs with the saved computer (phase B): it needs its address and this phone's token, which live in
 *  the window's storage. Forgotten there, it is gone here too, and a sync that is running ends. */
function savePeer() {
  const peer = activeConnection() ?? listConnections()[0] ?? null;
  const value = peer ? JSON.stringify({ baseUrl: peer.baseUrl, token: peer.token, id: peer.id }) : "";
  if (value !== peerSaved) {
    peerSaved = value;
    saving = saving.then(() => localSetting("set_setting", { key: "sync_peer", value })).catch(() => { peerSaved = undefined; });
  }
  return saving;
}

/**
 * At start, adopt a mode set over the phone's HTTP API since the last run, or
 * record the current one so the API reads the truth. A change reloads once.
 */
export async function syncPhoneMode() {
  if (!tauriShell || !isPhoneApp()) return;
  onConnections(savePeer);
  await savePeer();
  if (phoneMode() === "standalone") {
    // Back on the network, or back in the app: catch up, never blocking the window.
    const kick = () => void localSetting("sync_now", {}).catch(() => {});
    window.addEventListener("online", kick);
    document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") kick(); });
  }
  const stored = await localSetting("get_setting", { key: PHONE_MODE_SETTING }).catch(() => null);
  if (stored === "standalone" || stored === "computer") {
    if (stored !== phoneMode()) {
      storePhoneMode(stored);
      location.reload();
    }
  } else {
    await localSetting("set_setting", { key: PHONE_MODE_SETTING, value: phoneMode() }).catch(() => {});
  }
}

/** Tool groups (ids in `ALL_TOOLS`) whose functions need a computer, mirroring
 *  `tools::needs_computer` (a test there reads this list). A phone on its own does not offer them in an editor. */
const COMPUTER_TOOL_IDS = new Set([
  "file_system", "file_search", "file_manage", "present_file", "code_exec", "shell_exec", "terminal",
  "wsl_exec", "teamwork", "schedule", "app_control", "compete", "browser",
]);

/** False for a tool group a phone on its own cannot run (hidden, not errored). */
export function toolOnThisDevice(id: string): boolean {
  return !(phoneStandalone() && COMPUTER_TOOL_IDS.has(id));
}

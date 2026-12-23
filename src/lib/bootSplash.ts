/**
 * The start of the page: what covers the app until it is there, and when the window may be seen.
 *
 * The native window opens unseen (src-tauri/src/reveal.rs) and appears once this says there is a picture in it: the
 * start-up animation's first frame, or, with none, the app itself. boot.ts starts the animation before the app's own code
 * is fetched, so it plays while the app loads behind it, and it is drawn in a worker, because starting the app keeps this
 * thread busy. While it plays the app is on the page but clear (styles.css, "Start-up"): what shows behind the mark is the
 * app's own backdrop, a gradient or the desktop through a see-through window included, so leaving changes no colour.
 */
import { invoke } from "@tauri-apps/api/core";
import { isLocalBrowser, isRemoteShell } from "@/lib/remote/transport";
import SplashWorker from "./splashWorker?worker&inline";
import { ANIMATIONS, LEAVE, boxFor, playSplash, startupAnimation, type Play } from "./splash";

const html = document.documentElement;
/** The page of a window on this computer: not a browser's or a phone's, which are on screen before it. */
const native = "__TAURI_INTERNALS__" in window && !isLocalBrowser() && !isRemoteShell();
/** A worker that has drawn nothing by now isn't going to. */
const DEAD_MS = 1500;

let canvas: HTMLCanvasElement | null = null;
let worker: Worker | null = null;
let player: { go: () => void; leave: () => void } | null = null;
/** The app is ready to be seen; the animation has come to its finished mark; the window has been told it may be seen. */
let up = false, played = false, told = false;
let timer = 0;

/** Once for a launch, not for a reload: that keeps the session. */
function firstTime(): boolean {
  try {
    if (sessionStorage.getItem("mz.splashShown")) return false;
    sessionStorage.setItem("mz.splashShown", "1");
  } catch { /* private mode: every load */ }
  return true;
}

function seen() {
  if (told || !native) return;
  told = true;
  void invoke("window_drawn").catch(() => {});
}

/** Once the frame holding the current state is out: the next one says so, as the end of this one is a frame before the
 *  window has it (filmed). A page that gets no frames (its window hidden) goes by the clock; `fn` may be called twice. */
function painted(fn: () => void) {
  setTimeout(fn, 100);
  requestAnimationFrame(() => requestAnimationFrame(fn));
}

/** Nothing covers the app any more. */
function end() {
  clearTimeout(timer);
  removeEventListener("pointerdown", end);
  removeEventListener("keydown", end);
  delete html.dataset.splash;
  player?.leave(); // drawn on this thread, it would ask for frames until it is told to go
  worker?.terminate();
  canvas?.remove();
  worker = canvas = player = null;
  if (up) painted(seen);
}

/** The mark goes as the app comes up, once both are ready for it. */
function leave() {
  if (!up || !played || !player) return;
  html.dataset.splash = "out";
  canvas!.style.pointerEvents = "none"; // a click is for the app now
  player.leave();
  timer = window.setTimeout(end, LEAVE * 1000 + 40);
}

/** From boot.ts, before the app's code is there. An extra window has no animation: it is not the app being opened. */
export function startSplash() {
  if (new URLSearchParams(location.search).has("window") || !firstTime()) return;
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const picked = startupAnimation((window as unknown as { mzBoot?: { anim?: unknown } | null }).mzBoot?.anim); // index.html
  html.dataset.splash = "in";
  if (picked === "none") return; // the plain background until the app is up
  const name = calm ? "still" : picked, { at } = ANIMATIONS[name];
  // A window that appears with its page has something in its first frame: all of Still's mark, the start of the others.
  const from = !native ? 0 : name === "still" ? 0.12 : 0.03;
  const light = html.classList.contains("light"), css = (v: string, or: string) => html.style.getPropertyValue(v) || or;
  const o: Play = {
    name, from, calm, light, W: innerWidth, H: innerHeight, dpr: devicePixelRatio || 1,
    accent: css("--color-accent", "#4f9cf9"), bg: css("--color-bg", light ? "#fafafa" : "#0b0d10"),
  };
  canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  const [w, h] = boxFor(name, o.W, o.H);
  // Its own size in the middle, whatever the window's becomes meanwhile. The stylesheet isn't here yet.
  canvas.style.cssText = `position:fixed;inset:0;margin:auto;width:${w}px;height:${h}px;z-index:100`;
  document.body.prepend(canvas); // not last: index.html says why

  const drawn = () => {
    if (!player) return;
    clearTimeout(timer);
    seen();
    player.go();
    timer = window.setTimeout(() => { played = true; leave(); }, (at - from) * 1000);
  };
  // A click, a tap or a key: whoever is here has no use for it.
  addEventListener("pointerdown", end);
  addEventListener("keydown", end);
  timer = window.setTimeout(end, DEAD_MS);
  if (!canvas.transferControlToOffscreen) { player = playSplash(canvas, o, drawn); return; }
  const off = canvas.transferControlToOffscreen(), wk = (worker = new SplashWorker());
  wk.onmessage = drawn;
  wk.onerror = end;
  wk.postMessage({ canvas: off, o }, [off]);
  player = { go: () => wk.postMessage("go"), leave: () => wk.postMessage("leave") };
}

/** The app is on the page and drawn as it will stay, or has had its time to be. */
export function appUp() {
  if (up) return;
  up = true;
  if (player) leave();
  else end();
}

/**
 * Whether anyone can see the window, and whether it has the focus.
 *
 * Anything that repaints or polls on its own clock reads this to do less when
 * nobody is looking. `hidden` comes from the page's own visibility, which the
 * backend drives on the desktop: hiding to the tray or minimising sets the
 * webview invisible (see `background.rs`), so `document.hidden` turns true.
 * `focused` is the ordinary window focus — the app behind another window is
 * still on screen, just not being worked in.
 */

export interface AppActivity {
  hidden: boolean;
  focused: boolean;
}

type Listener = (a: AppActivity) => void;

const listeners = new Set<Listener>();

/** Other windows lie over all of this one (Windows, `background.rs`; macOS makes the page hidden itself). */
let covered = false;

function read(): AppActivity {
  return {
    hidden: document.visibilityState === "hidden" || (covered && !document.hasFocus()),
    // hasFocus rather than the blur event alone: a click into an embedded
    // iframe (an HTML report) blurs the window but keeps the document focused.
    focused: document.hasFocus(),
  };
}

let current: AppActivity = read();

/** For styles.css: what moves on its own slows down behind another window, and stops when nothing of this one shows. */
const mark = () => {
  document.documentElement.toggleAttribute("data-behind", !current.focused);
  document.documentElement.toggleAttribute("data-unseen", current.hidden);
};
mark();

function update() {
  const next = read();
  if (next.hidden === current.hidden && next.focused === current.focused) return;
  current = next;
  mark();
  for (const fn of [...listeners]) fn(current);
}

document.addEventListener("visibilitychange", update);
window.addEventListener("focus", update);
window.addEventListener("blur", update);

export function setCovered(on: boolean) {
  covered = on;
  update();
}

export function appActivity(): AppActivity {
  return current;
}

/** Subscribe to changes. Returns the unsubscribe function. */
export function onAppActivity(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/**
 * `read` for something only a person looking needs, asked for by an event: at once while the window can be seen, otherwise
 * once, when it is seen again. An automation answering in the background had a hidden window read its lists 14 times a run.
 */
export function whenSeen(read: () => unknown): () => void {
  let owed = false;
  return () => {
    if (!current.hidden) return void read();
    if (owed) return;
    owed = true;
    const off = onAppActivity((a) => {
      if (a.hidden) return;
      off();
      owed = false;
      read();
    });
  };
}

/** How long nobody can see the window before what is kept only to make the next step quick is let go. */
export const AWAY_MS = 5 * 60_000;
let awayTimer = 0;
const onAway = new Set<() => void>();
/** Run `fn` each time the window has been out of sight for `AWAY_MS` (hidden to the tray, minimised, covered). */
export function whenAway(fn: () => void): void {
  onAway.add(fn);
  if (onAway.size > 1) return;
  const arm = (a: AppActivity) => {
    window.clearTimeout(awayTimer);
    if (a.hidden) awayTimer = window.setTimeout(() => onAway.forEach((f) => f()), AWAY_MS);
  };
  onAppActivity(arm);
  arm(current);
}

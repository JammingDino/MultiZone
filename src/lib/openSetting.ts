// Opening Settings at one place, apart from the search box: that brings the whole settings index, which the start-up script leaves out.
import { useApp } from "@/store/app";
import { landOn } from "@/lib/landOn";
import { smoothScroll } from "@/lib/smoothScroll";
import type { SettingsEntry } from "@/lib/settingsSearch";

const norm = (s: string | null) => (s ?? "").replace(/\s+/g, " ").trim();

/**
 * Open Settings on the tab holding `entry`, unfold Advanced if it hides there,
 * and bring the section into view with a brief highlight, however late it is
 * drawn (lib/landOn.ts).
 */
export function openSettingAt(entry: Pick<SettingsEntry, "tab" | "heading" | "advanced">) {
  const s = useApp.getState();
  s.openSettings();
  s.setSettingsTab(entry.tab);
  let unfolded = false;
  jump(entry.tab, (root) => {
    const h3s = [...root.querySelectorAll("h3")];
    const h3 = h3s.find((h) => norm(h.textContent) === entry.heading) ?? h3s.find((h) => norm(h.textContent).startsWith(entry.heading));
    if (h3) return sectionOf(h3, root);
    if (entry.advanced && !unfolded) {
      const toggle = [...root.querySelectorAll<HTMLButtonElement>('button[aria-expanded="false"]')].find((b) =>
        norm(b.textContent).startsWith("Advanced"),
      );
      if (toggle) {
        unfolded = true;
        toggle.click();
      }
    }
    return null;
  });
}

/** Open Settings → Memory at one memory, lit for a moment. */
export function openMemory(id: string) {
  const s = useApp.getState();
  s.openSettings();
  s.setSettingsTab("memory");
  jump("memory", (root) => root.querySelector<HTMLElement>(`[data-memory-id="${CSS.escape(id)}"], [data-memory-topic="${CSS.escape(id)}"]`), "center");
}

let stopJump = () => {};

/** One jump at a time: a new one drops the last. */
function jump(tab: string, find: (root: HTMLElement) => HTMLElement | null, block: ScrollLogicalPosition = "start") {
  stopJump();
  const scroll = (el: HTMLElement) => el.scrollIntoView({ block, behavior: smoothScroll() });
  stopJump = landOn(`[data-settings-content="${tab}"]`, find, (el) => reveal(el, scroll), scroll);
}

/** The same walk the index generator does: the largest box holding only this heading. */
function sectionOf(h3: HTMLElement, root: HTMLElement): HTMLElement {
  let el = h3;
  while (el.parentElement && el.parentElement !== root && el.parentElement.querySelectorAll("h3").length === 1) {
    el = el.parentElement;
  }
  return el;
}

function reveal(el: HTMLElement, scroll: (el: HTMLElement) => void) {
  el.setAttribute("data-settings-target", "");
  scroll(el);
  // Focus follows, so Tab continues from the setting rather than the search box.
  el.setAttribute("tabindex", "-1");
  el.focus({ preventScroll: true });
  el.classList.remove("mz-settings-flash");
  void el.offsetWidth; // restart the animation when the same section is picked twice
  el.classList.add("mz-settings-flash");
  window.setTimeout(() => el.classList.remove("mz-settings-flash"), 1800);
}

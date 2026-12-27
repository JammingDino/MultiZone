// A theme written onto <html>: the app's window and a shared chat's guest page (src/guest/chat.tsx) both wear it.
// Apart from the store, so the guest page does not load the app to be painted like it.

import type { ThemeColorKey, ThemePrefs } from "@/store/app";
import { afterPaint } from "@/lib/afterPaint";
import { accentButton, accentInkOn, shade } from "@/lib/color";
import { lookOf } from "@/lib/gridTheme";
import { BASE_PALETTE, isTranslucent, surfaceVars, windowAlpha } from "@/lib/themes";

export const THEME_COLOR_KEYS = {
  bg: "--color-bg",
  panel: "--color-panel",
  panelHover: "--color-panel-hover",
  border: "--color-border",
  text: "--color-text",
  textMuted: "--color-text-muted",
} as const;

let colours = "";

export function paintTheme(theme: ThemePrefs) {
  const html = document.documentElement;
  // Other colours on a page that is up: all of them in one frame (styles.css, data-repaint).
  const was = colours;
  colours = JSON.stringify([theme.mode, theme.mode === "light" ? theme.colorsLight : theme.colorsDark]);
  if (was && was !== colours) {
    html.dataset.repaint = "";
    afterPaint(() => { delete html.dataset.repaint; });
  }
  html.classList.toggle("light", theme.mode === "light");
  html.classList.toggle("dark", theme.mode === "dark");
  html.style.colorScheme = theme.mode; // makes native form controls (select, input) match the theme
  html.style.setProperty("--color-accent", theme.accent);
  // Away from the page: lighter on a dark theme, darker on a light one — the
  // direction the two shipped defaults already went. This used to be set to the
  // accent itself, which left every filled button inert under the pointer.
  html.style.setProperty(
    "--color-accent-hover",
    shade(theme.accent, theme.mode === "light" ? -0.14 : 0.14),
  );
  // What the accent may colour once text has to read on it (AA, 4.5:1): a filled
  // button's fill and ink, and the accent as text on the panel. Where the accent
  // already reads these are the accent itself. Set from the panel below.
  const button = accentButton(theme.accent);
  html.style.setProperty("--color-accent-fill", button.fill);
  html.style.setProperty("--color-on-accent", button.ink);
  html.style.setProperty("--color-accent-fill-hover", button.hover);
  // Accent text sits on the page background (title bar, banners) as well as on panels: read on the worst of them.
  const pal = { ...BASE_PALETTE[theme.mode], ...(theme.mode === "light" ? theme.colorsLight : theme.colorsDark) };
  html.style.setProperty("--color-accent-ink", accentInkOn(theme.accent, [pal.bg, pal.panel, pal.panelHover]));
  html.style.setProperty("--color-danger-ink", accentInkOn(theme.mode === "light" ? "#b42122" : "#f26464", [pal.bg, pal.panel, pal.panelHover]));
  html.classList.toggle("shadows", !!theme.shadowsEnabled);
  // The composer's tokens are pure CSS (PromptHighlight), so they follow the
  // message style through a class rather than each overlay reading the store.
  html.classList.toggle("mz-editorial", theme.messageStyle === "editorial");
  html.dataset.cards = lookOf(theme.gridCards); // the look of a board's cards (styles.css)

  // Glass and the see-through window: classes for which is on, and the numbers
  // they are drawn with (lib/themes.ts).
  const glass = !!theme.glassEnabled;
  html.classList.toggle("glass", glass);
  for (const s of ["frosted", "clear", "tinted"] as const) {
    html.classList.toggle(`glass-${s}`, glass && (theme.glassStyle ?? "frosted") === s);
  }
  html.classList.toggle("translucent", isTranslucent(theme));
  html.classList.toggle("see-through", windowAlpha(theme) < 1);
  const backdrop = (theme.backdrop ?? "solid") !== "solid";
  html.classList.toggle("backdrop", backdrop);
  html.classList.toggle("backdrop-motion", backdrop && !!theme.backdropMotion);
  for (const [name, value] of Object.entries(surfaceVars(theme))) html.style.setProperty(name, value);
  // Palette overrides for the mode being shown. Every key is cleared first, so
  // switching modes (or resetting a colour) drops back to the stylesheet value
  // instead of leaving the other mode's inline override in place.
  const overrides = (theme.mode === "light" ? theme.colorsLight : theme.colorsDark) ?? {};
  for (const [key, cssVar] of Object.entries(THEME_COLOR_KEYS)) {
    const value = overrides[key as ThemeColorKey];
    // One that is no colour (set over the API) would blank the surface it paints.
    if (value && CSS.supports("color", value)) html.style.setProperty(cssVar, value);
    else html.style.removeProperty(cssVar);
  }
  // The strong border shade is derived rather than exposed — one fewer control
  // for something no one wants to tune independently.
  if (overrides.border && CSS.supports("color", overrides.border)) html.style.setProperty("--color-border-strong", overrides.border);
  else html.style.removeProperty("--color-border-strong");
}

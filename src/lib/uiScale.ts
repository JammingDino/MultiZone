/**
 * How big the interface is when nobody has chosen a size (T179). One number for
 * the whole app: it sets the root font size, which every size in it is a
 * multiple of, and message text goes with it.
 *
 * It answers to the screen, not the window: half a 4K screen is read from as
 * far away as all of it. A screen that is already scaled (Windows at 150%)
 * reports fewer pixels, so it needs less from us.
 */
export function screenScale(s: { width: number; height: number; dpr: number }): number {
  const short = Math.min(s.width, s.height), long = Math.max(s.width, s.height);
  if (short >= 2000) return 1.5; // 4K at 100%
  if (short >= 1700 || (long >= 2560 && s.dpr === 1)) return 1.25; // 4K at 125%; 2560x1440 at 100%
  if (long >= 2560) return 1.125; // 4K at 150%
  return 1;
}

export const thisScreen = () => screenScale({ width: window.screen?.width ?? 0, height: window.screen?.height ?? 0, dpr: window.devicePixelRatio || 1 });

type Sizes = { uiSizeAuto?: boolean; uiFontSize?: unknown; fontSize?: unknown; fontSizeLinked?: unknown };

/** The app's own defaults: a stored 16 or 14 is not a choice, as rows written before 0.23 hold every default. */
export const UI_PX = 16, MESSAGE_PX = 14;

/** Whether a stored row that says nothing about it follows the screen: only if no size in it was picked by hand. */
export const followsScreen = (stored: Sizes): boolean =>
  typeof stored.uiSizeAuto === "boolean" ? stored.uiSizeAuto
  : !stored.fontSizeLinked && [stored.uiFontSize ?? UI_PX, stored.fontSize ?? MESSAGE_PX].every((v, i) => typeof v !== "number" || v === [UI_PX, MESSAGE_PX][i]);

/** The Appearance sliders' ranges; a value set over the API outside them (0 made message text invisible) is held to them. */
export const UI_RANGE = [12, 28] as const, MESSAGE_RANGE = [10, 32] as const;
const within = (v: unknown, [lo, hi]: readonly [number, number], d: number) =>
  typeof v === "number" && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : d;

/** The two sizes in use, in px: the interface's and message text's. */
export function sizesFor(s: Sizes, scale: number): { ui: number; message: number } {
  if (s.uiSizeAuto) return { ui: UI_PX * scale, message: Math.round(MESSAGE_PX * scale * 2) / 2 };
  const message = within(s.fontSize, MESSAGE_RANGE, MESSAGE_PX);
  // Linked keeps the ratio the defaults have (16 px interface to 14 px messages).
  return { message, ui: s.fontSizeLinked ? Math.round((message / MESSAGE_PX) * UI_PX) : within(s.uiFontSize, UI_RANGE, UI_PX) };
}

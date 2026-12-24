/**
 * Reading a colour someone typed (0.11.3).
 *
 * Every colour in the app is stored as `#rrggbb` — the theme writes them
 * straight into inline styles and the API validates them as hex — but a hex
 * colour arrives in more than one shape: with or without the `#`, in either
 * case, and often as the three-digit shorthand a CSS file was written in. All
 * of those are the same colour, and a field that accepts only one of them is a
 * field that rejects a value the user correctly pasted.
 */

/**
 * The canonical `#rrggbb` form of a typed colour, or `null` if it isn't one.
 *
 * Deliberately hex-only: named CSS colours would parse here and then have to
 * survive a round trip through a native colour swatch, which cannot show one,
 * and through the theme API, which does not accept one.
 */
export function normalizeHex(input: string): string | null {
  const body = input.trim().replace(/^#/, "");
  if (!/^[0-9a-fA-F]+$/.test(body)) return null;
  if (body.length === 3) {
    return `#${[...body].map((c) => c + c).join("").toLowerCase()}`;
  }
  if (body.length === 6) return `#${body.toLowerCase()}`;
  return null;
}

/** A CSS colour as it stands (hex, a name, `rgb()`), or null for text that is more than one: for markup built as a string. */
export function safeColour(input: string | null | undefined): string | null {
  return input && /^(#[0-9a-f]{3,8}|[a-z]{3,24}|(rgb|hsl|oklch|lab|lch|oklab|hwb)a?\([\w\s.,%/+-]*\))$/i.test(input) ? input : null;
}

/** True when the text is a colour this app can store. */
export function isHex(input: string): boolean {
  return normalizeHex(input) !== null;
}

/**
 * The same colour moved towards white (positive `amount`) or black (negative),
 * as a fraction of the distance to it. Used for the accent's hover shade.
 *
 * The theme shipped a hand-picked `--color-accent-hover` per mode, and then
 * every custom accent overwrote it with the accent itself — so the moment a
 * user picked their own colour, every filled button in the app stopped
 * reacting to the pointer. Deriving it means any accent gets a hover.
 */
export function shade(hex: string, amount: number): string {
  const c = normalizeHex(hex);
  if (!c) return hex;
  const towards = amount >= 0 ? 255 : 0;
  const f = Math.min(1, Math.abs(amount));
  const mix = (channel: number) => Math.round(channel + (towards - channel) * f);
  const parts = [1, 3, 5].map((i) => mix(parseInt(c.slice(i, i + 2), 16)));
  return `#${parts.map((n) => n.toString(16).padStart(2, "0")).join("")}`;
}

/**
 * The text colour for a label on a filled `background`: white, unless white
 * falls under 3:1 on it (amber, green, a light accent), then near-black.
 * Anything that isn't hex (a CSS variable) keeps white, as before.
 */
export function inkOn(background: string): string {
  if (!normalizeHex(background)) return "#ffffff";
  return contrast(background, "#ffffff") >= 3 ? "#ffffff" : "#111111";
}

const lum = (hex: string) => {
  const c = normalizeHex(hex) ?? "#000000";
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  const [r, g, b] = [1, 3, 5].map((i) => lin(parseInt(c.slice(i, i + 2), 16) / 255));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

/** The WCAG contrast ratio of two hex colours. */
export function contrast(a: string, b: string): number {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/**
 * A zone colour as a filled button's background: the colour itself, unless its
 * ink is white and white reads under 4.5:1 on it (violet, indigo), then darkened
 * just enough that it does. The stored colour is never changed.
 */
export function fillFor(accent: string): string {
  if (!normalizeHex(accent) || inkOn(accent) !== "#ffffff") return accent;
  let fill = normalizeHex(accent)!;
  for (let k = 0.04; contrast(fill, "#ffffff") < 4.5 && k <= 1; k += 0.04) fill = shade(accent, -k);
  return fill;
}

/**
 * How much of `accent` (as a percentage, at most `max`) can go into a
 * `color-mix` with `text` and still read at 4.5:1 on `surface`; the rest is the
 * text colour. Steps of 5, so a colour that already reads keeps `max`.
 */
export function inkMix(accent: string, surface: string, text: string, max: number): number {
  const a = normalizeHex(accent), t = normalizeHex(text);
  if (!a || !t) return max;
  const ch = (h: string, i: number) => parseInt(h.slice(i, i + 2), 16);
  const mixed = (p: number) => `#${[1, 3, 5].map((i) => Math.round((ch(a, i) * p + ch(t, i) * (100 - p)) / 100).toString(16).padStart(2, "0")).join("")}`;
  let p = max;
  while (p > 0 && contrast(mixed(p), surface) < 4.5) p -= 5;
  return p;
}

/**
 * The accent as text on `surface`: the accent itself when it reads at 4.5:1,
 * else moved toward black on a light surface (white on a dark one) just far
 * enough that it does. The accent is untouched wherever it is a fill or a line.
 */
export function accentInk(accent: string, surface: string): string {
  if (!normalizeHex(accent) || !normalizeHex(surface)) return accent;
  const toward = lum(surface) > 0.4 ? -1 : 1;
  let ink = accent;
  for (let k = 0.04; contrast(ink, surface) < 4.5 && k <= 1; k += 0.04) ink = shade(accent, toward * k);
  return ink;
}

/** The accent as text that has to read on several surfaces (page background, panel, hovered row): on the worst of them. */
export function accentInkOn(accent: string, surfaces: string[]): string {
  const ok = surfaces.filter((c) => normalizeHex(c));
  if (!ok.length) return accent;
  return accentInk(accent, ok.reduce((a, b) => (contrast(accent, b) < contrast(accent, a) ? b : a)));
}

/** A filled button's colours for an accent: white text on the accent darkened
 *  until it reads at 4.5:1 (as far as a third of the way to black, so the button
 *  is still that colour), else dark text on the accent itself (yellow, green);
 *  and the fill under the pointer. */
export function accentButton(accent: string): { fill: string; ink: string; hover: string } {
  let fill = normalizeHex(accent) ?? accent;
  for (let k = 0.02; normalizeHex(accent) && contrast(fill, "#ffffff") < 4.5 && k <= 0.34; k += 0.02) fill = shade(accent, -k);
  const white = !normalizeHex(accent) || contrast(fill, "#ffffff") >= 4.5;
  if (!white) fill = normalizeHex(accent)!;
  return { fill, ink: white ? "#ffffff" : "#111111", hover: shade(fill, white ? -0.12 : 0.12) };
}

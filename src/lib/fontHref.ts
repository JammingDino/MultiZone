/** The Google Fonts stylesheet for a picked face; "" for none and for Inter, which ships with the app (assets/fonts/inter.css).
 *  The only place the app names Google Fonts: scripts/no-google-fonts.test.mjs holds it to that. */
export function pickedFontHref(family?: string): string {
  if (!family || family.toLowerCase() === "inter") return "";
  return `https://fonts.googleapis.com/css2?family=${encodeURIComponent(family)}:wght@400;500;600;700&display=swap`;
}

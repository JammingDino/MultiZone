/** A whole number as people write it ("50,000", "50 000"), or null: never the first digits of something else. */
export function wholeNumber(text: string): number | null {
  const t = text.trim();
  return /^(\d+|\d{1,3}([,\s]\d{3})+)$/.test(t) ? Number(t.replace(/[,\s]/g, "")) : null;
}

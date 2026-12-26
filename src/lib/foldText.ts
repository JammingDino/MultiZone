/** Text as a search box compares it: case and Latin accents aside, however the accent was typed. Japanese and Thai marks stay. */
export const fold = (s: string): string => s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

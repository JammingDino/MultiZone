/** An email's indexed text opens "Email from X to Y, date. Subject: S" and then the body: split it so a result can show sender and subject as meta and start at the body. */
export function mailSnippet(text: string): { from: string; subject: string; body: string } | null {
  const m = /^Email from (.+?) to .*?, [^.\n]*\d{4}\. Subject: ([^\n]*)(?:\n\n([\s\S]*))?$/.exec(text);
  return m ? { from: m[1], subject: m[2], body: m[3] ?? "" } : null;
}

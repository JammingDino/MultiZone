/** A calendar link that may be asked without a secure connection and has a password or key in it (docs/TRIGGERS.md). */
export function keyInTheOpen(link: string | undefined): boolean {
  const m = /^\s*(?:http|webcal):\/\/([^/?#]*)([^#]*)/i.exec(link ?? "");
  return !!m && (m[1].includes("@") || /[?&][^=&]*(?:key|token|pass|pwd|secret|auth|sig)[^=&]*=[^&]|\/private-/i.test(m[2]));
}

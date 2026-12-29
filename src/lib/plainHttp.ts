/**
 * A browser gives a page on a plain http address (a phone on the home network) neither `crypto.randomUUID`, which every
 * sent message needs, nor `navigator.clipboard`. Imported first by a page, this puts both back.
 */
export const uuid = () =>
  "10000000-1000-4000-8000-100000000000".replace(/[018]/g, (c) => (+c ^ (crypto.getRandomValues(new Uint8Array(1))[0] & (15 >> (+c / 4)))).toString(16)) as ReturnType<Crypto["randomUUID"]>;

/** Why a page has no microphone to ask for: on plain http a browser gives none, whatever the person allows. */
export const noMicrophone = () => new Error(isSecureContext ? "This window cannot record sound."
  : "Your browser only lets a secure (https) page use the microphone. Turn on Tailscale HTTPS in Settings → Phone & remote, or use the phone app.");

/**
 * On plain http a hotel's or a train's network answers in the computer's place, with its sign-in page. Its own answers are
 * never pages, so that is no answer: worded as a browser words a dead network.
 */
export function noPage(res: Response): Response {
  // 511 is the standard's own status for such a page.
  if ((res.ok || res.status === 511) && res.headers.get("Content-Type")?.startsWith("text/html")) throw new TypeError("Failed to fetch");
  return res;
}

async function writeText(text: string) {
  const back = document.activeElement as HTMLElement | null, box = document.createElement("textarea");
  box.value = text;
  box.style.position = "fixed";
  box.style.opacity = "0";
  document.body.append(box);
  box.select();
  const ok = document.execCommand("copy");
  box.remove();
  back?.focus({ preventScroll: true });
  if (!ok) throw new Error("The browser refused to copy.");
}

if (!crypto.randomUUID) crypto.randomUUID = uuid;
if (typeof document !== "undefined" && !navigator.clipboard) Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });

import { useEffect, useState } from "react";
import { incomingPairLink } from "@/lib/remote/mapping";
import { isPhoneApp } from "@/lib/remote/phone";
import type { ShareIntake } from "@/lib/shareIntake";

/**
 * A `multizone://pair` link that opened the phone app (the computer's QR code scanned with the camera). Held for the
 * pairing screen, which shows the address and waits for a press; a link that isn't a plain one is dropped. Asked for
 * apart from the other intake (`useAppData`) because the pairing screen is up with no app behind it.
 */
export function usePairLink() {
  const [link, setLink] = useState<string | null>(null);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window) || !isPhoneApp()) return;
    const take = () => void import("@tauri-apps/api/core")
      .then((m) => m.invoke<ShareIntake | null>("take_share_intake", { pairOnly: true }))
      .then((p) => { if (p?.action === "pair" && p.text && incomingPairLink(p.text)) setLink(p.text); })
      .catch((e) => console.warn("couldn't read the pairing link", e));
    (window as unknown as { __mzPairIntake?: () => void }).__mzPairIntake = take;
    take();
  }, []);
  return [link, setLink] as const;
}

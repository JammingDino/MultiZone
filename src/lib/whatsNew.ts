// When to show a version's release notes after an update (pure, so it is testable).

export interface WhatsNewInput {
  enabled: boolean;
  /** Version whose notes were last shown or recorded; "" on an install that never recorded one. */
  seen: string;
  current: string;
  /** Nothing configured yet: a brand-new install is not an update. */
  freshInstall: boolean;
  hasNotes: boolean;
}

/** `show`: open the dialog. `record`: remember `current` as seen. */
export function whatsNewDecision(i: WhatsNewInput): { show: boolean; record: boolean } {
  if (!i.current || i.seen === i.current) return { show: false, record: false };
  // A fresh install, or a version with no notes, is recorded silently so the next update compares correctly.
  if (i.freshInstall || !i.hasNotes) return { show: false, record: true };
  return { show: i.enabled, record: !i.enabled };
}

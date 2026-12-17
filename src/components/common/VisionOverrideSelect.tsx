import { useApp } from "@/store/app";
import { isVisionCapable } from "@/lib/vision";
import { isMediaCapable } from "@/lib/media";

const MEDIA_INPUT = {
  image: { key: "visionOverrides", label: "Images", off: "No converts images to text (OCR) first" },
  audio: { key: "audioOverrides", label: "Audio", off: "No sends a transcript" },
  video: { key: "videoOverrides", label: "Video", off: "No refuses video" },
} as const;

/**
 * The same per-model setting as a plain Yes/No (4 Dec review): on Auto the
 * answer is the one detected from the model name, a click pins it, and "Auto"
 * unpins it. A pinned answer is filled with the accent; an automatic one is only
 * shaded, so the difference shows without a third option to read.
 */
export function MediaInputToggle({ model, kind }: { model: string; kind: keyof typeof MEDIA_INPUT }) {
  const { key, label, off } = MEDIA_INPUT[kind];
  const overrides = useApp((s) => s.appSettings[key]);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const m = model.trim();
  const pinned = m ? overrides[m] : undefined;
  const yes = pinned ? pinned === "on" : kind === "image" ? isVisionCapable(m) : isMediaCapable(m, kind);

  function save(next: "on" | "off" | null) {
    if (!m) return;
    const map = { ...overrides };
    if (next) map[m] = next;
    else delete map[m];
    setAppSettings({ [key]: map });
  }

  return (
    <div role="group" aria-label={label}>
      <div className="mb-1 flex flex-wrap items-center justify-between gap-x-2 text-xs text-[var(--color-text-muted)]">
        <span>{label}</span>
        {pinned ? (
          <button
            type="button"
            onClick={() => save(null)}
            title="Go back to detecting it from the model name"
            className="text-[10px] hover:text-[var(--color-accent)]"
          >
            Set · back to Auto
          </button>
        ) : (
          <span className="text-[10px] opacity-70" title="Detected from the model name. Click Yes or No to set it yourself.">
            Auto
          </span>
        )}
      </div>
      <div
        className="flex overflow-hidden rounded border border-[var(--color-border)]"
        title={`Yes sends it to the model as it is. ${off}.`}
      >
        {([true, false] as const).map((v) => {
          const chosen = yes === v;
          return (
            <button
              key={String(v)}
              type="button"
              aria-pressed={chosen}
              disabled={!m}
              onClick={() => save(v ? "on" : "off")}
              className={`flex-1 py-1.5 text-xs transition disabled:opacity-50 ${
                !chosen
                  ? "text-[var(--color-text-muted)] hover:bg-[var(--color-panel-hover)]"
                  : pinned
                    ? "bg-[var(--color-accent-fill)] font-medium text-[var(--color-on-accent)]"
                    : "bg-[var(--color-panel-hover)] font-medium"
              }`}
            >
              {v ? "Yes" : "No"}
            </button>
          );
        })}
      </div>
    </div>
  );
}

/** The three, under one heading: the zone editor's More options and Settings → Providers show the same block. */
export function MediaInputs({ model }: { model: string }) {
  return (
    <div>
      <div className="mb-1.5 text-xs text-[var(--color-text-muted)]">
        What {model.trim() || "the model"} can take in <span className="opacity-70">· applies to every zone on this model</span>
      </div>
      {/* items-end: a pinned caption can wrap to two lines on a phone; the Yes/No rows stay level. */}
      <div className="grid grid-cols-3 items-end gap-3">
        <MediaInputToggle model={model} kind="image" />
        <MediaInputToggle model={model} kind="audio" />
        <MediaInputToggle model={model} kind="video" />
      </div>
    </div>
  );
}

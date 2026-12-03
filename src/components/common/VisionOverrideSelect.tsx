import { useApp } from "@/store/app";
import { isVisionCapable } from "@/lib/vision";
import { isMediaCapable, type MediaKind } from "@/lib/media";

/**
 * Three-way per-model override for image input — Auto / On / Off — stored in
 * the `visionOverrides` app setting keyed by the exact model name (so the same
 * model shares one setting across zones, quick chat, and one-shot overrides).
 * Auto defers to the name heuristic (lib/vision.ts); On always sends images to
 * the model; Off always converts them to text via OCR first.
 */
export function VisionOverrideSelect({ model, className }: { model: string; className?: string }) {
  const visionOverrides = useApp((s) => s.appSettings.visionOverrides);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const m = model.trim();
  const value = (m && visionOverrides[m]) || "auto";
  const detected = isVisionCapable(m);

  async function onChange(next: string) {
    if (!m) return;
    const map = { ...visionOverrides };
    if (next === "auto") delete map[m];
    else map[m] = next as "on" | "off";
    await setAppSettings({ visionOverrides: map });
  }

  return (
    <select
      value={value}
      onChange={(e) => onChange(e.target.value)}
      disabled={!m}
      className={className ?? "input"}
      title="Whether attached images are sent to this model directly or converted to text via OCR first. Auto detects support from the model name — override it when detection gets your model wrong."
    >
      <option value="auto">
        {m
          ? `Auto — ${detected ? "detected as image-capable" : "not detected, images sent as OCR text"}`
          : "Auto (set a model first)"}
      </option>
      <option value="on">On — always send images to the model</option>
      <option value="off">Off — always convert images to text (OCR)</option>
    </select>
  );
}

/**
 * The same three-way choice for audio and video input (0.18.1), stored in
 * `audioOverrides` / `videoOverrides`. On sends the file itself; Off transcribes
 * audio and refuses video.
 */
export function MediaOverrideSelect({ model, kind }: { model: string; kind: MediaKind }) {
  const key = kind === "audio" ? "audioOverrides" : "videoOverrides";
  const overrides = useApp((s) => s.appSettings[key]);
  const setAppSettings = useApp((s) => s.setAppSettings);
  const m = model.trim();
  const value = (m && overrides[m]) || "auto";
  const detected = isMediaCapable(m, kind);
  const noun = kind === "audio" ? "audio" : "video";

  async function onChange(next: string) {
    if (!m) return;
    const map = { ...overrides };
    if (next === "auto") delete map[m];
    else map[m] = next as "on" | "off";
    await setAppSettings({ [key]: map });
  }

  return (
    <select value={value} onChange={(e) => onChange(e.target.value)} disabled={!m} className="input">
      <option value="auto">{m ? `Auto — ${detected ? "detected" : "not detected"}` : "Auto (set a model first)"}</option>
      <option value="on">On — send the {noun} itself</option>
      <option value="off">{kind === "audio" ? "Off — send a transcript" : "Off — refuse video"}</option>
    </select>
  );
}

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
      <div className="mb-1 flex items-center justify-between text-xs text-[var(--color-text-muted)]">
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
                    ? "bg-[var(--color-accent)] font-medium text-white"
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

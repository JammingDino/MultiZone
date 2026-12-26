import { useRef, useState } from "react";
import { usePinchZoom } from "@/lib/pinchZoom";

/** A picture, or the pages of a PDF sent as pictures, in a preview dialog: fitted, and zoomed with a pinch. */
export function PreviewPictures({ pictures, alt }: { pictures: string[]; alt?: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [zoom, setZoom] = useState(1);
  // The size it fits at, taken as a pinch leaves it: every zoom is a multiple of it.
  const [fit, setFit] = useState<number | null>(null);
  usePinchZoom(box, zoom, (z) => {
    if (zoom === 1) setFit(box.current?.querySelector("img")?.clientWidth ?? null);
    setZoom(z);
  }, 1, 6);
  const wide = zoom > 1 && fit ? { width: fit * zoom, maxWidth: "none", maxHeight: "none" } : undefined;

  if (alt !== undefined) {
    return (
      <div ref={box} className="max-h-[75vh] max-w-full overflow-auto overscroll-contain">
        <img src={pictures[0]} alt={alt} style={wide} className="block max-h-[75vh] max-w-full rounded object-contain" />
      </div>
    );
  }
  return (
    <div ref={box} className="max-h-[75vh] max-w-[80vw] overflow-auto overscroll-contain">
      <div className="flex w-fit min-w-full flex-col items-center gap-4">
        {pictures.map((src, i) => (
          <div key={i} className="flex flex-col items-center gap-1">
            <span className="text-xs text-[var(--color-text-muted)]">Page {i + 1}</span>
            <img src={src} alt={`Page ${i + 1}`} style={wide} className="max-w-full rounded border border-[var(--color-border)]" />
          </div>
        ))}
      </div>
    </div>
  );
}

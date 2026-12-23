// Draws the start-up animation off the page's own thread (bootSplash.ts), which is busy starting the app meanwhile.
import { playSplash, type Play } from "./splash";

let play: ReturnType<typeof playSplash>;
self.onmessage = ({ data }: MessageEvent<"go" | "leave" | { canvas: OffscreenCanvas; o: Play }>) => {
  if (data === "go" || data === "leave") play[data]();
  else play = playSplash(data.canvas, data.o, () => self.postMessage("drawn"));
};

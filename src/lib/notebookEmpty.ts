import type { Notebook } from "./types";

/** Nothing recorded, transcribed or noted yet: a notebook that is still a blank page. */
export const isEmptyNotebook = (n: Pick<Notebook, "status" | "hasAudio" | "segments" | "entries">) =>
  n.status === "new" && !n.hasAudio && !n.segments?.length && !n.entries?.length;

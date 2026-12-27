/** Zoom is counted from fit-to-width. */
const MAX_ZOOM = 6;

/** The most a diagram zooms: a very wide one, shrunk far to fit, still reaches twice its own size. */
export function maxZoom(natural: number, shown: number) {
  return natural > 0 && shown > 0 ? Math.max(MAX_ZOOM, (2 * natural) / shown) : MAX_ZOOM;
}

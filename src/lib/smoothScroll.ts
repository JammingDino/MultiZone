/** `behavior` for a scroll the app makes. A browser slides a "smooth" one with Reduce Motion on too. */
export const smoothScroll = (): ScrollBehavior => (matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth");

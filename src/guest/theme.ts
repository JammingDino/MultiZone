// The host's theme as a guest's page wears it, kept for the next visit's first paint, with the guest's own light or dark
// over it if they chose one. The same for a shared chat's page and a shared board with chats open on it.
import type { ThemePrefs } from "@/store/app";
import { recall } from "./who.ts";

export const THEME = "mzGuestTheme", MODE = "mzGuestMode";
export const system = () => (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");
export function readTheme(): Partial<ThemePrefs> | null { try { return JSON.parse(recall(THEME) ?? "null"); } catch { return null; } }
export const guestTheme = (host: Partial<ThemePrefs> | null, own: string | null): ThemePrefs =>
  ({ accent: "#4f9cf9", ...host, mode: own === "light" || own === "dark" ? own : host?.mode ?? system() }) as ThemePrefs;

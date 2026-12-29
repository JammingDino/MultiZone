/**
 * Packs (docs/PACKS.md): the shapes Rust's `commands/packs.rs` speaks, and how
 * any entry point (a zone's menu, a board, the palette, a file dropped on the
 * zone library) opens Settings → Data → Packs with something already chosen.
 */
import { create } from "zustand";
import { fileSlug } from "@/lib/exportText";
import { useApp } from "@/store/app";
import type { ItemText } from "@/lib/itemTexts";

export const PACK_KIND = "multizone.pack";

export interface PackSelection {
  name?: string;
  zoneIds?: string[];
  skillIds?: string[];
  skillFolders?: string[];
  mcpServerIds?: string[];
  savedRunIds?: string[];
  triggerIds?: string[];
  boardIds?: string[];
}

export type Pack = { kind: typeof PACK_KIND; version: number; name: string; /** `leftOut`: how many cards stayed with their owner. */ boards?: { leftOut?: number }[] } & Record<string, unknown>;

export type PackItemKind = "zone" | "skill" | "skillFolder" | "mcpServer" | "savedRun" | "automation" | "board";

export interface PackPreview {
  name: string;
  description: string | null;
  appVersion: string | null;
  items: { kind: PackItemKind; name: string; installAs: string; detail: string; needs?: string[]; scripts?: string[]; texts: ItemText[] }[];
  runsCode: string[];
  renamed: number;
  /** A library pack's, to send with its install. */
  hash?: string;
}

export interface PackInstallResult {
  installed: { kind: PackItemKind; id: string; name: string }[];
  renamed: number;
  failures: string[];
}

export interface LibraryPackRow {
  id: string;
  name: string;
  description: string | null;
  version: string;
  installedVersion: string | null;
  updateAvailable: boolean;
}
export interface LibraryView { source: string; name: string | null; packs: LibraryPackRow[]; error: string | null }
export interface UpdateItem {
  kind: PackItemKind;
  packId: string;
  name: string;
  status: "added" | "removed" | "changed";
  lines: string[];
  /** The new version's own texts. */
  texts: ItemText[];
  /** Edited here and changed in the pack: the user chooses. */
  edited: boolean;
  deletedHere: boolean;
  /** Installed before boards and automations kept track: nobody can tell whether you changed it, so it counts as edited. */
  unsure: boolean;
  /** A board or an automation: the new one can be added beside yours. */
  canKeepBoth: boolean;
  /** An automation that starts in another way now: the new one is added beside yours, whatever you choose. */
  beside: boolean;
}
export type UpdateChoice = "mine" | "theirs" | "both";
export interface UpdatePreview { packId: string; name: string; fromVersion: string; toVersion: string; upToDate: boolean; items: UpdateItem[]; runsCode: string[]; seen: string }
export interface UpdateResult { version: string; updated: string[]; kept: string[]; added: string[]; removedFromPack: string[]; skipped: string[]; failures: string[] }

export const KIND_LABEL: Record<PackItemKind, string> = {
  zone: "Zone",
  skill: "Skill",
  skillFolder: "Skill (folder)",
  mcpServer: "MCP server",
  savedRun: "Saved run",
  automation: "Automation",
  board: "Board",
};

/** What a choice about an item you changed does, in words. */
export function choiceHint(kind: PackItemKind, choice: UpdateChoice): string {
  if (choice === "mine") return "Yours stays exactly as it is.";
  if (choice === "both") return `Yours stays as it is. The new one is added beside it${kind === "automation" ? ", switched off," : ""} and is the one later updates change.`;
  if (kind === "board") return "Yours is replaced. What is on it is kept in the board's History (not its paper or scale).";
  if (kind === "automation") return "What you changed in its steps and settings is replaced, for good.";
  return "What you changed is replaced, for good.";
}

/** The parsed file when `text` is a pack, else null. */
export function packFromText(text: string): Pack | null {
  try {
    const v = JSON.parse(text);
    return v && typeof v === "object" && v.kind === PACK_KIND ? (v as Pack) : null;
  } catch {
    return null;
  }
}

/** A file name for a pack: `research-buddy.mzpack.json`. */
export function packFileName(name: string): string {
  return `${fileSlug(name, "pack")}.mzpack.json`;
}

/** What an entry point asked the Packs section to show: a selection to share, or a file to install. */
export const usePackRequest = create<{ share: PackSelection | null; install: Pack | null; nonce: number }>(() => ({
  share: null,
  install: null,
  nonce: 0,
}));

/** Open Settings → Data at Packs, with `req` chosen. */
export function openPacks(req: { share?: PackSelection; install?: Pack } = {}) {
  usePackRequest.setState((s) => ({ share: req.share ?? null, install: req.install ?? null, nonce: s.nonce + 1 }));
  useApp.setState({ settingsTab: "data" });
  useApp.getState().openSettings();
  setTimeout(() => document.getElementById("packs")?.scrollIntoView({ block: "start" }), 300);
}

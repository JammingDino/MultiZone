# Packs

*Sharing phase 1 (docs/designs/sharing-and-platforms.md), 12 Dec 2026, w3.*

A pack is one JSON file (`name.mzpack.json`) holding any mix of zones, skills, folder skills, MCP servers, saved runs and boards. Send it to a friend; they install it in one step.

## Make one

- **Settings → Data → Packs → Choose what to share**, then **Save pack…**.
- Or from where the thing lives: a zone's right-click menu (**Share as a pack…**), a board's menu (**Share as a pack…**), or the palette (**Share or install a pack…**).
- A zone brings the MCP servers its tools use; a saved run brings its zone.

## What never goes in

- API keys, tokens, passwords: MCP env and header values are blanked (the names stay, so the friend is told what to fill in); fields named like a secret (`apiKey`, `token`, `password`, `Authorization`, …) are emptied; strings that look like a key (`sk-…`, `ghp_…`, `xox…-`, `AKIA…`, JWTs, `Bearer …`) become `[removed]`; `?api_key=…` in a URL loses its value.
- Paths in your home folder: `/Users/you/…`, `/home/you/…`, `C:\Users\you\…` become `~/…`.
- A zone's provider and model (it follows the friend's chat model), its fallback zone and library link.
- Board sound recordings and project links.

Tested in `commands/packs.rs` (`stripping_takes_out_keys_tokens_secrets_and_home_paths`).

## Install one

- **Settings → Data → Packs → Install a pack…**, or drop the file on the zone library (Add zones → file or link).
- A preview lists every item, what it is, the name it installs under, env names to fill in, and a warning box for anything that runs code here: an MCP server that starts a program, a folder skill's scripts.
- Nothing blocks on a prompt (your decision of 12 Dec): **Install** installs it all. Skills arrive switched on; MCP servers are on and connect.
- **Name clashes**: a name you already have gets " (2)", " (3)", … (a skill `name-2`, since it is typed as `/name`). Every install mints new ids, so nothing you have is overwritten and installing twice gives two copies.

## Over the API

| Route | |
| --- | --- |
| `POST /api/packs/export` | `{selection: {name?, zoneIds, skillIds, skillFolders, mcpServerIds, savedRunIds, boardIds}}` → the pack |
| `POST /api/packs/preview` | `{pack}` → items with `installAs`, `needs`, `scripts`; `runsCode`; `renamed` |
| `POST /api/packs/install` | `{pack}` → `{installed: [{kind, id, name}], renamed, failures}` |

`app_control` (an agent) may not install a pack whose zones carry approval rules.

## Not yet

- A library others publish to, and updates (phase 2). `multizone://install?url=` links.
- Packs are JSON, not zip: a folder skill carries its text files only (up to 100); binary files are left out.

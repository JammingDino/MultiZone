# Packs

*Sharing phase 1 (docs/designs/sharing-and-platforms.md), 12 Dec 2026, w3.*

A pack is one JSON file (`name.mzpack.json`) holding any mix of zones, skills, folder skills, MCP servers, saved runs, automations and boards. Send it to a friend; they install it in one step.

## Make one

- **Settings → Data → Packs → Choose what to share**, then **Save pack…**.
- Or from where the thing lives: a zone's right-click menu (**Share as a pack…**), a board's menu (**Share as a pack…**), or the palette (**Share or install a pack…**).
- A zone brings the MCP servers its tools use; a saved run or an automation brings its zones.

## What never goes in

- API keys, tokens, passwords: MCP env and header values are blanked (the names stay, so the friend is told what to fill in); fields named like a secret (`apiKey`, `token`, `password`, `Authorization`, …) are emptied; strings that look like a key (`sk-…`, `ghp_…`, `xox…-`, `AKIA…`, JWTs, `Bearer …`) become `[removed]`; `?api_key=…` in a URL loses its value.
- Paths in your home folder: `/Users/you/…`, `/home/you/…`, `C:\Users\you\…` become `~/…`.
- A zone's provider and model (it follows the friend's chat model), its lead (a provider and model too), its fallback zone and library link.
- Board sound recordings and project links.
- What on a board is its owner's: cards of chats, goals, windows, widgets, automations and notebooks, pictures made in a chat, the path of a PDF behind its page's picture, the rule a frame follows, and which arrows are connected. The drawing itself (strokes, shapes, text, notes, pictures, maths, graphs, frames) goes whole. After saving, the app says how many cards stayed here.
- The folder an automation watches.
- An automation's webhook address, mail server, app password, token, your email address, calendar, project, the chat it goes on in or reports on, and run history. An installed pack brings none of these either, so a password you type never goes to one its maker chose. What you wrote in its prompts and filters ("from", "subject") does travel.

Tested in `commands/packs.rs` (`stripping_takes_out_keys_tokens_secrets_and_home_paths`).

## Install one

- **Settings → Data → Packs → Install a pack…**, or drop the file on the zone library (Add zones → file or link).
- **A board is read the same way as it is written**: a pack made by an older MultiZone, or by hand, loses the same things, and the preview says how many cards were left out. A picture given as a web address waits for a press, so opening the board tells no one that you did.
- A preview lists every item, what it is (**Show all** opens all it says, in full: see below), the name it installs under, env names to fill in, and a warning box for anything that runs code here: an MCP server that starts a program, a folder skill's scripts, a zone with tools that run commands, change files, use a web browser or change MultiZone itself. MCP env and header values in a pack are left blank to fill in, whatever the file holds.
- **Show all**, for each item:
  - A zone: its instructions, its tools, its own words for them, and its tool settings (such as how long a command may run, or whether it asks you while it works).
  - A board: every word on it, page by page: notes, text, labels, sums, graphs, and the address of a picture from the web. Pictures and pen strokes are counted, not shown.
  - An automation: what sets it off (the mail filter, folder, repository or times), its prompt and steps, its limits, and that it arrives paused.
  - A skill's files, a saved run's prompt and fields, an MCP server's command or address.
  - A field MultiZone doesn't know is shown as it is, under **Other settings**. Whatever an install wouldn't write says **(left out)**.
  - A very long text is drawn in parts, with **Show more** to its end. Until all of it is there, the box at the top says there is more to read.
- **A pack can't loosen your rules.** A zone's approval rules come along where they are stricter, its shell sandbox when it is Always, and its plan rule when only you start planning (a middle setting would be looser than one you choose later). What would let more run without asking, or outside the sandbox, is left out, and the warning box says so ("Zone "Coder" wanted to run commands without asking. That was left out: you can switch it on in the zone"). The same for your own packs, brought back in. An allowed folder is also a limit (outside it an edit asks), so without it every edit in that zone asks.
- **A single zone file or link** (Add zones in the zone library) is held to the same: its page shows the same warning box before you install it, and **Show all** has its instructions and tool settings. A zone you save to your own library keeps its rules. One saved before 0.23.11 can't be told from an imported one, so it is treated as imported: save it again to keep them.
- Nothing blocks on a prompt (your decision of 12 Dec): **Install** installs it all. Skills arrive switched on; MCP servers are on and connect. **Automations arrive paused**, a webhook closed to the internet: choose your own folder, address or token in Settings → Automations, then switch it on. Everything else it was set to (steps, caps, retries, what it does if MultiZone closes) comes along.
- **Name clashes**: a name you already have gets " (2)", " (3)", … (a skill `name-2`, since it is typed as `/name`). Every install mints new ids, so nothing you have is overwritten and installing twice gives two copies.

## Over the API

| Route | |
| --- | --- |
| `POST /api/packs/export` | `{selection: {name?, zoneIds, skillIds, skillFolders, mcpServerIds, savedRunIds, triggerIds, boardIds}}` → the pack |
| `POST /api/packs/preview` | `{pack}` → items with `installAs`, `needs`, `scripts`, `texts` (`{name, text}`, each whole); `runsCode`; `renamed` |
| `POST /api/packs/install` | `{pack}` → `{installed: [{kind, id, name}], renamed, failures}` |

`app_control` (an agent) may not install a pack whose zones carry approval rules.

## Install links

`multizone://install?url=https://example.com/name.mzpack.json` opens MultiZone on the same install preview as a dropped file, and installs nothing until you press **Install**. The address must be `https` (and carry no user name or password), the file at most 8 MB; anything else (another scheme, `http`, another `multizone://` link) is refused. Registered: macOS in `src-tauri/Info.plist` (the app gets it as `RunEvent::Opened`), Windows by the installer's registry keys (`installer-hooks.nsh`; the link arrives as the program's argument, also when the app is already running), Android by an intent filter for `multizone://install` (the share intake hands the link to the page). Not Linux packages yet. A debug build also takes `http://127.0.0.1/…` so a test can serve a pack.
`POST /api/packs/link {link}` does what the OS does (fetch, then show the preview in the window) and returns `{url, preview, pack}`; the window hears it as `pack-link`.

## Not yet

- Packs are JSON, not zip: a folder skill carries its text files only (up to 100); binary files are left out. A pack may only hold plain relative file names (`scripts/run.sh`): one with a `:` or `\` in a name, a dot or space at its end, `..`, or a name Windows keeps for a device (`con`, `nul`) is refused whole, on every system.

## Library

*Sharing phase 2, 12 Dec 2026, w1.* A library is a GitHub repo you control. No server of ours.

### Use one

- Set the address in **Settings → Data → Packs → Library**, or in the zone library under **From your library**. Default: empty (the built-in curated library shows either way). Over the API: `PUT /api/library/source {url}`.
- Its packs list in the zone library beside the curated zones. **Install** shows the same preview as any pack, then installs; nothing blocks on a prompt.
- Where each pack came from, its version and what it installed are remembered (table `library_installs`, migration 160).
- An install puts in only what you were shown: if the pack in the repo changed since you opened its preview, nothing is installed and you are asked to look again.
- When the repo has a newer version the card says **Update available**. The update screen lists what changed per item: prompt changed (before and after), tools added or removed, an MCP server's command or address, variables to fill in, a skill's files. Added and removed items are named; a part that runs code (an MCP server that starts a program, a skill script, a zone's shell or file tools) is called out, and so is a rule that was left out. If you changed the item, the list is against yours, not against the pack's old version. A zone that a switched-on automation runs in says so.
- **Update** takes the new version of everything you did not change. An item you also edited here asks which to keep (**Keep mine**, the default, or **Take the new one**). New items install; items the pack dropped stay where they are; one you deleted stays deleted. Your zone's provider and model, its approval rules and sandbox, MCP values you filled in, names and on/off are never overwritten. A new version can only add stricter rules, and not where you set your own: a rule you made looser or stricter in the zone since you installed it stays as you set it, whatever you choose here. The preview says what was left out, and which stricter rules of the pack aren't added for that reason. A stricter rule you passed over with **Keep mine** is offered again the next time the pack changes that zone. Something that couldn't be updated is named, and the card goes on saying **Update available** for it.
- **A file of a folder skill** that the new version drops is deleted, if it is still as the pack made it. One you changed stays, and so does every file of your own.
- **A server that would start or reach something else** waits for you again: another command, argument or variable needs your approval as a new one does, and one with another address is switched off until you switch it on in Settings → MCP, so what you filled in doesn't go there by itself.
- **Boards and automations are updated in place** (T181): the same board, the same automation, so open tabs, links, run history and its place in the sidebar stay.
  - One you changed asks: **Keep mine** (the default), **Take the new one**, or **Keep both** (the new one is added beside yours, and is the one later updates change). What you changed is judged by what is there, paths included.
  - A board as it was before an update is in its History, named "Before update 1.1" (what is on it and its pages, not its paper or scale). Your name for it, its sound and how pen and touch work on it are never part of an update.
  - An automation keeps its switch, name, zones (also each step's), project, folder, repository, calendar, mail server, sign-ins, webhook address and token, daily and hourly limits and run history. The update never switches one on. The preview says in full what would be different here: prompt, steps that come and go, a question it no longer asks, when it runs. A step that is new runs in the zone the pack made for it, or in the automation's own if it names none; the preview says which. A run that is going, or waiting for your answer, finishes the old way. If one is on and the new version couldn't run, it is left as it was.
  - If the new version is set off in another way (a webhook instead of a schedule), it is added beside yours, switched off.
  - **Installed before this**: MultiZone remembered which board or automation came from the pack, but not how it looked. If it is still exactly what the pack brought, it is updated like any other. If not, the preview says it can't tell whether you changed it, and asks, with Keep mine as the default. This also offers what earlier updates left behind.
  - A pack installed from a file has no updates: installing it again gives a second copy, as always.
- Between the preview and **Update**, nothing may move: if the library or one of the things here changed meanwhile, nothing is written and you are told to look again. Something you edit while the update runs is left as you made it, named, and stays on offer. If MultiZone closes halfway, the next update goes on from there.

### Over the API

| Route | |
| --- | --- |
| `GET/PUT /api/library/source` | `{url}` |
| `GET /api/library/packs` | `{source, name, packs: [{id, name, description, version, installedVersion, updateAvailable}], error}` |
| `POST /api/library/preview` | `{packId}` → as `/api/packs/preview` |
| `POST /api/library/install` | `{packId}` → as `/api/packs/install`, and remembered |
| `POST /api/library/update/preview` | `{packId}` → `{fromVersion, toVersion, items: [{kind, packId, name, status, lines, texts, edited, unsure, canKeepBoth, beside, deletedHere}], runsCode, seen}` |
| `POST /api/library/update` | `{packId, choices?: {"zone:<packId>": "theirs", "board:<packId>": "both"}, seen?}` (`seen` from the preview: 409 when something changed since) → `{updated, kept, added, removedFromPack, skipped, failures}` |

`app_control` (an agent) may not install or update to a pack whose zones carry approval rules, nor update one that changes an automation that is switched on or a zone it runs in: you do that, where you see what changes.

### Publish your own

Repo layout:

```
index.json
packs/research-buddy.mzpack.json
packs/another.mzpack.json
```

`index.json`:

```json
{ "kind": "multizone.library", "version": 1, "name": "My library",
  "packs": [ { "id": "research-buddy", "name": "Research Buddy", "description": "…",
               "version": "1.0.0", "path": "packs/research-buddy.mzpack.json", "sha256": "…" } ] }
```

1. Save packs from Settings → Data → Packs (no keys or tokens go in) into `packs/`.
2. `node scripts/library-index.mjs path/to/repo --name "My library"` writes `index.json` (new packs start at 1.0.0; `sha256` is filled in).
3. Commit and push the repo. Put its address in Settings.
4. To release a change: save the pack over its file, run the script with `--bump research-buddy` (or `--set research-buddy=1.2.0`), commit, push. Everyone who installed it sees **Update available**.

Rules: `path` stays inside the repo; a `sha256` that doesn't match refuses the pack; versions compare as numbers (`1.10.0` is newer than `1.9.0`, `1.2.0-beta` older than `1.2.0`). A GitHub address `https://github.com/you/lib` reads the default branch; `…/tree/branch/folder` reads a branch or folder. Any http(s) folder holding `index.json` also works.

An id in a pack is only ever looked up in what that pack installed here, so a pack can't name something of yours to overwrite it.

Tested in `commands/library_source.rs` (source URLs, version compare, index parsing, the diff, edit detection, boards and automations in place) and `scripts/library-index.test.mjs`.

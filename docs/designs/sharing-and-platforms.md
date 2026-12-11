# Sharing zones, skills and boards; the web and iPhone apps

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes. Two halves: sharing things, and more ways in to your computer.*

## What you get

- **Share a zone, skill, saved run or board as one file or link.** A friend taps it, sees what it brings (tools, MCP servers, scripts), and installs it.
- **A library others can publish to**, with updates: "a new version of Research Buddy is out", with what changed, and one tap to take it.
- **The web app**: open your MultiZone from any browser (a work laptop) over your network or Tailscale, after pairing like the phone.
- **The iPhone app**: the same as the Android app, as a remote for the computer and on its own with sync.
- Family or team accounts with shared budgets: possible later, not proposed now (see decision 4).

## How it fits what exists

Reused:
- **The zone library** (`commands/library.rs`, `ZoneLibrary.tsx`): portable zone presets as JSON, install, export (`exportZoneJson`), and drift detection (a zone that no longer matches its preset) that becomes the update check.
- **Saved runs you can share** (0.21.1), **skill packs** (`skillpacks.rs`: folder skills with `SKILL.md`), **board export** (PNG, PDF), the settings bundle.
- **The updater's GitHub fetch** for reading a library index.
- **Browser mode** (loopback, one-time login, the phone's HTTP transport) and **pairing** (`remote/pairing.rs`): the web app is browser mode reachable over your network with a paired-device token.
- **The Tauri mobile build**: the crate is already split for iOS; nothing has been built or tested (RELEASE_PLAN 0.17.x).

New:
- A **pack**: one zip with a manifest (kind, name, version, what it needs: tools, MCP servers, minimum app version, a content hash). `multizone://install?url=` opens it in the app.
- An **install preview** listing everything the pack brings, with risky parts called out.
- A **library index**: a JSON file in a GitHub repo you control, listing packs and versions. No server of ours.
- The web app: browser mode allowed on the network bind, paired by code, at desktop width.
- The iPhone build: Xcode project, signing, WKWebView fixes, the iOS share sheet.

## Phases

1. **Packs and the web app** (about 1.5 weeks). Export and one-tap install of zones, skills, saved runs and boards with the preview; the web app over your network and Tailscale.
2. **Library and updates** (about 1 week). Index from a GitHub repo, browse it in the zone library, update with changes shown.
3. **iPhone** (about 2 weeks, once Xcode and a developer account are in place). Remote first, then on its own with sync.
4. **Family or team budgets** (large, later, only if wanted). Needs accounts, which REQUIREMENTS lists as out of scope.

## Risks and costs

- **Installs run code.** A pack that brings an MCP server or scripts can do anything you can. The preview names it, MCP servers need your yes, and skills arrive switched off, as self-written skills do today.
- **Leaking yourself.** An exported zone carries its instructions, which may mention you. The export shows exactly what goes in, and model and provider are never included.
- **Apple.** Full Xcode is not installed on the Mac mini (only the command line tools); it is a 10-15 GB download and the disk has about 40 GB free. Friends' iPhones need TestFlight, which needs the Apple Developer Program (US$99 a year); a free account installs only to your own phone, for 7 days at a time.
- **iOS limits.** No long background work like Android's keep-alive service: long turns run on the computer, and a standalone iPhone pauses when the screen is off. No local whisper on the phone.
- **The web app** is the same exposure as the phone: paired tokens, your network and Tailscale only.

## Decisions for you

1. **The library is a GitHub repo you control**, with no server of ours? *Recommended: yes.*
2. **Installs that bring MCP servers or scripts always ask, and skills arrive switched off**? *Recommended: yes.*
3. **Install full Xcode on the Mac mini and join the Apple Developer Program** for the iPhone app? *Recommended: yes, but after phases 1-2, so the disk and fee wait until then.*
4. **Park family and team accounts**, and use guest caps from live sharing instead? *Recommended: yes.*

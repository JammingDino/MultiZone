# Findability audit, 0.23.8 features

*13 Dec 2026, w1. The question: "can I find all these new features in the app, visually?" Audited like a new user: a full profile (42 chats, 4 projects, 11 zones, 4 boards, 2 goals), What's New dismissed, and each feature reached from the home screen using only visible UI. No command palette, no settings search, no API, no URL tricks. Shots: `MultiZone2-shots/findability/` (`contact-sheet.png` is the overview; `f-<feature>-1280.png` and `-390.png` show the entry point outlined in red). Script: `pw/wf-main.mjs` in the harness.*

**Clicks** = clicks from the home screen to the control or section (at 390 px, +1 for opening the sidebar when the entry lives in it). "+ scroll" means the section is below the fold once there.
**Rating**: *obvious* = 2 clicks or fewer and labelled; *findable* = 3-4 clicks, an icon without a label, or a scroll to find it; *hidden* = only via the palette, settings search or help, or more than 4 clicks.

| Feature | Path (visible UI) | Clicks 1280 / 390 | Before | After | Fix |
|---|---|---|---|---|---|
| Connections (17 Dec) | Settings > **Connections** (first item); pane menu; palette; zone editor > **Connect more tools** | 2 / 3 | | obvious | New: lists what is connected and what can be. |
| Side by side (22 Dec) | home screen **Side by side** start, and **Ask two models the same thing** under the box; icon beside New chat; pane menu; palette | 1 / 1 | hidden | obvious | Before: a second zone in Zones, then "Other zones" in a chat's panel. |
| Local models on first run (22 Dec) | the first screen finds them itself: **Start chatting** | 1 / 1 | | obvious | Later ones: Settings > Connections > On this computer. |
| Goals | sidebar footer **Goals** | 1 / 2 | obvious | obvious | |
| New goal | home screen **Goal** start (box takes folder, check, cap; **Plan it**) | 1 / 1 | obvious | obvious | 18 Dec: the chip became a start on the box. |
| Automations | sidebar footer **Automations** | 1 / 2 | obvious | obvious | |
| Gmail, Calendar, GitHub automations | Automations > New automation > the **When** row of source buttons | 2 / 3 | findable | obvious | The Automations intro now names GitHub issues and pull requests. The "When" drop-down is now a row of buttons (File, Webhook, Schedule, Email (IMAP), Gmail, GitHub, Calendar) that wraps at 390 px; same saved values (w3). |
| Reply to emails preset | Automations > **Reply to emails** button (also zone library card) | 2 / 3 | obvious | obvious | |
| Approved drafts (opt-in) | Automations > "Let zones put drafts in Gmail" tick | 2 / 3 | obvious | obvious | A proposed draft raises its own card, the top bar ("Read it") and "Waiting for you"; not exercised here (needs real Google). |
| Requests at once | Settings (opens on Providers) > open a provider | 2 / 3 | obvious | obvious | |
| Everything | sidebar footer **Everything**; **Everything →** over the home list (pane menu too) | 1 / 2 | obvious | obvious | 18 Dec: moved from a home chip into the open sidebar. |
| People & Topics | Everything > **People & Topics** tab | 2 / 2 | obvious | obvious | |
| Mail sources for Everything | Everything > bottom-right control | 2 / 2 | findable | obvious | The control was a lone icon; it now reads **Sources & settings**. |
| Notebook | sidebar icon beside New board (label only when the sidebar is wide) | 1 / 2 | findable | obvious | Home screen **Meeting** start, then **New notebook** (2 clicks, both widths); **New notebook** also in the pane menu. |
| Packs | Zones > **Packs** button in the library header (or Settings > Data > Packs) | 2 / 3 | findable | obvious | The button opens Settings > Data > Packs; the header wraps at 390 px. Also from a board's or zone's menu (w3). |
| Library (GitHub repo of packs) | Zones > the library address and pack cards sit under the curated zones | 1 + scroll / 2 + scroll | findable | findable | |
| Live shared chat | open a chat > **Share** in its header | 2 / 3 | obvious | obvious | |
| Public link | chat > Share > Share this chat > "Public link" tick | 4 / 5 | findable | findable | By design (off by default, after the share exists). |
| Live shared board | open a board > people icon in the board toolbar (tooltip only) | 2 / 3 | findable | findable | **Decision** below. |
| Join a shared board | home screen **Board** start > **Join with a link** | 2 / 2 | obvious | obvious | Now also in the pane menu (**Join a shared board...**), as the palette and board menu already had it. |
| Agent browser | Zones > zone > **Use a browser** | 5 / 6 (inside Choose tools > Web group) before; 3 / 4 after | hidden | findable | **Use a browser** is now a switch in the zone editor's Behaviour section. |
| Shell sandbox | Settings > Runs > Shell sandbox | 2 / 3 | obvious | obvious | |
| Zone sandbox folders | Zones > zone > a Code-type tool set, then scroll Behaviour | 3 / 4 | findable | findable | Only shown when the zone has shell tools (the Runs page says where to find it). |
| Guest tools (zone) | Zones > zone > scroll Behaviour | 2 + scroll / 3 + scroll | findable | findable | |
| Tools on demand | Settings > Runs > scroll | 2 + scroll / 3 + scroll | findable | findable | |
| Boards parity options | Settings > Boards (the tool rail, style panel and zoom bar are on every board) | 2 / 3 | obvious | obvious | |

**Counts (23 entry points):** before 12 obvious, 10 findable, 1 hidden; after 16 obvious, 7 findable, 0 hidden.

## Decisions needed

1. ~~Gmail, Calendar and GitHub automations~~ Done (w3, 13 Dec): the "When" drop-down is a row of source buttons.
2. ~~Packs and the library~~ Done (w3, 13 Dec): a **Packs** button in the zone library header opens Settings > Data > Packs.
3. **Share a board** is an unlabelled toolbar icon with a tooltip. Making the label visible needs a toolbar layout choice (the toolbar is already full at 1280).
4. **What's New "Try it" rows** reach eight of these in one click but appear only once per version; afterwards it is Settings > Data > Updates > release notes. Whether they should have a permanent home (Help?) is a call.
5. **Not exercised:** a pending approved draft or comment (needs the fake Google/GitHub servers), a goal that has actually run, and the native window (browser mode only).

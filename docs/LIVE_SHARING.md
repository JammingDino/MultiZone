# Live sharing

*Phase 1 of [the design](designs/live-sharing.md), 12 Dec 2026, w2. Shared chats; boards with cursors are phase 2.*

Share one chat with friends on your network or your Tailscale tailnet. They open a link in a browser, with no account and nothing to install, and see the chat live. They can type; the agent answers in the room; everyone sees the answer stream.

## Share a chat

1. **Settings → Phone & remote**: switch on remote access and pick your network or Tailscale, so other computers can reach this one. (Off the network the link only works on this computer, and the Share dialog says so.)
2. Open the chat and press **Share** in its header (also the pane's **⋯ → Share…**, and **Share this chat…** in the palette).
3. Set the daily limit per guest (default $1; Settings → Phone & remote → Live sharing sets the default) and press **Share this chat**.
4. Send the link, e.g. `http://100.101.102.103:8765/guest#ABCD-EFGH-JKMN`. The code is in it, and shown on its own. It lets new people join for 24 hours.

A guest types their name and is in. They see the whole chat so far, who is here and who is typing, and what they've spent today against their limit.

## While it is shared

- **Who's here**: the chat's header shows the guests' names and who is typing; the guests see you as Host.
- **Who said what**: a guest's messages carry their name ("Ana (guest)"), and the model reads them as "[Ana, a guest in this shared chat]: …".
- **Guest-safe tools only**: every turn in a shared chat, yours too, gets only web search, the date and time, charts, plots and diagrams. Never files, commands, the agent's browser, MCP servers, sub-agents, memories or settings, whatever the zone allows. Settings → Phone & remote → Live sharing narrows that set; a zone's `toolConfig.guestTools` narrows it per zone. Nothing outside it can be added. Your memories stay out of the prompt, and a zone that runs a command-line agent (Claude Code, Codex) refuses to answer, since it brings its own tools.
- **You pay**, up to the daily limit per guest. A guest at their limit is told politely and can still read along; raise the limit in the Share dialog. Spend counts what the provider reports, else your price for the model (Settings → Usage). A model with no price counts as $0 and the dialog marks that guest "unpriced".
- A guest can't start a turn while the agent is answering, or use `/` commands.

## Stop it

- **Remove a guest** (✕ beside their name): their page says sharing has stopped, their token stops working, and the code changes, so their link no longer lets anyone in. Send the new link to anyone else who still needs to join.
- **New link**: a new code; people already in stay in.
- **Stop sharing**: everyone is out at once and the link is dead.
- Locking a chat (or trying to share a locked one) shuts guests out: a guest would read it without the password.

## How it is kept apart

A guest's token is its own kind, stored as a hash in `chat_guests`, and only the five guest routes accept it. The app's own sign-in never looks at it, so every other route answers a guest 401: other chats, settings, files, providers, memories, the event stream, `/api/local/invoke`. The guest routes are pinned to the shared chat, and the guest's event stream carries only that chat's turn, title and presence. The guest page is a small page of its own (`/guest`), not the app.

## Over the API

| | |
|---|---|
| `GET/POST/PATCH/DELETE /api/chats/:id/share` | the share: status (link, code, guests with spend, who's here, the tool set); start `{capUsd?, hours?}`; change `{capUsd?, hours?, newCode?}`; stop |
| `DELETE /api/chats/:id/share/guests/:guestId` | remove a guest |
| `POST /api/chats/:id/share/presence` | the host is here `{typing?}` |
| `GET /guest`, `POST /api/guest/join` | the guest page; join `{code, name}` → token |
| `GET /api/guest/me`, `GET/POST /api/guest/messages`, `POST /api/guest/typing`, `GET /api/guest/events` | a guest's own routes (Bearer token; `?token=` on the event stream) |

App settings: `guestTools` (list), `shareGuestDailyCapUsd` (number). Migration 150: `chat_shares`, `chat_guests`, `messages.author`. Events: `share-presence {chatId, people}`.

## Checked

12 Dec 2026, profile `ww2` on the mock provider, the host's window through Vite and two Playwright guests (Ana at 390 px, Ben at 900 px) on `127.0.0.1` (`pw/share-w2.mjs`, 45 checks, run three times): history on join; the host's and guests' messages live both ways and attributed; presence and typing on every side; a shared turn offered only the guest set and a `bash` call refused; Ben's token refused on 13 app routes and `/api/local/invoke`; Ana told at $1.44 of $1.00 and the dialog showing it; Ben removed (his page told, his token and old link dead, Ana still in); sharing stopped (Ana out). Screenshots: `MultiZone2-shots/live/w2-share-*.png`. Unit tests in `remote/share.rs`: the guest set never holds a dangerous tool whatever a setting lists; zone over app; spend by day and the cap; refusals; tokens dying on removal and end; expiry; a locked chat refused; the guest stream's filter.

**Not checked:** a guest on a second machine over the LAN or Tailscale (the Mac mini's firewall drops an unsigned build's LAN port, as in WEB_APP.md); a real model; the Android app as host; Windows.

## Limits (phase 1)

- One turn's cost can take a guest past their limit; the next message is the one refused.
- A model with no price and no reported cost doesn't count against the limit (marked "unpriced").
- The join route has no rate limit; the code is about 60 bits and expires.
- The guest page shows text, not the app's full rendering (no charts drawn, tool steps as a line).
- Boards, cursors, a public link and a guest's own key are later phases.

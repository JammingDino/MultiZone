# Live sharing

*Phases 1–4 of [the design](designs/live-sharing.md): shared chats and shared boards with cursors (12 Dec 2026, w2); a public link and a guest's own key (13 Dec 2026, w1).*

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
- **Guest-safe tools only**: every turn in a shared chat, yours too, gets only web search, the date and time, charts, plots and diagrams. Never files, commands, the agent's browser, MCP servers, sub-agents, memories or settings, whatever the zone allows. Settings → Phone & remote → Live sharing narrows that set; a zone's `toolConfig.guestTools` narrows it per zone (zone editor → Behaviour → "Tools for guests in a shared chat"; "Follow Settings" drops the zone's own list). A guest who closes the page leaves "who's here" at once: the page closes its stream on `pagehide`. Nothing outside it can be added. Your memories stay out of the prompt, and a zone that runs a command-line agent (Claude Code, Codex) refuses to answer, since it brings its own tools.
- **You pay**, up to the daily limit per guest. A guest at their limit is told politely and can still read along; raise the limit in the Share dialog. Spend counts what the provider reports, else your price for the model (Settings → Usage). A model with no price counts as $0 and the dialog marks that guest "unpriced".
- A guest can't start a turn while the agent is answering, or use `/` commands.

## Stop it

- **Remove a guest** (✕ beside their name): their page says sharing has stopped, their token stops working, and the code changes, so their link no longer lets anyone in. Send the new link to anyone else who still needs to join.
- **New link**: a new code; people already in stay in.
- **Stop sharing**: everyone is out at once and the link is dead.
- Locking a chat (or trying to share a locked one) shuts guests out: a guest would read it without the password.

## How it is kept apart

A guest's token is its own kind, stored as a hash in `chat_guests`, and only the five guest routes accept it. The app's own sign-in never looks at it, so every other route answers a guest 401: other chats, settings, files, providers, memories, the event stream, `/api/local/invoke`. The guest routes are pinned to the shared chat, and the guest's event stream carries only that chat's turn, title and presence. The guest page is a small page of its own (`/guest`), not the app.

## Share a board

Press the people icon on a board's toolbar (also **Share board…** in its right-click menu, and **Share this board…** in the palette), set the daily limit per guest and press **Share this board**. The link is `http://…:8765/guest/board#ABCD-EFGH-JKMN`.

A guest names themselves and draws on the one board with you, live: a pen in four colours, notes, text, select and move, the eraser, undo and redo, pan (drag with Pan, the middle or right button, or scroll) and zoom (Ctrl/⌘ + scroll). Double-click a note or text to change it.

- **Who's where**: everyone's cursor with their name, and a dashed box in their colour round what they have selected. The toolbar names who's here.
- **Edits at once merge.** Two people drawing at once both keep their strokes; one moving a note while another rewrites it keeps both; a deletion wins over an edit. (How, below.)
- **Undo is yours.** Undo takes back only your own last edit, whatever the others did since; the host's too.
- **View-only**: the pencil beside a guest in the Share dialog makes them view-only (an eye): they watch, move around and see cursors, but can't draw or ask the agent. Press it again to let them draw.
- **Ask the agent**: the guest's **Ask the agent** panel is the board's room chat, "<board> · shared board", made on the first share (with your default zone) and used again next time. It is an ordinary shared chat: guest-safe tools, no memories, your daily cap per guest, and you see it in your chat list. The agent reads the board as it is before each question. It does not draw on the board yet.
- **Remove a guest, new link, stop sharing**: as for a chat (above). The board stays as it is, with everyone's work. **Deleting the board** deletes its "… · shared board" chat too, with the share and its guests (a deleted chat's guest history goes with the chat, as for any shared chat).
- Only the board is shared: not its recording, notebook or project, and not the paths of PDF files placed on it.

## How a board merges

Every item of a shared board gets `u`, an id of its own (sharing adds them; a new item gets one when it is drawn; a pasted copy gets a new one). A save names the board's `updatedAt` it was made from (`baseRev`); if someone saved since, the server refuses it as stale (409) instead of letting it win. The window or guest page then reads the board, merges (`src/lib/boardLive.ts`: item by item and field by field against what it last read; both sides' additions stay, each after the item it followed; a deletion on either side wins; a field both changed goes to the later save) and saves again. Undo is the same merge with the edit's before and after swapped, so it reverts only that edit. Others' saves reach the window by `boards-changed` and the guests by their event stream, and are merged with any unsaved edits of their own.

The board's format is unchanged but for the optional `u` (old clients keep it as they copy items); versions, PNG/PDF export and the phone sync row are as before.

## Over the API

| | |
|---|---|
| `GET/POST/PATCH/DELETE /api/chats/:id/share` | the share: status (link, code, guests with spend, who's here, the tool set); start `{capUsd?, hours?}`; change `{capUsd?, hours?, newCode?}`; stop |
| `DELETE /api/chats/:id/share/guests/:guestId` | remove a guest |
| `POST /api/chats/:id/share/presence` | the host is here `{typing?}` |
| `GET /guest`, `POST /api/guest/join` | the guest page; join `{code, name}` → token |
| `GET /api/guest/me`, `GET/POST /api/guest/messages`, `POST /api/guest/typing`, `GET /api/guest/events` | a guest's own routes (Bearer token; `?token=` on the event stream) |
| `GET/POST/DELETE /api/boards/:id/share` | a board's share (its room chat's status plus `chatId`, `boardId`); share `{capUsd?, hours?}`; stop. Change it, or remove a guest, on `/api/chats/:chatId/share…` |
| `PATCH /api/chats/:id/share/guests/:guestId` | `{canEdit: false}` view-only, `true` can draw and ask again |
| `POST /api/boards/:id/share/cursor` | the host's cursor `{x, y, pg?, sel?}` (board units, page id, the `u` of each selected item) |
| `PATCH /api/boards/:id` `{…, baseRev}` | a save that is refused (409 `stale:`) if the board changed since `baseRev` |
| `PATCH /api/chats/:id/share` `{public}` (also on `POST`, and `POST /api/boards/:id/share`) | the public link on or off; status gains `public`, `publicLink`, `networkLink` (`link` is the public one while on); 400 with what to do when Tailscale isn't installed, signed in, or Funnel isn't allowed |
| `POST/DELETE /api/guest/key` | a guest's own key `{key}` → `{ownKey, keyFor: {provider, host}}` (409 when the chat's provider can't take one); forget it. `GET /api/guest/me` adds `ownKey`, `keyFor` (or `keyWhy`) and `busy` (the agent is answering: the chat page re-reads it when its stream reconnects, so a missed `done` cannot leave it stuck) |
| `GET /guest/board`, `GET/PUT /api/guest/board`, `POST /api/guest/board/cursor` | a board guest's page; the board (`{board: {id, title, updatedAt, paper, pages, items}, me: {canEdit}, people}`); save `{items, pages?, baseRev}` → `{rev}` (409 stale, 403 view-only); the guest's cursor |

App settings: `guestTools` (list), `shareGuestDailyCapUsd` (number). Migration 150: `chat_shares`, `chat_guests`, `messages.author`; migration 170: `chat_shares.board_id`, `chat_guests.can_edit`. Events: `share-presence {chatId, people}`, `board-cursor {chatId, boardId, id, name, kind, x, y, pg, sel}`; a board guest's stream also carries `boards-changed` for that board only.

## A public link, for friends without Tailscale (13 Dec 2026, w1)

Off by default. In the Share dialog, tick **Public link, for friends without Tailscale** (the warning beside it says what it means). The link becomes `https://<this computer>.<tailnet>.ts.net:8443/guest#ABCD-EFGH-JKMN`, which anyone on the internet can open, no Tailscale needed.

- **What it uses.** Tailscale Funnel, on port 8443 (so a Funnel you run yourself on 443 is left alone). It needs Tailscale installed and signed in on this computer, and Funnel allowed in your tailnet (the tailnet admin's Access controls: the `funnel` node attribute, with HTTPS certificates on). If any of that is missing, the dialog says which, with the admin console link Tailscale gives.
- **What it reaches.** Funnel points at a listener of its own on `127.0.0.1`, never the app's API: it serves the guest page and the guest routes only. No app files, no web app, no pairing, no webhooks, no `/api/health`, no host route, even with the host's own token. An allowlist checked before routing refuses every other path as well (`remote/funnel.rs`), and a unit test walks every route the app has. Only a public share's code and guests work there: a network-only share's code, or a token from it, is refused on the public address.
- **Rate limits.** Joining through the public link: at most 6 tries a minute from one address and 30 from everyone (429, "wait a minute").
- **Off.** Untick it, stop sharing, delete the chat or board, or quit the app, and the last public share turns Funnel off (`tailscale funnel --https=8443 off`). If the app dies with it on, the next start turns it off. After a restart a share is never public until you tick it again. The link still expires with the code (24 hours unless you set it).

## A guest's own key

On the guest page, **Use my own API key** says which provider the chat runs on and where the key would go ("your OpenRouter key; it goes only to openrouter.ai"). A guest who gives one pays for their own turns: the host's daily cap doesn't apply to them and nothing is charged to it; **Stop using my key** goes back to the host paying, up to the cap.

- The key is held only in the app's memory, for that guest, until they take it back, are removed, the share stops, or the app quits. It is never written to the database or a file, never logged, never sent back to the page, and the page doesn't store it either.
- It is sent only to that provider, as the bearer of the requests of that guest's own turns, and only while the chat still runs on that same provider at that same address (a fallback to another provider uses the host's key and counts against the cap). The provider must be on https (or on this computer): a plain-http address on the network is refused, as is a command-line zone.
- A provider's error that quotes the key back has it replaced by "[your key]" before it reaches the page, the chat's event log or the app's log.
- Over a network link (`http://`) the key crosses your network unencrypted on its way to this computer; the public link is https.

## Boards, part two (13 Dec 2026, w2)

- **The agent draws.** Asked in the board's chat ("sketch the circuit", "add a note with…"), the room's agent gets `board_write` besides the guest-safe tools. It is pinned to this board (a `board_id` or `title` it names is replaced or dropped, so it never writes elsewhere or makes a board), needs no approval prompt, and its turn is charged to the asking guest's daily cap as before. Its items get ids and are added through the same stale-save check as a person's (read, add, save naming the revision, read again if someone saved first), so they merge with everyone's edits. Everyone sees an **Agent** name and a cursor at what it drew. A view-only guest can't ask.
- **Pictures, shapes, PDFs.** The guest page has Box, Ellipse and Arrow tools and **Picture** and **PDF** buttons. `POST /api/guest/board/image?pg=&x=&y=&w=&h=` (PNG, JPEG, GIF or WebP, up to 4 MB, checked by its first bytes) takes the picture as the body, on the guest's own board only; 403 for a view-only guest, 413 too big, 415 not a picture. A PDF is read by the guest page (pdf.js, served to guests as `/pdf.worker.min.mjs` while a board is shared) and its pages are sent the same way, so they are plain pictures (no sharper re-draw when zoomed). A guest's own save can no longer set an item's `pdf` path to a file on the host's computer.
- **Pages and order merge.** Pages merge by id: both people's new pages stay (each after the page it followed, mine after theirs), a page either side removed goes, a rename is kept, and a reorder of pages by one person holds while the other's new page is kept. A change of drawing order (bring to front) holds the same way for the items both still have. If only the other side reordered, theirs stands; if both did, the later save's. The guest page has **+ Page** and **Front** to try it.

## Two MultiZone apps on one board (phase 4, 13 Dec 2026, w2)

Someone with MultiZone can join your shared board from their app instead of a browser. In their app: **Join a shared board…** (command palette, the home screen's **Join a board**, or a board's right-click menu), paste the link you sent (`http://…:8765/guest/board#ABCD-EFGH-JKMN`), give a name, **Join**. A chat link is refused ("open it in a browser"): the app joins boards only.

- **It opens as a tab, live.** Both of you draw at once and the edits merge exactly as with a browser guest (the same `LiveSync` and three-way merge, by each item's `u`). Each sees the other's cursor. The board's toolbar says **Joined as Ben** in place of Share (a joined board can't be shared on; only its host shares it).
- **Their own agent.** **Ask my agent** opens their app's chat "<board> · joined board" beside the board. It answers on *their* models and key, and draws with `board_write`, pinned to the joined board (another board, or a new one, is never written) without an approval prompt. Its items reach you as that guest's save, merged like a person's, with that guest's cursor at what it drew. That chat gets the guest-safe tools plus `board_write`, since the board's text is someone else's. Your own agent still answers in your room chat, on yours.
- **Asking your agent from their app.** **Ask the host's agent** on the board's toolbar opens a small chat panel: the question goes through the same `POST /api/guest/messages` a browser guest uses, so it lands in your board's room chat (everyone sees it), is answered on *your* models and key, and counts against that guest's daily cap. The answer streams into their panel from your guest event stream (`stream` events, relayed to their window as `host-ask`). Refusals show in your words: the daily cap, view-only, \"the agent is still answering\" (the panel waits that one out for up to 20 s, since the host holds a turn a few seconds after its answer ends). A re-read (`GET /api/boards/:id/host-ask`, also on every stream reconnect and 6 s after a send) frees the panel if an end-of-turn event was missed. Nothing new on your side. API: `GET`/`POST /api/boards/:id/host-ask` on the joining app (refusals come back 400 with the host's words, 409 while answering).
- **Your limits apply.** The joining app only calls your `/api/guest/…` routes with an ordinary guest token, so view-only (its saves get "view-only"), removal, link expiry and the public link's rules all hold. It appears in your Share dialog as a guest.
- **Afterwards.** When you stop sharing or remove them, their tab says **Share ended · read-only** and their app keeps the board as a read-only copy (view, export, read by their agent; drawing and saves are refused). The token is forgotten.
- **How (the joining app).** `joined_boards` (**migration 290**) links the local board to the host's address; the guest token is in the secret store. Reading the board (`GET /api/boards/:id`) reads it from the host and keeps the copy at the host's revision; a save (`PATCH … {items, pages, baseRev}`) goes to the host's `PUT /api/guest/board`, a 409 coming back as the usual stale error. The host's guest event stream is relayed into the app's windows (board changes, cursors, sharing stopped), its own echo dropped. What the host sends is checked like any save and loses any `pdf` path. A joined board's settings (paper, units) are the host's: changing them is refused. If the host can't be reached the copy shows as it was, and saves fail until it is back. `src-tauri/src/remote/joined.rs`.
- **Pictures and PDF pages** you add in a joined board go to the host through its picture route, under its 4 MB guest limit (over that, your app says so and nothing is sent). A guest save that smuggles in a new picture over 4 MB is refused by the host (413).
- **Restart and leave.** Quit and reopen the app mid-share and the board is still live (the token is in the secret store), or says **Share ended · read-only** if the host stopped meanwhile. **Leave** on the board's toolbar (or deleting the board) removes your copy and forgets the token; the host is not told and its board is untouched.
- **Make an editable copy.** Once the share has ended, the toolbar (and the board's right-click menu) offers **Make an editable copy**: an ordinary board of yours, "<title> (copy)", opened in a tab beside it, with the items, pages, paper and units, and no link to the host, guest token or file paths. The read-only joined board stays. While the share is live there is nothing to copy (the board is the host's). `POST /api/boards/:id/copy` does the same (400 if live or not joined).
- **API.** `POST /api/boards/join {link, name}` → `{boardId, chatId}`; `Board.joined {host, name, chatId, ended}`; `POST /api/boards/:id/share/cursor` on a joined board goes to its host.

**Checked**, 13 Dec 2026: two fresh instances, `ww2a` hosting and `ww2b` joining, on `127.0.0.1` with the mock on `ww2b` (`pw/two-apps-w2.mjs`, 18 checks, all passed; shots in `MultiZone2-shots/two-apps/`): the palette entry and dialog; a chat link refused; the joined tab live, with the host's board and Ben in the host's guest list; a stroke drawn in Ben's tab on the host; the host's note in Ben's app; cursors both ways (the host's sent through its API); Ben's agent drawing on the host's board and not on Ben's own board or a new one, answered by Ben's mock; view-only refused; stop sharing → "Share ended", the copy kept with everyone's work and read-only. Unit tests: link parsing, the host's items cleaned, event mapping and echo, the chat pinned and read-only after the end (Rust); host, joining app and its agent editing at once (`scripts/board-two-apps.test.mjs`).

**Not checked (phase 4):** two computers over the LAN or Tailscale (both instances were on one Mac); a real model drawing; Windows, Android.

## Checked

12 Dec 2026, profile `ww2` on the mock provider, the host's window through Vite and two Playwright guests (Ana at 390 px, Ben at 900 px) on `127.0.0.1` (`pw/share-w2.mjs`, 45 checks, run three times): history on join; the host's and guests' messages live both ways and attributed; presence and typing on every side; a shared turn offered only the guest set and a `bash` call refused; Ben's token refused on 13 app routes and `/api/local/invoke`; Ana told at $1.44 of $1.00 and the dialog showing it; Ben removed (his page told, his token and old link dead, Ana still in); sharing stopped (Ana out). Screenshots: `MultiZone2-shots/live/w2-share-*.png`. Unit tests in `remote/share.rs`: the guest set never holds a dangerous tool whatever a setting lists; zone over app; spend by day and the cap; refusals; tokens dying on removal and end; expiry; a locked chat refused; the guest stream's filter.

Boards, 12 Dec 2026, profile `ww2` on the mock, the host's window through Vite and two Playwright guests (Ana at 390 px, Ben at 1000 px) on the app's own `/guest/board` (`pw/live-boards-w2.mjs`, 60 checks, run three times): shared from the board's toolbar; cursors and names on every side and Ben's selection seen by the host and Ana; three strokes drawn at the same moment by Ana, Ben and the host, all kept; Ana moving the Tomatoes note while Ben rewrote it, her save held in flight so it was refused as stale, merged and saved again, both kept; Ana's undo moving it back and keeping Ben's words, the host's undo taking back only the host's stroke; a stale save over the API refused and nothing lost; Ben made view-only (his page told, pen off, a save and a question refused 403, drawing changes nothing); Ana asking the agent from the board, her answer past the $0.50 limit and the next refused politely; Ben's question offered only the guest-safe tools and sent the board's current text; Ana's token refused on 13 app routes (other boards, the board's own app route, chats, settings, sync) and `/api/local/invoke`; Ana removed (her page told, token and link dead); sharing stopped (Ben out); the board reopened with every edit, a version kept, and its phone-sync row the same 14 fields as an unshared board. Screenshots: `MultiZone2-shots/live-boards/w2-*.png`. Unit tests: `scripts/board-live.test.mjs` (merge, own-edits undo, two editors saving at once) and `remote/share.rs` (room chat, ids, view-only, removal, stale saves, PDF paths, cursor checks, the board stream filter).

**Not checked:** a guest on a second machine over the LAN or Tailscale (the Mac mini's firewall drops an unsigned build's LAN port, as in WEB_APP.md); a real model; the Android app as host; Windows.

Boards part two, 13 Dec 2026, profile `ww2` on the mock, the host through Vite and three Playwright guests (Ana, Ben, view-only Vic) (`pw/live-boards2-w2.mjs`): 31 checks, all passed on the last run: the agent drew a labelled box and arrow that Ben saw with an Agent name; an agent call naming another board landed on this one only; Ben added a picture and a PDF page, Ana a box; a picture over 4 MB, a non-picture and a planted host path refused; view-only Vic refused (agent question, picture) with the buttons off; two pages added at once with Ana's save held stale; Ana's bring-to-front kept beside Ben's new note; install links (a non-https address and another multizone link refused; the preview shown in the window; nothing installed). Screenshots: `MultiZone2-shots/live-boards2/w2-*.png`. Unit tests: `scripts/board-live.test.mjs` (pages added at once, reordered, removed and renamed; drawing order kept beside the other side's additions and deletions) and `remote/share.rs` / `install_link.rs`.

Public link and own key, 13 Dec 2026, profile `ww1p` on the mock with a fake `tailscale` CLI on `MULTIZONE_TAILSCALE` that records what it is asked (`pw/funnel-w1.mjs`, 56 checks, all passed; `pw/funnel-dialog-w1.mjs` for the dialog): no Tailscale, signed out and Funnel not allowed each told plainly (a half-applied Funnel turned off again); on, `status --json` then `funnel --bg --https=8443 http://127.0.0.1:<its own port>`, the link `https://…ts.net:8443/guest#…`; the public listener served `/guest` and refused all 399 host routes from `/api/routes` with the host's own token, plus `/`, `/index.html`, `/assets/…`, `/api/local/*`, `/api/pair`, `/api/hooks/x` and `..`, `//`, `%61` and OPTIONS tricks; a network-only share's code and token refused there; the 7th join a minute from one address refused (429), another address not; Ana joined through it at 390 px and chatted; her own key sent on her turn (past a $0 cap, the host not charged), not on the host's turn; a provider error quoting it showed "[your key]"; the key in neither the profile (database, WAL, files) nor the app's log nor the page's storage; Stop using my key and the cap applied again; off ran `funnel --https=8443 off` and closed the listener; with two public shares only the last one's end turned it off; a public board served its guest page and its scripts but not the app's page; deleting a public board turned Funnel off within the watcher's round; quitting turned it off, and a killed app's leftover Funnel was turned off at the next start. Screenshots: `MultiZone2-shots/funnel/w1-*.png`. Unit tests: `remote/funnel.rs` (every route in the table refused on the public listener but the guest ones; the join limit per address and overall; status and Tailscale's complaints read as what to do) and `remote/share.rs` (the key goes only to its provider at its address, skips the cap, is scrubbed from errors, forgotten on removal and end; a network-only code refused on the public link).

**Not checked (phase 3):** the real Tailscale CLI and a real Funnel (whether it passes `X-Forwarded-For` as expected, its exact wording when Funnel isn't allowed, how long it takes); a guest on the real internet; a real provider's key; Windows and Linux paths to `tailscale`.

## Limits (phase 1)

- One turn's cost can take a guest past their limit; the next message is the one refused.
- A model with no price and no reported cost doesn't count against the limit (marked "unpriced").
- The join route on the network has no rate limit (the code is about 60 bits and expires); on the public link it does.
- The guest page shows text, not the app's full rendering (no charts drawn, tool steps as a line).
- Boards: the agent's drawing is `board_write` only (marks, nodes, edges; no new boards, no other board). A guest's pictures go up to 4 MB (a PDF's first 3 pages, from a file up to 10 MB, are read in the guest's own browser and go up as pictures, so the host's window need not be open). The guest page loads the app's own scripts from `/assets/`, which the network address serves only while a board is shared.
- Public link: Tailscale Funnel only (no other tunnel); one profile at a time (two app profiles on one computer would share port 8443); the public state is kept in memory, so a restart leaves every share network-only. A guest's own key is the chat provider's kind of key only (no picking another provider or model), and requests outside the guest's turn proper (a title, a summary) still use the host's key.

**Checked (follow-ups, w3, 13 Dec 2026):** `pw/two-apps-w3.mjs` on `ww3a`/`ww3b`: the host's mouse in its own window reaches a browser guest and the joined app; a small picture from the joined app reaches the host once; over 4 MB refused (joined app and a browser guest's save); restart live and restart after the share ended; Leave. Shots in `MultiZone2-shots/two-apps-2/`. Not checked: two computers; a real model.

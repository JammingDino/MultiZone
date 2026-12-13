# Live shared boards and chats with a friend

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes.*

## What you get

- **Share one chat or board with a friend.** They open it in a browser, no install, and see what you see.
- **Live together**: who is here and typing; on a board, each other's cursors, and both drawing at once without overwriting each other.
- **The agent in the room.** Either of you can ask it; everyone sees the answer stream, and it can draw on the shared board.
- **You choose who pays** for the model: you, with a cap per guest, or the guest's own key for their messages.
- **Stop sharing any time**; the guest sees only what you shared, nothing else on your computer.

## How it fits what exists

Reused:
- **Browser mode** (0.21.0): the whole interface already runs in a browser over the phone's HTTP transport, with a one-time login.
- **Paired devices** (`remote/devices.rs`, `pairing.rs`): one token per device, stored as a hash, revocable on its own. A guest is a device with a token limited to one chat or board.
- **The event stream** (`api/events.rs`): every window already gets chat updates live, which is how a guest sees streaming.
- **Board sync rules** and boards on a phone-sized screen.
- **Tailscale**, which already reaches your computer from the phone.

New:
- **Guest tokens** scoped to one item and to a small set of guest routes (no settings, files, tools or other chats).
- A **guest view** in the browser: the one chat or board, presence, cursors.
- **A board format that merges by itself** (a CRDT such as `yrs`, the Rust port of Yjs; a new dependency): two people's strokes and notes combine instead of the later save winning. The agent writes through the same layer.
- A **Share** button on chats and boards with the link, the guest list, the cap, and Stop sharing.

## Phases

1. **Shared chat** (about 2 weeks). Guest link over your network or Tailscale; presence and typing; you pay, capped per guest; the guest-safe tool set.
2. **Shared board** (about 2 weeks). The merging board format, live cursors, the agent drawing; boards converted on first share.
3. **A link for friends without Tailscale** (about 1 week). Through Tailscale Funnel (a public address for one port of your computer), opt-in, guest routes only. Guest's own key, held in memory only.
4. **Two MultiZone apps on one board** (later). Each side runs its own models, the board merges between them.

## Risks and costs

- **Your agent and a guest.** A guest could ask your agent to read your files. Shared chats run with a guest-safe tool set (web search, boards, charts; no files, shell, MCP or your memories), whatever the chat's zone allows.
- **Exposure.** A Tailscale or network link reaches only people you let on. A Funnel link is on the open internet: guest routes only, an expiring link, rate limits, and off by default.
- **Money.** A guest's messages use your key unless they bring one. A daily cap per guest; past it they are told and you are asked.
- **Privacy.** The guest sees the shared chat's whole history; share a fresh chat or a branch when that matters.
- **Format change.** Moving boards to a merging format touches board sync and versions; it ships behind a conversion with a backup.

## Decisions for you

1. **Phase 1 over your network and Tailscale only**, no public link yet? *Recommended: yes.*
2. **Shared chats use a guest-safe tool set** (no files, shell, MCP or memories)? *Recommended: yes.*
3. **You pay by default, with a daily cap per guest you set** (the guest's own key in phase 3)? *Recommended: yes.*
4. **Chats first, boards with cursors second**? *Recommended: yes.*

## Phase 4 design: two MultiZone apps on one board

*13 Dec 2026, w2. For a quick yes; the smallest version is built alongside (docs/LIVE_SHARING.md).*

**Joining.** In the second app, **Join a shared board…** (New chat row, palette, the board's right-click menu) takes the share link the host sent (`http://…:8765/guest/board#CODE`) and your name. The app joins as an ordinary guest (`POST /api/guest/join`), keeps the guest token, and opens the board in a tab of its own, beside a local chat for asking your agent. A chat link (`/guest#…`) is refused with "open it in a browser"; the app does not join shared chats.

**Merging both ways.** Nothing new on the host. The joining app's backend reads and saves the board through the guest routes (`GET/PUT /api/guest/board`, `baseRev`, 409 when stale) and relays the host's guest event stream (board changes, cursors, "sharing stopped") into its own window. The board tab uses the same `LiveSync` and three-way merge (`src/lib/boardLive.ts`) as the host and the browser guest: each item has its `u`; additions on both sides stay, a deletion wins over an edit, the same field changed by both goes to the later save. Each save also refreshes a local copy of the board, at the host's revision.

**Whose models answer.** Each side's own. The host's agent answers in the host's room chat, on the host's models and key, as today. The joining app's agent answers in the joining app's chat, "<board> · joined board", on its own models and key, and draws with the existing `board_write`, pinned to the joined board (another board or a new one is never written) and saved through the same read, add, save-with-`baseRev`, retry loop, so it merges like a person's edit. On the host its items arrive as that guest's save and its cursor as that guest's; each agent draws as itself. The joining app's chat gets the guest-safe tool set plus `board_write`: the board's text comes from someone else.

**Afterwards.** The local copy stays in the joining app's boards list. While the share is live it is the host's board: edits go to the host, and the board's settings (paper, units) are the host's. When the host stops sharing or removes you, the tab says "The share has ended" and the copy turns read-only: it can be viewed, exported and read by your agent, not changed. (A writable copy is a later step: duplicate it.)

**Security.** The joining app only ever calls the host's `/api/guest/…` routes with the guest token, so it gets exactly what a browser guest gets and the host's limits all apply: view-only (403), the daily cap on the host's agent, picture size, link expiry, removal, Funnel's allowlist and rate limits. The host learns nothing more about the joining app than a guest name. Going the other way, what the host sends is untrusted: items are checked like any save (shape, size), a `pdf` path is dropped (the joining app's Everything would read the file it names), and the token is used only against the link's own address. The token is kept in the joining app's secret store, never in a file or a log, and is forgotten when the share ends.

**Out of scope.** Joining a shared chat from the app (use the browser page); asking the host's agent from the app (the host's room chat stays on the browser page); a writable fork after the share ends; two-way sharing where the joining app re-shares the board; offline edits queued while the host is unreachable (edits need the host up; the tab says so); voice or video.

### Questions for you

1. **Join from the app with the same link a browser guest gets**, nothing new on the host? *Recommended: yes.*
2. **Your agent answers on your app with your models and key**, never the host's? *Recommended: yes.*
3. **Your agent's chat on a joined board gets the guest-safe tools plus drawing** (no files, shell or MCP), since the board's text is someone else's? *Recommended: yes.*
4. **After the share ends, keep a read-only copy** (duplicate it to edit)? *Recommended: yes.*
5. **Shared chats stay browser-only for now**? *Recommended: yes.*

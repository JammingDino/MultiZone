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

# Everything (the second brain), phase 1

*Built 12 Dec 2026, w3. Design and decisions: [designs/second-brain.md](designs/second-brain.md), [designs/DECISIONS.md](designs/DECISIONS.md).*

## What you can do

- **Search everything at once**: chats, boards (titles, page names, notes, text, shape labels, the text of PDFs placed on them), memories, and the files in your project folders and global knowledge base. Each result opens where it came from: a chat at the message, the board, Settings → Memory, or the file.
- **Ask a question** ("what did I decide about the sync conflict rule?"): the answer cites numbered sources you can click. Decisions and to-dos are listed first.
- **Decisions and to-dos**: pulled out of each chat once it has been quiet for 10 minutes, each linked to its message. Delete one that is wrong. Only chats active in the last 14 days and every new chat are read; older chats are searchable but not read (so an upgrade doesn't spend hours of background calls on old chats) until you press **Read older chats too** in Settings → Everything, which shows how many there are and that each is read by its own provider's small model, or the extraction model if chosen. It is `brain.extractOlder`; `GET /api/brain` shows `extractOlder` and `olderChatsUnread`.
- **Timeline**: with no words, or "Newest first", results group by week. Filter by kind (chats, boards, memories, files), time (week, month, year) and project.
- **Zones can search it**: the `ask_everything` tool (in the Memory tool group) returns numbered sources for the model to cite.
- **Leave things out**: a chat from its pane menu (Include in Everything), a project from Settings → Knowledge → Everything. Locked chats are never indexed.

Where to find it: the palette ("Everything"), the sidebar search ("Search everything for …") and its collapsed rail, the home screen, and every pane menu.

## Privacy rules

- Embeddings come only from a model on this computer or its network (loopback, LAN, `.local`, Tailscale). Pick one in Settings → Knowledge → Everything (for example Ollama with `nomic-embed-text`). Without one, or if the address is not local, Everything searches by words only. Project folders indexed with any model are searched by words, so no query goes to a cloud embedder.
- Locked chats, their branches and sub-agents are never indexed and never shown; a chat locked after indexing is hidden at once and removed on the next pass.
- Decisions and to-dos are read by the model you set, or by each chat's own provider on its small model (it has already seen the chat). At most 20 chats an hour. Off with one switch.

## How it works

- **One index**: the knowledge index (`kb_documents` / `kb_chunks`, migration 019 and 060). The brain's documents live under a hidden project row `__brain__`, one per chat, board or memory, with the place (message or item id) and time of each chunk. Project folders keep their own rows and are searched where they are.
- **Kept fresh by the change log**: the phone-sync `sync_log` (089, 093) logs every write to chats, messages, boards and memories by trigger, deletes included. Every 30 s the brain reads what changed since its cursor and re-indexes only those sources (unchanged text is skipped by hash). An embedding failure keeps the passage searchable by words and retries later.
- **Search**: keyword ranking (FTS5, bm25) over every index, fused by reciprocal rank with cosine ranking over the brain's own vectors when a local model is set.
- **Branches and sub-agents** are not indexed separately (they repeat their parent).
- **A phone** asks the computer over the API; it keeps no index of its own (a standalone phone without the computer gets nothing yet; phase 3).

## API

- `GET /api/brain` status; `GET /api/brain/search?q=&kinds=&from=&to=&projectId=&sort=&limit=`; `POST /api/brain/ask {question}`; `GET /api/brain/facts?kind=&q=`; `DELETE /api/brain/facts/:id`; `POST /api/brain/optout {kind, id, excluded}`; `POST /api/brain/refresh {full?}`.
- Settings: app_settings `brain` `{enabled, embedProviderId, embedModel, extract, extractProviderId, extractModel, extractOlder (false), quietMinutes, perHour}` via `PATCH /api/settings/app_settings`.
- Migration **110** (`110_brain.sql`): source columns on `kb_documents` / `kb_chunks`, `brain_optout`, `brain_cursor`, `brain_facts`, `brain_extracted`.

## Not yet (later phases)

- Email; a standalone phone asking the computer; people and topics.
- A minimum similarity: with a local model every passage gets a cosine rank, so a query with no real match still lists the nearest ones.
- Chat attachments are not indexed on their own (their text is hidden text, left out like message search does).

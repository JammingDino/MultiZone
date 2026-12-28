# Everything (the second brain), phase 1

*Built 12 Dec 2026, w3. Design and decisions: [designs/second-brain.md](designs/second-brain.md), [designs/DECISIONS.md](designs/DECISIONS.md).*

## What you can do

- **Search everything at once**: chats, boards (titles, page names, notes, text, shape labels, the text of PDFs placed on them), memories, and the files in your project folders and global knowledge base. Each result opens where it came from: a chat at the message, the board, Settings → Memory, or the file.
- **Ask a question** ("what did I decide about the sync conflict rule?"): the answer cites numbered sources you can click. Decisions and to-dos are listed first.
- **Decisions and to-dos**: pulled out of each chat once it has been quiet for 10 minutes, each linked to its message. Delete one that is wrong. Only chats active in the last 14 days and every new chat are read; older chats are searchable but not read (so an upgrade doesn't spend hours of background calls on old chats) until you press **Read older chats too** in Settings → Everything, which shows how many there are and that each is read by its own provider's small model, or the extraction model if chosen. It is `brain.extractOlder`; `GET /api/brain` shows `extractOlder` and `olderChatsUnread`.
- **What a result says**: its title, then a line or two in plain words from where it matches best, with the matching words marked (`text` and `marks` on `GET /api/brain/search`). Markdown, tables, formula source, code and JSON are taken out of the line, and a goal's own instructions to its lead are never indexed. `ask_everything` and Ask still read the passage as it was written (600 characters). One row for each chat or board; its other matches open under "2 more places".
- **Timeline**: with no words, or "Newest first", results group under Today, Yesterday, This week, Last week and then months. Filter (one button) by kind (chats, boards, memories, files), time (week, month, year) and project.
- **Zones can search it**: the `ask_everything` tool (in the Memory tool group) returns numbered sources for the model to cite.
- **Leave things out**: a chat from its menu in the sidebar or its pane menu (Include in Everything), a project from Settings → Knowledge → Everything. Locked chats are never indexed.

Where to find it: the palette ("Everything"), the sidebar search ("Search everything for …") and the sidebar footer (open or collapsed), **Everything →** over the home screen's list, and every pane menu.

## Privacy rules

- Embeddings come only from a model on this computer or its network (loopback, LAN, `.local`, Tailscale). Pick one in Settings → Knowledge → Everything (for example Ollama with `nomic-embed-text`). Without one, or if the address is not local, Everything searches by words only. Project folders indexed with any model are searched by words, so no query goes to a cloud embedder.
- Locked chats, their branches and sub-agents are never indexed and never shown; a chat locked after indexing is hidden at once and removed on the next pass.
- Decisions and to-dos are read by the model you set, or by each chat's own provider on its small model (it has already seen the chat). At most 20 chats an hour. Off with one switch.

## How it works

- **One index**: the knowledge index (`kb_documents` / `kb_chunks`, migration 019 and 060). The brain's documents live under a hidden project row `__brain__`, one per chat, board or memory, with the place (message or item id) and time of each chunk. Project folders keep their own rows and are searched where they are. The word index (`kb_chunks_fts`) reads the passages from `kb_chunks` instead of keeping its own copy; an index made before gives its copy up once, 20 s after the start (`knowledge::drop_words_copy`, not a migration).
- **Kept fresh by the change log**: the phone-sync `sync_log` (089, 093) logs every write to chats, messages, boards and memories by trigger, deletes included. Every 30 s the brain reads what changed since its cursor and re-indexes only those sources (unchanged text is skipped by hash). An embedding failure keeps the passage searchable by words and retries later.
- **Search**: keyword ranking (FTS5, bm25) over every index, fused by reciprocal rank with cosine ranking over the brain's own vectors when a local model is set.
- **Branches and sub-agents** are not indexed separately (they repeat their parent).
- **A phone** asks the computer over the API; it keeps no index of its own (see Phase 3).

## API

- `GET /api/brain` status; `GET /api/brain/search?q=&kinds=&from=&to=&projectId=&sort=&limit=`; `POST /api/brain/ask {question}`; `GET /api/brain/facts?kind=&q=`; `DELETE /api/brain/facts/:id`; `POST /api/brain/optout {kind, id, excluded}`; `POST /api/brain/refresh {full?}`.
- Settings: app_settings `brain` `{enabled, embedProviderId, embedModel, extract, extractProviderId, extractModel, extractOlder (false), quietMinutes, perHour}` via `PATCH /api/settings/app_settings`.
- Migration **110** (`110_brain.sql`): source columns on `kb_documents` / `kb_chunks`, `brain_optout`, `brain_cursor`, `brain_facts`, `brain_extracted`.

## Not yet (later phases)

- People and topics: done in phase 4, below.
- A minimum similarity: with a local model every passage gets a cosine rank, so a query with no real match still lists the nearest ones.
- Chat attachments are not indexed on their own (their text is hidden text, left out like message search does).

## Phase 3: email and the phone

*12 Dec 2026, w3.*

- **Email is off until you tick a mailbox.** Settings → Knowledge → Everything (or the Everything tab's settings) lists each connected mailbox: the account of each "New email (IMAP)" automation, and Gmail once Google is connected (Settings → Automations). Passwords and the Google sign-in are the ones the automations already keep in the keychain. Per mailbox: a folder (IMAP; default INBOX) or label (Gmail; default all mail), "Only mail from" a date, and "Find decisions and to-dos in this mail" (off by default; it sends each new message to the model set under Find decisions and to-dos, and does nothing until one is set).
- **What is indexed:** subject, sender, recipients, date, body text (HTML turned to text), and the text of attachments that are text or PDF and under 200 KB (each cut at 20,000 characters). Images, archives and bigger files are left out. Kind `email`: the Email chip, the timeline and `kinds=email` on search; `ask_everything` and Ask cite them. A hit opens a read view in the Everything tab (headers, text, attachment text; the mailbox itself is never opened).
- **Kept fresh:** on the 30 s pass, up to 40 new messages per mailbox (a big backlog takes several passes; IMAP starts from the "from" date with `SEARCH SINCE`, Gmail lists the newest 300 matches). Messages are stored as text in `brain_mail`, so the read view and a re-index never go back to the server. Embeddings are local-only as before.
- **Opting out** (untick, or `POST /api/brain/mail/sources {id, enabled: false}`) deletes that mailbox's stored mail, its index entries and its mail facts at once. Changing the folder or date starts it over.
- **The phone:** a phone paired with the computer has the Everything tab (palette, sidebar search, menu) and searches and asks through the computer's API, the same screen as on the desktop at phone width. A standalone phone shows "Connect to your computer to search everything" with a "Connect to my computer" button (the switch in Phone & remote) instead of an empty index.
- **API:** `GET /api/brain/mail` (mailboxes and their settings), `POST /api/brain/mail/sources {id, enabled, folder?, fromDate? (ms), facts?}`, `GET /api/brain/mail/:id` (one email). Migration **190** (`brain_mail_sources`, `brain_mail`, `brain_mail_facts`).
- **Checked:** unit tests for the mail text, attachments, from date, off by default, fetch-then-next-pass and opt-out (IMAP fake) and Gmail opt-in (Google fake); live on `ww3` with the fakes and the mock (ask "what did Sam say about the invoice", open the email, a new mail on the next pass, opt-out); the Everything tab at 390 px paired, and the standalone state. **Not checked:** a real mailbox (TLS, big folders, odd MIME), PDF attachments, email facts with a real model, the phone app on a device.

## Phase 4: people and topics

*13 Dec 2026, w3.*

- **People & Topics** is a tab in Everything beside Search. People first, then topics, most places first; each has a page with their **decisions, to-dos, chats, boards, emails and notebook lines**, newest first, each opening where it lives ("Ask about Sam" starts a question narrowed to them).
- **Where names come from**, all in the same background pass as decisions (so by the same model, the same 14-day rule and 20 chats an hour, and none of it while *Find decisions and to-dos* is off): the model reads people and topics out of each quiet chat along with the decisions; guests of a shared chat; senders and recipients of mail in mailboxes you ticked (your own IMAP address is skipped); notebook speakers you named ("Speaker 2" is no name). Mail topics are not read; a topic page finds emails and boards by its words. Nothing leaves the computer except to the model you chose for decisions.
- **One person, not three.** The same email is the same person. A name matches a name written the same way; a bare first name ("Sam") joins the one person who has that first name, and "Sam Taylor" joins a bare "Sam" unless that person already has a different full name. The fuller name is shown. Topics ignore case and a plural ("sheds" is "shed").
- **Yours to fix.** Rename (kept even when a longer name turns up), merge into another of the same kind (its names, emails and places move, and what is found under those names later joins), hide (gone from the list, kept under the Hidden box; found again it joins the hidden one rather than coming back). Merge and rename stick.
- **Narrow a search or a question.** Pick "Person: …" or "Topic: …" in the filter row (more than one: each must hold). A passage passes when its chat, mail or notebook is one the person or topic was found in, or its words name them. `ask_everything` takes `person` and `topic`. An unknown name is refused, not ignored.
- **Left out means left out.** A chat left out (or in a left-out project) loses its people and topics at once; a locked chat's never show; turning a mailbox off drops its mail's people; a left-out project's notebooks too.
- **API:** `GET /api/brain/entities?kind=&q=&hidden=`, `GET /api/brain/entities/:id` (the page), `PATCH /api/brain/entities/:id {name?, hidden?}`, `POST /api/brain/entities/:id/merge {into}`; `entities=` (ids or names, comma-separated) on `GET /api/brain/search`; `entities: [..]` on `POST /api/brain/ask`. `GET /api/brain` adds `people` and `topics`. Migration **240** (`brain_entities`, `brain_entity_aliases`, `brain_mentions`).
- **Checked:** unit tests for name and email merging (same email, first name joins the only Sam, a second Sam splits, "You" and "Speaker 1" are no one, plurals), merge/rename/hide that stick, opt-outs and locks, the filter (linked or named, each must hold, unknown refused), the model's answer format (old list still reads) and an end-to-end Sam across a chat, a shared-chat guest, an email and a notebook with the filtered ask; live on `ww3` with the mock, a fake IMAP mailbox and a seeded notebook (Sam found in 5 places as one person, the shed topic page with its decisions, a filtered ask answered with sources, merge, rename, hide, an opted-out chat adding nothing), 1300 and 390 px. **Not checked:** a real model naming people (the mock uses a simple pattern), Gmail, a phone app on a device, hundreds of people.
- **Fewer, lasting topics (13 Dec).** A real model named about 4 topics per chat, each seen once ([REAL_MODEL_CHECK.md](REAL_MODEL_CHECK.md)). The prompt now asks for at most 2 lasting subjects (a project, a thing, a place; not one-off actions) and only 2 are kept per chat; names merge by case, trim and plural ("Shed roof" = "shed roofs"). The Topics list shows only topics seen in 2+ sources, with a "Show all (N)" toggle; `GET /api/brain/entities?all=true` lists the rest. A topic you renamed or merged always shows. **Not checked:** a real model following the new prompt.
- **Quality rules (13 Dec, from a real-model check):** the topic reader is given the ~30 most-used topic names and asked to reuse one when the subject is the same, so recurring topics reach the two-source floor. A mail sender is no person when the message has List-Unsubscribe or Precedence: bulk/list/junk (migration **270**, `brain_mail.bulk`) or the address has no-reply / notifications / mailer-daemon / bounce style words; chats an automation started name no people (no stray GitHub logins). A bare first name joins a person who has an email only when the same chat's text has their full name or email, or you merged them; otherwise it is a separate person to merge. Ask and the `ask_everything` tool bring in the to-dos and decisions of emails that were found, not only of chats.
- **Known limits:** two different people sharing a first name are told apart only when both full names have been seen; a topic is whatever the model calls it, so "shed" and "garden shed" are two until you merge them; the notebook transcript was seeded into the database on `ww3` (there is no API to write one without audio).

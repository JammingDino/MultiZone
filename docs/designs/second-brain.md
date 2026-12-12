# Second brain over everything

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes.*

## What you get

- **Ask across everything** (chats, boards, memories, project files, PDFs, later email): "what did I decide about the sync conflict rule?" gets an answer whose every claim links to the exact message, board or page.
- **A decisions list**: decisions and to-dos pulled out of your chats as they go quiet, each with its date and source.
- **Timelines**: one topic, person or project across time ("everything about the Xiaomi phone, by week").
- **One search box** for all of it, with filters by kind and date, and the same thing as a tool any zone can use.
- **From the phone**: a paired phone asks the computer; a standalone phone asks the computer when it can reach it, else searches its own chats.

## How it fits what exists

Reused:
- **The knowledge index** (`knowledge/mod.rs`): chunking, embedding through a provider, vectors stored as plain blobs, brute-force cosine, fused with a full-text index (`kb_chunks_fts`, migration 060). It already covers project folders and the global knowledge base.
- **Live re-index** (`knowledge/watcher.rs`) for files, and **PDF text and OCR** for PDFs and images.
- **Chat search** (`messages_fts`, migration 042), the **memory topic tree**, and **boards as text** (`board_read`).
- **The sync change log** (migration 089 and 093): every change to chats, messages, memories and boards is already logged by trigger, with tombstones for deletes. That is the brain's change feed, so it never misses an edit or keeps a deleted chat.

New:
- The index gains **source kinds** (chat message, board, memory, file, later email), each chunk pointing back to where it came from.
- A **background pass** that, when a chat has been quiet for a while, asks a cheap or local model for the decisions and to-dos in it (table `brain_facts`: text, kind, date, source).
- An **Everything** pane (search, decisions, timeline) and an `ask_everything` tool. Entry points: the palette, the sidebar search, the home screen.

## Phases

1. **One index over chats, boards, memories and folders** (about 1.5 weeks). The Everything search with citations that jump to the source, `ask_everything`, full-text only when no embedding model is set.
2. **Decisions and timelines** (about 1 week). The background pass, "what did I decide" answered from it, the timeline view.
3. **Email and the phone** (about 1 week). Email once triggers can read it (triggers.md, phase 3); a standalone phone asking the computer.
4. **People and topics** (built 13 Dec 2026, see SECOND_BRAIN.md). Who and what keeps coming up, linked.

## Risks and costs

- **Privacy.** Embedding every chat with a cloud model sends all of them to that provider. The brain uses a local embedding model (Ollama or LM Studio) or full-text search only.
- **Locked chats** (encrypted) are never indexed, and a project or chat can opt out.
- **Disk.** About 3 KB per chunk at 768 dimensions; 200,000 chunks (years of chats) is about 600 MB, or about 150 MB if stored at 8 bits.
- **Speed.** Brute-force search stays at a few milliseconds up to a few hundred thousand chunks; past that it needs a proper vector index. The first index runs only when idle.
- **Wrong "decisions".** A model can misread a chat. Every fact cites its source, and you can delete one.

## Decisions for you

1. **Use only a local embedding model for the brain** (full-text search without one), never a cloud one? *Recommended: yes.*
2. **Include every chat by default**, with a per-project and per-chat opt-out (locked chats never)? *Recommended: yes.*
3. **Pull out decisions and to-dos in the background** with the cheapest or local model? *Recommended: yes.*
4. **A standalone phone asks the computer** rather than keeping its own full index? *Recommended: yes.*

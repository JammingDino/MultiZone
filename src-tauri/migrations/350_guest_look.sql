-- A guest's icon, and who exactly said a message (docs/LIVE_SHARING.md): two guests may share a name.
ALTER TABLE chat_guests ADD COLUMN icon TEXT;
ALTER TABLE messages ADD COLUMN author_id TEXT;
ALTER TABLE messages ADD COLUMN author_icon TEXT;

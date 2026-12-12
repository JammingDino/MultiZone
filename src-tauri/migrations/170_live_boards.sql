-- Live shared boards, phase 2 (docs/LIVE_SHARING.md). A board is shared through
-- a chat share of its own: the board's room chat, where guests ask the agent.
-- `board_id` names the board the share opens; guests can be made view-only.
ALTER TABLE chat_shares ADD COLUMN board_id TEXT REFERENCES boards(id) ON DELETE CASCADE;
CREATE INDEX IF NOT EXISTS idx_chat_shares_board ON chat_shares(board_id);
ALTER TABLE chat_guests ADD COLUMN can_edit INTEGER NOT NULL DEFAULT 1;

-- Sub-agents only when asked (0.24): the user asked for agents on this message.
-- `/agents` is taken out of the stored text, so regenerate reads this instead.
ALTER TABLE messages ADD COLUMN agents_asked INTEGER NOT NULL DEFAULT 0;

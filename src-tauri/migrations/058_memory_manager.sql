-- Memory manager (0.22.x).
--
-- `pinned`: shown every turn in the system prompt, whatever the message is
-- about. Everything else is recalled per turn by relevance, within the
-- `memoryBudgetTokens` budget, instead of the whole list riding along.
-- `source`: 'user' when the user stated the fact (or typed it in the viewer),
-- 'model' when the model inferred it. User facts rank first and survive the
-- per-scope trim longest. NULL on rows from before this migration reads as
-- 'model'.
ALTER TABLE memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN source TEXT;

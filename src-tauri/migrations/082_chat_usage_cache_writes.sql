-- Lifetime cache writes per chat, as usage_daily has kept them since 081.
-- Null for chats recorded before this: their writes were never counted, and
-- adding to null keeps them unknown rather than a partial figure.
ALTER TABLE chat_usage ADD COLUMN cache_write_tokens INTEGER;
ALTER TABLE chat_usage ADD COLUMN cache_write_1h_tokens INTEGER;

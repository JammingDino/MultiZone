-- Keyword search over knowledge-base chunks, beside the embeddings.
--
-- Embedding search misses exact tokens: a rare term, an error string, a config
-- key. "What does it say about X" is often exactly that, and message search
-- already has FTS5 (042); sources did not. Fused with the cosine ranking in
-- `knowledge::search`.
--
-- `rowid` is aligned with `kb_chunks.rowid`, kept by triggers as 042 does, so
-- no indexing path can forget it. Chunks are only ever inserted and deleted
-- (a re-index deletes a document's chunks and writes new ones).

CREATE VIRTUAL TABLE IF NOT EXISTS kb_chunks_fts USING fts5(
  text,
  tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO kb_chunks_fts(rowid, text) SELECT rowid, text FROM kb_chunks;

CREATE TRIGGER IF NOT EXISTS kb_chunks_fts_ai AFTER INSERT ON kb_chunks
BEGIN
  INSERT INTO kb_chunks_fts(rowid, text) VALUES (new.rowid, new.text);
END;

CREATE TRIGGER IF NOT EXISTS kb_chunks_fts_ad AFTER DELETE ON kb_chunks
BEGIN
  DELETE FROM kb_chunks_fts WHERE rowid = old.rowid;
END;

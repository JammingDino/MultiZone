-- Who approved a stdio MCP server's command ('you' or 'claude', src/mcp/trust.rs),
-- and Claude's check of a command (src/mcp/review.rs): `review_fp` is the
-- fingerprint it judged and `review_reason` its one-line reason. A review of an
-- older fingerprint says nothing about the command as it is now.
ALTER TABLE mcp_servers ADD COLUMN trusted_by TEXT;
ALTER TABLE mcp_servers ADD COLUMN review_fp TEXT;
ALTER TABLE mcp_servers ADD COLUMN review_reason TEXT;

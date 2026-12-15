-- A stdio MCP server runs a program, so it starts only for the exact command
-- the user approved (src/mcp/trust.rs). `trusted_fp` is the fingerprint of that
-- command; a row whose fingerprint no longer matches waits for approval again.
-- Servers already here were added by the user: 'legacy' is turned into their
-- real fingerprint at the first launch, so an upgrade asks nothing.
ALTER TABLE mcp_servers ADD COLUMN trusted_fp TEXT;
UPDATE mcp_servers SET trusted_fp = 'legacy' WHERE transport = 'stdio';

-- A server that has completed its handshake at least once. The first start of a
-- stdio server may be downloading a package, so it gets a long wait; one that
-- has started before gets a short one. Servers that already have saved tools
-- have started before.
CREATE TABLE IF NOT EXISTS mcp_started (
    server_id TEXT PRIMARY KEY REFERENCES mcp_servers(id) ON DELETE CASCADE
);
INSERT OR IGNORE INTO mcp_started (server_id) SELECT DISTINCT server_id FROM mcp_tools;

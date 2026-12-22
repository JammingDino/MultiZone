-- What each MCP tool said it does when the user last agreed to it: a tool whose description or input now differs asks
-- again, whatever allows it (approvals.rs). A row stays when the server drops the tool, so coming back changed counts.
CREATE TABLE mcp_tool_seen (
    server_id    TEXT NOT NULL REFERENCES mcp_servers(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    description  TEXT,
    input_schema TEXT,
    PRIMARY KEY (server_id, name)
);
INSERT INTO mcp_tool_seen SELECT server_id, name, description, input_schema FROM mcp_tools;

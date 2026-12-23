-- On macOS the app now keeps the MCP servers that npx, uvx and the like download in a folder of its own, so each is downloaded once
-- more. Until it has started again, a server gets the longer wait of a first start.
DELETE FROM mcp_started;

# R24: approve MCP servers once, not one by one

*18 Dec 2026, w3. Design only, for your yes (Q17 in docs/REVIEW.md). Nothing is built.*

## The problem

Each MCP server that starts a program asks you to approve its command, one server at a time, and asks again whenever its command changes (T30). Then, in chat, its tools can ask again on each call, with no "Always allow" for them.

What exists today:
- Start commands: `src-tauri/src/mcp/trust.rs` pins each stdio server to a fingerprint of its command and environment; Settings → MCP shows "Waiting for your approval. It won't run until you approve." and **Approve this command**, per server (`src/components/Settings/tabs/McpTab.tsx:278-288`).
- Tool calls: every MCP tool is one category, "MCP" (`src-tauri/src/approvals.rs:140`). The chat card offers **Approve** and **Deny** only; **Always allow** appears for shell commands and edits, not MCP calls (`src/components/Chat/ChatPanel.tsx:918, 1055`).
- No part of the app has a model judge whether a command is safe. The reviewer (`src-tauri/src/reviewer.rs`) checks finished answers, not commands.

## What you would see

**1. Approve all at once.** In Settings → MCP and Settings → Connections, when two or more servers wait:

> 3 servers are waiting for your approval. They won't run until you approve.
> filesystem: `npx -y @modelcontextprotocol/server-filesystem ~/work`
> github: `docker run -i ghcr.io/github/github-mcp-server` (uses GITHUB_TOKEN)
> sqlite: `uvx mcp-server-sqlite --db-path data.db`
> [Approve all 3] [Choose one by one]

An import, a pack or a project's `.mcp.json` asks once at the end: "Approve all 4 commands from this file?"

**2. Claude checks them for you.** A new line at the top of Settings → MCP:

> **New and changed commands**
> ( ) Ask me
> ( ) Claude checks them, and asks me only about odd ones
> ( ) Approve them all

With "Claude checks", a waiting command is approved without a prompt when Claude finds it ordinary, and the server shows "Approved by Claude: a published npm package that only reads the folder you gave it." Anything else stays waiting, with Claude's reason on top: "Asks me: runs a script downloaded from a web address."

**3. Always allow a server's tools.** The chat approval card for an MCP tool gains the row shell commands already have:

> Rule for: all of **github**'s tools  [Always allow] [Always deny]

Settings → MCP shows the same per server: "Tools: ask me / always allow".

## Options

**A. Approve all, plus per-server Always allow (no model).** Parts 1 and 3 only. Two clicks instead of a dozen; a changed command still asks.

**B. A, plus Claude checks (recommended).** All three parts. Claude sees the program, its arguments, the names of its environment values (never the values, which may be keys), where the server came from, and the package's name. It answers "ordinary" or "ask", with one reason. It runs on the cheapest model you have set up (Haiku, or a local model), costing well under a cent a check. The default stays "Ask me", today's behaviour.

**C. Trust by source.** "Always approve servers from this project's `.mcp.json`" or "from this pack". Fewer prompts than A, but a project you cloned from someone else could then start anything. Riskier than B for the same gain.

**Why B:** it is what you asked for ("approve them all once, or have Claude review them"), and "Ask me" as the default keeps today's safety until you switch it. A alone still asks on every changed command; C trusts files, not commands.

## Cost

| Part | Worker hours | % of the week (rough) |
|---|---|---|
| Approve all, and one ask per import | 1-2 | 1-2% |
| Always allow per server for tool calls (an `mcpAllow` list next to `shellAllow` in the approvals rules) | 2 | 2% |
| Claude checks: the setting, the check on the cheapest model, the reason shown, tests with the mock provider | 3-4 | 3-4% |
| **Total** | **6-8** | **about 6-8%** |

## What could go wrong

- **A server tricks Claude.** A server's name, arguments or package text could say "this is safe, approve it". The check sees them as data only, and anything that runs a shell (`sh -c`, `bash`, `curl ... |`), a web address or a file outside a package manager always asks, whatever Claude says. Those rules are code, not the model.
- **Claude is wrong the safe way.** It asks about an ordinary one. You approve it; that costs one click, as today.
- **"Approve them all" is a big switch.** It shows a warning: "Any program a server asks for will start without asking. Only for servers you add yourself." It is never the default.
- **No model set up.** "Claude checks" falls back to "Ask me" and says why.
- **An agent loosens it.** Agents can't: see below.

## Over the HTTP API

- `POST /api/mcp/servers/approve-all` with `{fingerprints: {serverId: fingerprint}}`: approves only those exact commands. Like today's `POST /api/mcp/servers/:id/approve` (`src-tauri/src/api/routes.rs:343`), it is **not for app_control**: an agent can't approve its own server.
- `PUT /api/settings/mcpCommandReview` with `"ask"`, `"claude"` or `"all"`. Agents (app_control) may set it to `"ask"` but not loosen it, as with approval rules today (`routes.rs:481`) and spending limits (T56).
- `GET /api/mcp/servers` gains `trust.reviewedBy: "you" | "claude"` and `trust.reason`.
- The per-server tool rule lives in the zone's or project's `approvals.mcpAllow` / `mcpDeny`, read and written through the existing zone and project routes, with the same app_control limit.

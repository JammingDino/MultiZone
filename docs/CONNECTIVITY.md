# Connectivity

How other things reach MultiZone, and how MultiZone reaches other things, as the code is now. Older design notes are in git history.

## The HTTP API

- The whole app is available over HTTP, with live events as server-sent events. `GET /api/routes` lists every route with a line about each (`?q=word` filters). A test fails the build when a new command has no route and no stated reason to stay window-only.
- Turn it on in Settings. It uses port 8765 unless you change it, needs a token, and listens on this computer only unless you open it to your network (Part 3).
- `GET /api/health` says whether it is enabled, listening, answering and whether your token was accepted. A port already in use is shown as an error.
- On a fresh profile, `/api/zones` is empty until the window has loaded once with a provider set up: that is when the starter zones are made.
- Code: `src-tauri/src/api/`, `src-tauri/src/commands/api.rs`.

### Agents using it

`app_read` and `app_control` let a model use the same routes from inside the app. The request is served in-process, so it needs no port or token and works with the server off. `app_control` asks you like any risky tool, and some things stay yours (approving a command, signing in).

### Browser mode

"Open in browser" runs the same app in a tab on this computer. It has its own listener, on this computer only, and signs the tab in with a one-time code.

## Connectors

### MCP

- Two kinds of server: a program on this computer (`stdio`), or an address on the web (`http` / `sse`) with your own headers.
- A catalog gives ready-made entries (built in, plus your own) and says what each one needs. Installing only saves it.
- A program runs only after you approve that exact command.
- A diagnosis runs the checks in order and names the first one that fails.
- Code: `src-tauri/src/mcp/`.

### The three routes to Google, honestly sized

1. An MCP program on this computer, from the catalog or typed in.
2. A hosted MCP server, with a token sent as a header.
3. MultiZone's own Gmail and Calendar sign-in, with your own Google client ([GOOGLE.md](GOOGLE.md)).

### Settings → Connections

One page for models, MCP servers, Google and automations.

- Paste something and it works out what it is. A key that several services could own is never guessed.
- On a computer, it looks for model servers and SearXNG on the usual local ports, on this computer only.
- SearXNG, a mailbox or a GitHub token can be tried before saving.
- Agents can't use the find or try routes.
- Code: `src/components/Settings/tabs/ConnectionsTab.tsx`, `src/lib/connect.ts`, `src-tauri/src/commands/connections.rs`.

## Part 3 — the phone as a second window

Other devices are off until you turn them on.

- **On your network:** pick which of the computer's addresses to listen on. The computer announces itself there, and the phone app can also search the network for it.
- **Pairing:** a short, single-use code that expires gives each device its own token. You can remove one device without touching the others.
- **What works remotely:** chats, live events, and answering approvals. The computer does the work.
- **Away from home:** Tailscale reaches the computer. An optional setting serves the app over Tailscale HTTPS to your own devices, so a browser can use the microphone and install it as an app. MultiZone has no relay or account of its own.

## The phone on its own

The phone app also runs by itself, with its own chats and providers; "Connect to my computer" switches it to remote. On its own, it can sync with its paired computer. Tools that need a computer stay off. See [PHONE_STANDALONE.md](PHONE_STANDALONE.md).

## Sharing with other people

A link invites guests to one chat or board, and nothing else in the app. It works on your network or tailnet; a public link through Tailscale Funnel is a separate choice. See [LIVE_SHARING.md](LIVE_SHARING.md).

Code for devices and sharing: `src-tauri/src/remote/`, `src/lib/remote/`.

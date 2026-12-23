# The web app

*Sharing phase 1 (docs/designs/sharing-and-platforms.md), 12 Dec 2026, w3.*

Use MultiZone from a browser on another device (a work laptop, a tablet) on your network or your Tailscale tailnet. Everything runs on the computer; the browser is a window onto it, like the Android app.

## Turn it on (on the computer)

1. **Settings → Phone & remote**: switch on remote access and pick the address: your network (`192.168.…`) or **Tailscale (utunN)** (`100.…`). Loopback is the default, so nothing is on the network until you choose.
2. **Settings → API → Network access → Open MultiZone in other devices' browsers**. It shows the address to open, e.g. `http://192.168.1.3:8765`.
3. In **Phone & remote**, tap **Pair a device**.

## Sign in (on the other device)

Open the address. The page asks for a name and **Get a code**; the computer shows a six-digit code with that name beside it; type it in. The browser gets its own device token, listed with your phones in Phone & remote, and revoked there on its own.

- A wrong code is refused, and five wrong guesses burn the code. No token, a wrong one or a revoked one gets `401` and the page goes back to pairing.
- Never on the internet by default: the server binds only the address you picked; a Tailscale address counts as private, a public one is flagged in the picker. There is no relay and no password-only login.
- Plain HTTP on your own network, as with the phone. Over Tailscale the traffic is encrypted by Tailscale.

## What works in the browser

The same interface as the window, laid out for the width: the phone layout below 768 px, the desktop panes above. Chats (streaming, sub-agents, approvals, plans), zones and the zone library, boards, saved runs and schedules, packs (save downloads the file; install takes a file from this device), the Files panel (the computer's files), search, memory, Settings, pictures in a message, and dictation with the browser's own microphone.

## What doesn't, and is hidden

Native file and folder pickers would open on the computer's screen, so their buttons are hidden in the browser: default file folder, the knowledge base's folder, extra skill folders, the Markdown mirror folder, Import from Markdown, Import settings, a cloned voice's sample file. Type a project's folder path instead.

Also only on the computer: opening a file in its own app or revealing it in Finder, the computer's microphone, the quick-assistant shortcut and tray, window blur, updates, the API's own settings and token, chat-lock passwords, and resetting the database.

## Checked

12 Dec 2026, on the Mac mini, profile `ww3`, Chromium via Playwright: paired at 390 px (wrong code refused, right code in), a chat on the mock provider answered, the same session at 1280 px, a forged token sent back to pairing (`packs/w3-web-*.png`). The browser reached the network router on `127.0.0.1`: the Mac mini's firewall drops connections to an unsigned debug build on its LAN address, so the hop from a second machine is not yet checked.

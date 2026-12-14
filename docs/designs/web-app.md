# The web app

*15 Dec 2026, w3. Design only; nothing is built. For a quick yes. One of the 12 Dec picks, "Web + iPhone apps"; iPhone waits for Xcode, so this is the web half. Builds on [sharing-and-platforms.md](sharing-and-platforms.md) and [WEB_APP.md](../WEB_APP.md).*

## In short

Make the browser a proper remote for your own computer over Tailscale, with a real `https://` address so the microphone, copy buttons and "install as an app" work. Keep it off the public internet. Park a hosted web app with no computer.

## 1. What works in a browser today

Three ways in already exist, all served by the app on your computer:

| Way in | Who | Where | Power |
|---|---|---|---|
| **Browser mode** (0.21) | you, on the computer itself | `127.0.0.1:8766`, one-time code in the URL | everything, plus native pickers |
| **The web app** (12 Dec) | a paired browser on another device | your network or Tailscale address, plain `http://` | everything a phone has: chats, zones, boards, Files panel, settings, shell and file tools through the agent |
| **Guest pages** (`/guest`, `share.rs`) | friends in a shared chat or board | network/Tailscale, or a public `https://…ts.net:8443` link through Funnel | guest-safe tools only (search, charts, `board_write`); Funnel's listener refuses all 399 host routes |

Measured gaps against the desktop app:

- **Over the network, the browser is not a "secure context", so the microphone, the clipboard and installing as an app are switched off by the browser.** Measured today in Playwright Chromium: on `http://127.0.0.1` all three exist; on `http://<a network name>` `navigator.mediaDevices`, `navigator.clipboard` and service workers are all missing. So dictation and every Copy button fail over the LAN or a Tailscale IP. WEB_APP.md says dictation works; that was checked on `127.0.0.1` only.
- **Native pickers are hidden** (default folder, knowledge folder, skill folders, imports, a voice sample). You type a path instead. No upload-a-file-to-the-computer or download-from-the-Files-panel replacement.
- **No install as an app**: no web manifest, no service worker (grep of `src/` and `public/`).
- **Never tested from a second machine.** The 12 Dec check ran on `127.0.0.1`: the Mac mini's firewall drops an unsigned debug build on its LAN address.
- **Desktop-only**: open in Finder, tray, quick-assistant shortcut, updates, the API's own settings, chat-lock passwords.
- **Plain HTTP on your own network** sends the device token unencrypted (Tailscale encrypts it).

## 2. The options

### (a) The browser as a full remote for your computer

**You get:** your whole MultiZone (chats, agents, files, shell, local models) from a work laptop or tablet, the same as the Android app connected to the computer. Nothing new to host.

**Security:** a paired browser token can do anything you can, including the shell. Today tokens never expire (revoked by hand), live in the page's `localStorage`, and no Content-Security-Policy is sent (`csp: null`; none set in Rust), so a script injected into the page could use the token. Over Tailscale only your own devices can reach it. Over a public Funnel link the pairing page and the full API would face the internet, guarded only by "someone armed pairing on the computer" and a six-digit code; one stolen token is then your shell from anywhere.

**Size:** tailnet only, with HTTPS: about 3-4 worker-days (guess). Adding a public link safely (scoped tokens, a second factor): about 4-6 more (guess).

### (b) A hosted web app with no computer

Two ways to build it, both large:

- **We run a server.** Accounts, your keys and chats on our machine, hosting and uptime. Breaks the local-first rule ("no cloud sync, no accounts", REQUIREMENTS.md). About 20-30 worker-days plus running costs for ever (guess).
- **Everything in the tab** (static files, data in the browser's storage, calls straight to providers). The Rust backend (SQLite, the agent loop, tools) won't run in a browser as it is, so this is a second, TypeScript copy of the core to keep in step. Some providers refuse direct browser calls (CORS; guess, not checked per provider). No files, shell or local models. About 15-25 worker-days (guess).

**You get:** chat with cloud models from any browser, with the computer off. **Security:** keys sit in the browser (b2) or on our server (b1); no shell or files to expose.

### (c) A hybrid

The tab works on its own when the computer is off and syncs when it's back, like the Android phone on its own plus sync (`/api/sync/changes`, `/api/sync/apply` already exist). It is (b2) plus about 5 days of sync wiring (guess), so 20-30 worker-days in all, with (b2)'s risks.

## 3. Recommendation: (a), in phases

**Phase 1: your MultiZone in any browser on your tailnet, over HTTPS** (about 3-4 worker-days, guess; ships on its own).
- A switch in Settings → Phone & remote, **"Serve the web app over Tailscale HTTPS"**: runs `tailscale serve` (tailnet only, never Funnel) to give `https://<computer>.<tailnet>.ts.net` a real certificate. Reuses Funnel's CLI runner, status checks and plain-English errors (`remote/funnel.rs`), and turns itself off on quit and after a crash in the same way.
- Accept the `…ts.net` name in the network Host check (by reading the code, `lan_host_allowed` would refuse it today with 421).
- With HTTPS the microphone and copy buttons work. Add a web manifest so the page installs as an app.
- Sign a browser out after 30 days unused; a **Sign out** in its menu; a Content-Security-Policy header on the served page.
- Prove it from a second machine on the tailnet (a signed build, or your laptop), not only from `127.0.0.1`.

**Phase 2: files without the native pickers** (about 3 days, guess). Upload a file from the browser into a project or the knowledge base; download from the Files panel; pick a folder from a browsable list of the computer's folders instead of typing a path.

**Phase 3, only if you need a device that can't run Tailscale:** a public link for the full app (about 4-6 days, guess). Through Funnel, with per-device power ("chat only" by default, shell and files only if you allow them), a passkey or second confirmation on the computer for each new browser, and rate limits on pairing.

**Parked:** (b) and (c). The Android phone already covers "away from the computer"; revisit with the iPhone app.

## 4. Questions for you

1. **Is Tailscale on the other device enough** (your laptop, a tablet), or must you reach MultiZone from a device that can't run Tailscale, like a locked-down work laptop? *Recommended: Tailscale only; skip phase 3 until you hit that device.*
2. **Should a browser have full power (files, shell) like the phone?** *Recommended: yes on your tailnet; chat only by default for anything public.*
3. **Sign out a browser after 30 days unused?** *Recommended: yes (the phone stays as it is).*
4. **Park the hosted web app with no computer, (b) and (c)?** *Recommended: yes; it means accounts or a second copy of the core, and the phone covers the need.*

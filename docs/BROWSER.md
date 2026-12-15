# The agent's browser

*12 Dec 2026, w2; tabs, iframes, uploads, downloads and a kept profile added 13 Dec, w3. Phase 2 of [computer use](designs/computer-use.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md): drive the user's own Chrome or Edge in a throwaway profile, no Docker, macOS first.*

## What you can do

- **Give a zone a browser.** Turn on the **Use a browser** tool group in a zone (Zones → Tools, or `toolsEnabled: ["browser", …]` on `POST /api/zones`). The agent can then open pages, look, read, click, type, press keys, scroll, wait and go back.
- **Watch it live.** The **Browser** pane (workspace section, or the pane menu's Browser) shows what the agent sees about once a second. It opens itself the first time a chat's browser starts. Each browser step's card in the chat says what it did and shows a screenshot of the page after it.
- **Take over and hand back.** **Take over** pauses the agent: its next browser step waits (up to 15 minutes). Click on the picture to click the page, type in the box under it, press Enter, Tab, Backspace or Back, and scroll with the wheel. **Hand back** lets the agent go on; its next result says you took over, so it looks again.
- **Submitting, signing in and paying ask first** unless you allow them. A click or Enter that would send a form, sign in or pay is caught before it runs and goes to the approval rules' new **Submit, sign in, pay** category. Left unset it asks, in ordinary chats and in unattended runs alike; set it to Auto in Settings → Approvals, a project's policy, or a zone's (`approvals: {"categories": {"submit": true}}`). The approval card says what it would do, e.g. *Signs in: "Log in" on example.com/login*.
- **Nothing of yours is in it.** Each chat's browser starts on a fresh profile in the app's data folder (`browser-profiles/run-…`): none of your logins, cookies, history or extensions. The profile is **deleted** when the browser closes.
- **Tabs.** A link that opens a new tab (`target=_blank`, `window.open`) makes it the current one: the agent's next step and the pane are on it, and the step says so. `browser_tabs` lists the tabs and `switch`es to one by number. The pane's header shows "2 tabs".
- **Frames.** `browser_look`, `_read`, `_click` and `_type` reach into iframes: their elements are listed after the page's, numbered on from it, under a "--- inside a frame ---" line. Same-site and cross-site frames both work (a cross-site frame runs in its own process, which the agent's connection attaches to).
- **`file:` pages (0.23.9).** The browser still opens a local page, but not MultiZone's own key files or the usual credential files (the list uploads use), by address, by link, by script or in a frame. See [SANDBOX.md](SANDBOX.md).
- **Uploads.** `browser_upload {ref, files}` puts files in a file field. It may only upload this chat's attachments (by the name you know them by, including a file the browser downloaded) or a file inside the chat's project folder (relative or absolute, symlinks resolved); anything else is refused. It is held like a submit: **Submit, sign in, pay** decides it, and the approval card says *Uploads resume.txt on example.com/apply*.
- **Downloads.** A download the page starts is saved into the chat's files (an attachment of the chat), never opened or run, and the step card says *Downloaded report.csv (8 B), saved in this chat's files*. Over **50 MB** it is deleted and the step says so (`downloads_refused`).
- **A kept profile for a zone (off by default).** Turn on *Keep this zone's browser logged in* in the zone's Behaviour (`toolConfig: {"browser_profile": true}`) and its browser uses `browser-profiles/zone-<zone id>` instead of a throwaway: cookies and logins stay between runs and chats of that zone, and closing the browser keeps the folder. It is still never your own browser's profile. Settings → Runs → Agent browser lists the kept profiles with their folder and size, each with a **Wipe** button (`DELETE /api/browser/profiles/:zoneId`: it closes that zone's browser if open, then deletes the folder). One chat at a time can use a zone's profile.

## When the browser closes (and the profile goes)

- the agent calls `browser_close`, or you press × in the pane (`DELETE /api/chats/:id/browser`);
- an unattended run (a scheduled run; goals and triggers when they arrive, via `TurnOverride::autonomous`) ends;
- nobody has used it for 10 minutes (not while taken over);
- the chat is deleted, or the app quits;
- anything a crash or a kill left behind is swept at the next start: a browser still holding a leftover profile is stopped (only if its command line names that folder), then the folder is deleted.

Only folders named `run-…` directly inside `browser-profiles` are ever deleted.

## Which browser

The first of Google Chrome, Microsoft Edge, Chromium and Brave that is installed, unless app setting `browserPath` names another Chromium-based browser (Settings → Runs → Agent browser). It runs headless (no window on your screen), 1280×800, with `--remote-debugging-port=0` on 127.0.0.1 and the DevTools socket read from the profile's `DevToolsActivePort`. Paths for Windows (`Program Files`, `LOCALAPPDATA`) and Linux (`/usr/bin/google-chrome`, `chromium`, …) are written but untested.

## Submit detection

`browser::classify` (unit-tested) looks at the element the step lands on:

- **Click** on a button (`<button>`, `role=button`, `input[type=submit|button|image]`) counts when it submits a form sent by POST, or a form with a password or card field, or when its label says what it does: *pay, buy, checkout, place order, subscribe…* (pay), *sign in, log in, sign up, register…* (sign in), *submit, send, post, publish, confirm, delete, apply, book…* (submit). Links never count; a search form (GET, no password) doesn't.
- **Enter** (`browser_key` Enter, or `browser_type` with `enter: true`) in a text field of such a form counts; in a textarea it doesn't.
- The kind is **pay** when card fields or pay words are present, else **sign in** when a password field or sign-in words are, else **submit**.

## The tools (zone tool group `browser`)

| Tool | What it does |
|---|---|
| `browser_open {url}` | Opens the URL, starting the chat's browser if needed. |
| `browser_look {screenshot?}` | Links, buttons and fields as numbered `[ref]`s with values (passwords show as "(filled)"), plus a screenshot for a model that can see. |
| `browser_read {max_chars?}` | The page's visible text (default 8000 characters). |
| `browser_click {ref | text | x,y}` | Real mouse click at the element's centre. |
| `browser_type {text, ref? | field?, clear?, enter?}` | Types into a field (clears it first unless `clear: false`). |
| `browser_key {key}` | Enter, Tab, Escape, Backspace, Delete, arrows, PageUp/Down, Home, End, Space. |
| `browser_scroll {direction?, pages? | ref | text}` | Scrolls by pages, or to an element. |
| `browser_wait {text?, seconds?}` | Waits for text to appear (or just waits), up to 60 s. |
| `browser_back` | History back. |
| `browser_tabs {switch?}` | Lists the open tabs (`{n, title, url, current}`); `switch: n` moves to tab n. |
| `browser_upload {ref, files}` | Puts attachments (by name) or project files in a file field. Asks like a submit. |
| `browser_close` | Closes the browser and deletes its profile. |

Every step's result carries `url`, `title` and `shot` (the step's stored screenshot id). Alerts and confirms are accepted and reported as `dialog`. The steps are category **web** for approvals; only a submit is decided by **submit**.

## API

- `GET /api/chats/:id/browser[?image=false]`: `{open, url, title, takenOver, browser, profile, image}`.
- `GET /api/chats/:id/browser/steps`, `GET /api/browser/shots/:id` (`{image}`, a JPEG data URL).
- `POST /api/chats/:id/browser/take-over {on}`; `POST /api/chats/:id/browser/input {input: {kind: click|type|key|scroll|open|back, …}}` (only while taken over, and not for `app_control`: it is your hand on the browser, so the agent uses `browser_*`, which ask before a submit).
- `DELETE /api/chats/:id/browser`: `{closed, profileDeleted}` (`profileDeleted` is false for a zone's kept profile).
- `GET /api/browser/profiles`: the kept profiles, `[{zoneId, zoneName, path, bytes, inUse}]`; `DELETE /api/browser/profiles/:zoneId`: `{wiped}`.
- `GET /api/chats/:id/browser` also says `tabs` (how many are open).
- App setting `browserPath`; approval category `submit` everywhere approvals are set.
- Event `browser-changed {chatId}` on `GET /api/events`.

Screenshots are kept with the chat in `browser_shots` (migration 140) and go when the chat is deleted.

## Checked

- Unit tests: submit detection (sign-in by click and by Enter, a form without `<form>`, card fields and pay words, POST form vs GET search, links, `type=button`, textarea, whole-word matching), profile deletion (only `run-…` inside the root), the startup sweep (leftovers removed, other files kept), the `submit` approval category (unset asks even with the old slider on "all"), the tool-size budget.
- Live on `ww2` with the mock provider and local test pages (`MultiZone2-shots/browser/`): a three-step application form filled and submitted (9 steps, 9 screenshots); the submit stopped for approval in an ordinary chat ("Submits a form: “Submit application” …") and done after approving; a sign-in by Enter in the password field asked as a sign-in and, denied, left the page signed out; a search ran without asking; the same flow as a scheduled run in a zone with submit allowed ran with no prompt (event `browser_submit … (auto)`), and in a zone without it asked (approved over the API); both runs' browsers closed and their profiles were deleted at the end; take over from the pane, a click on the picture and typing reached the page, the agent's step waited until Hand back and then saw the typed value; Close from the pane deleted the profile; restarting the app left no browser or profile behind.

## Checked, 13 Dec (w3, `ww3`)

Chromium (Playwright's) driven by the scripted mock on local pages, two origins (`127.0.0.1` and `localhost`, which Chromium treats as different sites): a `target=_blank` link opened a second tab, the next read was on it, `browser_tabs` listed two and `switch: 1` went back; a field in a same-site iframe and one in a cross-site iframe were typed into and their buttons clicked (the pages showed *Nick is Ada*, *Note is hello cross*); an attached `resume.txt` was uploaded after the approval card (the page saw the name `resume.txt` and its contents) and `/etc/hosts` was refused; `report.csv` was downloaded into the chat's files (attachment row and file on disk) and a 60 MB file was refused over the cap; a cookie set in one run was there in a new chat's browser in the same zone, then gone after Wipe (and Settings listed the folder with its zone name). Rust tests: the upload path rule (attachment by name, project file relative/absolute, climbing out, a folder, a symlink out, no project), download capping (over the cap deleted even half-written, partial files make the step wait), a kept profile survives the startup sweep and a throwaway's removal never touches it. Screenshots in `MultiZone2-shots/browser2/`.

## Not built / not checked

- **Running the browser inside the shell sandbox** (the design's "launched inside the same sandbox"): Chromium applies its own Seatbelt sandbox and nesting it was not tried; the throwaway profile is the protection.
- **A visible window** for take-over on the computer itself: the pane is the window, which also works from a phone.
- Frames inside a cross-site frame, and a hidden file field that only a styled label opens (the agent needs the field's own ref; file fields are listed even when hidden). Tabs cannot be closed by the agent. A download that grows past 50 MB is deleted when the step next looks, so the disk can briefly hold more; the cap is a constant (`DOWNLOAD_CAP`). A kept profile is not encrypted: wipe it when the zone is done.
- An agent asking you to take over (it can use `ask_user`).
- Not checked (13 Dec): a real site's pop-ups, uploads and downloads; the upload approval card and the zone switch on screen (the approval went through the API); a zone profile on a second computer or a Windows/Linux path.
- Not checked: Chrome or Edge themselves (only Chromium here; the Mac mini has neither, and Brave is the user's own and was not touched), Windows and Linux, a real model driving it (only the scripted mock), a real site, the Settings and zone switches on screen, an orphaned browser stopped by the startup sweep (the quit handler already closed it in the restart test).

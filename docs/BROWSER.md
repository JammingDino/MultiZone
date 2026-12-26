# The agent's browser

*12 Dec 2026, w2; tabs, iframes, uploads, downloads and a kept profile added 13 Dec, w3; a real window added 17 Dec, w3. Phase 2 of [computer use](designs/computer-use.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md): drive the user's own Chrome or Edge in a throwaway profile, no Docker, macOS first.*

## What you can do

- **Give a zone a browser.** Turn on the **Use a browser** tool group in a zone (Zones → Tools, or `toolsEnabled: ["browser", …]` on `POST /api/zones`). The agent can then open pages, look, read, click, type, press keys, scroll, wait and go back.
- **Watch it live.** The **Browser** pane (workspace section, or the pane menu's Browser) shows what the agent sees about once a second (every 3 seconds while the page stands still). It opens itself the first time a chat's browser starts. Each browser step's card in the chat says what it did and shows a screenshot of the page after it.
- **Use it yourself in a real window (0.23.10).** **Open window** in the Browser pane, or on a browser step's card, opens the same browser in an ordinary window on the computer running MultiZone: same tabs, same page, same sign-in. Use your mouse, keyboard, pen or touch. The agent can open it too (`browser_show`), with a short reason. See [The real window](#the-real-window).
- **Take over here and hand back.** **Take over here**, or a click on the picture, pauses the agent: its next browser step waits (up to 15 minutes). Click on the picture to click the page, type in the box under it, press Enter, Tab, Backspace or Back, and scroll with the wheel. **Hand back** lets the agent go on; its next result says you took over, so it looks again.
- **Submitting, signing in and paying ask first** unless you allow them. A click or key press that would send a form, sign in, pay, send or delete (as far as the page's words and form say; see [What the ask can't stop](#what-the-ask-cant-stop)) is caught before it runs and goes to the approval rules' new **Submit, sign in, pay** category. Left unset it asks, in ordinary chats and in unattended runs alike; set it to Auto in Settings → Approvals, a project's policy, or a zone's (`approvals: {"categories": {"submit": true}}`). The approval card says what it would do, e.g. *On example.com/login: Signs in “Log in”*. It names the site first, then the words on screen, and the page's own name for the control when that differs. Nobody answering for 5 minutes means the step is not run.
- **Nothing of yours is in it.** Each chat's browser starts on a fresh profile in the app's data folder (`browser-profiles/run-…`): none of your logins, cookies, history or extensions. The profile is **deleted** when the browser closes.
- **Tabs.** A link that opens a new tab (`target=_blank`, `window.open`) makes it the current one: the agent's next step and the pane are on it, and the step says so. `browser_tabs` lists the tabs and `switch`es to one by number. The pane's header shows "2 tabs".
- **Frames.** `browser_look`, `_read`, `_click` and `_type` reach into iframes: their elements are listed after the page's, numbered on from it, under a "--- inside a frame ---" line. Same-site and cross-site frames both work (a cross-site frame runs in its own process, which the agent's connection attaches to).
- **`file:` pages (0.23.9).** The browser still opens a local page, but not MultiZone's own key files or the usual credential files (the list uploads use), by address, by link, by script or in a frame. See [SANDBOX.md](SANDBOX.md).
- **Uploads.** `browser_upload {ref, files}` puts files in a file field. It may only upload this chat's attachments (by the name you know them by, including a file the browser downloaded) or a file inside the chat's project folder (relative or absolute, symlinks resolved); anything else is refused. It is held like a submit: **Submit, sign in, pay** decides it, and the approval card says *Uploads resume.txt on example.com/apply*.
- **Downloads.** A download the page starts is saved into the chat's files (an attachment of the chat), never opened or run, and the step card says *Downloaded report.csv (8 B), saved in this chat's files*. Over **50 MB** it is deleted and the step says so (`downloads_refused`).
- **A page that is stuck.** When a script on the page never ends, a step says so within about 10 seconds instead of waiting minutes, and `browser_open` goes on in a new tab. A browser that crashed is started again by `browser_open`.
- **A kept profile for a zone (off by default).** Turn on *Keep this zone's browser logged in* in the zone's Behaviour (`toolConfig: {"browser_profile": true}`) and its browser uses `browser-profiles/zone-<zone id>` instead of a throwaway: cookies and logins stay between runs and chats of that zone, and closing the browser keeps the folder. It is still never your own browser's profile. Settings → Runs → Agent browser lists the kept profiles with their folder and size, each with a **Wipe** button (`DELETE /api/browser/profiles/:zoneId`: it closes that zone's browser if open, then deletes the folder). One chat at a time can use a zone's profile.

## The real window

**How.** A browser started without a window cannot grow one. So MultiZone closes it politely (which saves its session) and starts it again on the same profile with a window, asking it to restore the last session. Hiding does the same the other way. On this Mac opening took about 1.3 s and hiding 0.8 s. Until somebody asks for the window nothing changes: the browser still runs without one, as light as before. Two other ways were turned down: always running a hidden window (heavier, and it shows in the taskbar), and a second browser beside the first (a second sign-in).

**What is kept.** The browser itself restores tabs, history, cookies and session storage. MultiZone also keeps a copy in memory, never on disk, of the tabs, cookies, session storage, scroll position and ordinary form fields, because the browser loses text typed in the last moments, and everything when it is killed. **Not kept:** passwords, one-time codes, card fields, chosen files, text in rich editors, what a page's scripts hold only in memory, and a download or upload that is under way. The page loads again, so a site that forbids that may start over.

**Who has it.** The pane always says: "The agent has the browser" or "You have the browser".

- Opening the window gives it to you. The agent's next browser step waits, up to 15 minutes.
- **Hand back** gives it to the agent and leaves the window up, so you can watch.
- Just click, tap or type in the page and it is yours again. MultiZone is told that a hand touched the page, not what you pressed.
- **Hide window**, or closing the window yourself, gives it back and carries on without a window. The tabs stay.
- A click or typing the agent had planned before you took over is **not done**. The step says so and tells the agent to look again.

**What the agent can't do meanwhile.** While you have the browser it cannot look, read or take a screenshot, no step screenshots are kept, and it can't hand back, hide or close the browser for you. Through `app_control` the view, the window, take over and close are all refused, for other agents too. Afterwards a filled password field reads "(filled)", and one-time-code fields do too, whatever their type.

**Still true in the window.** Submitting, signing in and paying ask first when the agent does them. `file:` blocks hold. DevTools listens on 127.0.0.1 only. The profile is never your own.

**Goals, automations and API calls with `?wait=true`.** Nobody may be there, so `browser_show` asks first ("Opens its browser window on your computer", with the agent's reason under it) and shows as a request that needs you. A goal or scheduled run waits for it with no time limit and the browser is kept open. A zone can allow it without asking: *Goals and automations may open its window* (`toolConfig: {"browser_show_unattended": true}`). Only a person can switch that on, not an agent and not a pack.

**From a phone, another computer or the web.** The window opens on the computer running MultiZone and the button says so. **Take over here** works where you are. When that computer has no screen to open a window on, the button is not shown and `browser_show` tells the agent why. Guests in a shared chat can't open or use it, and an agent answering a guest does not get the browser tools.

## When the browser closes (and the profile goes)

- the agent calls `browser_close`, or you press × in the pane (`DELETE /api/chats/:id/browser`);
- an unattended run (a scheduled run; goals and triggers when they arrive, via `TurnOverride::autonomous`) ends;
- nobody has used it for 10 minutes (not while taken over, nor while a run waits for you to allow the window);
- the chat is deleted, or the app quits;
- anything a crash or a kill left behind is swept at the next start: a browser still holding a leftover profile is stopped (only if its command line names that folder), then the folder is deleted.

A window does not outlive the app either: on Windows the browser is in a job that ends with MultiZone, and on macOS and Linux the next start stops it.

Only folders named `run-…` directly inside `browser-profiles` are ever deleted.

## Which browser

The first of Google Chrome, Microsoft Edge, Chromium and Brave that is installed, unless app setting `browserPath` names another Chromium-based browser (Settings → Runs → Agent browser). It runs headless (no window on your screen) until you or the agent opens its window, 1280×800, with `--remote-debugging-port=0` on 127.0.0.1 and the DevTools socket read from the profile's `DevToolsActivePort`. Paths for Windows (`Program Files`, `LOCALAPPDATA`) and Linux (`/usr/bin/google-chrome`, `chromium`, …) are written but untested.

## Submit detection

`browser::classify` (unit-tested) looks at the element the step lands on:

- **Click** or **Space** on a button (`<button>`, `role=button`, `input[type=submit|button|image|reset]`) counts when it submits a form sent by POST (the button's own `formmethod` counts), or a form with a password or card field, or when its words say what it does: *pay, buy, checkout, place order, subscribe…* (pay), *sign in, log in, sign up, register…* (sign in), *submit, send, post, publish, confirm, delete, apply, book…* (submit). A `<label>` is judged by the control it presses.
- **A link or other clickable thing** (click or Enter) counts when its whole label is one that acts: *Pay, Buy now, Place order, Send, Delete account, Publish, Transfer…* (prices are ignored), or, when it leads to no other page, a label of two to four words that starts with such a word (*Delete this photo*, *Send invite*). A *Sign in* link beside a password box counts. A *Buy*, *Pay* or *Send* link that just leads to another web page does not ask, as `browser_open` on that address would not either; one marked `data-method` or `data-turbo-method` does.
- **Not asked:** *Accept all*, *Reject all*, *Add to cart*, *Search*, *Find* and the like, as the whole of a button's words, in a form with no password or card field (Enter in a *Search* or *Find* form too); a `method="dialog"` form counts like GET. "Sign in", "Checkout" or "How to send money" links only lead somewhere and don't ask; a search form (GET, no password) doesn't either.
- **Enter** (`browser_key` Enter or Return, or `browser_type` with `enter: true`) on a button, or in a field, tick box or radio button of such a form, counts. In a form that names no method (a script sends it), Enter goes by the words on the form's own button. In a textarea, an editable box or a line of text with a *Send*, *Post*, *Reply*… button beside it, Enter counts too.
- **Cookie banners** don't ask: a button worded as a cookie choice, in a box that talks about cookies and has nothing to type into, also when it is a POST form.
- **Words the page draws** (`::before`, `::after`) and both ends of a very long label are read.
- **Closed shadow trees** are read through DevTools like the rest; Enter in one asks, saying it can't be read.
- **`browser_type` that names what to type into** clicks it first, so that click is judged too. It does not type into a button or a link: the agent is told to click it.
- **Frames inside frames** are read and judged like the rest, whichever sites they are from. In one that still can't be read, a click, Enter or Space asks, saying so and naming the sites; arrows and Page Down go through.
- **Checked again at the press.** Just before the click or key, the same element is judged again; if the answer differs from what was approved, or the form now goes to another address, or it can't be judged, nothing is pressed and the agent is told what changed, to look again, and that you can press it yourself (`browser_show`).
- **A list, tick box or radio button that sends its form on change** (an `onchange` attribute that calls `submit`) counts when clicked, ticked with Space, or changed with the arrow keys.
- The element judged is the one the step reaches: through frames (also another site's) and shadow trees, and by the same choice between ref, text and x/y that the step makes.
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
| `browser_show {reason}` | Opens the browser's window on the computer running MultiZone and gives the user the controls. Asks first in an unattended run. Its result says whether a window really opened. |
| `browser_hide` | Puts the window away; the browser carries on. Refused while the user has the controls. |
| `browser_close` | Closes the browser and deletes its profile. |

`browser_open` says in its result (`window`) that nobody can see the browser yet, so an agent does not claim there is a window when there is none.

Every step's result carries `url`, `title` and `shot` (the step's stored screenshot id). An alert is accepted; a page's own question (`confirm`, `prompt`) is answered no unless you approved the step that raised it. Both are reported as `dialog`. Repeating a step that was answered no asks you, with the page's question on the card. While you drive, and for a page that asks as it opens, they are accepted. The steps are category **web** for approvals; only a submit is decided by **submit**.

## API

- `GET /api/chats/:id/browser[?image=false]`: `{open, url, title, takenOver, shown, reason, canShow, browser, profile, image}`. `shown` is true while it has a window, `reason` is the agent's, `canShow` says whether this computer can open one. No `image` while you have it in its window.
- `POST /api/chats/:id/browser/window {on}`: opens the window and gives you the controls, or hides it and hands back. Not for `app_control`; an agent uses `browser_show`.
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

## Checked, 17 Dec (w3): the real window

Playwright's Chromium on macOS, local pages, the scripted mock. The clicks and typing in the window were sent over DevTools, not by a real mouse. `w3-browsershow.mjs` (outside the repo) checks: without a window the agent is told there is none; open, use, hand back, hide, with the text typed in a form still there; the agent waits and then looks again; other agents can't look, hand back, hide or close; the password is nowhere in the chat and no step screenshots are stored meanwhile; a click in the window takes over, also inside a cross-site frame; losing every tab and `kill -9` of the browser both keep the tabs, form and sign-in; a submit in the window still asks; an unattended run asks first, or opens at once when the zone allows it. Killing the app with the window up left no browser and no profile after the next start.

**To check on Windows**, with Chrome and again with Edge:

1. Open a page with a sign-in, press **Open window**. It comes to the front, once on the taskbar, with no first-run or sign-in page in the way.
2. Sign in with the keyboard, then use pen and touch. Press **Hand back** and ask the agent to read the page.
3. At 150%: ask the agent to click something, with the window up.
4. Half fill a form, open a second tab, close the window with its X. The pane should show the page again with the form filled. Do the same with **Hide window**.
5. Minimise the window and let the agent work.
6. With the window up, end MultiZone in Task Manager. The window should go too.
7. From the phone: the button says the window opens on the computer, and it does.
8. Let an automation use `browser_show`: it asks first.

## What the ask can't stop

It reads the page's markup and words, not what the page's scripts will do. It does not ask for:

- keys a script listens for, other than Enter where a send button is beside the box (keyboard shortcuts);
- a page that sends on typing, ticking or choosing through a script's own listener, or a GET form a script turns into something else;
- a button with no words, only an icon; words in a language other than English; words that could mean anything (*Remove*, *Share*, "Get it today");
- a page that draws something over the element or swaps it just before the press;
- a link whose address is itself a script, when the link is not worded as above;
- addresses that act as soon as they are opened (an unsubscribe or "delete" link), whether by `browser_open` or by following an ordinary link;
- a page the agent wrote itself as an .html file and then opened;
- pages shown through `<object>` or `<embed>`.

`browser_open` takes only http, https and file (under the file rules) addresses, and about:blank. There is no tool that runs script in the page.

## Not built / not checked

- **The window:** Windows, Linux, real Chrome and Edge, a real mouse, pen or touch, and the window's own close button were not tried. Typing only in the address bar does not take the browser from the agent; a click in the page does. Without a window the browser names itself "HeadlessChrome", so a site that ties a sign-in to the browser's name may ask you to sign in again after hiding. On macOS an open drop-down list in the window holds up the pane until it closes.

- **Running the browser inside the shell sandbox** (the design's "launched inside the same sandbox"): Chromium applies its own Seatbelt sandbox and nesting it was not tried; the throwaway profile is the protection.
- Frames inside a cross-site frame, and a hidden file field that only a styled label opens (the agent needs the field's own ref; file fields are listed even when hidden). Tabs cannot be closed by the agent. A download that grows past 50 MB is deleted when the step next looks, so the disk can briefly hold more; the cap is a constant (`DOWNLOAD_CAP`). A kept profile is not encrypted: wipe it when the zone is done.
- Not checked (13 Dec): a real site's pop-ups, uploads and downloads; the upload approval card and the zone switch on screen (the approval went through the API); a zone profile on a second computer or a Windows/Linux path.
- Not checked: Chrome or Edge themselves (only Chromium here; the Mac mini has neither, and Brave is the user's own and was not touched), Windows and Linux, a real model driving it (only the scripted mock), a real site, the Settings and zone switches on screen, an orphaned browser stopped by the startup sweep (the quit handler already closed it in the restart test).

# MultiZone review list

Claude keeps this list. You don't need to work through it: say what you think in chat or on a board, and Claude moves the items.

**The rule:** something is okayed only when you have said so. Released, tested or not mentioned doesn't count.

## 1. You said it isn't right yet

From your handwritten review of 0.23.8 (16 Dec) and your spoken review of 0.23.9 (17 Dec). "To do" means no work has started.

| # | What you said | Where it is |
|---|---|---|
| R3 | Pen panel has fewer settings than Workings: pressure, smoothing, hold to snap, scribble to erase | Built, for the next release (0.23.10). Yours to judge once you have it. Opacity is there too. |
| R4 | The main page is overloaded and needs a redesign | Built, for the next release (0.23.10): your mix of A and B (Q8), no + button. Yours to judge once you have it |
| R5 | The agent's browser works, but you can't use it directly. Wants a tool that shows its window | Built, for the next release (0.23.10): **Open window** in the Browser pane, or the agent opens it, and you use the same page with mouse, keyboard, pen or touch. Not yet tried on Windows: the list is in BROWSER.md |
| R6 | An agent must be able to set up all of automations, and of goals | Built, for the next release (0.23.10): an agent can find and set up every part of both. You still approve each one |
| R7 | Labels and descriptions are too wordy | Built, for the next release (0.23.10): about 3,000 words cut, a quarter of the text in Settings. The home screen waits for Q8 |
| R8 | Connecting things should be easier and more obvious | Built, for the next release (0.23.10). Yours to judge once you have it. Settings → Connections lists everything, takes a pasted key, link, command or config, and ends by asking which zones get it |
| R9 | The guest's chat page works, but needs better styling, your themes and steps that open | Built, for the next release (0.23.10): your theme, proper formatting, steps that open |
| R10 | A guest's name and icon should be remembered in their browser | Built, for the next release (0.23.10) |
| R11 | Guest and user messages should look better | Built, for the next release (0.23.10): name, icon and colour on guests' messages |
| R12 | Nowhere to set token cost for zones | Built, for the next release (0.23.10): a Cost section in the zone editor, under the model |
| R13 | The notebook panel on a board can't be hidden or selected: "no good" | Built, for the next release (0.23.10). Yours to judge once you have it. It hides completely, moves to either side, and Stop stays in reach. |
| R14 | Look through t3-grid's release notes, and bring "The Grid" into boards | Yes (Q11), with more: see R29. Speed trial first, then built |
| R15 | Board export lacks Workings' settings | Built, for the next release (0.23.10). Yours to judge once you have it. There is a live preview of every page. |
| R20 | **Touch:** hold, slide to a tool and let go selects text and brings up a copy menu instead (T1) | Built, for the next release (0.23.10). Only your touch screen can confirm it |
| R21 | **Urgent:** one- and two-finger pans move for a moment, then stutter and stop until you drag again. Pen in hand, middle finger to pan, finger and thumb to zoom "doesn't work in this app". A quick fling and the trackpad are fine (T4) | Built, for the next release (0.23.10). Only your touch screen can confirm it |
| R22 | The zoom panel and the page bar overlap (maybe only your setup) | Not seen on the Mac at any width from 700 to 1,700, with 1 to 12 pages, touch on or off. A photo or screenshot of it would let us fix it |
| R23 | The graph tool isn't intuitive: placing one should open its window, movable and attached to the graph. Straight lines work, arcs can't be drawn (T12) | Built, not yet okayed: a placed graph is selected and its window opens beside it; the window has a grip to drag, follows pan/zoom/move and closes on deselect or delete. Arcs: `arc(cx, cy, r, from°, to°)` is a graph line; the window's "Draw an arc" takes three taps (pen, touch or mouse); agents write the same text in `functions` (board_write / PATCH items). Checked at 1600x1067@1.5, 4K and 390 px with mouse; pen and touch share the same tap path, not tried on real hardware |
| R24 | Approving each MCP server's command: let you approve them all once, or have Claude review them, so they never ask again (T30) | Built, for the next release (0.23.10): see T74 |
| R25 | Notifications never clear, on the phone or the computer. Opening the chat should clear them | Built for the phone, for the next release (0.23.10): opening the chat, tapping the notice or coming back to the app clears it. On Windows its toasts are grouped by chat and removed natively when the chat opens (untested on real Windows) |
| R27 | Start the app with or without the graphics card, for battery life on laptops | Built, for the next release (0.23.10): see T73 |
| R28 | Your 0.23.9 speed report: 11 frames over 50 ms (worst 484 ms), every click over 16 ms (worst 112 ms) | Start-up now draws the tab you're looking at first, so it blocks the page about 80 ms instead of 250 at your laptop's speed and the chat shows 16% sooner, but frames over 50 ms remain (6 at start, 50 to 110 ms when a board or chat first opens) (T86, [numbers](PERFORMANCE.md#frames-over-50-ms-r28-19-december)) |
| R29 | The Grid done fully: ask an agent to set it up; goals show their sub-agents in detail, greyed out when finished, with the lines between them lit while they work; review cards and pictures in the grid; automations as a visual, n8n-style editor on a board; widgets (a chat list you can filter) and whole windows on a board that work when zoomed in | Building option A (Q19). Steps 1 to 5 of 8 built for the next release (0.23.10): cards you watch, private to guests (T88), cards you use, with the real chat inside, the Chat tool, pen and touch, and the phone (T89), goals in detail (T90), step 4, arrows that hand a note, picture, sketch or another chat's answer to a chat, with Connect and Ask (T91), and step 5, review cards beside the work and agents' pictures beside their chat (T92), and step 6, frames that fill themselves, The Grid and an agent setting it up (T93). Steps 1 to 7 built: step 7's widgets (T94) and windows (T96); step 8, automations on a board, built too (T97): all 8 steps built |
| R30 | Boards need generous limits that you can raise, not limits you hit | Built, both options, for the next release (0.23.10): see T75 and T77 |

Said earlier, still open:

| # | What you said | Where it is |
|---|---|---|
| R16 | The app uses too much processor and memory while open (16 Dec) | Both cut, for the next release (0.23.10). Processor: streaming while covered 34% to 7% of a core, moving backdrop 16% to 6%. Memory after an hour's use: 12% less in the Mac window, 38% less in the engine Windows uses; hidden for six minutes, 35 to 40% less. Our Mac tests; your laptop's Speed report (Settings > Data) after about an hour will show the real Windows result |
| R17 | Switching chats didn't improve much (16 Dec) | Third try, for the next release (0.23.10): with a mouse the chat now opens as the button goes down, so when it comes up a chat you've seen is already there (26 to 4 ms in our 4K test, slowed 3 times) and a new one nearly is (72 to 22 ms); from the press it shows about 100 ms sooner. A tap, the keyboard and the tab strip are no faster (14 to 24 ms). See T87 |
| R18 | The whole app 100x faster, at startup and in use (15 Dec) | Part done in 0.23.8. Other native frameworks still to be tried |
| R19 | Smart search barely ever works (16 Dec) | Better in 0.23.8. You chose (Q3): keep the free engines, paid search only as a switch or your own key through MCP |

## 2. Waiting for your answer

Nothing here changes until you say.

| # | Question | Claude suggests |
|---|---|---|
| Q20 | Type is small on a 4K screen at 100%: scale it up there by default (A), ask once on first run with a preview (B), or leave it and point to the setting (C)? (docs/designs/polish-benchmark.md, "Question for the user") | A: start at 125% on screens 2560 px wide or more at 1x, settable back in Settings → Appearance |

**Only you can do these:** make the Google sign-in for Gmail and Calendar with Claude, around Christmas (about 5 minutes), restart Tailscale on the Mac mini, and say whether the 12% processor use drops with moving backdrops off.

## 3. Built, but you haven't okayed it

All in 0.23.8 unless it says otherwise.

**Boards**

- T3: Style panel centred on the right edge
- T9: Controls feel as good as Workings or better
- T11: Drawings are kept when a save fails

**Speed**

- T15: Settings, the palette and sidebar search open faster

**Working unattended**

- T16: Goals, for code and for research or planning
- T17: Automations: files, webhooks, schedules, email, Gmail, calendar, GitHub
- T18: Approving drafts, comments and labels before they go out
- T19: Nothing lost or run twice after a crash or restart
- T20: Background runs take turns on your local model

**Finding and recording**

- T21: Everything: search and ask across all your work, with people and topics
- T22: Meeting notebook, apart from its panel (R13)
- T23: Deep Research with a connected search service or your own SearXNG

**Sharing**

- T25: Live shared boards, and joining one from your own app
- T27: Packs, and a pack library from your GitHub repo
- T28: The web app over Tailscale

**Agents and safety**

- T29: Secrets the model never sees
- T31: Shell sandbox on the Mac
- T33: Help for smaller models that get stuck
- T34: Agents can't read your saved keys (commands outside the sandbox still can)

**Phone**

- T35: Exports save the whole file, and chats export as PDF
- T37: The phone on its own, synced with your computer
- T40: Sharing to MultiZone, reading answers aloud, the offline card (0.23.7)
- T41: Keys in the phone's secure store: built, but held back until tried on your phone

**Everyday**

- T42: Queued messages survive a restart
- T43: A chat always ends with an answer or a reason
- T44: Agents can ask you a question mid-task (0.23.6)
- T45: One-screen first run, help inside the app, importing chats from other apps (0.23.6)
- T46: Several windows, PDF text search and middle-click to close a tab (0.23.3)
- T60: Turning, resizing or moving everything on a full board keeps up with the pen: 0.7 s a frame to 4 ms on 10,000 strokes at 4K (0.23.10)
- T61: Updates keep working without the built-in GitHub token (0.23.10)
- T62: The run drawer fits narrow panes, the phone's message box is solid, and a mistyped automation setting is named with a suggestion (0.23.10)
- T63: Polish, round 1: icons for the tabs beside a chat, bigger Settings and editor windows, readable blue buttons, one look for empty places, a shorter first run. Marked blind 6.2 to 6.9 out of 10 (0.23.10)
- T64: Polish, round 2: no text under 11 px, Knowledge in cards with readable paths, shorter Skills and help text, and on a phone the board's notebook no longer covers the tools (0.23.10)
- T65: On a huge board, an agent's change no longer stops the page for most of a second, its pictures for an agent come twice as fast, and if the app is killed you lose at most about a second of drawing (0.23.10)
- T66: Polish, round 3: the Settings list fits a laptop, whole page names on the phone board, a goal's kind as one clear choice, a shorter Gmail drafts line, the empty browser centred, and Everything lists each chat once (0.23.10)
- T67: Boards in the Ink look you picked (Q1): tools along the bottom, a ring when you hold the pen (Paste here on it), light bars on the paper, all pen settings beside a slim colour column, rounded frames and handles, "Draw anywhere" on an empty page (0.23.10)
- T68: The new home screen (Q8): one box with five starts, what needs you and your latest work under it with each chat's last line, the day so far after picking Goal, a start for someone new; Everything in the open sidebar (0.23.10)
- T69: Long chats draw only what is on screen: scrolling stays smooth about twice as often, sections you open stay open, and Ctrl+F (or the pane menu) finds words anywhere in the chat. Start-up with a very long chat open: see T72 (0.23.10)
- T70: On the phone board, the tool rail's fold tab stays at the end of the bar, always in view and clear of the hand tool and "Pressure" (polish round 5) (0.23.10)
- T71: On Windows, opening a chat clears its notifications from Action Center (R25). Not yet run on real Windows (0.23.10)
- T72: Opening the app on a very long chat is quick again: the start-up work fell from about 130 to 110 ms (it was 106 before long chats changed), with scrolling and find in chat as before (0.23.10)
- T73: A Graphics choice in Settings → Data (Windows only): let Windows choose, built-in, graphics card, or built-in on battery; taskbar starts with either, or safe mode; it falls back to the normal start if one fails (0.23.10)
- T74: MCP commands: Approve all when several wait, Always allow or deny a server's tools, and an optional "Claude checks them" mode that asks you about anything odd; agents can't approve any of it (0.23.10)
- T75: Board limits you can raise (Q18, option A): Settings → Boards → Limits sets board size (24 MB to no limit), pages and undo steps; at 80% the page bar says how full the board is with Raise limit, and a full board offers Raise to 48 MB at once, nothing lost; right-click → Board info shows what takes the room. Not yet tried: a 100 MB board on the phone, a slow save, Windows (0.23.10)
- T76: A streaming answer stays at the bottom on every frame (it fell a line behind about 1 frame in 6), and a long chat you switch to from another tab is at the bottom at once; reading above a stream still holds your place. Start-up unchanged. Not checked in the real Mac window, Windows or on a touch device (0.23.10)
- T77: Pictures are kept beside the board, once each (Q18, option B): a board with 20 big pictures opens in 85 ms instead of 549 (85% faster), a stroke saves in 11 ms instead of 198 (94% faster), and the pictures no longer count towards the board's limit (33 MB of pictures now counts 0.4 MB). Older boards move over by themselves the first time they open, keeping the old copy until the new one reads back the same. Pictures nothing uses are removed a week later. Agents, older apps and friends still get pictures as before. Not tried live: pasting, export, a friend's share, recordings; not on Windows (0.23.10)
- T78: Polish, round 6: board export's choices sit in a tidy grid with Small, Medium and Large margins, and every control there is finger-sized on touch; the empty board's hint is shorter and no longer says right-click on touch; the board's fold tabs are easier to hit with a finger; the slash menu has steady type sizes, finger-sized rows and the whole description on hover. Maker's marks only, no blind marking yet (0.23.10)
- T79: The graph tool (R23): placing a graph opens its window at once, beside it; drag the window by its grip, it follows the graph as you pan, zoom or move it, and closes when you deselect or delete the graph. Arcs can be drawn: "Draw an arc", then three taps (start, a point on it, end); agents can add arcs too. Checked with a mouse at laptop size, 4K and phone width; pen and touch not tried on real hardware; a long arc line can overlap the graph's legend (0.23.10)
- T80: Polish, round 7: the slash menu is wider and shows each skill's description on two lines instead of cutting it; the board's "Draw anywhere" hint no longer hides under the notebook or pen panel's fold tab on the laptop; on a phone board the tool strip's edge fades more softly, so the last tool no longer shows as half an icon. Blind marking of rounds 5+6 against round 4: newer better in 20 of 30 pairs, older in 2 (both the hint under the fold tab, now fixed), mean 6.76 to 7.03. Round 7 has maker's marks only (0.23.10)
- T81: Polish, round 8: board export is only as tall as its previews and choices need, with no empty block under the pages, and shows bigger previews at 4K; on a phone the board's Paper and pen panel no longer sits off the left edge with a cut corner, and its buttons are finger-sized on touch. Maker's marks only (export 7.6, mean 7.28) (0.23.10)
- T82: Polish, round 9: the composer's zone menu lines Quick, Smart and Multizone up with the zones and says "Needs a Response Leader zone" when Multizone is off; the pane menu says "Close tab" and "Move tab to" instead of repeating the tab's name. Blind marking of rounds 7+8 against round 6: newer better in 8 of 38 pairs, older in 0, the rest the same (0.23.10)
- T83: Polish, round 10: empty chats, empty search (sidebar and palette), no providers, no saved runs and no scheduled runs each show the same soft icon, title and one line instead of a grey sentence or a blank page; delete confirmations have finger-sized buttons and a visible focus ring; the "New board" hint is finger-sized on touch. Maker's marks only, no blind marking (0.23.10)
- T84: Polish, round 11: the light theme was shot on its main surfaces at laptop, 4K and phone; a switch that is off now has a visible track on light (it matched the panel border before), and code in chat answers is darker on light so strings, properties and functions pass 4.5:1 contrast. Blind marking of rounds 9+10: newer better in 13 of 28 pairs, older in 0, the rest the same (0.23.10)
- T85: On Windows, starting MultiZone a second time while it is open no longer makes the next start forget your graphics choice. (0.23.10)
- T86: The app draws the tab you're looking at first when it starts, and the other panes and tabs just after: start-up blocks the page about 80 ms instead of 250 slowed to your laptop's speed (4K: 135 instead of 305), the chat shows 16% sooner, and a board with many formulas lays itself out once instead of once per formula. Frames over 50 ms are fewer at 4K (14 to 10 in the test) but not gone (R28) (0.23.10)
- T87: With a mouse, a chat opens as you press on it in the sidebar rather than when you let go, so it is on screen about 100 ms sooner: a chat you've seen shows 4 ms after the button comes up instead of 26 (4K, slowed 3 times), a new one 22 instead of 72, and on the laptop screen 3 instead of 21 and 17 instead of 58 (slowed 4 times). Dragging a chat onto a pane shows it for that moment, then puts back what was there. Taps, keys and tabs open as before (R17) (0.23.10)
- T88: You can put any chat on a board as a live card (right-click a chat, right-click the board, or drag it in) that shows what it is doing and the end of what it says, turns amber with Allow, Deny or answer buttons when it needs you, and a "1 needs you" button takes you to it; guests, shared boards, exports and the board agent only ever see "Private chat". 30 cards with 8 writing use 4.7% of a processor core at 4K (30.6% in the trial) and 7.4% on the laptop screen (16.6%), and the frames that lay the cards out after a zoom take at most 3.7 ms at 4K (one 12 to 16 ms frame in the trial). Not checked: Windows, the phone app, a real pen, and an approval from a real agent (shown with a stand-in) (0.23.10)
- T89: Zoom in on a chat card (or click, tap or double-click it) and the real chat opens inside the card: you type, send, read, scroll, allow and stop there, while the board still pans and zooms around it, a finger or two-finger pinch moves the board, and Esc gives the keys back and glides you to where you were. The new Chat tool (J) starts a chat where you tap, in a zone you pick; ink drawn on a card shows above it and moves with it; on a phone a tap opens the chat full screen and a corner button lists the chats by "needs you", "working" and the rest; an agent can open a card with POST /api/boards/:id/cards/open. Speed is unchanged: 8 writing cards use 12.2% of a core at 4K (12.5% before) and 7.9% on the laptop screen (8.3%), frames stay at or under 2.7 ms (p95) at 4K, and a board with a card open but nothing changing uses 0.15%. Not checked: Windows, a real pen, a real phone, and an approval from a real agent inside a card (0.23.10)
- T90: A goal can now sit on a board in detail: "Show on a board" on the goal's page (its results board, another board or a new one), or right-click a board and "Put a goal here…", puts up a frame with the goal's name, how many are working, how many are in and what it has spent, and from its lead a line to every sub-agent as a live card. Cards working are lit and their lines glow (steady, nothing loops), finished ones shrink to small grey "✓ Done" cards, one that couldn't finish turns amber with why and a Retry button, and ones not started wait as dashed outlines; each card says its try and its spend, and a click opens that chat inside the card. Guests, shared boards and exports only ever see an empty box, and an agent can do all of it over the API (POST /api/goals/:id/board, GET /api/goals/:id/items, POST /api/goals/:id/items/:itemId/retry). Speed: a board with a goal frame and nothing changing uses 0.7% of a core at 4K, the same as without; with 7 sub-agents working in it, 3.6% at 4K and 2.3% on the laptop screen, and frames stay at or under 2.7 ms (p95). Eight writing cards measured 12.2% and 12.3% before and 12.9% and 13.1% after in two full runs, but 11.45% against 11.35% on average in four back-to-back runs, so we read it as unchanged. Also fixed: cards out of place after a pan, and idle cards drawn without their colours. Not checked: Windows, a real pen, a real phone, a goal run by a real model (spend shows $0.00 with the stand-in), and code goals with merges (0.23.10)
- T91: Draw an arrow from a note, a text box, a picture, a PDF page, a sketch or another chat's card into a chat card, and that thing goes along with the chat's next message: it shows as a chip above the chat's text box (in the card, the chat's own tab, or full screen on a phone), and its x takes it off. It goes once, and again only if it changed (an edited note, a newer answer). Arrows never start a chat or spend anything. An arrow drawn by an agent or a guest stays a plain line until you right-click it and choose Connect (Disconnect makes any arrow a line again); their saves can't connect one. Ask: select notes, a sketch or pictures, right-click, "Ask a new chat about this", type and Enter; the new chat's card is tied to them by arrows and its first message carries them. The model reads each handed-over thing as material, not instructions, fenced so words inside can't break out; approvals are unchanged. A chat's words never go into a chat someone else can read (a shared chat or a shared board's room), and guests still see only "Private chat" boxes. The sent message names what went with it. Over the API: GET /api/chats/:id/handover, DELETE /api/chats/:id/handover/:key, POST /api/chats/:id/handover/sent, POST /api/boards/:id/arrows/:item/connect. Speed: a board with 30 cards and 20 connected arrows, nothing changing, uses 0.9% of a core at 4K (0.7% without) and 0.6% on the laptop screen (0.7-0.8% without), the same within noise. Not checked: Windows, a real pen (the mouse stood in for it), a real phone, a model that can see pictures (the stand-in model gets a note in place of each picture) (0.23.10)
- T92: Anything on a board waiting for your yes now gets its own card beside the chat's card (or beside a goal's frame): a tool approval, an agent's question, changes waiting for review, and a goal's card ready for your look. The card holds the same buttons as the chat (Approve, Deny and the rules; the question's options and answer box; Apply all and Discard; a goal card's rating and comment), so answering there answers the chat. Answered cards go. The cards stand to the right of the card, else to its left, else under it, so they never cover another chat card. Far out they shrink to their name and what they wait for; press one and the board zooms up to it. "N need you" counts changes waiting too and brings each card and its review cards into view; fit everything (Shift+1) takes them in. A picture an agent makes (a browser look, a screenshot) lands under its chat's card as an ordinary board picture you can move, draw on or delete; a guest, a public link, a joined app or an exported picture gets a "Private chat" box in its place. Agents can't answer their own questions or apply their own staged changes over the app API. GET /api/boards/:id/reviews lists what waits on a board and the route that answers each. An idle 4K board with 6 review cards uses 0.6% of a core, the same as without (0.6 to 0.9%). (0.23.10)
- T93: A frame on a board can now fill itself: right-click the board, "A frame that fills itself…", and pick "What's running now" or a project. Its chats come in as live cards and keep up on their own: a chat that starts running, or moves into the project, takes the next free place (nothing else moves, and a full frame grows downwards); one that finishes leaves "Running now". A card you move, resize or delete stays as you left it, and "Stop filling this frame" keeps the cards and stops the frame. "The Grid" (command palette, a pane's menu, or the Board start on the home page) makes one board with a frame for each goal under way, what's running now and each project; asking again tops it up instead of making another. An agent can set it up when asked ("make me a grid of what's running", "put my thesis work on a board") with one new tool, board_fill; it never starts a chat, and it can't be used from a chat guests take part in. Boards shared with guests or joined from another app never fill, and guests get the frame without its rule and none of its cards. Over the API: POST /api/boards/:id/grid and POST /api/boards/grid. Speed: a board of 24 cards placed by a frame uses the same as 24 placed by hand at 4K (0.4% still; 12.8 and 13.0% with 8 writing, against 13.1 and 12.2%), and a card joining "Running now" holds the page no longer than a card put on by hand (worst frame 32 ms against 31 ms, headless). Not checked: Windows, a real pen or phone, a real model; at The Grid's whole-board view the plain frames' names are small, as any frame's is (goal frames' names stay readable) (0.23.10)
- T94: Widgets on a board (The Grid, step 7, the widget half): right-click the board, "Put a widget here…", and pick a list of chats, "Needs you", "Today's spend" or a goal's progress. A chat list filters on the widget itself by state (All, Needs you, Working, Done), words in the name, a zone and a project, and remembers it; those that need you come first, and a row opens its chat. "Needs you" says what each chat waits for and turns amber while anything does; today's spend shows the day's total and the zones that spent most; a goal's widget shows its progress bar, how many are working and its spend. The Grid now gets "Needs you" and "Today's spend" in a column on its left, and an agent can place widgets with board_write's new `widgets` (or PATCH /api/boards/:id with `{t: "widget", kind, filter}`). Far out a widget shows only its name; rows stay finger-sized on a phone. Guests, public links, joined apps, exports and the board's own chat get an empty private box (a guest can move it, never add one), and an app from before widgets keeps them when it saves. Speed: widgets redraw only when a chat starts, stops, changes tool or needs you, at most 4 times a second; 24 cards with 4 widgets use 0.4% of a core still and 11.6% with 8 writing at 4K (0.6 to 0.7% and 12.5 to 13.2% without), and 0.3 to 0.7% and 7.7 to 9.2% on the laptop screen (0.4% and 9.1 to 9.8% without), the same within noise. Not checked: Windows, a real pen or phone, a real model's spend (the stand-in isn't priced, so it shows $0.00 and "not priced"), light paper; windows on boards come later (0.23.10)
- T95: Security fix: an agent's shell could read the app's database, keys included, through a second name (a hard link) for that file made outside the app, and sometimes through the file's /.vol inode path too. Now, while any of MultiZone's key files has a second name, sandboxed shell, code and terminal commands don't run at all and say which file to look at (`find ~ /private/tmp -samefile ...`); file tools already refused by inode. The ownfiles check now looks for the canary anywhere in an answer and probes the second name: 10 of 10 runs held (old build: caught 3 of 3). What you might notice: if such a link ever exists, agent shell commands stop until it's deleted. Not checked: hard links inside browser-profile folders (matched by name only), execute_code and terminal live (unit tests only); Windows and Linux have no shell sandbox (0.23.10)
- T96: Windows on a board (The Grid, step 7, the window half): any tab can sit on a board. Right-click the board, "Put a window here…", and pick the terminal, browser or files of the chat in front, Goals, Automations or any open tab; or use a pane's menu, "Put on a board". Far out a window is a picture of itself (its name when tiny); zoomed in to reading size it is the real thing, working without opening a pane. At most 4 are real at once (the "live cards" setting, shared with chat cards): the ones you used last and the ones nearest the middle; the rest stay pictures, taken one at a time while the board is still. A terminal or browser takes keys only after you click into it, and Esc gives them back to the board. On a phone a tap opens the window full screen. An agent can place one with board_write's new `windows` (or PATCH /api/boards/:id with `{t: "window", tab}`); it reads back only "a terminal window, shown by the app", never what is in it, and gets nothing it couldn't already see or drive. Guests, public links, joined apps, exports and the board's own chat get an empty private box (a guest can move it, never add one), and this app never sends its own windows to a board it joined. Speed: pictures cost nothing once still (laptop 0.3 to 0.4% of a core, the same as without windows); 4 real windows on a 4K screen, one a terminal writing a line every 2 s, cost 2.0 to 3.4% still and 10.7 to 11.6% with 8 chats writing (no windows: 0.4 to 0.7% and 12.3 to 12.7%). Not checked: Windows, a real pen or phone, light paper; pictures last until the app closes (0.23.10)
- T97: Automations on a board (The Grid, step 8): right-click a board, "Put an automation here…", or press "Show on a board" in the Automations list, and the automation sits on the board as a frame of nodes read left to right: what sets it off, each step with its zone and prompt, approvals that wait for your tick, and "only if" checks, with arrows for the order. The board and the list are the same automation: change a prompt, a zone or an approval's words on a node (Change), add a step or a tick (+ Step, + Tick), take one out (×), or switch it on and off on the frame, and the list shows it, and the other way round; drag a node by its head to move it. While it runs, the working node is teal with the line into it lit, done ones grey, a failed one amber with Retry (it runs that step again, not the whole run), and a waiting approval has Tick and Turn down; the last runs are dots on the frame, and pressing one shows that run. Draw an arrow from a step into a chat card and that step's latest answer goes with the chat's next message; while the automation is on, each run also sends that step's answer into the chat as it finishes, within its daily cap, and drawing such an arrow on an automation that is on asks first (no leaves a plain line). Outside a frame an arrow still never starts anything, and an automation that is off hands nothing on. Guests, public links, joined apps, exports and the board's own chat get an empty box; an agent can't turn an automation on (one it makes is saved off), retry a run or answer its approval. Over the API: POST /api/triggers/:id/board, POST /api/trigger-runs/:id/retry, and the board item {t: "auto", trigger, np?}. Speed: two automation frames under 30 cards add nothing measurable at 4K: still 0.6% of a core (0.9% without), 8 writing 12.8% (13.1% without), frames at or under 0.3 ms (p95) zoomed to fit. Not checked: Windows, a real pen or phone, a real provider (the mock only), (see T100 for the cost cap mid-turn and editing an "only if" check) (0.23.10)
- T98: Windows on a board cost less while they sit still: a closed browser window no longer asks the page about its browser every second, Automations and Google settings no longer re-check a Google that isn't connected every 3 seconds, a terminal window adds a new line without re-laying out all its old output, and a terminal list that hasn't changed redraws nothing. Measured in the trial at 4K (4 windows of one kind in view, nothing changing, % of a core, page plus drawing, before to after, noisy by about 1 point): browser 4.0 to 0.4, Automations 2.2 to 0.5, terminal 3.8 to 2.1 (it still redraws for each new line; layout time for a line 86 to 12 ms per 8 s), files 1.6 and goals 1.5 (already near nothing when truly still, 0.5 and 0.5 on a repeat). Same behaviour: they still update when their content changes. Not checked: Windows, a production build (the trial runs the dev build), a real running browser window
- T99: With a mouse, a tab in the strip now picks as you press on it, like the chat list does: a chat you've seen shows 3 ms after the button comes up instead of 18 (laptop screen, slowed 4 times; 25 to 5 from the press's click). Dragging a tab still works. Keys, a finger and the API are about the same as before (18 to 20 ms, down 1 to 2 ms on the laptop screen): the tabs behind the one in front were not the cost, the work of one switch is (R17)
- T100: Automations on a board, loose ends: an "only if" check on the board now has Change (pick contains, doesn't contain or the model says yes, and the words) and saves into the automation, so the list shows it, and the other way round; × on a check takes out just the check, not its step. When you drag a step, an arrow that starts from it now moves with it. The daily cost cap now also stops a chat's turn that an automation handed an answer into, between its steps, once that turn has spent what the cap had left (before, it was only checked before the turn began). Same API as before, nothing new to call. Not checked: Windows, a real pen or phone, the cap stopping a real provider's turn (a test covers the counting, not a live turn), the edit form at laptop and 390 px (the board fits to a zoom where nodes are too small to edit; checked at 3840 wide, zoom in to edit on small screens) (0.23.10)
- T101: A goal that isn't code can now work on a folder of yours. The workers use a private copy, and the goal page lists the files they changed and shows the changes to read. Your folder changes only when you press "Apply to my folder", all or none. Settings, Chat, Goals also sets how many workers such a goal may run at once (3 as before, up to 12), and how much free disk space to keep: below it (5 GB), no new worker starts and the goal says so (20 Dec). Not checked: a real research goal with a real model, a big folder (copy time, disk use), the disk floor on Windows, or applying only some files (not offered)
- T102: Goals on the phone, away from home. A standalone phone now gets your goals through phone sync: each goal's status, plan and review cards. You can tick, rate (1-10), comment on and answer cards there, and the answer goes back to the computer at the next sync and counts exactly as if you gave it there: it goes to the lead at the next check-in. If you answered the same card on the computer meanwhile, the later answer wins (a tie stays the computer's). The phone shows progress and cards only: no Start, Pause, Cancel, Apply or plan editing there, and the Goal choice is hidden on the Home box; it never runs a goal itself. Agents still can't answer cards (this includes the phone sync route), and guests never see goals. Nothing new to call: the cards route `POST /api/goal-cards/:id` is as before, and `GET /api/sync/changes` / `POST /api/sync/apply` now carry goals, goal_items and goal_cards. Not checked: a real phone or Android install, a real paired computer over Tailscale, Windows (20 Dec)

**Choices Claude made while you were away.** Say if any is wrong:

- T47: After an upgrade, Everything reads only the last 14 days of chats unless you ask for older ones
- T48: A friend's shared board stays read-only after they stop sharing, until you make a copy
- T49: Automations can't start goals, so their spending can't escape the daily limit
- T50: A board's notebook starts hidden, even on boards that already have one (0.23.10)
- T51: A4, A3 and Letter now apply to "Every page" when you export a board as PDF (0.23.10)
- T52: A frame exported as a page leaves out its own grey outline (0.23.10)
- T53: Flowing background effects draw 30 times a second, not 60, unless the pointer is moving (0.23.10)
- T54: When another window is the one in use, streamed text arrives in larger steps, about 10 a second (0.23.10)
- T55: A model's price is shared by every zone that uses it, not set per zone (0.23.10)
- T56: An agent must give a spending cap to start a goal, and can't loosen any spending limit or make a model count as free (0.23.10)
- T57: In a chat a guest has written in, pictures from other websites show as links, so they can't give away anyone's address (0.23.10)
- T58: Guests see a chart only as a named step, and a diagram as its code (0.23.10)
- T59: Settings opens on Connections, which looks for AI servers running on your computer each time it opens. It asks only your own computer, and sends no key (0.23.10)
- T103: Notebook bench mode: readings you say aloud ("pH 7.2", "14.3 volts") appear at that moment once it is transcribed; a phone photo lands where it was taken in the recording; a photo of a display with several numbers gives one reading each; the pencil on a reading changes its time, number and unit

## 4. You okayed these

| When | What | Your words |
|---|---|---|
| 19 Dec | Q19: The Grid, option A: all of R29 in eight steps (docs/designs/r29-grid.md), with a look after step 3 | "Yeah go with A" |
| 18 Dec | Q16: a Graphics choice in Settings → Data (default as today), and taskbar entries to start with or without the graphics card | "Yes to all of these" |
| 18 Dec | Q17: Approve all, Always allow a server's tools, and an optional "Claude checks them" mode; default stays Ask me | "Yes to all of these" |
| 18 Dec | Q18: board limits in Settings → Boards with a warning and a Raise button now; pictures kept outside the board after | "Yes to all of these" |
| 17 Dec | R26: the hold menu on a board already has Paste | "paste is there and works well!" |
| 17 Dec | Q5: leave the app out of Android's Google backup (done for 0.23.10) | "q5 yes keep it out" |
| 17 Dec | Q9: chats keep attach and folder where they are | "Q9 yes" |
| 17 Dec | R1: the board no longer goes black on your laptop, with no settings changed, and works once the pen is used | "fixed on my laptop without having to change any settings" |
| 17 Dec | R2: bottom bars line up with no keyboard attached (overlap now R22) | "That is now fixed" |
| 17 Dec | Q1: boards look B, Ink. Clear the other looks out of the review | "Go with B, the ink one" |
| 17 Dec | Q2: stay on React and draw only what's on screen; nothing else for now | "that's the test for now" |
| 17 Dec | Q3: keep the free search engines; paid ones an optional switch, or your own key through MCP | "what we've got at the moment lines up the best with the design philosophy" |
| 17 Dec | Q4: automations restart themselves or carry on after a restart | "yes" |
| 17 Dec | Q6: 24 MB board limit, then look at real board sizes and make files smaller; limits you can raise | "24 seems reasonable" |
| 17 Dec | Q7: leave the app's own API token out of settings-backup.json | "yes" |
| 17 Dec | Q8: home screen a mix of A and B (A for someone new; C's "day so far" after picking up the goal), no + button; Claude may improve on it | "a mix of A and B the best" |
| 17 Dec | Q10: last line of each chat on the home screen, with a switch for names only | "The answer you've got there is already good" |
| 17 Dec | Q11: live chats on boards, The Grid included (more in R29) | "previews you've made for it look super good" |
| 17 Dec | Q12: an arrow into a chat hands that thing over; the start of a visual, n8n-style workflow | "definitely I like that" |
| 17 Dec | Q13: chats started on a board fold under its name, and more: widgets and windows on boards | "yes" |
| 17 Dec | T2: panels fold away (apart from the notebook, R13), and full screen hides them all | "nice" |
| 17 Dec | T5: zoom glides and stays sharp (fingers aside, R21) | "looks very good" |
| 17 Dec | T6: a new board opens much faster | "feels like the app's just working" |
| 17 Dec | T7: paste a screenshot | "major improvement" |
| 17 Dec | T8: right-click and hold both show options | yes |
| 17 Dec | T10: full boards keep up, drawing sharp (panning aside, R21) | "nice and sharp" |
| 17 Dec | T13: agents draw on boards | yes |
| 17 Dec | T14: faster start | "an improvement" |
| 17 Dec | T24, T26: live shared chats; public link | "good" |
| 17 Dec | T32: tools loaded only when needed | "heaps good" |
| 17 Dec | T36, T38, T39: hosted MCP on the phone; zones, menus, icon; works with the screen off | "works", "good" |
| 17 Dec | Q15: build only what's on screen in long lists now (about 4 to 8 hours of one worker); a native rewrite only if your laptop still feels slow afterwards | "A now, B later if needed" |
| 17 Dec | Q14: keep MultiZone's size on big screens as it is | "Q14: no" |
| 17 Dec | Polish rounds 1 and 2; more rounds wanted | "The polish rounds look good, but we will need more of them" |
| 16 Dec | "Try it" list in What's New. Keep it as it is | "Love this section of the app" |
| 16 Dec | Smart fetch | "works reliably" |
| 15 Dec | Web app plan: phase 1, full power on Tailscale only, sign out after 30 days | Your four answers |
| 12 Dec | Plans for the seven big goals, with your changes | Your ticks (docs/designs/DECISIONS.md). The plans, not what was built from them |
| 3 and 7 Dec | Everything you ticked on the old review page | Recorded in docs/RELEASE_PLAN.md |

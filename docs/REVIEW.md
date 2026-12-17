# MultiZone review list

Claude keeps this list. You don't need to work through it: say what you think in chat or on a board, and Claude moves the items.

**The rule:** something is okayed only when you have said so. Released, tested or not mentioned doesn't count.

## 1. You said it isn't right yet

From your handwritten review of 0.23.8 (16 Dec). "To do" means no work has started.

| # | What you said | Where it is |
|---|---|---|
| R1 | **Urgent:** the board goes black once the pen is detected | Likely fix in 0.23.9. Only your laptop can confirm it |
| R2 | Bottom bars don't line up with no keyboard attached | Built, for the next release (0.23.10). Yours to judge once you have it. |
| R3 | Pen panel has fewer settings than Workings: pressure, smoothing, hold to snap, scribble to erase | Built, for the next release (0.23.10). Yours to judge once you have it. Opacity is there too. |
| R4 | The main page is overloaded and needs a redesign | Three designs ready, with pictures: see Q8. Nothing is built until you say yes |
| R5 | The agent's browser works, but you can't use it directly. Wants a tool that shows its window | Built, for the next release (0.23.10): **Open window** in the Browser pane, or the agent opens it, and you use the same page with mouse, keyboard, pen or touch. Not yet tried on Windows: the list is in BROWSER.md |
| R6 | An agent must be able to set up all of automations, and of goals | Built, for the next release (0.23.10): an agent can find and set up every part of both. You still approve each one |
| R7 | Labels and descriptions are too wordy | Built, for the next release (0.23.10): about 3,000 words cut, a quarter of the text in Settings. The home screen waits for Q8 |
| R8 | Connecting things should be easier and more obvious | Built, for the next release (0.23.10). Yours to judge once you have it. Settings → Connections lists everything, takes a pasted key, link, command or config, and ends by asking which zones get it |
| R9 | The guest's chat page works, but needs better styling, your themes and steps that open | Built, for the next release (0.23.10): your theme, proper formatting, steps that open |
| R10 | A guest's name and icon should be remembered in their browser | Built, for the next release (0.23.10) |
| R11 | Guest and user messages should look better | Built, for the next release (0.23.10): name, icon and colour on guests' messages |
| R12 | Nowhere to set token cost for zones | Built, for the next release (0.23.10): a Cost section in the zone editor, under the model |
| R13 | The notebook panel on a board can't be hidden or selected: "no good" | Built, for the next release (0.23.10). Yours to judge once you have it. It hides completely, moves to either side, and Stop stays in reach. |
| R14 | Look through t3-grid's release notes, and bring "The Grid" into boards | Read, and a design is ready with pictures: see Q11. Nothing is built until you say yes |
| R15 | Board export lacks Workings' settings | Built, for the next release (0.23.10). Yours to judge once you have it. There is a live preview of every page. |

Said earlier, still open:

| # | What you said | Where it is |
|---|---|---|
| R16 | The app uses too much processor and memory while open (16 Dec) | Both cut, for the next release (0.23.10). Processor: streaming while covered 34% to 7% of a core, moving backdrop 16% to 6%. Memory after an hour's use: 12% less in the Mac window, 38% less in the engine Windows uses; hidden for six minutes, 35 to 40% less. Our Mac tests; your laptop's Speed report (Settings > Data) after about an hour will show the real Windows result |
| R17 | Switching chats didn't improve much (16 Dec) | Faster in 0.23.8 (55 to 15 ms in our test). A second try for 0.23.10: new chats draw what fills the window first (about 10% quicker), and a search hit lands without a jump. The 10 ms goal is not reached; showing only what's on screen in long lists is the next step (Q15) |
| R18 | The whole app 100x faster, at startup and in use (15 Dec) | Part done in 0.23.8. Other native frameworks still to be tried |
| R19 | Smart search barely ever works (16 Dec) | Better in 0.23.8, but it needs a search service to be dependable: see Q3 |

## 2. Waiting for your answer

Nothing here changes until you say.

| # | Question | Claude suggests |
|---|---|---|
| Q1 | How should boards look: A Drafting, B Ink or C Named? (Pictures at the end of the web page) | B, Ink |
| Q2 | Stay on React, and draw only what's on screen? | Yes |
| Q3 | Which search service should web search use? And may Claude run five test searches on it? | Exa, and yes |
| Q4 | Should new automations carry on by themselves after a restart? | Yes: it asks before repeating anything risky |
| Q5 | Stop Android backing up the app's saved keys? Your chats would no longer come back that way on a new phone | No suggestion: your call |
| Q6 | Keep the new board limit of 24 MB, up from 8? | Yes |
| Q7 | Leave the app's own API token out of settings-backup.json? | Yes |
| Q8 | Which home screen: A your own work under a calmer box, B one box with five starts, or C a log of your day? (Pictures at the end of the web page) | A |
| Q9 | Move attach and folder behind a + button, in every chat too? One more click; drop and paste stay instant | Yes |
| Q10 | Show the last line of each chat on the home screen? Others could read it over your shoulder; locked chats never show it | Yes, with a switch to show names only |
| Q11 | Put live chats on boards as cards: ones you place by hand, and frames that fill themselves, with The Grid ready-made? (Pictures at the end of the web page) | Yes, by hand first, after a speed trial |
| Q12 | An arrow into a chat hands that thing over with your next message, and never starts anything or spends money by itself? | Yes |
| Q13 | Fold chats started on a board under the board's name in the sidebar? | Yes |
| Q15 | Speed, in plain words, with Claude's own time: today a long chat keeps every message on the page, about 30,000 pieces where 370 are visible. A: build only what's on screen, about 4 to 8 hours of one worker (5 to 10% of a week's usage), every platform. B: rewrite the desktop interface natively (GPUI), about 2 to 4 weeks of 3 or 4 workers, most of each week's usage, other work paused, and the Windows pen loses pressure unless GPUI is patched. C: a graphics-card surface for boards only, about 1 to 2 days of one worker | A |

**Only you can do these:** make the Google sign-in for Gmail and Calendar (about 5 minutes), restart Tailscale on the Mac mini, and say whether the 12% processor use drops with moving backdrops off.

## 3. Built, but you haven't okayed it

All in 0.23.8 unless it says otherwise.

**Boards** (T1 to T8 are your 15 Dec review; the black screen stopped you checking them)

- T1: Hold, slide to a tool, let go
- T2: Side, top and bottom panels fold away
- T3: Style panel centred on the right edge
- T4: One finger pans once you've used a pen
- T5: Zoom glides and stays sharp
- T6: A new board opens without the stutter
- T7: Paste here takes a screenshot; the import button sits beside +
- T8: Right-click or hold a board in a list for its options
- T9: Controls feel as good as Workings or better
- T10: Full boards keep up with your hand
- T11: Drawings are kept when a save fails
- T12: Workings' tools: symbols, calculator, stencils, dimensions, bending lines, importing its files
- T13: Agents draw on boards and change what's there

**Speed**

- T14: Faster start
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

- T24: Live shared chats, apart from the guest page (R9 to R11)
- T25: Live shared boards, and joining one from your own app
- T26: Public link for friends without Tailscale
- T27: Packs, and a pack library from your GitHub repo
- T28: The web app over Tailscale

**Agents and safety**

- T29: Secrets the model never sees
- T30: You approve each MCP server's command
- T31: Shell sandbox on the Mac
- T32: Tools loaded only when needed
- T33: Help for smaller models that get stuck
- T34: Agents can't read your saved keys (commands outside the sandbox still can)

**Phone**

- T35: Exports save the whole file, and chats export as PDF
- T36: Give a hosted MCP server's tools to a zone
- T37: The phone on its own, synced with your computer
- T38: Zones scroll, menus fit, the new icon (0.23.6)
- T39: Keeps working with the screen off; a notice when a run finishes (0.23.6)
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

## 4. You okayed these

| When | What | Your words |
|---|---|---|
| 17 Dec | Q14: keep MultiZone's size on big screens as it is | "Q14: no" |
| 17 Dec | Polish rounds 1 and 2; more rounds wanted | "The polish rounds look good, but we will need more of them" |
| 16 Dec | "Try it" list in What's New. Keep it as it is | "Love this section of the app" |
| 16 Dec | Smart fetch | "works reliably" |
| 15 Dec | Web app plan: phase 1, full power on Tailscale only, sign out after 30 days | Your four answers |
| 12 Dec | Plans for the seven big goals, with your changes | Your ticks (docs/designs/DECISIONS.md). The plans, not what was built from them |
| 3 and 7 Dec | Everything you ticked on the old review page | Recorded in docs/RELEASE_PLAN.md |

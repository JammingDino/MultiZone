# The home screen: your work first, features in one place

*17 Dec 2026, w1. Design only, for your yes (R4 in docs/REVIEW.md). Nothing is built. Pictures are mockups in the app's own theme, with invented work in them.*

## The problem

- **Everything is the same size.** In your picture there are 17 things to press around one text box: eight in the box, six feature links, three boards. A busy profile adds recent folders inside the box. Nothing says what matters.
- **It shows features, not your work.** The only work on it is three boards, two of them called "Untitled board". A chat you left ten minutes ago, or a goal waiting for your answer, is not there.
- **It repeats the sidebar.** New board, New notebook, Goals and your boards are all in the sidebar beside it.
- **Two folder icons mean different things** (give access to a folder; file this in a project), and on a phone the box's buttons wrap onto three rows.

The links are there because features could not be found (docs/FINDABILITY.md), so they cannot just go. The rule all three directions use:

1. **Home shows** the box you type in, what needs you, and your latest work.
2. **The sidebar covers** places: Goals, Automations, Zones, and Everything, which today is missing from the open sidebar.
3. **Only when it fits:** asking a question offers research; pasting a share link offers to join the board; a new feature gets one row until you use or dismiss it.

## The directions

**A. Carry on (recommended).** A greeting, the box, then one plain list: things waiting for you on top with a button, then your latest chats, boards, notebooks and goals mixed together, newest first. Each row says where you left off. The small picture says what it is: the board's own drawing, a goal's progress ring, a recording's wave, the zone's icon. No cards, no lines between rows. Starting anything else is behind **+**.

**B. One box, five starts.** Chat, Research, Goal, Board and Meeting sit on top of the box like tabs. Pick Goal and the box changes: folder, check, spending cap, "Plan it". Your words stay when you switch. Under it, one line: "2 things need you" and the last thing you worked on.

**C. The day so far.** Home is a log of your day, with the box at the bottom as in a chat. You can answer a goal or allow a command right there. The richest view of work, but the most to read.

## Where everything goes

Clicks from the home screen, now then A / B / C. "0" means it offers itself. The phone is the same unless noted.

| On home today | A | B | C | Clicks now | Then |
|---|---|---|---|---|---|
| Text box, `/` commands, paste, drop, send | same | same | bottom | 0 | 0 |
| Attach a file | + | + | + | 1 | 2 (drop and paste stay 0) |
| Give a folder; recent folders | + (recents inside) | + | + | 1 | 2 |
| Dictate | box | box | box | 1 | 1 |
| Zone: Quick, Smart, Multizone, a zone, New zone | zone button | same | same | 2 | 2 |
| Add zones; leader; sub-agents | in the zone menu; button reads "Everyday + 2" | same | same | 2 | 2 |
| Project, new project, study project, draw an icon | folder button, shows the name once set | same | same | 2 | 2 |
| Tags | in the folder button's menu | same | same | 2 | 2 |
| Research, with sources | + ; offered when you ask a question | tab | as A | 1 | 2, or 1 when offered / 1 / as A |
| New board, New notebook | sidebar, + | tab | sidebar, + | 1 | 1 (A, C on a phone: 2) |
| New goal | sidebar Goals, + | tab | as A | 1 | 1 (A, C on a phone: 2) |
| Join a board | + ; offered when you paste a link | + | + | 1 | 2, or 1 when offered |
| Everything | end of the list, sidebar | sidebar | sidebar | 1 | 1 (B, C on a phone: 2) |
| Recent boards | in the list | "Carry on with", sidebar | in the log | 1 | 1 |
| *Not there today:* latest chats, goals, notebooks | in the list | the last one | in the log | 1-2 (sidebar) | 1 |
| *Not there today:* approvals, questions, stopped runs | top of the list | "2 things need you" | answer in place | 2 or more | 1 / 2 / 1 |
| Notes (needs a model, no zones yet, picture read as text, drop notice, voice meter) | same place, only when true | same | same | 0 | 0 |

Nothing on this list becomes harder than two clicks with a label, which is what FINDABILITY.md calls obvious. The command palette and pane menu keep all of it.

## Recommendation: A

It fixes the actual complaint (too much that is not yours) and is the only one where home becomes useful in itself: you open the app and the next thing to do is there. B is the tidiest and best for showing features, but spends its best spot on starts you make a few times a week. C is good for someone running many goals, and empty for everyone else. B's Goal box is worth taking later for the Goals page.

**Details of A**
- **Box:** five controls instead of eight: +, zone, project, mic, send. On a phone they fit one row, 40 px each.
- **Place:** the box stays at the same height however long the list is. Greeting 27 px, row titles 14.5 px, details 12.5 px, one left edge for all. The column is 768 px; in a big pane (4K) 980 px with larger text. It follows the pane's width, not the window's.
- **How many:** six rows, eight in a tall pane, three in a short one. Up to three that need you, then the newest. Empty "Untitled" boards, empty chats and sub-agents' chats are left out.
- **Brand new user:** the same rows say "Try one of these": a file, research, a board, a meeting, a goal. They give way one at a time as your own work arrives, so there is no separate welcome screen. With no model connected, the first row is "Connect a model".
- **Mouse:** a row lights up; its time becomes "open beside" and "...". Right-click gives the chat's or board's own menu. **Keys:** Down from the empty box enters the list, Enter opens, typing goes back to the box. **Touch:** whole row, 60 px; long press for the menu.
- **Typing** fades the rows that don't need you, so the page is just your message.
- **Motion:** the greeting fades and the box rises as now; the list comes in as one block, 160 ms. On send, the box glides to its place in the chat (220 ms) instead of cutting. A row that starts to need you slides to the top. Only movement and fading, so it holds 240 Hz; with reduced motion, fades only.

## Questions for you

1. **Is A right, rather than B or C?** *Suggested: yes.*
2. **Attach and folder move behind +, one more click (drop and paste stay instant). Do the same in every chat, so both boxes match?** *Suggested: yes.*
3. **Show the last line of each chat in the list?** Handy, but readable over your shoulder; locked chats never show it. *Suggested: yes, with a switch to show names only.*

## Build steps

1. **The list's data.** One route, `GET /api/home`: what needs you (approvals, questions, goal cards, stopped runs), then latest work with its one line. Settings for rows, last lines and hiding the list, so an agent can set them. Updates on events, never on a timer.
2. **The list** in place of the links and recent boards; Everything in the open sidebar. Board drawings are small pictures made once and kept until the board changes.
3. **The box:** the + menu, zones folded into one menu, project and tags into one. Split HomeScreen.tsx (1,615 lines) into box, list and sending first, with no change on screen.
4. **Offers:** research on a question, join on a pasted link (the way a pasted folder path already works), one row for a new feature. Then the first-run rows.
5. **Motion**, then the chat box to match (question 2). Last: help, FINDABILITY.md, the review list.

## Risks

- **Harness scripts press today's links by name.** Likely to need changes: `wf-main`, `w5-homechip`, `w5-homeresearch`, `w2-recentdirs`, `phone-popups`, `w3-zones2`, `wf-7`, `ww2-sweep`, `ww2-sweep-full`, `sweep53-pages`, `sweep54-pages`, `s58-join2`, `s58-nb2`, `s58-nbui`, `s56-open`, `ww3-goalsui` and the `ww1-s-goal` set. 28 scripts find the box by "Send a message", so those words stay. No repo test covers the home screen; step 1's choosing and ordering gets one.
- **Features lost again.** Re-run the FINDABILITY audit after step 4; nothing may drop below "obvious" that is obvious now.
- **Privacy.** Locked chats show a name at most. Chats kept out of Everything keep their last line off home too.
- **Speed.** Home is the first screen at launch. The list must not delay the box: draw the box at once and fit the list in after, at a size known beforehand so nothing jumps. Test with 10,000 chats.
- **Sending.** The box's send path also makes projects, grants folders and adds zones; step 3 must not change it.

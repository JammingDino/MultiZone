# The Grid on boards: your chats as live cards

*17 Dec 2026, w1. Design only, for your yes (R14 in docs/REVIEW.md). Nothing is built. Pictures are mockups over the real board, with invented work in them.*

## What t3-grid is

A replacement screen for one Mac app, T3 Code (an app for coding agents). It is a **status map that draws itself**: every open chat on every one of your computers is a card, under the computer it runs on. You glance at it, open a card to answer, and tick it away when done. People use it to watch many coding agents at once. It is new and small: six releases, all between 13 and 15 December, and 60 stars.

| Release | What changed |
|---|---|
| 1.0 | The map, a pop-up to read and reply, a shelf for hidden chats, notes, terminals, web previews, project frames, weekly limits |
| 1.1, 1.2 | Start a chat where you right-click; a bell on chats with news; cards stop jumping about; tidy up in one click, with undo; 10,000 chats at 60 frames a second (was 2 to 6) |
| 1.3, 1.3.1 | **The real chat inside a card**; waiting chats glow; only running ones on show; a chat counts as read only when you use it |
| 1.4 | See which copy of the code a chat works in, and merge it |

The lesson: in three days it went from a map you look at to a place you work in, and speed and "cards must not move" each needed fixing on the way.

**Licence: MIT.** Ideas are free to use. Code may be copied if its copyright note and licence text are kept with our app. The chat inside its cards is T3 Code's, under T3's own terms, so that part isn't theirs to give. I suggest taking ideas only: the code is tied to T3's insides and would not fit ours.

## What is worth taking

| Idea | Do we have it? | Take it? |
|---|---|---|
| Chats as cards on a canvas | No. Boards and chats sit side by side in panes | **Yes**, this design |
| The whole chat inside a card | No | **Yes** |
| A chat that needs you stands out, with a count | A mark in the sidebar, a notice in the open chat | **Yes**, and answer it on the spot |
| Cards keep their place; tidy up with undo | Boards have tree layout and undo | **Yes**, as a rule |
| A "new" mark that goes when you use the chat | No, chats have no such mark | **Yes** |
| A board that fills itself | No | **Yes**, as a frame, beside your own drawing |
| Start a chat at a spot; lines to its helpers | No | **Yes**; lines for goals |
| Far cards drawn as a picture; notes; frames | Yes | Have it, reuse it |
| Each computer's load; terminals and web previews on the canvas | Terminals, as a pane | Not now: it is about machines, not your work |
| See and merge a copy of the code | Goals merge by themselves, with tests | No |

**What we can do and t3-grid can't:** draw. Our boards have ink, notes, maths, PDFs and goals, so a chat can sit next to the sketch it is about and be given it. Panes already show three or four chats well; boards are for more than that, or when the drawing matters.

## The design

**A card is a window onto an ordinary chat.** The board stores which chat, where and how big. It never stores the chat's words, so old versions, copies and sync can't leak them.

**What you see depends on the size on screen, not the zoom number.** Letters stay at reading size; a bigger card shows more of the conversation, never smaller print.

| Width on screen | You see |
|---|---|
| Under 120 px | Its name (on two lines) and its state in a word |
| 120 to 279 px, or under 150 px tall | Name, state, time, what it is doing now, and the last words if there is room |
| 280 px and over | The chat itself: the end of it, drawn by the chat's own message components |
| Clicked into | The real chat: scroll, select, files, send. A small card first glides up to reading size; Esc glides back to where you were |

Brightness says what is going on: idle cards sink into the board, finished ones are lighter until you use them, working ones wear the theme's accent with a run of light along the foot, and one that needs you is amber in every theme (three or more in one frame become a count on the frame). All of it comes from the app theme (`src/lib/gridTheme.ts`). A word says it too, so colour is never the only sign. What moves is stepped eight times a second, only while the view is still and something is writing.

**Starting one.** The Chat tool (rail, right-click, key J): tap a spot, pick a zone, type, Enter. Ctrl+Enter sends it and opens a fresh card beside it. Select notes or a sketch and press **Ask** to start one that already has them. Drag any chat in from the sidebar, or use "Put on a board" in its menu.

**Arrows.** An arrow **into** a chat means "it gets this": a note, sketch, PDF page or another chat's last answer goes along with your next message, shown above the text box, where you can take it off. It is sent again only if it changed. Arrows never start a chat, so they never spend anything. Any other arrow is just a line, and so is one drawn by an agent or a guest until you click **Connect**.

**Goals lay themselves out.** The lead is on the left; the items stand along one line, the goal's own branch. Working items are tall, merged ones small with a tick and joined to the line, waiting ones are outlines. The frame has progress, spend against the cap, Check in now and Pause. A research goal gets the same frame on its results board, each item tied to its result. Move a card and it stays where you put it; **Tidy up** puts all back, and undo reverses that.

**Frames that fill themselves.** Any frame can be told what to hold: a goal, a project, or what is running. New chats take the next free place and nothing else moves. **The Grid** is a ready-made board of these, one frame per project.

**When it needs you.** The card turns amber and stays at least 28 px however far out you are. Click it to get the question or the command in full, with the same buttons as in the chat, without moving the board. The corner reads "2 need you": press it to go to each in turn. Only pressing the button answers (mouse, finger, pen tap, or Tab and Enter): never a pen stroke passing over it, and never an agent.

**Pen and touch.** A pen draws on cards as on anything else, and ink on a card moves with it. A tap opens a card with a finger, or with the pen when Select is in hand. In an open chat one finger scrolls it, and ink over it fades until you close it; two fingers always move the board. The wheel scrolls only the chat you clicked into.

**Shared boards: a guest never sees or runs a chat by way of a board.**
- The server swaps each chat card for an empty box, "Private chat", before anything is sent: no name, state, cost or id. This is the same place that removes PDF paths today. Guests in the app and on public links get the same.
- A guest's save can't add a chat card or change which chat one shows. If a guest deletes the box, the card goes; the chat stays.
- The agent in the board's shared chat sees only "private chat" too, and so does its picture of the board.
- To let guests in, you choose **Share this chat with the board's guests** on one card. That is today's chat sharing: they see all of it, its tools drop to the guest-safe ones, your daily limit applies, and they never see or answer approvals. Locked chats can't be shared. Stopping either share ends it.

**Deleting, undo, copies.** Delete takes the card off the board; the chat stays in the sidebar and keeps working if it was. The eraser skips cards. Deleting the chat itself is a separate menu item that asks first; its cards then say "This chat was deleted". Undo covers place, size and arrows, never a sent message. A copied card, or a copied or restored board, shows the **same** chat; **Branch here** makes a real copy with an arrow. Exported pictures show names only, unless you tick "Include what the chats say".

**Phone.** The board shows the cards; tap one and the chat opens full screen, Back returns to the same spot. The corner opens a list: needs you, working, the rest. A chat that isn't on the phone says "On your computer".

**Spending.** Looking, moving and zooming never call a model, and no summaries are written for cards: they show the chat's own words. The corner shows today's spend for this board and has **Stop all**. Starting several at once asks first. Today's limits still hold.

**By an agent or the API.** Cards are board items, so `PATCH /api/boards/:id` and `board_write` can place them; starting one, what a frame holds, tidy up and the settings get routes too. An agent that reads a board gets a chat's name and state, not its words.

## Speed: 4.17 ms a frame at 4K, 30 chats, 8 writing

| Part | How it is drawn |
|---|---|
| Far cards, ink, notes, lines | In the board's painted tiles, as now. A changed card repaints only its own rectangle |
| Near cards | Each a still layer of its own, plain solid colour, no blur behind it. Made one per frame as they come into view |
| The 8 writing | New words at most 10 times a second each, one card per frame: 80 small updates spread over 240 frames. Far out, only the one line, twice a second |
| The chat you are in | The real one. The last 4 you used stay ready; older ones go back to a still card |
| While you move or zoom | Nothing is updated. Everything slides as pictures, and the words catch up 0.1 s after you stop. Off screen or covered, nothing is drawn |

What we know: on this Mac a board of 10,000 strokes pans at 0.4 ms a frame at 4K, and an answer streaming in a 2,000-message chat typically takes 0.5 ms (slowed 3 times: 2.3 and 2.2, though one streaming frame in twenty took 6.7 or more). What we don't: how well the Surface's Iris Xe stacks this many layers at 4K. That is step 1, before anything is built on it.

## Questions for you

1. **Both kinds: cards you place by hand, and frames that fill themselves (with The Grid ready-made)?** *Suggested: yes, by hand first.*
2. **An arrow into a chat hands it over with your next message, and never starts anything?** The other way, "when this finishes, start that", can spend money while you aren't looking; goals and automations do that already. *Suggested: yes.*
3. **Chats started on a board show in the sidebar folded under the board's name?** Thirty of them would bury the rest. *Suggested: yes.*

## Build steps (from step 2 on, each is useful alone)

1. **Speed trial.** 30 fake cards, 8 writing, at 4K here and on your Surface. Over 4.17 ms: fewer near cards, or draw their words in the tiles.
2. **Cards you can watch.** Put a chat on a board, the sizes, the states, "need you" with answering, the private box for guests, export. The guest rule ships in this step, not later.
3. **Cards you can use.** The real chat inside, the Chat tool, pen and touch rules, the phone.
4. **Arrows and Ask.**
5. **Goals laid out**, on the goal page's button "Show on a board".
6. **Frames that fill themselves, and The Grid.** Then sharing one chat with a board's guests.

## Risks

- **A leak to a guest** is the worst one. Tests: every guest route, the picture and text the shared agent gets, versions, copies, an app that joined, and a guest save that tries to add a card.
- **Words from outside.** An arrow can carry a web page's or a guest's words into a chat with tools. They go in marked as material, not instructions, and approvals stay on.
- **Ink on near cards** needs a layer above them, as they lie over the canvas. Typeset maths has this problem today.
- **Older apps.** A phone on an older version must keep a card it doesn't know when it saves the board. Check before step 2 ships.
- **Phone corner.** In the phone picture the "need you" corner covers undo and redo. It needs its own row or a smaller form.

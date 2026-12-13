## Zones
A zone is a role for a model: a name, a model, instructions and the tools it may use. Make one in Settings > Zones > New zone, or install one from the Library. Pick the zone for a chat from the chip above the message box. Add several zones to one chat to get several answers side by side. A zone set to "Follow the chat" uses whatever model the chat uses.

## Compete
Compete runs the same task in several zones at once, each in its own copy of your files, and lets you compare the results. Use it when you want the best of a few tries, then keep the winner. Start one from the chat's menu or with /agents compete.

## Goals
A goal is work that takes days, on a git folder or not. Open Goals in the sidebar, describe what should be true when it's done, and give a test command and a spending cap. A lead writes the plan, workers build each item on its own branch, and an item is merged into the goal branch only when your tests pass. Rate, tick or comment on the cards; the lead reads them at each check-in. It never pushes: you merge the goal branch when you're happy.

A goal can also be research, writing or planning (a trip, a purchase): pick "Research, writing or planning", say what you want and, if you like, a finish line. Workers do each item with the zone's tools, every result goes on the goal's board with its sources, and the lead ends the goal only when the results meet your finish line.

## Plans
For a big task, ask the zone to plan first. A plan is a list of steps you can read, edit and approve before anything changes. Steps run one by one and tick off as they finish. Stop pauses the plan; Continue picks it up where it stopped.

## Boards
A board is a free canvas for drawing, notes, shapes and PDFs. Make one from the sidebar (New board). Tools sit in a rail on the left (tap one for its flyout) and the style panel on the right folds away; pen, touch and shortcut options are in Settings > Boards. Send a board to a chat as a picture, and agents can look at a board themselves. On a phone one finger draws and two fingers move and zoom.

## Meeting notebook
Record a meeting, or bring in an audio file, and get the transcript with who said what, a summary, the decisions and the to-dos on a board. Start one from the sidebar (the notebook button next to New board), the command palette (New notebook), or a board's notebook button. Ask everyone before you record; a red badge shows while it records. It transcribes on this computer's whisper (download a model in Settings > Dictation) unless you pick a provider under Notebook transcription. Speakers start as Speaker 1, Speaker 2: tap one to give the name, and it changes everywhere. Tap a line to hear that moment. Each to-do becomes a reminder (on its day at 9:00, or the next morning) that notifies here and on a synced phone. Delete audio, keep notes frees the space and keeps the rest. At the bench, type a reading (pH 7.2, 14.3 V) or add a photo; each is stamped with its moment. A number read off a photo waits for you to press OK or type over it, then goes in the readings table and chart on the board and in the write-up; tap a reading to hear that moment. A board can hold several recordings (Another recording in the panel). The send icon on a to-do makes it a schedule or runs an automation with its text. A phone on its own sends its recording to your computer to be transcribed there.

## Sub-agents
A zone can start helper agents for parts of a job. Under Settings > Chat you choose Automatically (they start when useful, faster but uses more of your quota) or Only when I ask (type /agents to allow them in a chat). Each helper shows as its own row under the chat.

## Phone and pairing
The Android app works on its own with its own models, or as a remote for your computer: the switch is Settings > Phone & remote > Connect to my computer. On its own, the phone keeps its chats and boards and copies them with a paired computer whenever they can reach each other (Sync with my computer, same page); it has no files, shell, schedules or MCP. To drive your computer: on the computer open Settings > Phone & remote, show the pairing code, and enter or scan it on the phone. They must be on the same network, or both on Tailscale. With the screen off, a chat that is working keeps going and shows a notification.

## Automations
An automation starts a run by itself: when a file lands in a folder, a webhook is called, on a schedule, when new email arrives (IMAP), or on a Gmail message or a Google Calendar event. Open Automations from the button at the bottom of the sidebar, the command palette or Settings > Automations; pick when, a zone and a prompt. Each firing is a new chat. A step can stop and ask you before it carries on: answer under "Waiting for you". A step can also run a second zone, ask you, or run only if the last answer says so; a failed step retries by itself, and a daily spend cap pauses the automation. A trigger can start from a new GitHub issue or pull request. Gmail and Calendar need one setup step, once: make a Google client of type Desktop app, paste its downloaded file into Settings > Automations > Google (Gmail and Calendar) ("How to get one" lists the five steps) and press Connect Google. A run can also propose a Gmail draft, a GitHub comment or a GitHub label: it waits for you, shows exactly what goes where, and only Approve makes it. A draft stays in your Gmail Drafts; nothing is ever sent. Drafts are off until you tick "Let zones put drafts in Gmail" under Google and connect again. GitHub uses the token of a GitHub automation watching that repository. Runs from automations, schedules and goals take turns on a model: Settings > Providers > (a provider) > Requests at once sets how many it takes together (blank: one for a local model; 0: no limit), and a waiting run says Waiting for that provider.

## Schedules
A schedule runs a prompt in a zone at set times, for example a daily summary. Make one in Settings > Schedules (on a computer, or a phone connected to one). Runs show up as chats. They need the computer to be on.

## Local models
Any server that speaks the OpenAI style API works: Ollama, LM Studio, oMLX and others. Add it in Settings > Providers with its address (for example http://localhost:11434/v1) and a key if it needs one. On a phone use the computer's network or Tailscale address, not localhost. Pictures go to a model as pictures when its own model list says it can see them; you can override this per model.

## Import
Bring your history in from ChatGPT, Claude.ai, Claude Code and Codex exports: Settings > Data > Import chats. Chats arrive as normal chats you can search and continue. You can also import a zone file or a whole settings export from the same page.

## Everything
Everything searches your chats, boards, memories and project files at once, and answers a question with numbered sources you can open. It also lists the decisions and to-dos it found in your chats. Open it from the command palette, the sidebar search or a pane's menu. Locked chats are never in it; leave a chat out from its pane menu, or a project out in Settings > Knowledge > Everything, where you can also tick a mailbox to search its mail. The People & Topics tab lists who and what keeps coming up, each with a page of their decisions, to-dos and chats. For searching by meaning, pick a model on this computer or your network there; without one it searches by words.

## The agent's browser
Turn on Use a browser in a zone's tools and the agent can open pages, read, click and type, in a fresh browser profile with none of your logins, deleted when it closes. Watch it in the Browser pane; Take over to click and type yourself, Hand back to let it go on. Sending a form, signing in or paying asks you first unless you allow it in Settings > Approvals. It needs Chrome, Edge, Chromium or Brave installed; pick another program in Settings > Runs > Agent browser, where a zone's kept sign-in profile can also be wiped.

## Shell sandbox
On a Mac, commands the agent runs can be fenced: they can read anything and use the network, but write only in the project folder, folders added to the chat, temp folders and tool caches. By default the fence is on for unattended runs (schedules, automations, goals); set it in Settings > Runs > Shell sandbox, or per zone. A blocked write shows a line under the command; add the folder to the chat or turn the sandbox off for that zone. To let one zone write in more folders, edit the zone (Zones, then the zone, Behaviour) and add them under "Folders sandboxed commands may write in".

## Live sharing
Share a chat or a board with people on your network or Tailscale: they open a link in a browser, with nothing to install, and see it live. Guests can type and the agent answers in the room; on a board everyone sees each other's cursors, and you can make a guest view-only. A shared chat's turns only get web search, the time, charts and diagrams, never files, commands, the agent's browser or your memories. Each guest has a daily spending cap. Start from Share in a chat's header, a board's people icon, a pane menu or the command palette (Share this chat). In the Share dialog, Public link, for friends without Tailscale, is off until you tick it and uses Tailscale Funnel; stopping the share closes it. The guest tools and the daily cap are in Settings > Phone & remote > Live sharing. Locking a chat shuts guests out. Which tools guests may use is set in Settings > Phone & remote > Live sharing, and per zone in the zone editor under "Tools for guests in a shared chat". Someone else running MultiZone can join your shared board from their app instead of a browser: Join a shared board in the command palette, on the home screen or in a board's right-click menu takes the link. The board opens as a tab, live with yours, and their own agent (Ask your agent beside it, on their own models) can draw on it. Your guest limits still apply to them. When you stop sharing, they keep a read-only copy. Pictures they add go through your picture limit (4 MB), the board stays live after they restart the app, and Leave on the board's toolbar removes their copy. When a share you joined ends, its board turns read-only; Make an editable copy (on its toolbar or right-click menu) makes a board of your own from it, with no link to the host.

## Packs
A pack is one file holding zones, skills, MCP servers, saved runs and boards, to send to a friend. Make or install one from the command palette (Share or install a pack), Settings > Data > Packs, a zone's menu, or a board's menu (Share as a pack). Set a GitHub repo as your library in Settings > Data > Packs > Library: its packs show in the zone library and say Update available when they change. Keys and passwords are taken out; the friend fills them in. Before installing you see every item, and a warning for anything that runs a program here.

## Tools on demand
Heavy tools (the browser, terminals, charts, boards, schedules, Google, site crawl) are sent to the model as one line each until it asks for them, so every request is smaller and cheaper. Nothing for you to do: the agent loads a group when it needs it. To send every tool in full, turn off Settings > Runs > Tools on demand.

## Search and shortcuts
Search messages finds words across every chat. The command palette (Ctrl or Cmd + K) runs any action by typing its name. Keyboard shortcuts lists the keys.

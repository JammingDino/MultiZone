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
A board is a free canvas for drawing, notes, shapes and PDFs. Make one from the sidebar (New board). Send a board to a chat as a picture, and agents can look at a board themselves. On a phone one finger draws and two fingers move and zoom.

## Meeting notebook
Record a meeting, or bring in an audio file, and get the transcript with who said what, a summary, the decisions and the to-dos on a board. Start one from the sidebar (the notebook button next to New board), the command palette (New notebook), or a board's notebook button. Ask everyone before you record; a red badge shows while it records. It transcribes on this computer's whisper (download a model in Settings > Dictation) unless you pick a provider under Notebook transcription. Speakers start as Speaker 1, Speaker 2: tap one to give the name, and it changes everywhere. Tap a line to hear that moment. Each to-do becomes a reminder (on its day at 9:00, or the next morning) that notifies here and on a synced phone. Delete audio, keep notes frees the space and keeps the rest.

## Sub-agents
A zone can start helper agents for parts of a job. Under Settings > Chat you choose Automatically (they start when useful, faster but uses more of your quota) or Only when I ask (type /agents to allow them in a chat). Each helper shows as its own row under the chat.

## Phone and pairing
The Android app works on its own with its own models, or as a remote for your computer: the switch is Settings > Phone & remote > Connect to my computer. On its own, the phone keeps its chats and boards and copies them with a paired computer whenever they can reach each other (Sync with my computer, same page); it has no files, shell, schedules or MCP. To drive your computer: on the computer open Settings > Phone & remote, show the pairing code, and enter or scan it on the phone. They must be on the same network, or both on Tailscale. With the screen off, a chat that is working keeps going and shows a notification.

## Schedules
A schedule runs a prompt in a zone at set times, for example a daily summary. Make one in Settings > Schedules (on a computer, or a phone connected to one). Runs show up as chats. They need the computer to be on.

## Local models
Any server that speaks the OpenAI style API works: Ollama, LM Studio, oMLX and others. Add it in Settings > Providers with its address (for example http://localhost:11434/v1) and a key if it needs one. On a phone use the computer's network or Tailscale address, not localhost. Pictures go to a model as pictures when its own model list says it can see them; you can override this per model.

## Import
Bring your history in from ChatGPT, Claude.ai, Claude Code and Codex exports: Settings > Data > Import chats. Chats arrive as normal chats you can search and continue. You can also import a zone file or a whole settings export from the same page.

## Search and shortcuts
Search messages finds words across every chat. The command palette (Ctrl or Cmd + K) runs any action by typing its name. Keyboard shortcuts lists the keys.

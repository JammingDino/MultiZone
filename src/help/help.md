## Zones
A zone is a role for a model: a name, a model, instructions and the tools it may use. Make one in Settings > Zones > New zone, or install one from the Library. Pick the zone with the chip in the box of a new chat, or at the top of an open one. Add several zones to one chat and they answer side by side. A zone set to "Follow the chat" uses whatever model the chat uses.

## Side by side
Ask two models the same thing and read both answers next to each other. On the home screen pick Side by side, over the message box (or its button at the top of the sidebar, or the command palette). Two models you have are picked for you: press one to change it, or add a third.

Every message in that chat then goes to all of them. The models stay in that chat and add nothing to your zones; to use one elsewhere, open This chat in the panel on the right (the speech bubble) and press Keep. You can also add zones to any chat there, or with Add zones before the first message. Settings > Runs > Side by side chooses whether they answer all at once or one at a time.

## Compete
Compete runs the same task in several zones at once, each in its own copy of your files, and lets you compare the results. Use it when you want the best of a few tries, then keep the winner. For one message in an open chat, press the sliders button in the message box and switch on Allow sub-agents, then Compete, or type /agents compete. It needs a project folder and a test command.

## Goals
A goal is work that takes days, on a git folder or not. Open Goals in the sidebar, describe what should be true when it's done, and give a test command and a spending cap. A lead writes the plan, workers build each item on its own branch, and an item is merged into the goal branch only when your tests pass. Rate, tick or comment on the cards; the lead reads them at each check-in. It never pushes: when a code goal is done, **Merge into main** on its page brings the work into the branch it started from (or leaves your folder alone if it can't merge cleanly), or merge the goal branch yourself. A part that couldn't finish says why and has **Try again**, also after the goal ended. **Looks good to all** clears the results waiting for you, with Undo. Cancelling keeps the work.

A goal that looks stuck says why on its page, and in the list and on home. If something outside it is in the way (the provider, a plan limit, a full disk, a moved folder), it waits and goes on by itself. If only you can fix it, it stops and asks one question; a goal waiting for you is marked in the sidebar. **Check in now** has the lead look at once.

A goal can also be research, writing or planning (a trip, a purchase): pick "Research, writing or planning", say what you want and, if you like, a finish line. Workers do each item with the zone's tools, every result goes on the goal's board with its sources, and the lead ends the goal only when the results meet your finish line.

## Plans
For a big task, ask the zone to plan first. A plan is a list of steps you can read, edit and approve before anything changes. Steps run one by one and tick off as they finish. Stop pauses the plan; Continue picks it up where it stopped.

## Automations
An automation starts a run by itself: at a set time (once, every day, on certain days or every so many minutes), when a file lands in a folder, a webhook is called, when new email arrives (IMAP), or on a Gmail message or a Google Calendar event. Open Automations from the button at the bottom of the sidebar, the command palette or Settings > Automations; pick when, a zone and a prompt. Schedules are here too, and so are the clocks of your goals.

A set time is the computer's own, also when you set it from a phone in another time zone (the next run there shows in the phone's time). On the night clocks go forward, a time that doesn't exist runs an hour later; on the night they go back, it runs once. Notes the app writes into chats and histories use a 24-hour clock and English day names.

The switch on a row pauses it and starts it again; **Run now** runs it at once; "…" has Edit, Run history and Delete. To change when a goal checks in, edit its row here.

Each run is a new chat, or with a time or a folder goes into a chat you pick under Where. Runs use the zone's normal tools and approvals, with the shell sandbox on, and only while MultiZone is open on the computer.

A step can stop and ask you before it carries on: answer under "Waiting for you". A step can also run a second zone, ask you, or run only if the last answer says so; a failed step retries by itself, and a daily spending limit pauses the automation. In the history, a failed run has **Try again** and a skipped one **Run it**. A model that says nothing for 10 minutes is asked once more and then the run fails; change the time in Settings > Runs > When a model goes quiet (your own chats are never cut off).

An automation can start from a new GitHub issue or pull request. Gmail and Calendar need one setup step, once: make a Google client of type Desktop app, choose its downloaded file in Settings > Connections, Gmail & Calendar ("First, make a Google client" lists the five steps) and press Connect Google. A run can also propose a Gmail draft, a GitHub comment or a GitHub label: it waits for you, shows exactly what goes where, and only Approve makes it. A draft stays in your Gmail Drafts; nothing is ever sent. Drafts are off until you tick "Let zones draft Gmail, each draft for your approval" under Google and connect again. GitHub uses the token of a GitHub automation watching that repository.

Runs from automations and goals take turns on a model: Settings > Providers > (a provider) > Requests at once sets how many it takes together (blank: one for a local model; 0: no limit), and a waiting run says Waiting for that provider.

## Boards
A board is a free canvas for drawing, notes, shapes and PDFs. Make one from the sidebar (New board). Tools run along the bottom (tap one for its flyout) and colour and style are on the right; choose what shows in Settings > Boards > Panels, with pen and touch options on the same page. Send a board to a chat as a picture, and agents can look at a board themselves.

Hold the pen, a finger or the right button still for a short menu of tools and colours, slide to one and let go. Put every panel away with Ctrl + \ and back with the same keys. One finger draws until you use a pen, then it moves the board; two fingers always move and zoom.

## Sidebar
Recent lists your chats and boards together, newest first. A pencil marks a board, and a small coloured square a chat that is in a project. Projects lists what is in each project, and Boards shows a picture of every board. The sidebar stays on the one you picked. Keep a chat or a board at the top with Pin to the top in its menu (right-click, ⋯, or press and hold). The search button finds chats and boards, and has the tag filter beside it. Help is at the bottom of the list in Settings.

## Tabs
**Ctrl+Shift+T** (Cmd+Shift+T on a Mac) opens the tab you closed last where it was, and pressing it again the one before. Drag a tab to a pane's edge to split it in half.

## Delete and undo
Delete a chat or a project from its menu. A notice with **Undo** stays for almost a minute: it brings the chat back with its tab, its messages and what you had half typed, and a project deleted with its chats comes back whole. Deleting a chat deletes its attached files too, unless something else still uses them. To only put something away, use Archive. The Undo on an agent's file changes is another thing: it puts files back, and asks first if a file changed since.

## Locked chats and passwords
Lock a chat from its menu in the sidebar (**Lock chat…**), with one app password for all locked chats or a password of its own. While locked and closed, its messages, title and files are encrypted on disk and hidden from search and Everything. **Lock now** closes it again; it also closes after a while without use (Settings > Data, Lock again after) and at a restart.

Forgot a password? The app password opens every chat locked since you set it, even one with its own. Otherwise it can't be recovered, and the chat can't be opened or deleted. **Remove lock…** and the app password are set at the computer, in the app's own window.

A goal the chat leads shows as Locked goal and waits; it goes on when you unlock the chat in that window or remove the lock (unlocking on a phone or in a browser only opens it there). What automations did in the chat is hidden too.

Deleting a locked chat needs it open or its password, also removes what it saved to memory, and asks about study sets made from it. A copy already on your phone stays readable there.

## Meeting notebook
Record a meeting, or bring in an audio file, and get the transcript with who said what, a summary, the decisions and the to-dos on a board. Start one from the sidebar (the notebook button at the top of the sidebar), the command palette (New notebook), or on a board: Add, New notebook. It is a card you drag by its head and size by its corner.

Ask everyone before you record; a red dot shows while it records, and with the card out of sight a small Recording, the time and Stop stays at the corner. When it is done, slide along its strip to see who said what at each moment, and press to play from there. Its arrow opens it: the transcript, notes, to-dos and readings, and a search. It transcribes on this computer's whisper (download a model in Settings > Dictation) unless you pick a provider under Notebook transcription.

Speakers start as Speaker 1, Speaker 2: tap one to give the name, and it changes everywhere. Tap a line to hear that moment.

Each to-do becomes a reminder (on its day at 9:00, or the next morning) that notifies here and on a synced phone. In the card's … menu, Delete the audio frees the space and keeps the notes, and Put on the board lays the write-up out on pages of its own. Taking the card off the board keeps the recording: Add, A notebook, puts it back.

At the bench, type a reading (pH 7.2, 14.3 V) or add a photo; each is stamped with its moment. A number read off a photo waits for you to press OK or type over it, then goes in the readings table and chart on the board and in the write-up; tap a reading to hear that moment. A board can hold several notebooks. The send icon on a to-do makes it a schedule or runs an automation with its text. A phone on its own sends its recording to your computer to be transcribed there.

## Plan limits
When a plan's usage limit is reached, the chat says when it will carry on, and then asks the model to go on, also after a restart. **Run now** tries at once, **Cancel** ends the wait, and so does **Regenerate** or **Resume**. A helper that waits has an hourglass on its row, and its lead's chat says until when, with **Open** and **Cancel**. To have another model answer instead, set **If provider fails, use** in the zone editor under More options; the chat says who answered, and can switch back at once. Goals and automations wait for the limit too.

## Sub-agents
A zone can start helper agents for parts of a job. Under Settings > Runs > Sub-agents you choose Automatic (they start when useful, faster but uses more of your quota) or Only when I ask (type /agents to allow them for a message). Each helper shows as its own row under the chat.

## Phone and pairing
The Android app works on its own with its own models, or as a remote for your computer: the switch is Settings > Phone & remote > Connect to my computer. On its own, the phone keeps its chats and boards and copies them with a paired computer whenever they can reach each other, with what you attached; files a chat made on the computer stay there (Sync with my computer, same page: **Sync chats**, and **Sync now**; deleting something on one deletes it on the other, boards too big to sync are named there, and if the computer goes back to an earlier copy the phone asks before giving it the newer chats back); it has no files, shell or automations.

Hosted MCP servers (a web address) work there too: add one in Settings > MCP, paste its access token, then tick its tools in a zone. One that starts a program needs the computer, and says so.

To drive your computer: on the computer open Settings > Phone & remote, show the pairing code, and enter or scan it on the phone. They must be on the same network, or both on Tailscale.

On a phone, Enter starts a new line and the button sends. With the screen off, a chat that is working keeps going and shows a notification.

## Web app
Use MultiZone in a browser on your laptop or tablet, with your chats, files and tools, while everything still runs on this computer.

Both devices need Tailscale, signed in to the same account. On the computer open Settings > Phone & remote and switch on Tailscale HTTPS under Web app over Tailscale. It shows an https address ending in .ts.net: open it in the other device's browser, choose Get a code, and type the code the computer shows (Pair a device must be waiting there first).

Because the address is https, the microphone, the copy buttons and installing it as an app work. Only your own Tailscale devices can reach it, never the public internet, and a browser left unused for 30 days is signed out. Switching it off, or quitting MultiZone, takes the address away. If Tailscale says HTTPS certificates are off, turn them on in the Tailscale admin console under DNS.

## Local models
Any server that speaks the OpenAI style API works: Ollama, LM Studio, oMLX and others. The first screen finds the ones running on your computer by itself, and Settings > Connections finds them later. For one on another computer, add it in Settings > Providers with its address (for example http://localhost:11434/v1) and a key if it needs one. On a phone use the computer's network or Tailscale address, not localhost. Pictures go to a model as pictures when its own model list says it can see them; you can override this per model.

## Models and keys
To add a service such as OpenAI, OpenRouter or Anthropic, make an API key on its website, then paste it in Settings > Connections: MultiZone knows most keys by how they start, and picks the service. For another address, use Settings > Providers. A key that is refused says so there: paste a new one, and check it belongs to that service.

## Files in a chat
Attach a file with the paperclip in the message box, or drag or paste it in. Pictures, PDFs, spreadsheets and text files are read with your message. To have a chat work on a whole folder, make a project with that folder.

## Projects
A project keeps chats about one thing together, and can point them at a folder. Open Projects in the sidebar, press New project, give it a name and, if its chats should read and change files, choose a folder. On its page, write what the project is under New chats, and every new chat in it starts out knowing that.

## Memory
A memory is a fact chats keep, like how you want your answers. Tell a chat to remember something, or add one in Settings > Memory. One you add there goes to every chat until you move it to a project. Edit or delete them on the same page.

## Skills
A skill is a page of instructions for one kind of task, such as how you write release notes. Make one in Settings > Skills with a name, when to use it, and the instructions. A zone with the Skills tool picks it up when a message fits, or type / and its name in the message box.

## Tool servers
A tool server (MCP server) gives zones more tools, such as your notes or an issue tracker. Add one in Settings > Connections by pasting its address or command, or pick one in Settings > MCP. Then choose which zones get its tools: a chat can use them only through a zone that has them. One that starts a program waits for your yes first (see MCP approval).

## Import
Bring your history in from ChatGPT, Claude.ai, Claude Code and Codex exports: Settings > Data > Import chats. Chats arrive as normal chats you can search and continue. Importing a newer ChatGPT or Claude export adds only the new messages. A whole settings export comes in on the same page (Import settings…); a zone file comes in under Zones, then Add zones.

## Backups and moving
Settings > Data > Settings backup & transfer: **Export settings…** saves providers, zones, skills, MCP servers, memories and preferences in one file, without chats, and **Import settings…** says what it will add and replace before you press it. Keys and tokens go in only if you tick Include keys and tokens. To keep chats as files, switch on **Keep each chat as a Markdown file** on the same page. A paired phone can copy your chats too (see Phone and pairing), but deleting on one deletes on the other, so it is not a backup.

## Everything
Everything searches your chats, boards, memories and project files at once, and answers a question with numbered sources you can open. It also lists the decisions and to-dos it found in your chats.

Open it from the command palette, the sidebar search or a pane's menu. Locked chats are never in it; leave a chat out from its menu in the sidebar (Include in Everything), or a project out in Settings > Knowledge > Everything, where you can also tick a mailbox to search its mail.

The People & topics tab lists who and what keeps coming up, each with a page of their decisions, to-dos and chats. For searching by meaning, pick a model on this computer or your network there; without one it searches by words.

## The agent's browser
Turn on Use a browser in a zone's tools and the agent can open pages, read, click and type, in a fresh browser profile with none of your logins, deleted when it closes. It works hidden: there is no window on your screen until you or the agent opens one.

Watch it in the Browser pane. To use it yourself, press Open window there or on a browser step in the chat: the same pages open in a real window, still signed in, for your mouse, keyboard, pen and touch, and the agent waits. An agent that needs you, say to sign in, can open the window itself and says why.

Press Hand back when you are done and the agent looks again; closing the window hands back too, and loses nothing. With the window open and the agent working, clicking or typing in it takes the browser back. Take over here (or a click on the picture) does the same without a window, also from a phone. From a phone or another computer, the window opens on the computer running MultiZone.

Goals and automations ask before they open a window, unless the zone allows it. The agent never sees what you type while you have the browser.

Sending a form, signing in or paying asks you first unless you allow it in Settings > Approvals. It needs Chrome, Edge, Chromium or Brave installed; pick another program in Settings > Runs > Agent browser, where a zone's kept sign-in profile can also be wiped.

## Shell sandbox
On a Mac, commands the agent runs can be fenced: they can use the network and read your files, but write only in the project folder, folders added to the chat, temp folders and tool caches. By default the fence is on for unattended runs (automations and other scheduled runs, goals, compete); set it in Settings > Runs > Shell sandbox, or per zone.

They can't read places where keys and passwords are saved (~/.ssh, ~/.aws, other tools' sign-ins, keychains, browser profiles); ssh and git still work through the ssh agent. If a command needs one, add that place in Settings > Runs > Shell sandbox, "Places with keys that agents may open". A blocked write shows a line under the command; add the folder to the chat or turn the sandbox off for that zone.

To let one zone write in more folders, edit the zone (Zones, then the zone, Behaviour) and add them under "Folders sandboxed commands may write in". A folder is kept by its real path; if a link is put in its place later, it stops counting.

## Places with saved keys
Agents' own file tools keep out of the same places as sandboxed commands: ~/.ssh, ~/.aws, other tools' sign-ins, keychains and browser profiles.

In a chat you are in, an agent that wants to read, write, move, copy or delete a file there asks you first, on the usual approval card, and your yes is for that one time. In a run nobody watches, or one with the shell sandbox on, it is refused and told which place to ask you about. A file you added to the chat yourself opens without asking; a folder does not stand for the keys in it. File names stay visible, and ssh's config, known_hosts and public keys and a project's own .env can be read as before.

To let agents open one place every time, add it in Settings > Runs > Shell sandbox under "Places with keys that agents may open". An agent also needs your yes to give itself more folders: a folder for a chat, a folder sandboxed commands may write in, or your home folder or a place with keys as a project's, goal's or zone's folder.

Tests that goals, compete and project checks run follow the shell sandbox too, and when it stopped one the result says so. Your own git hooks don't run for the commits and worktrees the app itself makes for a goal or compete; they do for git commands an agent runs. A command in an ordinary chat is not held by this: set Shell sandbox to Always for that.

## Secrets
Save a token or password once in Settings > Secrets, and an agent can use it without ever seeing it. The agent writes <secret:NAME> (say, <secret:GITHUB_TOKEN>) in a command, code it runs, an HTTP request, a terminal or an MCP tool, and the real value is filled in only when the tool runs. Results, the chat, exports and logs show <secret:NAME> instead of the value.

A zone can use only the secrets ticked for it in the zone editor ("Secrets this zone may use"); none are ticked until you tick them. A zone without access is told plainly that the call didn't run, and a guest in a shared chat never gets a value.

On a Mac, values are kept in the keychain, elsewhere in the app's database; once saved they can be replaced but never shown. A tool can still leak a value it changes first (for example by reversing or hashing it), so tick a secret only for zones you trust with it.

## MCP approval
An MCP server of type stdio runs a program on your computer, so MultiZone starts it only for the exact command you approved. A new server (added by hand, imported, from a pack or from a project's .mcp.json) waits, and a banner at the top says "MCP server ... will not start until you approve the command." Press Review, read the command, its arguments and the names of its environment variables on the page that opens, and press Approve this command.

Change the command, an argument or an environment value later and it asks again, so nothing new can run behind your back. Servers you had before this existed are approved as they are.

Web servers (http or sse) start nothing here and need no approval. Until you approve, the agent is told the server is waiting and carries on without its tools.

If a server later changes what one of its tools says it does, that tool asks before it runs, even if you always allow the server, until you look at the change in Settings > MCP and press That's fine. A goal can't ask you, so it goes on without that tool until then.

## Live sharing
Share a chat or a board with people on your network or Tailscale: they open a link in a browser, with nothing to install, and see it live. Guests can type and the agent answers in the room; on a board everyone sees each other's cursors, and you can make a guest view-only.

A shared chat only gets web search, the time, charts and diagrams, never files, commands, the agent's browser or your memories. All guests of a share together have one daily spending limit, so one guest can use it up for everyone: raise it or remove them in the Share dialog.

Start from Share in a chat's header, a board's people icon, a pane menu or the command palette (Share this chat). In the Share dialog, Public link, for friends without Tailscale, is off until you tick it and uses Tailscale Funnel; stopping the share closes it. Only you can start a share or make it public or wider; an agent can stop or narrow one. The guest tools and the daily cap are in Settings > Phone & remote > Live sharing.

Locking a chat shuts guests out. Which tools guests may use is set in Settings > Phone & remote > Live sharing, and per zone in the zone editor under "Tools for guests in a shared chat".

Someone else running MultiZone can join your shared board from their app instead of a browser: they paste the link into Join a shared board in the command palette or a board's right-click menu (on the home screen: Board, then Join with a link). The board opens as a tab, live with yours, and their own agent (Ask my agent beside it, on their own models) can draw on it. Ask the host's agent on the toolbar sends a question to your agent instead, in your board's chat, on your models and under your daily cap; the answer streams into their panel, and a cap, view-only or busy refusal is said plainly. Your guest limits still apply to them.

When you stop sharing, they keep a read-only copy. Pictures they add go through your picture limit (4 MB), the board stays live after they restart the app, and Leave on the board's toolbar removes their copy. If the host can't be reached while you draw, the board says Offline and keeps your changes, sending them (merged with the host's) when it is back, even after you restart the app. When a share you joined ends, its board turns read-only (changes you made while offline go into the copy); Make an editable copy (on its toolbar or right-click menu) makes a board of your own from it, with no link to the host.

## Packs
A pack is one file holding zones, skills, MCP servers, saved runs and boards, to send to a friend.

Make or install one from the command palette (Share or install a pack), Settings > Data > Packs, a zone's menu, or a board's menu (Share as a pack). Set a GitHub repo as your library in Settings > Data > Packs > Library: its packs show in the zone library and say Update available when they change.

An update changes the pack's boards and automations where they are, shows you what changes first, and asks about any you changed yourself.

Keys and passwords are taken out; the friend fills them in. Before installing you see every item, and a warning for anything that runs a program here. A pack can't loosen your approval rules or the shell sandbox: what would is left out, the warning says so, and you can switch it on in the zone. The same goes for a single zone from a file or a link; a zone you save to your own library keeps its rules.

## Tools on demand
Heavy tools (the browser, terminals, charts, boards, schedules, Google, site crawl) are sent to the model as one line each until it asks for them, so every request is smaller and cheaper. Nothing for you to do: the agent loads a group when it needs it. To send every tool in full, turn off Settings > Runs > Tools on demand.

A zone with many MCP tools lists them by name and loads the ones the agent searches for, once their descriptions get large. Change it per zone under the zone's tools: Load MCP tools on demand (Automatic, Always or Off).

## Archive
Put a finished chat or project out of the way without deleting it: **Archive** in its menu, on the project's page, or in the command palette for the open chat. Undo is in the notice.

It leaves the sidebar, home and the lists you pick from, and keeps everything: messages, files, memories and boards. An archived project takes its chats with it, and its automations keep running.

Search still finds it, marked Archived, and Everything > Filter > Show: Archived lists them all. Open one and press **Bring back**, or just send a message. An automation or goal that posts into an archived chat brings the chat back; if its project is archived, the project stays archived.

What each project cost is in Settings > Usage, under By project.

## Look and layout
Settings > Appearance has the colours, the **Start-up animation** (Still, Swarm, Meet, Unfold, Tiles or None; a click or a key skips it) and **Panes**. The sidebar and the side column keep their width when you resize the window, and the chats and boards in the middle give way: drag a divider to set another width, double-click it for the usual one, or choose under Panes to have them grow and shrink with the window.

## Search and shortcuts
Search chats finds a chat by its name or by any words in it. The command palette (Ctrl or Cmd + K) runs any action by typing its name. Keyboard shortcuts lists the keys.

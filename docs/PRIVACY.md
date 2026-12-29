# Privacy — MultiZone

*Checked against the code on 22 December 2026.*

MultiZone has no account, no telemetry, no analytics and no crash reporting.
The author runs no server, so nothing you do reaches them.

It does talk to other computers: the ones you set it up to talk to, and a few
cases listed below that happen without asking. This page lists each one and how
to turn it off.

---

## What is stored, and where

On a computer, in the app's data folder:

- macOS: `~/Library/Application Support/com.multizone.desktop`
- Windows: `%APPDATA%\com.multizone.desktop`
- Linux: `~/.local/share/com.multizone.desktop`

| What | Where in that folder |
| --- | --- |
| Chats, zones, projects, boards, memory, schedules, settings, usage and search indexes | `multizone.db` |
| Attachments | `attachments` |
| Command results too long to show whole, kept with their chat and deleted with it | `multizone-chat-outputs` |
| Copies of files taken before the agent changes them | `checkpoints` |
| Meeting recordings | `notebooks` |
| Cookies and history of the browser the agent uses | `browser-profiles` |
| Downloaded dictation models, and OCR models you add | `whisper`, `ocr_models` |
| Zones you saved to your library, and model sizes | `zone_library`, `models-dev.json`, `context-windows.json` |

Also outside it:

- The window's own storage keeps unsent drafts, the layout and how the app looks.
- Installed builds write a log (`multizone.log`, and `multizone_crash.txt` after a
  crash) in the system's temporary folder. It is not sent anywhere.
- Files you export, or that the agent writes, are where you or it put them.

On a phone, everything is in the app's private storage, and Android's cloud
backup is switched off for it.

**Keys.** Provider API keys are stored **in plain text** in `multizone.db`, not
encrypted and not in your system's keychain. So is the token for the app's API.
Anyone, or any program, that can read your user folder can read them. Your saved
secrets and the sign-ins for Google, mail, GitHub and joined boards are in the
Keychain on macOS, and in `multizone.db` in plain text everywhere else. If macOS does not let the app read
one (it asks again after an update), the app says so and leaves it where it is.
Chats you lock are encrypted.

**Removing it.** Settings → Data can reset the database, which deletes it, the
attachments and the saved command results. To remove the rest, delete the folder above, the log files and, on
macOS, the `MultiZone` entries in Keychain Access.

---

## What happens without you asking

**The update check.** A few seconds after it starts, the desktop app reads one
small file from GitHub to see if there is a newer version. The request says
nothing about you; GitHub sees your IP address, as any website would. If GitHub
refuses it, the app asks again with a read-only token that is the same in every
copy. **Turn it off:** Settings → Data → Updates → *Check for updates*. The phone app does
not check.

**The first screen** looks for model servers already running on this computer,
such as Ollama and LM Studio, by trying their usual ports. It asks only this
computer (127.0.0.1), and stops once a model is connected. The phone app does not
look.

**Opening a chat** may ask that chat's provider for its list of models, to learn
how much the model can hold, and keeps the answer: at most once a day, or once an
hour for a server on this computer or your local network. For a provider on the
internet, if neither it nor the app's copy knows the size, the app downloads a public list from `models.dev`, at most once a week.
It never does that for a provider on this computer or your local network.
Nothing from your chats is in either request. There is no switch for this; with
no provider set up, neither happens.

**Fonts.** Inter comes with the app, so a fresh install asks nobody for fonts. If
you pick another font, it is downloaded from Google Fonts when the app starts,
and Google sees your IP address and the font's name. **Turn it off:** Settings →
Appearance → Font and text size (under Advanced) → Font → *Default (Inter)*.

**Pictures in answers.** If an answer or a note links to a picture on the web,
showing it loads it from that site, so the site learns your IP address and the
address in the link. A web page or mail a model read can ask it to put words from
your chat into that address. **Change it:** Settings → Appearance → *Pictures
from the web in answers*: *Ask first* shows a box with the site's name and
fetches nothing until you press *Show*; *Never* fetches nothing. It covers
diagrams, boards, HTML file previews and exports too. Pictures on this computer
and in a chat's own files always show. A model cannot change this setting.
Links are only opened when you press them. People who join a chat or board you
share never load web pictures.

---

## What leaves when you use it

### Models

A message to a cloud model sends that provider the conversation, the
instructions, attachments and tool results. **That includes your files once a
tool has read them.** The app's own helper requests, such as naming or
shortening a chat, go there too. If you gave a zone a fallback zone, a turn can
go to the fallback's provider when the first one stops answering. A model running
on your own computer keeps all of this there. A provider that is a command-line
program, such as Claude Code, sends to its own company.

**Turn it off:** remove the provider, or use a local one.

Some turns run when you are not there: schedules, automations, goals, and a turn
that carries on by itself after a provider's usage limit resets. Closing the
window leaves the app running in the tray. **Turn them off:** Settings →
Automations; stop or delete the goal.

### Tools

| Tool | What is sent, and to whom |
| --- | --- |
| Web search | The search words, to your SearXNG server if you set one. Otherwise, or if it fails, to Yandex, DuckDuckGo, Bing, Brave, Yahoo and Ecosia, two at a time until one answers (the one that last answered is asked first), then to Wikipedia, Hacker News (Algolia) and Stack Overflow |
| Reading web pages | An ordinary page request, looking like a browser, to the site |
| HTTP requests | Whatever the model puts in the request, to the address it names |
| The agent's browser | What a browser sends to the sites it visits. Screenshots go to your model's provider |
| Commands and code | Anything a command can reach on the network |
| MCP servers | The tool's arguments, and the sign-in you gave, to that server. A server that runs on your computer is a program that can send what it likes |

**A search query is a disclosure:** if it holds words from your files, the search
engine has them. **Turn it off:** remove the tool from the zone; switch the MCP
server off in Settings → MCP. New MCP servers wait for your yes.

### Voice and meetings

Dictation and meeting transcription send the audio to the provider you picked, or
keep it on this computer with a local model. Speech sends the text to your speech
provider; with none set, your system's own voice reads it, and some system voices
work online. **Turn it off:** Settings → Dictation and Settings → Speech.

### Downloads you press

- *Download and use* for dictation on this computer gets whisper.cpp from GitHub
  and a model from Hugging Face.
- An update you accept is downloaded from GitHub.
- Importing a zone from a web address, an install link, or a pack library reads
  from the address or GitHub repository you gave.

### Search of your own documents and memory

The knowledge base sends your documents' text to the embedding provider you pick;
with a cloud one, that text leaves. The second brain only uses models on your own
computer.

### Gmail, Calendar, mail and other automations

Nothing here runs until you connect it. Google is reached with your own Google
client, to read mail and calendar, and to create drafts only if you allow that.
A mail account, a calendar address or a GitHub repository is checked while its
automation is on; a GitHub one can post comments or labels if you set it to. A
mail source for the second brain reads that mailbox onto your computer. **Turn it
off:** switch off the automation, or disconnect the account (Settings →
Connections).

### Webhooks

A webhook lets something else start an automation. It works only while the app's
API is on, and answers only this computer, your local network and Tailscale
unless you turn on its **public link**, which opens it to the internet through
Tailscale Funnel. Off by default; Settings → Automations.

### Sharing and public links

A chat or board you share can be read, and joined, by whoever has the link and
code, on your network or Tailscale. A **public link** puts it on the internet
through Tailscale Funnel; it is off by default. What guests ask goes to your
provider, and they can use only web search and charts, or less. **Turn it off:**
stop sharing in the chat's or board's share window. Joining someone else's board
sends your name and your changes to their computer.

### The API, and using it from your phone or browser

The app's API is off by default. Turned on, it listens to this computer only.
The network option opens it to your local network, over plain HTTP that is **not
encrypted**, and announces the app's name there; Tailscale gives an encrypted
address. Pairing a phone may search your local network for your computer.
**Turn it off:** Settings → API, and Settings → Phone & remote.

**The phone as a window onto your computer** keeps the chats on the computer.

**The phone used on its own** keeps its own chats and keys and talks to the
providers you give it. If you also pair it with your computer, the two copy to
each other: chats with the pictures and files you added to them, tags, memories,
plans, boards, pins, reminders and goals. What stays where it is: files a chat
made on the computer, locked chats, keys, providers, zones, projects, notebooks,
study sets, settings, and a board's sound recordings and earlier versions.
**Turn it off:** *Sync* in Settings → Phone & remote.

---

## Changes

This page is part of the app's source, and its history is public. Questions or a
correction: open an issue on the repository.

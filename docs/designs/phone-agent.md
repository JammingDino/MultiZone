# The phone as an agent

*22 Dec 2026, T166. Design only, for your yes. Nothing is built, and nothing here has run on a phone. It covers the phone **on its own** ([PHONE_STANDALONE.md](../PHONE_STANDALONE.md)). A phone connected to your computer already has the computer's tools.*

## What you get

1. **Files.** The agent reads, writes, edits and searches files on the phone, asks before it changes anything, and you can undo it.
2. **Ask my computer.** From a phone chat it hands a job to your computer ("run the tests and tell me"), and the answer comes back to that chat.
3. **Your folders.** You pick a folder (Documents, Camera, a synced notes folder) and the agent works in it.
4. **Small scripts.** It writes and runs code in a sealed box on the phone, with no signal needed. JavaScript first, then Python.
5. **Git.** It copies a repository to the phone, fixes something, and opens a pull request.
6. **Real commands, if you want them.** With the free Termux app installed, it can run real shell commands on the phone.

## The main finding

**Android won't let an app like ours run programs it downloads, but almost everything you'd want has an allowed route.**

- Files are easy.
- Android ships a sealed place to run JavaScript and WebAssembly, so scripts need no engine from us.
- Git works as a library, with no command line.
- **MultiZone should not run a shell of its own.** Android does allow the phone's basic shell, but it would run *as MultiZone*, so any command could open the database that holds your provider keys. On the Mac a sandbox stops that ([SANDBOX.md](../SANDBOX.md)); Android gives us no equivalent for a shell.
- Termux is a separate app, so Android itself keeps its commands away from MultiZone's files. That makes it the right place for real commands.

## A day with it

**Fix a typo in a repo, on the bus** (steps 1 and 5)
> **You:** The readme of my notes repo says "recieve". Fix it.
> **Agent:** Found it twice in `README.md`. *[card: the two changed lines · Allow · Refuse]*
> **You:** Allow.
> **Agent:** Saved on a new branch, `fix-readme-typo`. *[card: Send to GitHub and open a pull request? · Allow · Refuse]*

**Tidy the names of a folder of photos** (step 3)
> **You:** *[Add folder → Camera → Trip]* Name these by date and place, like "2026-12-14 Lake 01".
> **Agent:** 84 photos. The place isn't in 6 of them, so I left those out. *[one card: 78 old → new names, scroll to check · Rename 78 · Refuse]*
> *[after: "78 renamed · Undo"]*

**Run a small script over a CSV** (step 4)
> **You:** *[shares bank.csv to MultiZone]* What did I spend per month, without rent?
> **Agent:** *[card: a 14-line script · reads bank.csv · no internet]* Here's the table and a chart. I saved `per-month.csv` in Phone files.

**Ask the computer at home** (step 2)
> **You:** Ask my computer to run the tests on the app project and tell me.
> **Agent:** *[card: "To your computer, project App: run the test suite and report failures." · Send · Edit · Refuse]*
> *[card changes: Waiting for your computer → Working, 3 min → Done]*
> **Agent:** 2 of 812 failed, both in the date code. Want me to ask it to fix them?

## What Android really allows

We build for Android 16 (target level 36) and support Android 7 and later. Statements are from the makers' own pages unless marked as our reading or an estimate.

### Files

| Route | What it reaches | Limits |
|---|---|---|
| **The app's own folder** | Anything we put there. No permission needed. Private from other apps, and encrypted by Android 10 and later | Deleted if you uninstall the app ([Android](https://developer.android.com/training/data-storage/app-specific)) |
| **Folders you pick** (recommended) | Everything inside the folder, and nothing outside it. The permission can be kept after a restart | Android 11+ refuses the top of the storage, the top of an SD card, **the Download folder**, and `Android/data`. Access is lost if the folder is moved or deleted. Google warns it slows down over many files, and gives no figures ([Android](https://developer.android.com/training/data-storage/shared/documents-files)) |
| **"All files" access** | All shared storage, by ordinary paths, so our file tools would work almost unchanged | You switch it on in system settings. Still not other apps' private folders. Google Play allows it only for apps whose core job needs it, such as file managers ([Android](https://developer.android.com/training/data-storage/manage-all-files)). We ship from GitHub, so that rule doesn't bind us, but it would block a move to Play |

### Commands

| Route | Allowed? |
|---|---|
| Running a program from the app's own data | **No**, for apps built for Android 10 or later ([Android](https://developer.android.com/about/versions/10/behavior-changes-10)). Android's security rules leave a side door through the system's program loader, put there [for Chrome's crash reporter](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/untrusted_app_all.te). We should not build on it: it is watched, and could close |
| Programs shipped inside the APK | **Yes** ([the rule](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te)). They must be unpacked at install, which our build doesn't do today. They'd run as MultiZone, with the same key problem as a shell |
| The phone's own shell and about 200 small tools (`grep`, `sed`, `sort`; no git, Python or Node) | **Yes** ([list](https://android.googlesource.com/platform/system/core/+/refs/heads/main/shell_and_utilities/README.md)), but as MultiZone, so it could read our keys. Not used |
| **Termux** | **Yes, with your permission.** It stays built for Android 9's rules ([its build file](https://github.com/termux/termux-app/blob/master/gradle.properties)), so it can run what it downloads: git, Python, Node, ssh. Another app can send it a command once you grant that permission and set `allow-external-apps=true` in Termux. It returns at most 100 KB of text ([Termux](https://github.com/termux/termux-app/wiki/RUN_COMMAND-Intent)). Termux warns that Android 12+ may kill it when it is busy or starts many programs ([Termux](https://github.com/termux/termux-app#readme)) |
| Android's built-in Linux machine | **No.** Only apps that come with the phone may start one ([Android source](https://android.googlesource.com/platform/packages/modules/Virtualization/+/refs/heads/main/libs/framework-virtualization/README.md)) |

### Code in a sealed box

| Engine | Sealed off from our data? | Adds to the APK | Verdict |
|---|---|---|---|
| **Android's [JavaScriptEngine](https://developer.android.com/develop/ui/views/layout/webapps/jsengine)** (JavaScript and WebAssembly) | **Yes.** A separate process that sees only what we pass in ([reference](https://developer.android.com/reference/androidx/javascriptengine/JavaScriptSandbox)). Its memory can be capped, and if a script crashes it the app carries on | Under 0.2 MB (estimate): the engine is the phone's own WebView | **Use this.** Android 8+ with a recent WebView; we check, and say so if it's missing |
| **Python as WebAssembly** ([Pyodide](https://pyodide.org/en/stable/project/about.html), MPL-2.0) | Yes, run inside the box above | About 7-9 MB, once (the core download is 6.8 MB) | **Second.** Needs a trial: Pyodide targets browsers and Node, not this box. Fallback: a hidden WebView with the network off |
| Python's official Android build | **No.** It runs inside our own process ([Python](https://docs.python.org/3/using/android.html)) | About 21 MB for each processor type | No |
| [wasmi](https://crates.io/crates/wasmi), [QuickJS](https://crates.io/crates/rquickjs) or [Boa](https://crates.io/crates/boa_engine) in Rust (all free licences) | Only by the engine's own care, inside our process | 1-5 MB for each processor type (estimate) | Not needed; a fallback for phones without the box |
| [Wasmtime](https://docs.wasmtime.dev/stability-tiers.html) in Rust (Apache-2.0) | As above | Larger | No: Android is its lowest support level, with no automatic tests |
| The app's own WebView | **No.** It holds the app's window and its line to the backend | 0 | Never run agent code there |

Compiling code as it runs is not a problem: Android's rules [allow it for apps](https://android.googlesource.com/platform/system/sepolicy/+/refs/heads/main/private/app.te). Memory: we'd cap a JavaScript run at 128 MB. Python's use is not measured; we'd start at a 256 MB cap.

### Git

- **[git2](https://crates.io/crates/git2)** (libgit2; its licence [lets any app link it](https://github.com/libgit2/libgit2#license)) can copy, commit and send. We'd plug our existing secure connection into it ([it allows this](https://docs.rs/git2/latest/git2/transport/trait.SmartSubtransport.html)) rather than ship OpenSSL. About 1-2 MB for each processor type (estimate).
- **[gix](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md)**, all Rust, **can't send changes yet**. Worth a second look later.
- **Sign-in:** a GitHub token limited to the repositories you choose ([GitHub](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens)). GitHub's [enter-a-code sign-in](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps) is nicer, but you would have to register an app with GitHub. It can come later.

### Long runs with the screen off

- The kind of background service we use gets **6 hours in any 24**; opening the app resets the count ([Android](https://developer.android.com/develop/background-work/services/fgs/timeout)).
- **Our service doesn't handle that limit today.** Android then stops the app with an error. The code only lets go of its wake lock after 5 hours. This is from reading `KeepAliveService.kt`, not from a test. Step 0 fixes it.
- A new background run can't normally start while the app is out of sight ([Android](https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start)).
- A phone left lying still loses its network except in short windows ([Android](https://developer.android.com/training/monitoring-device-state/doze-standby)). Regular background checks run at most every 15 minutes ([Android](https://developer.android.com/develop/background-work/background-tasks/persistent/getting-started/define-work)), and later than that on a sleeping phone.
- So long work belongs on the computer. The phone is for jobs of minutes.

### Two dates to watch

- **2027: apps from outside Google Play.** Android will ask developers to verify themselves, worldwide, for apps installed on certified phones. There is a free account for up to 50 devices, with no government ID, and an "advanced" route for unverified apps ([Android](https://developer.android.com/developer-verification), [small account](https://developer.android.com/developer-verification/guides/limited-distribution)). MultiZone's APK needs one of these, whatever we decide here.
- **When we build for Android 17,** finding and reaching your computer on Wi-Fi needs a new permission ([Android](https://developer.android.com/privacy-and-security/local-network-permission)). Building for Android 16, as now, is unaffected.

## How it works for you

**Where files live.** A folder called **Phone files** inside the app, shown in the Files tab that the phone hides today. It also appears in Android's own Files app, so you can move things in and out. Sharing a file to MultiZone can put it there. A folder you pick shows beside it with its own name and a remove button.

**Approvals.** The same rules and cards as on the computer:

| The agent wants to | On the phone |
|---|---|
| Read or search Phone files or a picked folder | Goes ahead (your "read" rule) |
| Write, edit, rename or move | Asks, showing the change. "Allow edits in this folder for this chat" is one tap |
| Delete | Asks every time |
| Run a script | Asks the first time in a chat. The card shows the code and the files it may read |
| Write what a script made | Counts as a write, so it asks as one. A script can't touch your files itself |
| Hand a job to the computer | **Asks every time**, with the exact words |
| Send to GitHub | Asks every time. A new branch and a pull request by default; it can never overwrite history there |
| Run a Termux command | Asks every time, or follows your allow and deny lists for commands |

**Undo.** The same checkpoints, kept to 512 MB and 30 days as on the computer. Two changes are needed:
- A rename is recorded as a rename. Today undo keeps a full copy of each moved file, so 200 photos of 4 MB would take 800 MB and push out older undo.
- Undo in a picked folder first checks that the file is still the one the agent left. If you changed it since, it says so and leaves it alone.

Not undoable: anything sent to GitHub, done on the computer, or done in Termux. The card says so.

**Locked chats.** A locked chat can use files and scripts. Files it writes are ordinary files and are *not* locked with it, and the first write says so. It can't hand jobs to the computer, because the words would leave the phone.

**Saved keys.** Scripts get none, and have no internet to send them over. The GitHub token is sealed with [Android's keystore](https://developer.android.com/privacy-and-security/keystore) and used only by the git tools, never shown to the model. Provider keys sit in the app's private database today; step 1 seals those the same way.

**Synced chats.** The chat syncs as now. **Files, picked folders and undo stay on the phone.** On the computer those steps read "on your phone", with no Undo button, and an agent carrying on there is told that those files aren't on that machine.

**Everything over the API**, as elsewhere: files, picked folders, jobs and settings. The one exception is picking a folder or granting a permission, which Android requires a person to do.

## Handing a job to the computer

1. The agent writes the job in plain words, names one of the computer's projects, and can attach files (up to 25 MB each).
2. You see the exact text and press **Send**. A web page the agent has read can't send one by itself.
3. It becomes an ordinary chat on the computer, "From your phone: …", in that project, under the computer's own rules. It syncs back, so you can read every step later.
4. If the computer needs a yes, the question appears on the phone, marked **On your computer**.
5. The answer lands in the phone chat, and files it made go to Phone files.

| When the computer is | What happens |
|---|---|
| On and reachable | Starts at once |
| Asleep, on the same Wi-Fi | The phone sends the existing wake signal, then waits up to a minute. Wake-on-LAN must be switched on in that computer |
| Asleep or off, and you're away | It can't be woken: that signal doesn't leave the home network. The card says "Waiting for your computer", and you can edit or cancel it |
| Back later | The job starts the next time the phone reaches it. **After 24 hours it asks you again** instead of starting, so an old job never surprises you |
| Lost halfway | "Lost touch at 14:05." The next contact shows what really happened. A job is never run twice: each has its own number, and the computer remembers it |

**Hearing that it's done.** The phone stays connected for up to 10 minutes. After that it checks about every 15 minutes, and less often when it lies still. An instant notice would need Google's push service with a server in the middle, which goes against "nothing through a third party", so it isn't planned.

**An honest limit.** Jobs from the phone run with commands fenced to the project on a Mac. On Windows, only commands in WSL are fenced. Ordinary Windows commands ask you instead.

## What stays on the computer

Builds and test suites, terminals, the agent's browser, goals, schedules and automations, local models, folder indexing, servers that start a program, Claude Code and Codex, and controlling the app itself. From the phone you reach all of these by **asking the computer**.

## What an agent must never reach on the phone

- MultiZone's own files: database, keys, the computer's pairing token, logs, the window's storage. On the phone the rule is "only Phone files and picked folders", not a list of banned files.
- Other apps and their data, messages, contacts, calls, location, camera or microphone. We ask Android for none of these for agents.
- Tapping or reading the screen in other apps.
- The internet from inside a script.
- Any folder you haven't picked, or one you've removed.
- The computer, except through a job you sent.
- Its own permissions: it can't approve itself, pick a folder, or change these rules.

## The steps

Each step is useful by itself and can be the last one. Hours are for one worker. The share of a week uses about 1% an hour, as in recent rounds; some earlier work came out nearer 0.4%.

| Step | What you can do after it | Hours | Share of a week | APK size |
|---|---|---|---|---|
| **0. Make room** | A smaller download, and no crash on long background work | 2-3 | 2-3% | **about 69 MB smaller** |
| **1. Phone files** | Read, write, edit, search and undo; share files in and out | 9-11 | 9-11% | under 0.2 MB |
| **2. Ask my computer** | Jobs, waiting, wake, questions and answers on the phone | 11-14 | 11-14% | about 0.3 MB |
| **3. Your folders** | Pick folders; many renames on one card | 10-13 | 10-13% | under 0.1 MB |
| **4a. JavaScript** | Scripts over your files, with no signal needed | 8-10 | 8-10% | under 0.2 MB |
| **4b. Python** | The same, in Python | 5-7 | 5-7% | 7-9 MB |
| **5. Git** | Copy, branch, commit, send, pull request | 14-18 | 14-18% | 2-4 MB |
| **6. Termux** | Real commands, if you install it | 7-9 | 7-9% | under 0.1 MB |
| **All** | | **66-85** | **66-85%** | **still about 55 MB smaller than now** |

Steps 3, 4a and 5 need step 1, and 4b needs 4a. Step 2's file attachments also need step 1. Sizes are estimates except step 0, which was measured on the 0.23.10 APK: it is 200 MB, because leftover debugging names were never stripped from its two libraries (111 to 76 MB, and 86 to 53 MB). The cost is less readable crash reports, so we keep the names beside each release.

### How each step is built, what could go wrong, and how to test it

**0. Make room.** Strip the two libraries at build time. Answer Android's 6-hour signal: stop tidily and post "Paused: open MultiZone to carry on".
- *Risk:* low.
- *Without a handset:* check the APK's size in CI. On an emulator, Android has commands that shorten the 6 hours to a minute.
- *Needs a real phone:* that the update installs over the old app.

**1. Phone files.** The existing file tools, pointed at one folder. `needs_computer` stops listing them on a phone, and the allowed folders become exactly that list.
- *Risk:* a path trick reaching the database. The same hostile-path tests as on the computer, run against the phone's rule.
- *Without a handset:* a debug build with `MULTIZONE_PHONE=1` on the Mac runs the same code; the layout is checked at 390 px.
- *Needs a real phone:* the folder showing in Android's Files app, the keyboard over the editor.

**2. Ask my computer.** One new tool, a waiting list on the phone, and a small job route on the computer that remembers job numbers for good (today a repeated message is only spotted for 10 minutes).
- *Risk:* a job running twice, or a stale one starting. Covered by the job number and the 24-hour rule. It works with one computer, the paired one.
- *Without a handset:* two instances on the Mac, as phone sync was tested. Stop one mid-job, drop replies, change the clock.
- *Needs a real phone:* notices from a pocket, waking the computer, Tailscale.

**3. Your folders.** A small Kotlin part lists, reads, writes, renames and deletes through Android's picker permission. For an edit, the file is copied into the app, changed by the existing tool, checked against the original, and written back. Renames happen in place, without copying.
- *Risk:* slow on thousands of files, so listings are kept and searches capped with a clear message. A write cut off halfway is put back from undo's copy. Cloud folders may refuse some actions.
- *Without a handset:* a stand-in folder on the Mac that can be made slow, full or changed underneath; then the real picker on an emulator.
- *Needs a real phone:* speed on your camera folder, an SD card.

**4a and 4b. Scripts.** `execute_code` gains a phone runner: named files go in; printed text and new files come out. 30 seconds by default, and Stop really stops it.
- *Risk:* old WebViews lack parts of this, so we check and say so. Python may not run in the box; the first hour of 4b is that trial, and it stops there if both routes fail.
- *Without a handset:* the same wrapper under Node on the Mac; the box itself on an emulator.
- *Needs a real phone:* memory and heat on a big CSV.

**5. Git.** `git_clone`, `git_status`, `git_diff`, `git_commit` and `git_send` as tools, working in Phone files. Recent history only by default, with a size warning before a big download. It won't work inside picked folders, since the library needs ordinary paths.
- *Risk:* the largest new dependency, and written in C. libgit2 2.0 came out on 19 Dec 2026, so start on the version before it. Conflicts are shown and handed to the computer rather than half-solved.
- *Without a handset:* a local git server on the Mac for every case, including refusals and dropped connections.
- *Needs a real phone:* one real fix over mobile data.

**6. Termux.** Off until you turn it on. A setup page walks you through the two switches and tests them. Files are shared by picking Termux's folder, as in step 3.
- *Risk:* it depends on another project's app. Commands there can reach the internet and everything Termux can.
- *Without a handset:* Termux on an emulator.
- *Needs a real phone:* whether your phone's maker kills it in the background.

**An emulator matters most.** This Mac has Android's build tools but no emulator, so today everything specific to Android waits for your phone.

## Decisions for you

1. **Build order: 0, 1, 2, then stop for you to try it, then 3, 4, 5, 6?** *Recommended: yes.* Files and "ask my computer" cover most of a day, about 22-28 hours together. It's the roadmap's order, with your own folders moved after the computer.
2. **Folders you pick, or "all files" access?** *Recommended: folders you pick.* Android itself then keeps the agent out of everything else. The price is no Download folder and slower big searches. "All files" could be an extra switch later if that annoys you.
3. **Should the agent always ask before it sends a job to the computer, with no "always allow"?** *Recommended: yes.* The phone reads web pages, and the computer can run anything.
4. **Real commands through Termux as an optional last step, and never a shell inside MultiZone?** *Recommended: yes.* It's the only route that keeps commands away from your keys.
5. **May I install Android's emulator on the Mac mini?** *Recommended: yes.* A few GB of disk (81 GB is free; exact size not checked). It lets workers test folders, scripts and background limits without your phone.

## Not confirmed

- How fast picked folders are with thousands of files. Google gives a warning, not numbers.
- Whether Pyodide runs inside Android's script box, and how much memory it takes.
- The added sizes marked as estimates.
- The 6-hour crash, which comes from reading our code against Android's page.
- How hard your phone's maker is on background apps. That needs the phone's model and a real test.

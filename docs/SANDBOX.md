# Agent sandbox

## Places with saved keys are shut to sandboxed commands (22 Dec 2026, w1, T157)

A sandboxed command could write only in the project, but it could read `~/.ssh` and `~/.aws`, and it has the network. Now `bash`, `execute_code` and terminals in a sandboxed run can't open the places where other programs keep keys, passwords and sign-ins. One list, [secret_places.rs](../src-tauri/src/secret_places.rs); the agent browser's uploads and `file:` pages use it too.

- **The places.** Keys: `~/.ssh`, `~/.gnupg`, `~/.password-store`, the `age` and `sops` keys. Cloud and hosting: `~/.aws`, `~/.azure`, `~/.config/gcloud`, `~/.kube`, `~/.docker/config.json`, Podman's and Helm's sign-ins, Terraform, Vault, Databricks, Snowflake, Oracle, Aliyun, DigitalOcean, Hetzner, Fly, Netlify, Vercel, Wrangler, Supabase, Railway, Stripe, rclone, s3cmd, boto, the 1Password command line. Code hosting: `~/.git-credentials`, `gh`, `glab`, `hub`, `~/.netrc`. Package registries: `~/.npmrc`, `~/.yarnrc.yml`, pnpm's, `~/.pypirc`, pip's, Poetry's, uv's, Cargo's `credentials`, RubyGems, Composer, Maven's `settings.xml`, Gradle's `gradle.properties`, NuGet. Databases, data sets and AI tools: `~/.pgpass`, MySQL's, Kaggle, Hugging Face, Codex, Claude Code, Gemini, Copilot. `~/Library/Keychains`, and the profiles of Safari, Chrome, Chromium, Brave, Edge, Arc, Vivaldi, Opera, Firefox, Zen, LibreWolf and Orion. Also wherever `AWS_SHARED_CREDENTIALS_FILE`, `KUBECONFIG`, `CARGO_HOME`, `XDG_CONFIG_HOME` and the like point.
- **What stays readable.** The names and dates of the files; in `~/.ssh` the `config`, `config.d`, `known_hosts` and `*.pub` files; in `~/.gnupg` the public keyring and settings. So ssh and git work through the ssh agent. A project's own `.env` and `.npmrc` are the project's.
- **How a file is recognised.** Seatbelt goes by the real path, so a symbolic link, `..`, another letter case, `/System/Volumes/Data/…` and `/.vol/…` end at the same rule. A place that is itself a link, or holds links (a dotfiles folder), has the far end shut too. The folders above can't be moved, or copied whole with `clonefile`, which asks about the folder and not the files in it. **That last hole was in the protection of MultiZone's own database too, and is closed there as well.** While a key has a second name on disk (a hard link), sandboxed commands don't run and say which file it is.
- **Allowing one place.** Settings → Runs → Shell sandbox → "Places with keys that commands may read", or `PATCH /api/settings/app_settings` with `{"sandboxReadAllow": ["~/.ssh/id_ed25519"]}` (the whole list). An entry is a place on the list or something in one, never wider. It is for the whole app, stays on this computer (never exported or imported), and counts from the next message, and in terminals opened after it.
- **Agents can't allow it.** `app_control` may shorten the list, not add to it. Nor may it turn the sandbox down: the app's `shellSandbox`, a zone's `shell_sandbox`, a goal's `sandboxed: false`, and the same through a settings import or a pack.
- **What the agent and you see.** `sandbox_blocked` names the file and what to allow (`sandbox_allow_place`), and the card says it. Some tools hide the reason and only say they aren't signed in (git over https, `aws`, npm, `gh`, ssh): those results say it may be the sandbox.
- **What works differently in sandboxed runs.** Git over https to a private repository, when the sign-in is in the keychain, `gh` or `~/.git-credentials`; an ssh key that is not in the agent; `gh`, `aws`, `gcloud`, `kubectl`, `docker` sign-ins; private package registries. `npm` and `pip` skip a shut `~/.npmrc` or `pip.conf` without a word, so a registry address set there is skipped too, and they use the public one.
- **Windows and Linux.** Native shells there have no fence, so nothing is shut: a sandboxed run says `"sandbox": "unavailable"` and that it could read saved keys. A list of forbidden words in the command would not be a fence (a script reads what it likes), so there is none. `wsl_exec` has a real one: in its private view of the disk each place in the Linux home is covered, a file by an unreadable one and a folder by one holding only what stays readable. A hard link is not caught there. Not run on Windows.
- **What this can't stop.** Commands outside the sandbox, which is every ordinary chat unless Settings → Runs → Shell sandbox is **Always** (the default is unattended runs only). Keys kept somewhere else (an `IdentityFile` in another folder, a key in the project), in environment variables, or in `~/.gitconfig` and shell start files. Another program doing the reading: Docker, AppleScript, a job handed to `launchd`; the fence on writes has the same limit. The `read` tool, in a folder added to the chat. MCP servers and the Claude and Codex CLIs. A hard link to a browser's file, or to one deeper than the top of a place.
- **Checked.** Real sandboxed commands on macOS 15.3 against a made-up home: 24 secret files refused and 18 ordinary ones read, 25 other ways of naming, moving or copying one, one place allowed at a time, all three tools, signing through a real ssh agent with the key file shut. By hand with a made-up home and its files shut: `npm install`, `pip install`, `uv pip install`, `cargo publish --dry-run`, `git ls-remote` over https, and over ssh to a server on this Mac through the agent (without it: refused, with the key named). Live with the mock provider on a made-up home: refused, then read after allowing `~/.aws` in Settings, then refused again once taken back; an agent's four tries to allow or switch off were refused. The WSL script's choices with a stand-in for `mount`. Not checked: Windows, `gpg`, the keychain itself, a real cloud command line.

## MultiZone's own key files are off limits to agents (15 Dec 2026, w2, for 0.23.9)

An agent could `read` the app's database, or `settings-backup.json`, and find your provider keys in it. Now its tools refuse, and say why and what to do instead (`app_read` for settings and chats, or ask you).

- **Which files.** The database (with its `-wal`, `-shm` and copies beside it), `settings-backup.json`, every profile's own of both, the log and crash file (a failed request quotes its address, which can hold a key), the agent browser's profiles, and the window's own storage. One list, [own_data.rs](../src-tauri/src/own_data.rs). The rest of the data folder (attachments, plans, skills, worktrees, goal and compete folders) works as before.
- **Which ways in.** The file tools (read, search, list, write, edit, copy, move, delete, attach), what is read on an agent's behalf (checkpoints, diffs, proposals, skills, instructions, knowledge, compete copies), any path handed to the app's own API through `app_read` and `app_control`, the agent browser's uploads and `file:` pages (those also refuse the usual credential files, such as `~/.ssh`), and on macOS every sandboxed command.
- **How a file is recognised.** By what it is, not how it is spelled: `..`, a symbolic link, a hard link to the database, another letter case, `/System/Volumes/Data/…` and `/.vol/…` all end at the same file. The shell sandbox can only shut files by name, so while one of them has a second name on disk (a hard link made outside the app) sandboxed `bash`, `execute_code` and terminals don't run at all and say which file to unlink (19 Dec: such a link read the database through the sandbox, and so did `/.vol/…` whenever the system had last opened the file by that name).
- **What this can't stop.** A shell outside the sandbox runs with your rights and can read anything you can, these files included. That is `bash`, `execute_code` and terminals in an ordinary chat (the sandbox's default is unattended runs only), all of them on Windows and Linux, a `wsl_exec` outside the sandbox, MCP servers, and the Claude and Codex CLIs. Set Settings → Runs → Shell sandbox to **always** on macOS to close the first. A copy made earlier by such a shell is just a file, and so is a hard link to an older `settings-backup.json` (or, on Windows, to any of them).
- **Checked.** Unit tests for every file tool and spelling, and real sandboxed commands on macOS. Live with the mock provider: 67 attempts (13 spellings through `read`, `copy_file` and sandboxed `bash`, plus move, delete, write, edit, `grep`, attach, Python, `app_control` and `file:` pages) with the app's folder added to the chat, and a canary key in the database never came back; ordinary files, attachments, local pages and `app_read` still worked. Not checked: Windows and Linux.
- **Unchanged.** Where keys are stored, what `settings-backup.json` holds, your own window, scripts with the API token, paired devices, backup, restore and settings import.

## Terminals, WSL and folder allowances (12 Dec 2026, w3)

Phase 1 finished on top of the section below.

- **`terminal_start` is fenced too.** An agent's terminal, opened in a sandboxed run, starts its shell under the same Seatbelt profile as `bash`, so everything typed into it later (`terminal_write`) stays inside it. The setting is the same (app `shellSandbox`, zone `shell_sandbox`, the run's `sandbox`), decided when the terminal starts. Terminals you open in the panel are never sandboxed, and neither is a terminal the agent started in an unsandboxed run.
- **`wsl_exec` (Windows).** Under a sandboxed run each WSL shell starts as root in a private mount namespace (`unshare --mount`), where every Windows drive (`/mnt/c`, …) is an empty read-only folder except the project folder, which is mounted back at the same path and stays writable; the Windows interop socket (`/run/WSL`) is hidden so `cmd.exe` and `powershell.exe` can't be run from inside, and the shell is then dropped to your own user with no new privileges. A write to a hidden drive says "Read-only file system" and gets the same blocked note. Files inside Linux itself (`~`, `/tmp`) are not fenced. Switching the setting on or off starts a new shell. Native Windows `bash` and PowerShell stay policy-only. A `terminal_start` with `shell: "wsl"` is not wrapped.
- **Which tools were fenced.** A sandboxed result carries `sandbox_tools` (on macOS `bash`, `execute_code`, `terminal_start`; on Windows `wsl_exec`). The badge's tooltip lists them, and the app log has a line "shell sandbox on for chat …: wrapped …" each turn.
- **A refused write says where and how to allow it.** The result's `sandbox_blocked` names the path that was refused, and the folder to allow (`sandbox_allow_folder`; none when that would be your home folder or wider), and tells the agent to ask you. The agent is told to pass it on, so a scheduled run's answer says why a build stopped (not seen on a real build). The card shows the same line.
- **Allow a folder for a zone.** `POST /api/zones/:id/sandbox-allow` with `{"path": "/Volumes/data/out"}` adds an absolute folder to that zone's sandboxed runs (`remove: true` takes it back; the root, your home folder and anything wider are refused); it answers `{zoneId, allowed}`. It is stored as zone `toolConfig.shell_sandbox_allow`, so `POST /api/zones` can set the list too. The zone editor has it too (13 Dec, w2): Behaviour → "Folders sandboxed commands may write in", a list with Add (a full path, or Browse) and a remove button.
- **Checked.** Unit tests: the profile with an allowed folder, the blocked message and folder choice, editing the list (duplicates, relative, too wide), the WSL command line and path mapping. A real sandboxed terminal on macOS: write in the project and in an allowed folder worked, a write elsewhere was refused with the message, an unsandboxed terminal was unchanged. Live on `ww3` (see the RELEASE_PLAN entry).
- **Not checked.** The whole WSL fence: nothing ran on Windows (assumptions: WSL2, `unshare`, `setpriv`, `getent` in the distro, `wsl.exe -u root` allowed without a password, which is the WSL default); if the setup fails the shell errors rather than running unfenced.

## What was built (12 Dec 2026, w2)

Phase 1 of [computer use](designs/computer-use.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md): macOS first, network on, on by default for unattended runs.

- **What it does.** On macOS, `bash` and `execute_code` run under `/usr/bin/sandbox-exec` with a Seatbelt profile ([sandbox.rs](../src-tauri/src/sandbox.rs)). A sandboxed command can read anything but MultiZone's own key files and places with saved keys (above) and use the network, and can write only in:
  - the project folder (and, for a git worktree, its `.git/worktrees/<name>` and the main repository's `.git`, so `git commit` works);
  - folders added to the chat (the file tools' grants);
  - the temp folders (`/private/tmp` and the per-user `/var/folders/…` folder, which holds `T` and `C`), and `/dev`;
  - tool caches: `~/.cargo`, `~/.rustup`, `~/.npm`, `~/.node-gyp`, `~/.cache`, `~/.yarn`, `~/.pnpm-store`, `~/.bun`, `~/.gradle`, `~/.m2`, `~/go/pkg`, `~/Library/Caches`, `~/Library/pnpm`, and whatever `CARGO_HOME`, `RUSTUP_HOME`, `npm_config_cache`, `XDG_CACHE_HOME`, `GRADLE_USER_HOME` point at.
  
  Everything else in `$HOME` (dotfiles, other projects, Documents) is read-only to it. Children inherit the sandbox, so a compiler a build starts stays inside. `execute_code` runs from the project folder when sandboxed (unsandboxed it runs where it always did).
- **When it is on.** The run's own switch, else the zone's, else the app's:
  - app setting `shellSandbox`: `unattended` (default), `always` or `off` (Settings → Runs → Shell sandbox; `PATCH /api/settings/app_settings`);
  - zone `toolConfig.shell_sandbox`: the same three values; no key follows the app (Zones → Behaviour → Sandbox shell commands; `POST /api/zones`);
  - `sandbox: true|false` on `POST /api/chats/:id/messages` for that turn.
  
  "Unattended" means scheduled runs, compete candidates and their reviewer, and sub-agents of a sandboxed run. A sub-agent of an ordinary chat, a perspective or consult zone, and a usage-limit continue follow the turn they belong to. An API `?wait=true` send is not counted as unattended (the benchmark harness uses it); pass `sandbox: true` for it. Goals (the lead's plan and check-ins, and every worker; a goal's `sandboxed: false` turns it off for that goal) and triggered runs set the same flag (`TurnOverride::autonomous`), so they count as unattended too (integration, 12 Dec).
- **What the model sees.** A sandboxed result carries `"sandbox": "on"`. A refused write ("Operation not permitted" in the output) adds `sandbox_blocked`: where it may write, that it can read and use the network, not to try to get round it, and to ask the user to add the folder to the chat or turn the sandbox off for the zone. On Windows and Linux nothing is fenced; a run that asked for the sandbox says `"sandbox": "unavailable"` with a note that it ran with the user's normal rights. `execute_code`'s description no longer says "sandboxed".
- **What the user sees.** A "sandboxed" badge on the command's card (or "not sandboxed: not available on this OS"), and a line under the output when a write was blocked.
- **Checked.** Unit tests (decision order, profile contents, escaping, home not writable, granted folders, worktree git dirs, the blocked note). Real sandboxed runs in `cargo test` on macOS: write and `git commit` in the project, `cargo init && cargo build`, `npm test`, while `touch ~/…` and a write to another folder fail; `execute_code` likewise. Live on `ww2` with the mock: an ordinary chat ran unsandboxed, `sandbox: true` and a zone set to `always` were sandboxed (home write refused, project write kept), a scheduled run was sandboxed by default, and `sandbox: false` beat the zone.
- **Not built / not checked.** (`terminal_*` and `wsl_exec` followed on 12 Dec, w3, above.) Reading `~/.ssh`, `~/.aws` and the like has been blocked since T157 (above). Approvals don't yet treat sandboxed shell as safe to auto-approve. Linux and Windows sandboxes. Not checked: a sub-agent or compete run live, a large real build (Tauri, Android) under it, the Settings and zone switches on screen.

---

*The design below is from 10 Dec and kept for the reasoning.*


*10 Dec 2026, w2. Design only; nothing is built. Deferred since 2 Dec ([RELEASE_PLAN](RELEASE_PLAN.md), "Deferred (decided 2 Dec): a sandbox for agent shell and code runs"). That entry holds no wording from you beyond "deferred", so the questions at the end are the real asks.*

## What runs commands today

Everything below starts a process with your full user rights. The only brakes are the approval policy ([approvals.rs](../src-tauri/src/approvals.rs): ask, or allow/deny by command prefix) and the working directory, which is where a command starts, not a fence.

| Runs commands | Where | Note |
|---|---|---|
| `bash` | [tools/shell.rs](../src-tauri/src/tools/shell.rs) | The main one. Own process group, timeout, Stop. |
| `execute_code` | [tools/code_exec.rs](../src-tauri/src/tools/code_exec.rs) | Its description says "sandboxed subprocess". It is not: same rights as `bash`. Fix the wording whatever you decide. |
| `terminal_*` | [tools/terminal.rs](../src-tauri/src/tools/terminal.rs) | Long-lived shells. |
| `wsl_exec` | [tools/wsl.rs](../src-tauri/src/tools/wsl.rs) | Windows only; Linux, but with the Windows drives mounted writable. |
| MCP stdio servers | [mcp/mod.rs](../src-tauri/src/mcp/mod.rs) | `npx` and friends, trusted by what you installed. |
| Claude / Codex CLI runs | [llm/cli.rs](../src-tauri/src/llm/cli.rs) | Codex already runs read-only-sandboxed by its own flag; Claude has its own permission model. Out of scope: they confine themselves. |

## What a sandbox would protect against

1. A wrong or hijacked command (a web page or file the agent read says "run this") deleting or overwriting files outside the project: `rm -rf ~`, `git clean` in the wrong place, editing `~/.zshrc`.
2. Reading secrets the project does not need: `~/.ssh`, `~/.aws`, browser profiles, other projects.
3. Long unattended runs (overnight, compete, plan mode) where no one is there to click Approve. Today the choice is "ask every time" or "allow and hope".

It would **not** stop: data leaving over the network (unless the network is cut, which breaks most work), a command that does damage inside the project folder (git and checkpoints cover that), or an MCP server.

## Options

| Option | macOS | Linux | Windows |
|---|---|---|---|
| **A. Policy only** (today's allow/deny lists, plus a deny list of paths in the command text) | yes | yes | yes |
| **B. OS file-and-process confinement** | `sandbox-exec` with a Seatbelt profile | `bubblewrap`, or Landlock (kernel 5.13+) | restricted token plus job object; AppContainer is the strict form |
| **C. Container or VM** | Docker/Colima/Apple `container` | Docker/Podman | Docker Desktop or WSL2 |

**A. Policy only.** Text matching cannot see `sh -c "$(curl ...)"`, a script that does the deletion, or `python -c`. It reduces accidents; it is not a boundary. Already built. Effort for the path deny list: about 3 h.

**B. macOS, Seatbelt.** Wrap the shell as `sandbox-exec -p <profile> sh -c ...`: reads allowed broadly, writes allowed only in the working directory, the system temp folder and the tool caches (`~/.cargo`, `~/.npm`, `~/.cache`, `~/Library/Caches`, `target/`, `node_modules`), reads of `~/.ssh` and similar denied, network on. Apple marks `sandbox-exec` deprecated but it still ships and is what other agent tools use on macOS (Codex CLI uses Seatbelt; Claude Code's own sandbox does too). Children inherit it, so a build that spawns a compiler stays confined. Breaks: tools that write outside the allowed set (a first `brew`, `xcodebuild` into DerivedData, `git` global config writes), things that need the keychain (git credential helper, `gh auth`), Docker socket access. Each is fixed by adding a path, and a denied write names the path in the error, which the agent can report. About 2 days for `bash` plus `execute_code` plus `terminal`, with tests.

**B. Linux.** `bwrap` mounts the filesystem read-only with the project and temp writable, optionally unshares the network. Needs `bwrap` installed (not shipped; I may not install software, and users may lack it), and user namespaces enabled (Ubuntu 24.04 restricts them by default). Landlock needs no helper and works for file rules only, from our own process before exec, but not on older kernels. Same breakage list as macOS. About 2 days, after macOS, and no Linux machine here to check it on.

**B. Windows.** Job objects only limit resources and kill children; they do not stop file access. A restricted token or AppContainer does confine files and network, but the child then cannot read most of the system, so compilers, Node and Python installs and anything under `Program Files` need explicit grants one by one. This is the hardest of the three: about a week, and I cannot test it here. Cheaper and real: make `wsl_exec` the sandboxed route (mount only the project, not `/mnt/c`), and say in the docs that native Windows `bash` is policy-only.

**C. Container or VM.** The only real boundary for network and the whole filesystem, and the right answer for "run untrusted agent output". But the project must be mounted in, the toolchain must exist inside the image (a Rust, Node, Python and Android build image is large), file ownership and watcher events are awkward on macOS, and it needs Docker or similar installed and running. Builds and `npm install` work but slowly on first run. About 2 weeks to do well, and a bad fit for a trusted-circle desktop app as a default. Worth keeping as an opt-in later (a zone that runs "in this image").

## Recommendation

Do **B on macOS for `bash` first**, as an opt-in zone setting that defaults to off, and add the path deny list from A. Leave Linux, Windows and containers until the macOS version has been used for a week and you know which paths it needs.

First small step (about 1 day): a zone and global setting `shellSandbox`: `off` (today, the default) or `workspace` (Seatbelt: write only in the working directory, temp and tool caches; secrets folders unreadable; network on), settable over the API like everything else, the profile shown in Settings, and a denied write shown to the agent as "blocked by the sandbox: <path>, ask the user to allow it". With `workspace` on, the approval policy can treat shell as auto-approved for that zone, which is the real gain for overnight runs. Then `execute_code` and `terminal` the same way. Meanwhile, correct the `execute_code` description now so it stops saying "sandboxed".

## Your call

1. **Your call:** is a macOS-only first version fine, with Linux and Windows to follow only if you want them? (Windows would be policy-only plus the WSL route for a long while.)
2. **Your call:** opt-in per zone and off by default, or on by default for compete, plan-run and scheduled runs (the unattended ones) with an off switch?
3. **Your call:** network stays on in the sandbox (builds and installs work), or should a zone be able to turn it off (offline test runs, no exfiltration, but `npm install` fails)?
4. **Your call:** should I fix the `execute_code` wording to "not sandboxed" now, ahead of any of this?
5. **Your call:** is a container option ever wanted, or is the Seatbelt level enough for the circle you ship to?

Not checked: that `sandbox-exec` still works on this macOS version for a build like `cargo build` (a short spike would show which paths it needs), Landlock and bubblewrap behaviour on a real Linux box, anything on Windows.

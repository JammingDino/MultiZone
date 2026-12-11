# Computer use in a sandbox

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes. Phase 1 is the shell sandbox deferred since 2 Dec and designed in [SANDBOX.md](../SANDBOX.md) (10 Dec, unanswered).*

## What you get

- **Shell commands fenced to the project** (phase 1). An agent can only write inside its folder, temp and tool caches, and can't read `~/.ssh` or `~/.aws`. Overnight runs can then run shell without asking, because `rm -rf ~` can't land.
- **An agent with its own browser** (phase 2). It opens pages in a throwaway browser profile with none of your logins, clicks, types, scrolls and reads. You watch it live in a pane and can take over.
- **Every step on record.** Each action is a tool step with a screenshot, so a run can be replayed and checked.
- **Later, a whole desktop** (phase 3): a disposable Linux machine (container or VM) for GUI apps, deleted when the run ends.

## How it fits what exists

Reused:
- **Approvals** (`approvals.rs`: ask, or allow/deny by command prefix). A sandboxed zone can auto-approve shell.
- **The commands that run things**: `bash`, `execute_code`, `terminal_*` (`tools/shell.rs`, `code_exec.rs`, `terminal.rs`). The sandbox wraps them; nothing else changes.
- **Tool visuals** for screenshot steps, **attention panels** for "the agent wants you to take over", **checkpoints** for file changes inside the project.

New:
- **Phase 1:** a zone and app setting `shellSandbox`: `off` (today) or `workspace`. On macOS it wraps the command in `sandbox-exec` with a Seatbelt profile (the approach Codex CLI and Claude Code use). A blocked write reaches the agent as "blocked by the sandbox: <path>, ask the user to allow it". Set over the API, profile shown in Settings.
- **Phase 2:** browser tools (`browser_open`, `browser_look` for a screenshot plus the page text, `browser_click`, `browser_type`, `browser_key`, `browser_scroll`) driving your installed Chrome or Edge in a fresh temp profile over the DevTools protocol, launched inside the same sandbox. Page text first, screenshots when needed: text is far cheaper for the model.
- **Phase 3:** the same tools plus `desktop_*` against a container with a virtual screen, via Docker (installed on the Mac mini, not running; Apple's own `container` needs macOS 26, the Mac mini is on 15.3).

## Phases

1. **Shell sandbox on macOS** (about 1 week). `bash` first, then `execute_code` and `terminal`. Fix `execute_code`'s description now: it says "sandboxed" and is not.
2. **Browser in a throwaway profile** (about 2 weeks). Tools, live pane, take-over, steps with screenshots, ask-before-submit.
3. **Container desktop** (about 2-3 weeks). Opt-in; a 1-2 GB image downloaded once.
4. **Linux and Windows sandboxes** (about 1 week each, untested here). Windows stays policy-only, plus a WSL route that mounts only the project.

## Risks and costs

- **Web pages giving orders.** A page can tell the agent "now type the password". The browser has none of your logins or cookies, and the agent must ask before it submits a form, signs in or pays.
- **What the sandbox doesn't stop.** Data leaving over the network (network stays on, or builds break), damage inside the project folder (git and checkpoints cover that), MCP servers.
- **Apple.** `sandbox-exec` is marked deprecated but still ships; if it goes, phase 3's container is the fallback.
- **Money.** A screenshot is about 1-2k tokens; a 50-step browser task costs roughly $0.50-2 on a frontier model. Small local models are weak at it; a vision model is needed.
- **Disk.** Phase 3 images take 1-2 GB, and each run's container is deleted afterwards.
- **REQUIREMENTS.md** lists "a general web browser" as out of scope; phase 2 changes that line.

## Decisions for you

1. **Take SANDBOX.md's recommendations**: macOS first, network stays on, fix the `execute_code` wording now? *Recommended: yes.*
2. **Sandbox on by default for unattended runs** (goals, schedules, triggers, compete), off by default in ordinary chats, with a switch for each? *Recommended: yes.*
3. **Phase 2 uses your installed Chrome or Edge in a throwaway profile**, so no Docker is needed? *Recommended: yes.*
4. **The agent always asks before it submits a form, signs in or pays**, even in unattended runs? *Recommended: yes.*

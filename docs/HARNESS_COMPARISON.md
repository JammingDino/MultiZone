# Harness comparison — pi, opencode, MultiZone (September 2026)

What each harness sends to the model before the user says a word: the system
prompt and the default tool set. Sources read at HEAD on 2026-09-17:
`badlogic/pi-mono` (`packages/coding-agent/src/core/`), `anomalyco/opencode`
(`packages/opencode/src/{session,tool,agent}/`), and our
`src-tauri/src/{commands/messages/,tools/}`.

Figures for MultiZone were measured by building the actual tool list and
system snippets for three zone shapes in a test (bare zone prompt, no
project, no skills). Figures for the others are summed from their source
files. ~4 chars/token throughout.

## Per-turn baseline

| | pi (defaults) | opencode (build agent) | MultiZone: Code Companion | MultiZone: Code Team Lead |
|---|---|---|---|---|
| Tools offered | 4 (`read`, `bash`, `edit`, `write`) | ~12 (`bash`, `read`, `edit`, `write`, `glob`, `grep`, `task`, `todowrite`, `webfetch`, `websearch`*, `skill`, `question`) | **26** | **30** |
| Tool schema size | ~2.2k chars / ~0.55k tok | ~16k chars / ~4k tok | 22.0k chars / ~5.5k tok | 22.5k chars / ~5.6k tok |
| Harness system prompt | ~1.7k chars / ~0.4k tok | 8.6k chars / ~2.2k tok (`default.txt`; per-model variants 4–15k) | 2.2k chars / ~0.55k tok | 4.8k chars / ~1.2k tok |
| + user's own prompt | AGENTS.md if present | AGENTS.md if present | zone prompt (~1.4k chars for Code Companion) + AGENTS.md | zone prompt (~4k chars) |
| **Baseline total** | **~1k tok** | **~6.3k tok** | **~6.4k tok** | **~7.8k tok** |

\* `websearch` only when an Exa/Parallel key is configured.

The headline: our total is level with opencode's but the mix is inverted.
opencode spends its budget on a long behavioural prompt and a dozen tools;
we spend it on 26–30 tool schemas and keep the harness prompt short. pi
spends almost nothing and leans on the model already knowing how to code.

Our largest single schemas, Code Companion: `render_chart` 2.2k chars,
`draw_diagram` 1.5k, `smart_fetch` 1.4k, `create_skill` 1.3k,
`plot_function` 1.2k, `compact_context` 1.2k. Six tools a coding zone will
rarely call cost more than pi's entire request.

## System prompt: what each one says

### pi — `system-prompt.ts`
About 15 lines. One-sentence identity ("expert coding assistant operating
inside pi"), a one-line-per-tool list, a rules block that tools contribute to
("Use edit for precise changes…", "Use write only for new files…", "Be
concise", "Show file paths clearly"), a pointer to pi's own docs, project
context files, a skills list, and the cwd. Every section is wrapped in an XML
tag of its own name so an extension can replace one section and the
transcript can diff it (`diffSystemPromptSections`) — the prefix-cache
concern handled by making sections addressable rather than by ordering them.

No tone rules, no proactiveness rules, no git rules, no "never commit". pi's
position is that a frontier model does not need to be told these things.

### opencode — `session/prompt/*.txt` + `system.ts`
Claude Code's prompt, forked and then tuned per model family: `anthropic.txt`,
`gpt.txt`, `codex.txt`, `gemini.txt`, `kimi.txt`, `beast.txt` (GPT-4-era),
`meta.txt`, `trinity.txt`, `default.txt`. Selection by model id substring. All
of them carry: tone rules with worked `<example>` blocks (one-word answers
are best), proactiveness limits, "follow conventions / never assume a library
is available", "NEVER commit unless asked", tool-usage policy (batch
independent calls; prefer `Task` for open-ended search; prefer dedicated
tools over bash for file ops), and `file_path:line_number` references. The
Anthropic variant adds a "professional objectivity" section and pushes
`TodoWrite` hard ("Use these tools VERY frequently"). After the prompt:
an `<env>` block (cwd, worktree, git yes/no, platform, date), a verbose skills
list, and MCP server instructions.

Plan mode is a separate *agent* with edit permissions denied, plus a
synthetic reminder part appended to the user message (`reminders.ts`) rather
than a system-prompt section.

### MultiZone — `build_system_snippets`
Assembled from typed snippets, ordered most-stable-first for prefix caching:
zone prompt → project AGENTS.md → loop preamble (`continuity.rs`) → plan
mode / approved plan / plan offer → skills catalog → knowledge index → repo
map → project & tag context → leader roster → multi-zone identity → memories.

What we say that neither of them does:
- **The loop is explained.** "You are running in a loop… up to N times this
  turn. Never announce an action without taking it." Plus stall detection and
  a nudge when the model narrates instead of acting. Both competitors assume
  a model that keeps going; ours was written for local models that do not.
- **Plan offer** (1.1k chars, every tooled zone): when to call
  `enter_plan_mode` instead of writing a numbered list.
- **Leader preamble** (2.6k chars): the delegation protocol and roster.
- **Repo map**, **knowledge index**, **memories**: context neither competitor
  injects (opencode reads AGENTS.md; pi reads context files; neither has a
  memory store or a ranked symbol map).

What we do not say that opencode does, at length: tone and verbosity, don't
commit, don't add comments, check the library exists, run lint/typecheck
when done, batch tool calls. These live in our *zone prompts* instead
(Code Companion's seven "How you work" points cover the substance), which is
the right place for a product where the user authors the agent — but it means
a user-made zone with an empty prompt gets none of it.

## Tools, one by one

### Read
- **pi**: `read(path, offset?, limit?)`. Text truncated at 2000 lines / 50KB,
  images attached. Relative or absolute paths.
- **opencode**: `read(filePath, offset?, limit?)`. Absolute paths only. 2000
  lines default. Every line prefixed `N: ` so the model can quote line
  numbers; the edit tool's description then spends a paragraph explaining
  how to strip that prefix. Reads directories too. Images and PDFs attached.
- **ours**: `read_file(path, offset?, limit?, pages?, as_image?, as_text?)`.
  1200 lines default, 5000 max; reports total lines and the window so the
  model continues with `offset`. PDF handling is the most capable of the
  three (page images for vision models, text for the rest, page ranges). The
  vision-only options are withheld from text-only models.

### Edit
- **pi**: `edit(path, edits[{oldText,newText}])` — **multiple disjoint edits
  in one call**, each matched against the original file. Fewer round trips on
  a multi-hunk change than either of the other two.
- **opencode**: `edit(filePath, oldString, newString, replaceAll?)`.
  **Refuses to edit a file that has not been read this session** (enforced
  by the tool, not the prompt). GPT models get `apply_patch` instead.
- **ours**: `edit_file(path, old_text, new_text, replace_all?)`. Same shape as
  opencode; lenient whitespace matching when exact fails (neither competitor
  does this — it saves a retry on local models that reflow indentation).
  Read-before-edit is advice in the description, not enforced.

### Write
All three: create-or-overwrite, parents created. opencode's description
adds "NEVER proactively create documentation files (*.md)". Ours says use
`edit_file` for partial changes.

### Search
- **pi**: none by default. The rule "Use bash for file operations like ls, rg,
  find" is added to the prompt when grep/find/ls are off. They exist as
  opt-in tools.
- **opencode**: `glob` and `grep` (ripgrep), each ~600 chars, both pointing
  at `Task` for open-ended searches.
- **ours**: `find_files` and `search_file_text`, ~1k chars each, plus
  `list_directory` (nested JSON with a depth). Equivalent capability; twice
  the description.

### Shell
- **pi**: `bash(command, timeout?)`. Output truncated to the last 2000
  lines / 50KB; **full output saved to a temp file and the path returned**.
- **opencode**: `bash(command, timeout?, workdir?, description)`. Truncated
  and spilled to a truncation directory. Description carries OS/shell, a
  temp dir, "DO NOT use it for file operations", and a nine-line git/GitHub
  policy.
- **ours**: `run_command(command, shell?)`. **No output cap.** `cat` on a
  20MB log goes into context whole. `terminal_*` clips at 30k chars and WSL
  at 100k, but the plain shell tool does not. This is the one concrete
  correctness gap in the table.

### Delegation
- **pi**: none built in (extensions).
- **opencode**: `task(description, prompt, subagent_type, task_id?)`.
  Fresh context per call, resumable by id, background with notification.
  Agent types (`general`, `explore`) are permission profiles over the same
  tool set.
- **ours**: `spawn_subagent` / `send_subchat_message` / `collect_subagents` /
  `list_subchats` / `read_subchat` — five tools where opencode has one, but
  the sub-agent is a *zone* (its own model, prompt, temperature, toolset),
  which is the product's whole point. Plus `teamwork` (`claim_files`,
  `release_files`, `post_note`, `team_status`) for parallel edits on one
  tree, which neither competitor has at all.

### Progress and planning
- **pi**: nothing.
- **opencode**: `todowrite` — 2k-char description ending "When in doubt, use
  it", and the Anthropic prompt reinforcing it. Plan mode is a separate agent
  with writes denied.
- **ours**: `update_plan` (checklist) + `enter_plan_mode` / `draft_plan_step`
  / `exit_plan_mode` / `read_plan` (a plan the user edits and approves,
  which then becomes the task list) + the plan-offer preamble. More
  machinery than opencode; the approve-then-execute loop is a real feature
  they lack, but it is five tools and a preamble to express it.

### Ask the user
opencode `question` ≈ our `ask_user`. Same shape (options, custom answer,
"(Recommended)" convention). Ours is 1.5k chars, theirs 0.7k.

### Skills
All three: catalog in the system prompt, load-on-demand tool. opencode's
comment is worth stealing: models "ingest the information about skills a bit
better if we present a more verbose version in the system prompt and a less
verbose version in the tool description". Ours also has `create_skill` and
`update_skill` (2k chars between them) on every zone with skills.

### Web
- pi: none. opencode: `webfetch`, `websearch` (Exa). Ours: `smart_search`,
  `smart_fetch`, `smart_crawl`, `http_request`.

### Memory
Only ours (`save_memory` / `read_memory` / `delete_memory`, scoped
chat/project/global). The other two rely on AGENTS.md and the user.

### Compaction
- **pi**: harness-driven. Measures context tokens against the model's
  window minus a 16k reserve; when over, runs a separate summarisation call
  with a structured template (goals, decisions, files touched, open items),
  and replaces the history. The model is never asked to decide.
- **opencode**: harness-driven, same shape (`overflow.ts` → `compaction.ts`),
  with an auto-continue afterwards and plugin hooks on the prompt.
- **ours**: a **tool the model calls** (`compact_context`) with its own
  summary, at moderate safety (approval). Until today a system-prompt nudge
  told it when; that nudge counted the whole history rather than the
  uncompacted remainder, so it nagged forever after the first compaction and
  was removed. Nothing now triggers compaction except the model's judgement
  or the user asking. Both competitors' approach — measure the provider's
  reported `prompt_tokens` against the window and compact from the harness —
  would be more reliable and would take the 1.2k-char tool off every zone.

## Where this leaves us

**Advantages that are real and theirs to envy:** zones as sub-agents,
teamwork locks, user-approved plans, memory, repo map, PDF reading, the
loop preamble for weak models, snippet ordering for prefix caches.

**Costs we pay that they don't:**
1. Tool-schema weight. 26 tools for a pair programmer; six of them (charts,
   diagrams, plots, skill authoring, compaction) cost ~9k chars and are
   rarely used in a coding turn. The path hint (`PATHS: working directory
   is …`) is repeated in every file tool's description — eleven copies on
   the team lead, ~2.7k chars — where opencode states the cwd once in
   `<env>` and pi once in `<cwd>`.
2. No shell output cap. The one item here that is a bug rather than a
   trade-off.
3. Compaction is opt-in by the model. Both competitors trigger it from
   measured usage.
4. Behavioural defaults live only in zone prompts. A blank custom zone gets
   the loop preamble and nothing about conventions, committing, or
   verbosity.

**What to lift, in order of return per line of code:**
1. Cap `run_command` output like `terminal_*` already does; spill the rest to
   a file and return the path (pi's pattern).
2. State the working directory once in the system prompt and drop the
   per-tool `PATHS:` paragraph.
3. Multiple edits per `edit_file` call (pi's `edits[]`).
4. Harness-driven compaction from reported `prompt_tokens` vs. the model's
   context window; keep `compact_context` for the manual case only.
5. A short default rules block for tooled zones with an empty prompt
   (conventions, don't commit, verify) — opencode's substance at pi's length.

## Status after 0.18 (same day)

All five lifts landed, plus the rename:

| Item | Commit | Notes |
|---|---|---|
| Names models were trained on: `read`, `write`, `edit`, `glob`, `grep`, `bash`; `list_directory` folded into `read` | `0813aba` | old names still dispatch and render |
| `bash` output capped at 30k chars, rest spilled to a readable file; `workdir`; opencode's description | `5ad310b` | |
| cwd once in an `<env>` block; `PATHS:` gone from every tool | `bbe4a44` | |
| Read-before-edit / overwrite, refused when the file changed since (per chat, so per agent) | `50d4ba4` | opencode's rule, enforced by the tool |
| `edits[]` — several replacements per `edit` call | `8e906db` | pi's shape |
| Harness-driven compaction at window − 16k; window is a setting (default 128k) | `9b3a4fb` | pi/opencode's approach |
| Default working rules for a tooled zone with no prompt | `aab9fed` | |

Re-measured (same probe, no project dir): Code Companion 25 tools /
~5.3k tok schemas / ~0.58k tok harness prompt. The schema figure barely
moved — the `PATHS:` saving was spent on `bash`'s git rules and the
`edits[]` schema. The remaining lever is the *zone's* toolset, not the
harness: the six rarely-used-in-coding tools are still on by default.

## Claude Code zone against the real CLI, before and after the 30 Nov fixes (2026-12-02)

The 30 Nov usage fixes (9d28294…19eef5a) measured on the real Claude Code CLI
(2.1.332, Sonnet, plan login), through a Claude Code zone (`cli://claude`) set up
as Code Companion (its prompt and 14 tool groups, thinking off) in a project with
every approval category on. **Before** is 0.22.2 (6a1f133), **after** is
feat/0.21 at 89230fe; each on a fresh profile, driven over the API.

**Task.** A throwaway git repo (a small Python `inventory` package, 3 modules,
5 unittest tests of which 4 fail). Turn 1: "The tests fail. Run them, find out
why, and fix the code so they pass — don't change the tests. Then run them
again." Turn 2, same chat: "Make the ValueError for an unknown item name the
item, add a test for that message, and run the tests again." Passing = the
suite passes, no existing test line removed, and the new message names the item.
The work: read three files, change `store.py` and `report.py`, run the tests;
then change `store.py` and the tests and run them again.

**Method.** A `claude` shim first on the app's PATH logged every CLI start (its
arguments) and kept its stream-json. Prompt tokens per step = `input_tokens +
cache_read + cache_creation` of each assistant message id; output tokens are
left out (the partial-message lines under-report them). "Booked" is what the
app wrote to `chat_usage` for the chat. Compactions = `compact` system events
from the CLI and compaction messages in the chat.

| Run | Pass | Wall (s) | Zone CLI starts (turn 2 continued?) | Side starts | Steps (t1+t2) | Prompt tokens, CLI | Uncached (in + cache write) | Booked by the app | Compactions |
|---|---|---|---|---|---|---|---|---|---|
| before-1 | yes | 15.4 | 1 (yes) | title on sonnet | 4+2 | 125,441 | 3,030 | 209,863 (1.67×) | 0 |
| before-2 | yes | 22.4 | 1 (yes) | title on sonnet | 4+6 | 221,501 | 15,591 | 399,537 (1.80×) | 0 |
| after-1 | yes | 28.2 | 1 (yes) | title on haiku (+ one `claude --help` probe) | 7+4 | 258,830 | 27,095 | 259,604 (1.00×) | 0 |
| after-2 | yes | 23.5 | 1 (yes) | title on haiku | 4+6 | 220,766 | 15,416 | 221,540 (1.00×) | 0 |

First step's prompt: 18,585 tokens before, 18,643 after (+58, the tool list).
Each later step adds ~0.4–1.5k on both sides. before-2 and after-2 took the
same 10 steps and sent the same tokens (221.5k vs 220.8k); the other two runs
differ by how many steps the model chose (6 vs 11), which is the model, not the
harness. Wall time follows the step count.

A second, tool-less check: a zone with no tools, two turns ("three primes
between 10 and 30", "their sum").

| | Turn 1 starts | Turn 2 starts |
|---|---|---|
| before | zone (sonnet) + title (sonnet) | **a fresh zone CLI** (whole history re-sent) |
| after | zone (sonnet) + title (haiku) | none: the parked CLI continued |

**What the numbers say.**
- *Booking* (9d28294) is the largest visible change: before, the app booked
  1.7–1.8× the tokens the CLI used (each step added the turn's running total);
  after, it matches within 0.4%.
- *Titles on haiku* (605cf7a): the title call moved from sonnet with a 3.2k
  prompt to haiku with a 0.8k prompt.
- *Effort* (d2a4021): the zone CLI now gets `--effort medium`.
- *Respawns*: on a tool-using zone, an ordinary follow-up turn already
  continued the parked CLI in 0.22.2, so prompt tokens per step are unchanged;
  the tool-less zone (19eef5a) no longer respawns. No compaction on either side
  (the task never got near the window).
- *Not exercised here*: answers to `ask_user`, stall nudges and checks notes,
  a plan's task list, steers delivered as notes, and parked-run eviction. Those
  need a scripted user mid-turn, and are left for the 0.23.2 benchmark.

### Tree memories with a real model (same zone, after build)

Three chats in one project: chat 1 gives a release rule, a test-style rule and
a personal preference; chat 2 a staging host, a DBA sign-off rule for
migrations and a commit style; chat 3 asks what to watch for when shipping a
migration on a Friday.

- **Scopes** were right from the first run: project facts in the project, the
  preference ("short answers") in the app.
- **Topics** were not: with the old `save_memory` wording ("Pass `topic` …, or
  it is filed by keyword") Sonnet passed no topic on any of the six saves, and
  on an empty tree keyword filing has nothing to match, so all six sat at the
  top level and chat 3's topic map was empty. The description now asks for a
  topic on every fact (one from the map, or a new short one related facts can
  share). Re-run: Release (make release / not on Fridays, staging host, DBA
  sign-off), Testing, Commits, and Preferences in the app; chat 2 reused
  Release from the map, and chat 3's map listed all four.
- **Recall** worked in both runs: chat 3, without calling `read_memory`, named
  the Friday rule, the DBA sign-off and the pytest-style asserts. It did not
  follow the "short answers" preference closely (numbered paragraphs with
  bullets), which is compliance rather than recall.

## Harness benchmark, first run (0.23.2, 2026-12-02)

The same six tasks through several harnesses on one model (Sonnet via the
plan login: the CLI reports it as `claude-sonnet-5-5`), each result graded
automatically. The tasks, runner and graders live outside the repo, under the
harness skill's `bench-cc/suite/` (`run.mjs`, `metrics.mjs`, `judge.mjs`,
`table.mjs`, `tasks/<id>/`).

**Tasks.** Each is a throwaway repo copied fresh and committed before the
run, so the diff is exactly what the harness changed. The first seven are
small (10–50 s for one agent); the four in bold were added on the user's ask
for work with room for thinking and for more than one approach, and they
count for more below.

| Task | Kind | What it asks | Graded by |
|---|---|---|---|
| fix-inventory | fix, Python | the 30 Nov inventory package: 4 of 5 tests fail (`KeyError` for an unknown item, an item left at qty 0, no overdraw check, `$2.5` money format) | the task's tests restored as they were plus 3 hidden tests |
| fix-semver | fix, Node | a semver comparator that compares numbers as strings and ignores pre-release tags; 4 of 6 `node --test` tests fail | restored tests plus the semver 2.0 precedence chain (`alpha < alpha.1 < alpha.beta < beta < beta.2 < beta.11 < rc.1 < release`) |
| fix-csvstats | fix, Python | a CSV column reader that splits on commas (quoted fields break) and can't skip blanks, and an even-length median that's wrong | restored tests plus hidden ones: escaped quotes with CRLF, a whitespace-only cell, single and float medians |
| refactor-shipping | refactor, Python | turn two `if zone == …` chains into one `RATES` table that `quote`, `max_weight`, `zones` and `cheapest` all read | the existing tests plus hidden ones: a zone added only to `RATES` works everywhere, and no `zone == "near"` is left |
| fix-calc | fix, Python | an expression evaluator against a README spec: `^` left-associative and binding looser than unary minus, no `//`, error columns 0-based | restored tests plus hidden spec cases (`2^-1`, `-2^-2`, `-7 // 2`, error columns) |
| **big-tomlbug** | bug hunt, ~900-line real codebase | `tomlite`, the standard library's `tomllib` vendored with its own test suite (toml-test data files); three planted bugs in two modules (fraction-of-second padding in datetimes, minutes of a negative UTC offset, line-ending backslash in multi-line strings); the report only says a service config loads wrong | the suite restored plus hidden variants of each bug |
| **big-perf** | performance | `logstats`, a log summariser with six quadratic spots and `strptime` per line; 47 s on a 100k-line log, target under 1.5 s with an identical report | unit tests, hidden reports compared field by field on two logs, and a timing test (under 2 s, best of two) |
| **big-tomldump** | feature, design | add `dumps`/`dump` to tomlite: every TOML type round-trips, readable `[table]` output, TypeError for what TOML can't hold, tests and README | hidden round-trip of every toml-test file plus targeted cases, and a 10-point rubric on the diff, blind judge |
| **big-multi** | feature, three parts | a `check`/`json` command line, `get(doc, path)` with quoted keys and indexes, and `diff(old, new)` with a `MISSING` sentinel, paths shared between the two | hidden tests for each part, and a 10-point rubric on the diff, blind judge |
| research-wal | research | should a desktop app switch its SQLite database to WAL: what is gained, where WAL hurts or fails; cite the docs; write `answer.md` | 10-point rubric, blind judge |
| study-tcp | study set | 10 flashcards and a 5-question quiz from a page of lecture notes on TCP congestion control, as `study.md` | 10-point rubric (counts, accuracy against the notes, coverage of 5 topic groups, card and distractor quality), blind judge with the notes |

Every prompt ends with a line telling the harness not to stop for questions,
so none waits on a person. (The first cells said "Work on your own: …", which
a team lead could read as "go solo"; from big-tomlbug's second round on it is
"Don't stop to ask me questions: decide anything unclear yourself". The lead
went solo under both.) A fix **passes** when the restored and hidden tests
pass and no existing test line was removed; the diff size outside the tests is
recorded beside a reference fix's size, and more than 3× is flagged. The
**judge** is one Sonnet call per answer, with no tools, told the task, the
rubric (and the notes, for the study set) and the answer, never the harness;
each criterion scores 0 or 1.

**Harnesses.**
- **cli**: the Claude Code CLI on its own, `claude -p <task> --model sonnet
  --setting-sources "" --strict-mcp-config --no-session-persistence
  --dangerously-skip-permissions`, in the repo. No user settings, hooks or
  CLAUDE.md (the same isolation MultiZone gives its own CLI runs); its own
  default system prompt, tools and effort.
- **mz**: MultiZone (feat/0.21) with a Claude Code zone (`cli://claude`,
  Sonnet), set up as Code Companion (its prompt and 14 tool groups), in a
  project on the repo with every approval category on, driven over the API.
  The CLI underneath runs with MultiZone's system prompt and tools (over MCP)
  instead of its own, and `--effort medium`.
- **team**: MultiZone's Code Team (Code Team Lead with its six specialists,
  installed from the library onto the same Claude Code provider) for the code
  tasks, and team research (`POST /api/chats/:id/research`, `team: true`) for
  the research task.
- **teamforce**: the same Code Team with one more sentence, "Run this with
  your team (split or compete, your call), not solo", because left to itself
  the lead never convened anyone.
- *Skipped:* **MultiZone with an API zone** (no API key on this machine);
  **opencode, pi, Codex** (not installed; opencode would need its own
  interactive sign-in, so it can't run on this machine's Claude login
  unattended).

**Measured.** Every Claude Code process is logged: the CLI harness writes its
stream-json; for MultiZone a `claude` shim first on the app's PATH records each
start and tees its stream-json, so the zone's runs, side calls (title on haiku)
and every sub-agent are counted. Tokens and cost are each process's own
`result` line (input, output, cache read, cache write; `total_cost_usd` is the
CLI's list-price figure, which is also the best proxy for plan usage); steps
are model calls; tool calls are distinct `tool_use` ids. Plan usage before and
after each cell is the `/usage` session percentage, which moves in whole
points, so it is only meaningful summed over many cells.

**Results** (mean per cell; every cell is one fresh chat or CLI process;
cost is the CLI's own list-price figure, summed over every process the
harness started; rubric scores are out of 10).

| Task | Harness | Runs | Pass | Rubric | Wall (s) | Cost (USD) | Tool calls |
|---|---|---|---|---|---|---|---|
| **big-multi** | cli | 2 | 2/2 | 9.0 | 108 | 0.305 | 7.0 |
| | mz | 2 | 2/2 | 9.0 | 72 | 0.209 | 4.0 |
| | team | 2 | 2/2 | 9.0 | 94 | 0.297 | 6.5 |
| | teamforce | 2 | 2/2 | 9.0 | 81 | 0.505 | 22.5 |
| **big-perf** | cli | 2 | 2/2 | – | 98 | 0.079 | 3.0 |
| | mz | 2 | 2/2 | – | 96 | 0.109 | 6.0 |
| | team | 2 | 2/2 | – | 207 | 0.177 | 10.5 |
| | teamforce | 1 | 1/1 | – | 89 | 0.140 | 8.0 |
| **big-tomlbug** | cli | 2 | 2/2 | – | 22 | 0.097 | 8.0 |
| | mz | 2 | 2/2 | – | 20 | 0.101 | 5.5 |
| | team | 2 | 2/2 | – | 25 | 0.133 | 7.5 |
| **big-tomldump** | cli | 2 | 2/2 | 9.5 | 84 | 0.228 | 6.0 |
| | mz | 2 | 2/2 | 9.0 | 66 | 0.194 | 5.0 |
| | team | 2 | 2/2 | 9.0 | 68 | 0.215 | 5.5 |
| | teamforce | 1 | 1/1 | 9.0 | 83 | 0.319 | 17.0 |
| fix-inventory | cli / mz | 1 / 1 | all pass | – | 14 / 11 | 0.060 / 0.101 | 5 / 3 |
| fix-semver | cli / mz / team | 1 / 1 / 1 | all pass | – | 15 / 12 / 13 | 0.062 / 0.063 / 0.132 | 5 / 3 / 3 |
| fix-csvstats | cli / mz | 1 / 1 | all pass | – | 13 / 10 | 0.058 / 0.059 | 5 / 3 |
| fix-calc | cli / mz / team | 2 / 2 / 1 | all pass | – | 18 / 20 / 14 | 0.071 / 0.080 / 0.101 | 4 / 3 / 3 |
| refactor-shipping | cli / mz / team | 1 / 1 / 1 | all pass | – | 13 / 12 / 14 | 0.055 / 0.058 / 0.087 | 4 / 3 / 5 |
| research-wal | cli / mz / team research | 3 / 3 / 1 | – | 8.7 / 9.7 / 8.0 | 47 / 19 / 50 | 0.093 / 0.090 / 0.197 | 5 / 2 / 20 |
| study-tcp | cli / mz | 3 / 3 | – | 8.7 / 8.0 | 15 / 15 | 0.064 / 0.067 | 2 / 2 |

62 cells, $8.75 at list price in all. fix-inventory's MultiZone cell was the
first of the hour, so its whole prompt was a cache write (22.5k); later cells
read most of it from cache, as the CLI's own prompt always does.

**What the numbers say.**
- *Quality is a tie.* Every coding cell passed its hidden tests in every
  harness (once one ambiguous hidden check, `get(doc, "")` raising, was
  dropped from big-multi and all twelve runs regraded). Rubric scores on the
  two design tasks sit at 9–10 for everyone; the point most often lost was
  code quality (duplicated checks), by all harnesses alike. Sonnet on these
  tasks is past the point where the harness decides pass or fail, so the
  differences are cost, time and steps.
- *MultiZone with a Claude Code zone is as good as the CLI and usually
  cheaper and quicker on the larger work:* big-multi 31% cheaper and 33%
  faster, big-tomldump 15% cheaper and 21% faster, big-tomlbug level. It
  takes fewer tool calls throughout (it reads several files in one call).
  The exception was big-perf, which is what the tuning below fixed.
- *Research:* MultiZone scored higher (9.7 vs 8.7) in under half the time:
  it fetched sqlite.org's WAL page directly, where the CLI (in its first run)
  spawned a search agent and fetched four pages. Team research (split into three parts, 11
  fetches) cost twice as much and scored 8, partly because it answers in the
  chat rather than writing `answer.md` as asked.
- *Study set:* the CLI was slightly ahead (8.7 vs 8.0); the misses are card
  atomicity and distractor quality on both sides, and Code Companion is not
  the study zone, so this is not tuned here.
- *The Code Team never convened a team on its own*, on any of the seven
  code tasks it ran, including the three-part feature: the lead sized each
  one as solo work and did it itself. That is defensible for work Sonnet finishes in
  1–2 minutes, but it means the team harness is a single agent with a larger
  prompt and tool list (21–31k tokens of cache write against 11–17k): the
  same result for 1.1–2× the cost.
- *Made to use the team* (teamforce), it spawned 1–3 sub-agents and passed
  everything with the same scores, at 1.6–2.9× the single zone's cost and no
  faster. On tasks this size the panel buys nothing; whether it beats a single
  model needs tasks a single model fails, which none of these are. That is
  the next step for the SWE-bench question: harder tasks (real repository
  issues with hidden tests) where pass rates are below 100%.

### Tuning round: the bash tool's timeout

The one place MultiZone lost on the larger tasks was big-perf: 38% dearer
than the CLI with twice the tool calls, and the team took 207 s. The
transcripts showed why: the benchmark script runs 47 s, MultiZone's `bash`
stopped commands at 30 s, and a timeout threw away everything the command had
printed. Every MultiZone and team run hit it, re-ran the command, and then
worked around it (backgrounding the benchmark and polling with `sleep`, or
`git stash` to time the old code). Claude Code's own Bash waits 120 s.

Change (f03430d): `bash` now waits 120 s unless the zone's
`shell_exec.timeout_secs` says otherwise, takes a `timeout` argument up to
600 s, and on a timeout returns what the command printed so far with a hint to
pass `timeout`. Re-run of big-perf on the new build:

| Harness | Runs | Timeouts | Pass | Wall (s) | Cost (USD) | Tool calls |
|---|---|---|---|---|---|---|
| mz before | 2 | 2 of 2 runs | 2/2 | 96 | 0.109 | 6.0 |
| mz after | 3 | none | 3/3 | 108 | 0.111 (0.089 warm) | 3.7 (2.5 warm) |
| team before | 2 | 2 of 2 | 2/2 | 207 | 0.177 | 10.5 |
| team after | 3 | none | 3/3 | 73 | 0.127 (0.107 warm) | 2.3 |

"Warm" leaves out the first run after the rebuild, which paid a full cache
write (25–31k) because the tool's description changed. Kept: no timeouts,
the team's wall time down by two thirds, tool calls down by half or more, and
the warm cost now close to the CLI's $0.079. The single zone's wall
time did not fall, because the model now simply waits for the 47-second
script, twice (before and after), as the CLI does.

**Not tuned this round, for the next one:** the team lead's solo overhead
(a lighter prompt and tool list until the lead decides to convene anyone
would remove most of the 1.1–2× premium); team research writing to the file
the user named; and harder tasks, so quality can differ at all.

## SWE-bench subset (2026-12-02)

The first run's tasks were all passable by one Sonnet agent, so this round
uses real repository issues: 12 instances from **SWE-bench Verified**, chosen
from the ones the dataset rates "1–4 hours" or "> 4 hours" for a human
(Django 7, sympy 3, pytest 2). Docker isn't on this machine, so each instance
gets a shallow clone at its `base_commit` and a `uv` venv holding only the
dependencies. A `.pth` file puts the checkout on `sys.path`, using a path
relative to site-packages, so an APFS clone (`cp -c`) of the checkout imports
its own code. **Every instance was validated** before any run:
FAIL_TO_PASS fails with only the test patch applied, and FAIL_TO_PASS plus
PASS_TO_PASS all pass with the gold patch. No instance had to be dropped.
Three more instances also validated but went unused (sympy-12489,
django-13344, django-14631). Machinery: `bench-cc/swe/` under the harness
skill (`swe.py` for setup/validate/grade, `run.mjs`, `batch.sh`, `table.mjs`,
`results.jsonl`, `data/verified.json`).

**Prompt.** The issue text, the repo and commit, how to run that repo's tests
with `.venv/bin/python`, and "hidden tests will check it", plus the usual line
telling the harness not to stop for questions.

**Grading, the SWE-bench way.** The run's diff against `base_commit`, with
the test patch's files left out, is applied to a fresh clone. The test
patch's files go back to base, the test patch is applied, and the repo's
runner runs those test modules: `runtests.py --settings=test_sqlite
--parallel 1`, `bin/test -C`, or `pytest -rA`. An instance is **resolved**
when every FAIL_TO_PASS and every PASS_TO_PASS test passes. Django tests
with a docstring print the docstring on the line before the result, so each
result is recorded under both names.

**Harnesses** are those of the first run: **cli**, **mz** (Claude Code zone
set up as Code Companion), **team** (Code Team Lead with its roster) and
**teamforce**. teamforce was first run with the earlier benchmark's sentence,
"Run this with your team (split or compete, your call), not solo." In all 9
cells the lead **ignored it**: it sized the issue as small and said so ("I did
this solo rather than convening the team"). Those cells are kept as
**teamforce0**. The wording became "Use your team for this, not solo: spawn
at least one specialist with spawn_subagent before you report (for example a
Scout to map the code, an Implementer, or a Verifier to check the fix)", and
after that the lead spawned 1–2 sub-agents in 11 of 11 cells. I also tried a
one-line lead-prompt change, "when the user asks for the team, convene it
whatever the size". It didn't change the outcome in its one cell, so I
reverted it and didn't commit it.

**Per instance** (resolved/runs · mean list-price cost · mean wall):

| Instance | cli | mz | team | teamforce0 | teamforce |
|---|---|---|---|---|---|
| django-11885 fast-delete combining | 2/2 · $0.11 · 31s | 1/2 · $0.14 · 31s | 0/1 · $0.18 · 26s | 0/3 · $0.17 · 26s | 0/2 · $0.29 · 57s |
| django-13128 temporal subtraction | 2/2 · $0.06 · 15s | 2/2 · $0.10 · 30s | 1/1 · $0.11 · 24s | 1/1 · $0.13 · 35s | 2/2 · $0.20 · 54s |
| django-11400 related filter ordering | 1/2 · $0.07 · 20s | 1/2 · $0.08 · 19s | 0/1 · $0.09 · 18s | 1/1 · $0.11 · 26s | 1/2 · $0.14 · 38s |
| django-15128 change_aliases on combine | 1/2 · $0.10 · 34s | 1/2 · $0.12 · 38s | 0/1 · $0.14 · 39s | 1/1 · $0.22 · 75s | 1/2 · $0.35 · 120s |
| django-15629 db_collation to FKs | 0/2 · $0.10 · 31s | 0/2 · $0.12 · 33s | 0/1 · $0.11 · 25s | 0/1 · $0.15 · 42s | 0/2 · $0.19 · 51s |
| django-16263 prune count() annotations | 0/2 · $0.16 · 72s | 0/2 · $0.12 · 40s | 0/1 · $0.14 · 42s | 0/1 · $0.17 · 59s | 0/2 · $0.25 · 80s |
| django-16560 constraint violation_error_code | 2/2 · $0.10 · 24s | 0/2 · $0.19 · 42s | 1/1 · $0.14 · 26s | 1/1 · $0.14 · 32s | 0/2 · $0.18 · 36s |
| sympy-13878 precomputed CDFs | 2/2 · $0.18 · 76s | 1/2 · $0.26 · 102s | – | – | 2/2 · $0.32 · 103s |
| sympy-16597 even ⇒ finite | 0/2 · $0.31 · 558s* | 0/2 · $0.20 · 480s* | – | – | 0/2 · $0.23 · 593s |
| sympy-18199 nthroot_mod root 0 | 0/2 · $0.05 · 12s | 0/2 · $0.07 · 20s | – | – | 0/2 · $0.17 · 29s |
| pytest-5787 chained exceptions over xdist | 0/2 · $0.12 · 34s | 1/1 · $0.12 · 28s | – | – | 0/1 · $0.22 · 51s |
| pytest-10356 marks across the MRO | 1/2 · $0.07 · 17s | 1/1 · $0.11 · 30s | – | – | 0/1 · $0.20 · 48s |

\* Two cells hung after the model had finished, and their wall time is taken
at the model's last output. In one, the CLI waited 13 minutes inside its turn
on a background test it was polling, then hung on that shell; `run.mjs` now
ends a CLI process 10 s after its result line. In the other (mz, run 2), a
`bash` call hit the 600 s limit and the MultiZone turn never ended: the
CLI's result line was only half written and the turn stayed `running` until
the process was killed 9 minutes later. That one is a MultiZone bug (below).

**Per harness** (every cell; a or b or d on all 12 instances):

| Harness | Cells | Resolved | Rate | Instances solved at least once | Cost (USD) | $/resolved | Mean wall (s) | Tool calls | Sub-agents/cell |
|---|---|---|---|---|---|---|---|---|---|
| (a) cli | 24 | 11 | 46% | 7 of 12 | 2.86 | 0.26 | 77 | 7.5 | 0 |
| (b) mz | 22 | 8 | 36% | 7 of 12 | 2.99 | 0.37 | 79 | 9.1 | 0 |
| (d) teamforce | 22 | 6 | 27% | 4 of 12 | 5.07 | 0.84 | 110 | 10.5 | 1.0 |
| teamforce0 (asked, went solo) | 9 | 4 | 44% | 3 of 7 | 1.44 | 0.36 | 38 | 5.4 | 0 |
| (c) team (Django 7 only) | 7 | 2 | 29% | 2 of 7 | 0.92 | 0.46 | 28 | 4.9 | 0 |

84 cells, $13.27 list price. Every instance has at least one run on (a), (b)
and (d); (a) has two runs on all 12, while (b) and (d) have two on 10 of 12.

**What the numbers say.**
- *These are hard enough to fail, not hard enough to take long.* Resolve
  rates are 27–46%, against 100% in the first run. Yet Sonnet finishes a
  "1–4 hour" issue in 15–120 s for $0.05–0.35. The misses are wrong or
  partial fixes made quickly, not long struggles. Four instances defeated
  every harness: django-15629, django-16263, sympy-16597, and sympy-18199,
  whose FAIL_TO_PASS test needs `solveset` changes the issue never mentions.
- *The team does not help; made to delegate, it does worse.* teamforce
  resolved 27% at $0.84 per resolved issue, 3.2× the CLI's cost per resolved
  issue and 1.4× its wall time. It never resolved an instance that a
  single-agent harness missed. It lost instances that single agents won:
  django-16560 (CLI 2/2, and even the solo lead 1/1, against teamforce 0/2),
  pytest-5787 and pytest-10356 (mz 1/1, teamforce 0/1). Asked plainly to use
  the team (teamforce0), the lead ignored the ask, went solo, and scored like
  a single agent (44%). The sub-agent was usually one Scout or Verifier
  wrapped around work the lead still did itself, so the panel added cost and
  wall time but not a second opinion that changed the patch.
- *cli vs mz:* 46% vs 36% at about the same cost per cell. Both solved 7 of
  the 12 instances at least once, so the gap is mostly run-to-run variance at
  two runs a cell. Two instances lean the CLI's way:
  - **django-11885.** The CLI resolved it 2/2, and the MultiZone-based cells
    1 of 8. The others shipped a patch that breaks two `assertNumQueries`
    tests, saw them fail, and reported them as "query-count assertions that
    should now expect fewer queries", leaving them failing. The CLI kept
    working until they passed.
  - **django-16560.** The CLI resolved it 2/2, mz 0/2.

  mz won pytest-5787, which the CLI failed twice.

**Our harness: one bug found, not fixed in this run.** After a `bash` call
timed out at 600 s, MultiZone stopped reading the Claude Code process's
output part-way through its final result line. The turn then stayed
`running` (and `/cancel` did not end it) until the CLI process was killed.
It happened once in 22 mz cells. It needs a repro against the
stream reader (likely the read loop blocking on the timed-out tool's
cleanup), so it wasn't patched here.

**Benchmark fixes (outside the repo):** Node's `fetch` gives up on
response headers after 300 s while the turn carries on, so one cell was
graded mid-turn. That cell was dropped and re-run, and `run.mjs` now polls
`/turn-state` after a fetch failure. A CLI cell's wall time now stops at
its result line.

**Not run:** (c) team on the five sympy/pytest instances; second runs of mz
and teamforce on pytest-5787 and pytest-10356; third runs anywhere. Stopped
at 89% of the session window. With two runs per cell, one instance either
way between cli and mz is noise. The team's deficit holds on every instance
where they differ.

**What to tune next.**
1. *Existing tests that your change breaks are regressions.* Code Companion
   and the Code Team prompts let the model call a newly failing existing
   test "expected" and stop (django-11885: MultiZone 1/8, CLI 2/2). Say:
   unless the issue asks for the behaviour change, make the existing suite
   pass.
2. *The 600 s tool timeout hang* above: reproduce it with a long `sleep` on
   the Claude Code provider and fix the reader.
3. *The lead honouring "use your team".* Without the tool named, it went
   solo 9 of 9 times here, because its sizing rule outweighs the user's ask.
   One added sentence in step 2 wasn't enough by itself (1 cell, reverted).
   Change the sizing rule or the "Solo" shape.
4. *What a convened team does.* For issues this size, a Scout plus the lead
   doing the work only adds cost. If the panel is to beat one model, it
   should compete, with two Implementers on different diagnoses and a
   Verifier running the repo's tests on both, then pick. Run that on the
   instances a single agent resolves about half the time (django-11400,
   -15128, -16560, -11885, sympy-13878, pytest-5787, -10356), with 3+ runs a
   cell.

## 0.23.2 tuning (2026-12-02)

Three fixes from "What to tune next" above, checked with the real CLI on
Sonnet (Claude Code 2.1.332) on profile w1. Few cells: these confirm each
effect, they don't measure a rate. The rows are in `results.jsonl` with
`"round": "0.23.2"` (`ROUND=0.23.2 node table.mjs`); the tables above
leave them out.

**The hang after a 600 s tool.** The cause was not the stream reader.
Claude Code gives up on an MCP tool call after 300 s with no response or
progress, and `MCP_TOOL_TIMEOUT` does not lift that. It abandoned the
app's `bash` while the app was still running it, then called `bash` three
times and `execute_code` once. The bridge answered each with "No call to
bash is waiting for a result", since the app had not seen those calls.
Then it wrote its final answer. All of this went to a run parked on the
app's results that nobody was reading, so the pipe filled part-way
through the result line. At 600 s the app delivered the result to a call
the CLI had dropped, resumed the run, and read the buffered stream. It
replayed the first stale `bash` (the same test run, which timed out again
after 500 s). Stop didn't help, because it neither ended a running tool
nor touched the parked CLI. Fixes:
- The bridge's MCP config sets a per-server `timeout`. Checked against
  the CLI with a stub server: `timeout: 5000` aborts at 5 s; a 24 h value
  outlasts a 3 s idle limit.
- A parked run that has moved on without the app is replaced by a fresh
  run and its process is killed. It has moved on when its stdout shows its
  own tool result, a result line, or an exit.
- Stop drops the chat's parked CLI runs and ends a running tool, together
  with the process group its shell started.

Live checks: a `sleep 330` bash in a Claude Code zone returned `long-done`
at 330 s, with no abort in the CLI's stream. Stopping a `sleep 241` turn
ended it in 2 s, with the sleep and the CLI processes gone. Before the
shell fix, the sleep was left running. A repro test fails without the
resume guard: a fake CLI that gave up on a call, made a stale call, and
has a 200 KB result line stuck in the pipe.

**"Expected" failing tests.** Code Companion step 4 gains one sentence,
and the Code Team rules, which the lead carries too, gain one: an existing
test that newly fails after your change is a regression to fix or justify
explicitly, never "expected".

| django-11885 | Before | After |
|---|---|---|
| mz (Code Companion) | 1/2 · $0.14 · 31 s (MultiZone cells overall 1/8) | **2/2** · $0.15 · 39 s, 43/43 PASS_TO_PASS both times |
| team lead, asked in words | 0/3 · $0.17 · 26 s | 1/2 (below) |

The lead's failed run still broke the two `assertNumQueries` tests. It no
longer called them "expected". It called the lower counts "the intended
effect" and left the tests failing. It said so plainly, but it was wrong.

**The lead honours "use your team".** The ask in words wasn't read as an
ask ("use your team", "with your team", "not solo" now are), and a leader
never got the "user asked for sub-agents" note. With the note added (now
also "hand at least part of the work to one, whatever its size") and a
line in the Solo shape, the lead still went solo on django-11885 and said
why ("the fix was a single block in one file"). Moving the rule into the
step it was overriding, "Size it honestly … But if the user asked for the
team or sub-agents, that settles it", did it:

| teamforce0 ("Run this with your team (split or compete, your call), not solo.") | Before | After |
|---|---|---|
| Sub-agents spawned | 0 in 9/9 cells | 1 in 2/2 cells (after the sizing-step change; 0 in the 1 cell before it) |
| django-11885 | 0/3 · $0.17 · 26 s | 1/1 · $0.38 · 99 s, a sub-agent |
| django-13128 | 1/1 · $0.13 · 35 s | 1/1 · $0.38 · 68 s, a sub-agent |

As in the first round, convening costs 2–3× for one sub-agent. Whether it
pays is item 4 above, not this fix.

**No regression on a small task.** big-tomlbug on mz: passed, $0.09,
22 s, 6 tool calls (before 2/2, $0.09–0.11, 16–23 s, 5–6 calls).

**Not checked:** the lead without an ask, which this round didn't re-run
(the new sentence only applies when asked, and the note only on an asked
turn). Codex runs, whose bridge already had a 24 h tool timeout. A real
CLI giving up on a call in the app, now that the timeout prevents it: the
guard is covered by the unit test only. One mz-t2 cell counted a
concurrent test chat's processes; its row is corrected to the zone's own
($0.16, 5 calls).

## SWE-bench subset, second run (2026-12-03)

The 3 Dec review asked for the subset again "tonight", with a fix in
between. Same 12 instances, prompt and grading as on 2 Dec. The checkouts
had been deleted, so `swe.py setup` rebuilt them. The model was the same on
both nights (`claude-sonnet-5-5` through Claude Code 2.1.332). MultiZone was
a debug build of `feat/0.21` at 8ea49d5 on profile w2, run through `mzh` as
on 2 Dec. It has everything since that run: the 24 h tool timeout, the
hang fixes, the regression rule in Code Companion, the cut-off call fix,
and `bash` commands of up to an hour. Up to three cells ran at once: mz
cells on one app instance, cli cells beside them. `run.mjs` now counts a CLI
process for a cell by its working directory, so parallel cells don't count
each other. Wall times include some CPU contention.

Rows are in `results.jsonl` with `"round": "1203"` (feat/0.21 as it was) and
`"round": "1203fix"` (with the three fixes below). `node cmp.mjs` prints both
tables.

| Instance | cli 2 Dec | mz 2 Dec | mz 3 Dec | mz 3 Dec, fixed | cli 3 Dec |
|---|---|---|---|---|---|
| sympy-18199 | 0/2 · $0.05 · 12s | 0/2 · $0.07 · 20s | 1/2 · $0.13 · 83s | 0/2 · $0.12 · 41s | 0/2 · $0.07 · 38s |
| django-11885 | 2/2 · $0.11 · 31s | 1/2 · $0.14 · 31s | 2/2 · $0.20 · 92s | – | 2/2 · $0.17 · 87s |
| django-13128 | 2/2 · $0.06 · 15s | 2/2 · $0.10 · 30s | 2/2 · $0.15 · 44s | 1/1 · $0.14 · 42s | 2/2 · $0.11 · 35s |
| django-11400 | 1/2 · $0.07 · 20s | 1/2 · $0.08 · 19s | 2/2 · $0.09 · 26s | 1/1 · $0.10 · 38s | 2/2 · $0.08 · 28s |
| django-15128 | 1/2 · $0.10 · 34s | 1/2 · $0.12 · 38s | 2/2 · $0.26 · 89s | 1/1 · $0.25 · 69s | 2/2 · $0.15 · 357s |
| django-15629 | 0/2 · $0.10 · 31s | 0/2 · $0.12 · 33s | 2/2 · $0.40 · 113s | – | 2/2 · $0.21 · 66s |
| django-16263 | 0/2 · $0.16 · 72s | 0/2 · $0.12 · 40s | 0/2 · $0.23 · 106s | 0/2 · $0.38 · 123s | 0/2 · $0.22 · 269s |
| django-16560 | 2/2 · $0.10 · 24s | 0/2 · $0.19 · 42s | 2/2 · $0.22 · 51s | 1/1 · $0.23 · 49s | 2/2 · $0.17 · 42s |
| sympy-13878 | 2/2 · $0.18 · 76s | 1/2 · $0.26 · 102s | 2/2 · $0.30 · 329s | – | 2/2 · $0.29 · 290s |
| sympy-16597 | 0/2 · $0.31 · 558s | 0/2 · $0.20 · 480s | 1/2 · $0.17 · 1459s | 1/2 · $0.00 · 2703s | 0/2 · $0.26 · 1416s |
| pytest-5787 | 0/2 · $0.12 · 34s | 1/1 · $0.12 · 28s | 2/2 · $0.20 · 59s | – | 2/2 · $0.18 · 65s |
| pytest-10356 | 1/2 · $0.07 · 17s | 1/1 · $0.11 · 30s | 2/2 · $0.13 · 44s | 1/1 · $0.16 · 50s | 2/2 · $0.11 · 47s |

| Column | Cells | Resolved | Rate | Instances solved ≥1 | Cost (USD) | $/resolved | Mean wall (s) | Tool calls | CLI starts/cell |
|---|---|---|---|---|---|---|---|---|---|
| cli 2 Dec | 24 | 11 | 46% | 7 of 12 | 2.86 | 0.26 | 77 | 7.5 | 1 |
| mz 2 Dec | 22 | 8 | 36% | 7 of 12 | 2.99 | 0.37 | 79 | 9.1 | 1.1 |
| mz 3 Dec | 24 | 20 | 83% | 11 of 12 | 4.99 | 0.25 | 208 | 14.9 | 1.5 |
| mz 3 Dec, fixed | 11 | 6 | 55% | 6 of 8 | 1.88 | 0.31 | 544 | 12.4 | 1.0 |
| cli 3 Dec | 24 | 18 | 75% | 9 of 12 | 4.04 | 0.22 | 228 | 10.3 | 1 |

Cells are resolved/runs · mean list-price cost · mean wall. The fixed build
re-ran the three instances that failed on 3 Dec twice each, plus one run of
five others. Its two sympy-16597 cells hit the bench's 40-minute cap
mid-turn. Their CLI processes were ended there, so their cost reads $0.00
and their wall time is the cap.

**Both harnesses did far better than on 2 Dec, on the same model.** The
CLI went from 46% to 75% and mz from 36% to 83%. Both now made 40–60%
more tool calls a cell and ran them for about 3× as long, and both
resolved django-15629 4 of 4, which nothing solved on 2 Dec. Neither the
model name nor the CLI version changed. So most of the jump is something
outside MultiZone, the model behaving differently on a different day, and
it can't be credited to the app. The two-night comparison that holds is
the gap between the two columns on the same night. mz lost to the CLI by 10
points on 2 Dec and beat it by 8 on 3 Dec. At 24 cells a side that
reverses one cell's worth of noise, not a proven lead. On cost, mz spent
$0.25 per resolved issue and the CLI $0.22.

**Unresolved cells, by cause.**

| Cells | Instance | Cause | Kind |
|---|---|---|---|
| mz 3/3 (+fixed), cli 2/2 | django-16263 | Pruned unused `annotate()`s but not an unused `alias()` aggregate: the hidden test counts subqueries. Every run made the same partial fix | model |
| mz 1/2, cli 2/2 | sympy-18199 | Returned 0 for `a % p == 0` and stopped. The hidden test needs `solveset` changes the issue never names. One mz run did that work and passed | model |
| cli 1 | sympy-16597 | Broke `test_Mul_is_infinite` | model |
| cli 1 | sympy-16597 | Patch didn't make the three F2P tests pass | model |
| mz 1 | sympy-16597 | Ran `bin/test sympy/core` with a 1800 s timeout. The change makes a test in it spin, so the call ran all 30 minutes. Then the app dropped the CLI run (bug 3) and the bench's 40-minute cap graded the cell mid-turn | wall clock; app bug 3 |

**Bugs found and fixed (one commit each, with a test):**

1. **A bare tool name shifted every later result by one** (7da4e78). Claude
   Code models often call `bash` instead of `mcp__multizone__bash`. The CLI
   answers "No such tool available" itself and never asks the bridge. But
   the app read the call from the stream and ran it anyway. That result then
   sat on the bridge, and the next `bash` call took it, because a call whose
   arguments don't match yet is matched by name. From there every `bash`
   result was a step behind. Models said so: "the bash tool keeps returning
   output from an earlier call", "the first script ran twice". It also
   restarted the run: the app saw the CLI "move on" without its result and
   started a fresh CLI on the whole conversation, up to 6 times in one cell.
   It hit 5 of the 22 mz cells on 2 Dec, all unresolved (django-16560 both
   runs, -16263, sympy-13878, -16597), and 9 of 24 on 3 Dec. The bridge now
   leaves a bare name to the CLI. The fixed build had 4 bare-name cells and
   one CLI process each.
2. **`grep` with a file as its path searched nothing** (98ed967). It
   answered "0 files searched, 0 matches" for a file that had them. It
   happened in 15 MultiZone cells on 2 Dec and in 13 of 24 on 3 Dec. Models
   usually fell back to `bash grep`, after a wasted step. Now a file path
   searches that file.
3. **A run waiting on a long tool was dropped after 30 minutes** (1e1d9ab).
   A parked Claude Code run's idle timer didn't check whether the run was
   waiting on the app's tool. Since commands may now run up to an hour, a
   1800 s test run lost its CLI process. The result found nothing parked and
   the turn restarted from the whole conversation. Now only an idle run goes
   at 30 minutes. On the fixed build, sympy-16597's 1500 s test call kept its
   one CLI process.

**Bench fixes (outside the repo).** `run.mjs` ends anything still running
in a cell's checkout when the cell ends. The CLI's own `Bash` gives up at
10 minutes but leaves the test process behind: two sympy test processes
from one cli-n1 cell were still spinning after their calls ended. This is
where the 4 h runaway came from. `batch.sh` also stops at a weekly-usage
limit, and `run.mjs` tags rows with `ROUND`.

**Not a bug, but costly: long commands.** The model gives a broad test run
a timeout of 1500–1800 s. When its change makes a test spin, mz waits the
whole time, where the CLI's `Bash` gives up at 10 minutes. sympy-16597 mz
took 214 s once, and 25–45 minutes in the other runs. Worth trying: tell
the model about a command that has printed nothing for minutes, or suggest
in the `bash` description that it runs the narrow test files before a
whole suite.

**Cost and time.** mz 3 Dec: 24 cells, $4.99 list price, 83 min of cell
time. cli 3 Dec: 24 cells, $4.04, 91 min. The fixed build: 11 cells, $1.88 (the two capped cells uncounted). The whole
evening took about 4% of the weekly plan (83% → 87%).

**Not run:** the team and teamforce harnesses (the review asked about the
harness, and the 2 Dec run had already settled the team's deficit).
The fixed build on django-11885, -15629, sympy-13878 and pytest-5787, cut
for the session's usage window. A third run anywhere. The fixed build
resolved nothing new: what still fails is the model's work (table above).
On the cells it did run, it had one CLI process per cell, against 1.5 for
feat/0.21.

## SWE-bench, paired and deeper (2026-12-04)

The 4 Dec review (BQ 5) asked for more depth: cost, time and solve rate per
task, the same tasks on both harnesses every time, more tasks, a few on
Haiku, and optionally a local model.

**Method.** `pair.sh` runs every task on MultiZone (mz: a Claude Code zone,
Code Companion) and on the plain Claude Code CLI side by side, in the same
minute, so neither gets a quieter machine or a warmer hour. The launch
order alternates from pair to pair, and no more than these two cells run at
once. `table.mjs` reports only the tasks both harnesses ran, and the same
number of cells per side for each task (paired and balanced). It also lists
the cell pairs only one side solved. A cell cut off at the bench's
40-minute cap never got its cost line, so its cost is unknown: it is left
out of the $ columns and marked "capped". Costs are what the CLI reports
(list price). Grading is SWE-bench's own, as on 2 and 3 Dec.

The task set grew from 12 to 31. The 19 new ones are every SWE-bench
Verified task from django, sympy and pytest rated "1-4 hours" that wasn't
in the set yet; the 12 earlier ones were already the hardest of those
three repositories. One more, django-13212, failed validation (its
FAIL_TO_PASS names didn't match what the runner prints) and was left out.

Rounds, all Sonnet (`claude-sonnet-5-5`, Claude Code 2.1.332) unless noted:

| Round | Build | Tasks |
|---|---|---|
| 1204 | feat/0.21 at 0a4e223, debug | the 12 earlier tasks |
| 1204c | + 5924eab (system prompt from cache), debug | all 31 |
| 1204h | + c4d5c9d (bash timeout wording), release, **Haiku** | 8 tasks |
| 1204t | as 1204h, Sonnet | sympy-16597 and -13878, twice each |
| 1204r | as 1204h, Sonnet | 19 of the 31 again, for time on a release build |
| 1204h2 | + 13dbab3 (edit wording, since reverted), release, **Haiku** | the same 8 |
| 1204m | as 1204h2, bash ceiling set to 600 s | sympy-16597, twice |
| 1205k | work/w5 at 95e6f55 (feat/0.21 merged: compete mode), release | one compete pair, set aside (below) |
| 1205c, 1205cn | + 8938da6 (compete pick approval), release | the compete eval, below |
| 1205w | feat/0.21 at 5d3a9b8 + 02f6cfa, 779687c (Stop fixes, not on the bench's path), release, w3 profile | the 10 tasks with one cell a side, once more |

### Results

Fixed build (1204c, 1204t, 1204r and 1205w, paired: 31 tasks, 64 cells a side):

| Harness | Tasks | Cells | Solved | Solve rate | Tasks solved ≥1 | Mean wall (s) | Median wall (s) | Mean $/cell | $/solved | Tool calls | Capped |
|---|---|---|---|---|---|---|---|---|---|---|---|
| mz | 31 | 64 | 59 | 92% | 29 | 147 | 67 | 0.18 | 0.19 | 13.3 | 1 |
| cli | 31 | 64 | 57 | 89% | 29 | 128 | 61 | 0.15 | 0.17 | 10.3 | 0 |

Every paired Sonnet cell since 2 Dec (all rounds but the 1204m ceiling test, 31 tasks, 122 cells a side):

| Harness | Cells | Solved | Solve rate | Tasks solved ≥1 | Mean wall (s) | Median wall (s) | Mean $/cell | $/solved | Tool calls | Capped |
|---|---|---|---|---|---|---|---|---|---|---|
| mz | 122 | 98 | 80% | 30 | 165 | 59 | 0.18 | 0.23 | 12.9 | 3 |
| cli | 122 | 92 | 75% | 29 | 139 | 54 | 0.15 | 0.20 | 9.9 | 0 |

Before the fix (1204, the 12 earlier tasks):

| Harness | Tasks | Cells | Solved | Solve rate | Mean wall (s) | Median wall (s) | Mean $/cell | $/solved | Tool calls |
|---|---|---|---|---|---|---|---|---|---|
| mz | 12 | 12 | 11 | 92% | 332 | 71 | 0.24 | 0.27 | 14.3 |
| cli | 12 | 12 | 8 | 67% | 130 | 59 | 0.19 | 0.28 | 11.8 |

Per task on the fixed build (cells are solved/run · mean cost · mean wall; 19 tasks ran in 1204c and again in 1204r, the other 10 in 1204c and again in 1205w, sympy-16597 and -13878 three times):

| Task | mz | cli | Better |
|---|---|---|---|
| django-10554 | 2/2 · $0.23 · 202s | 2/2 · $0.15 · 54s | tie |
| django-11138 | 2/2 · $0.24 · 70s | 2/2 · $0.21 · 65s | tie |
| django-12325 | 2/2 · $0.28 · 252s | 2/2 · $0.12 · 70s | tie |
| django-12708 | 2/2 · $0.12 · 42s | 2/2 · $0.11 · 37s | tie |
| django-13344 | 2/2 · $0.11 · 155s | 1/2 · $0.13 · 171s | mz |
| django-13449 | 2/2 · $0.16 · 42s | 2/2 · $0.13 · 35s | tie |
| django-13837 | 2/2 · $0.08 · 30s | 2/2 · $0.09 · 28s | tie |
| django-14007 | 2/2 · $0.07 · 28s | 2/2 · $0.09 · 30s | tie |
| django-14011 | 2/2 · $0.15 · 77s | 2/2 · $0.17 · 85s | tie |
| django-14631 | 2/2 · $0.11 · 116s | 2/2 · $0.10 · 108s | tie |
| django-15268 | 2/2 · $0.18 · 56s | 2/2 · $0.14 · 44s | tie |
| django-15503 | 2/2 · $0.13 · 37s | 2/2 · $0.11 · 31s | tie |
| django-15957 | 2/2 · $0.15 · 54s | 2/2 · $0.12 · 38s | tie |
| django-16631 | 2/2 · $0.09 · 35s | 2/2 · $0.11 · 47s | tie |
| pytest-6197 | 2/2 · $0.18 · 144s | 2/2 · $0.15 · 87s | tie |
| sympy-12489 | 2/2 · $0.14 · 61s | 2/2 · $0.12 · 56s | tie |
| sympy-13852 | 2/2 · $0.19 · 146s | 1/2 · $0.19 · 171s | mz |
| sympy-14248 | 2/2 · $0.21 · 73s | 2/2 · $0.23 · 78s | tie |
| sympy-17630 | 2/2 · $0.21 · 110s | 2/2 · $0.17 · 91s | tie |
| django-11400 | 2/2 · $0.11 · 45s | 2/2 · $0.08 · 37s | tie |
| django-11885 | 2/2 · $0.16 · 65s | 2/2 · $0.17 · 90s | tie |
| django-13128 | 2/2 · $0.11 · 42s | 2/2 · $0.14 · 65s | tie |
| django-15128 | 2/2 · $0.16 · 62s | 2/2 · $0.19 · 261s | tie |
| django-15629 | 2/2 · $0.21 · 64s | 2/2 · $0.22 · 66s | tie |
| django-16263 | 0/2 · $0.50 · 280s | 0/2 · $0.28 · 323s | neither |
| django-16560 | 2/2 · $0.17 · 44s | 2/2 · $0.14 · 37s | tie |
| pytest-10356 | 1/2 · $0.14 · 72s | 2/2 · $0.13 · 63s | cli |
| pytest-5787 | 2/2 · $0.23 · 83s | 2/2 · $0.19 · 64s | tie |
| sympy-13878 | 3/3 · $0.21 · 274s | 3/3 · $0.27 · 259s | tie |
| sympy-16597 | 3/3 · $0.32 · 1180s (capped) | 2/3 · $0.18 · 896s | mz |
| sympy-18199 | 0/2 · $0.06 · 33s | 0/2 · $0.07 · 29s | neither |

Tasks: mz solved more 3, cli solved more 1, tied 25, neither solved 2.
Cell pairs: only mz solved 3, only cli solved 1, both 56, neither 4.

**Headline.** On the fixed build mz solved 59 of 64 cells (92%) and the
CLI 57 (89%); before the 1205w second runs it was 52 of 54 (96%) against
49 (91%). Three cell pairs went to mz alone (django-13344, sympy-13852,
sympy-16597) and one to the CLI alone (pytest-10356, in 1205w); both
failed django-16263 and sympy-18199 every time. Over every paired Sonnet
cell since 2 Dec, mz solved 98 of 122 (80%) and the CLI 92 (75%): only mz
solved 12 cell pairs, only the CLI 6. mz still costs a little more per
cell ($0.18 against $0.15) and a little more per solved task ($0.19
against $0.17). Its median time is 3 s longer
on the fixed build and 6 s shorter on the release-only round 1204r (see
"Time").

### Second runs of the one-run tasks (1205w, 5 Dec)

The 10 tasks that had one cell a side on the fixed build (django-11400,
-11885, -13128, -15128, -15629, -16263, -16560, pytest-10356, -5787,
sympy-18199) ran once more a side, with `pair.sh` as before (two cells at
once, alternating order), on a release build of feat/0.21 from the w3
worktree and the w3 profile (bash ceiling 3600 s, the same settings as
w5's apart from what the bench sets itself). The round alone: mz solved 7
of 10 at a median 53 s and $0.17 a cell, the CLI 8 of 10 at 59 s and
$0.16. Tool calls 11.6 against 9.5.

One result flipped: **pytest-10356**, which mz solved in 1204c, mz lost
this time and the CLI solved again. Both wrote nearly the same fix
(collect `pytestmark` across the class's `__mro__`), but mz walked the MRO
reversed (`reversed(obj.__mro__)`, base classes first) and the hidden
`test_mark_mro` wants the class's own marks first. A model's choice
between two readings of the issue, not the harness: the CLI chose the
other order. Every other task repeated its first result, including both
sides failing django-16263 and sympy-18199 again. django-15128's CLI mean
(261 s) is one slow 1204c cell (470 s); this time it took 53 s.

### What changed in the app

1. **A new chat read the system prompt from cache instead of writing it**
   (5924eab). Claude Code caches a system prompt only whole, and ours had
   the working directory, the date and the repository map in the middle.
   Every new chat, and so every bench cell, wrote about 20k tokens (prompt
   and tool list) to cache at the 1-hour price. The CLI read most of its
   own from cache. The environment and the repository map now go last, and
   the CLI bridge moves them to the top of the first message. The first
   step of an mz cell went from 20,369 tokens written and 0 read to 3,702
   written and 17,789 read. mz's cost gap fell from about +25% a cell
   (1204: $0.24 against $0.19) to about +10% (1204c: $0.18 against $0.15).
   This helps every Claude Code chat, not only the bench.
2. **bash's timeout reads as a ceiling a hanging command uses up**
   (c4d5c9d). On sympy-16597 the model gave a broad test run the whole
   hour (`timeout: 3600`). Its change made a test loop, and the cell sat on
   that one call until the bench's cap, where the CLI's `Bash` stops at
   10 minutes. The new wording did not stop it: in 1204t the model again
   asked for 1800 s and one of the two cells hit the cap. See "Time" below.
3. **Tried and reverted: edit naming the flat form for one change**
   (13dbab3, reverted in 1c2152c). On Haiku, mz wrote every edit as an
   `edits` array of one block and broke its JSON the same way each time
   (`"old_text">` instead of `"old_text":`): 15 refused calls in 3 of 8
   cells in 1204h, 12 in a row in django-16560, which it then lost. The
   CLI's flat `Edit` never failed, and Sonnet never did it. The new
   description named the flat `path`/`old_text`/`new_text` form for one
   change, but on the rerun (1204h2) Haiku broke 18 calls in 4 of 8 cells,
   so the wording made no difference and was reverted. Still open: a
   parser that accepts `">` as `":`, or the flat form only for models that
   break the array, would each need their own test.

**Bench fix (outside the repo).** `swe.py` now gives every test run its own
`TMPDIR`. pytest's own test suite leaves directories it can't delete in the
shared `pytest-of-<user>`. The next pytest run's cleanup of those failed the
setup of all 146 tests, so mz's pytest-6197 cell was graded as a failure.
Graded again with its own `TMPDIR`, the same patch passes 2/2 and 145/145.
The row says `"regraded"`.

### Where mz loses or both fail

- **django-16263** (both, every run since 2 Dec): the model removes unused
  `annotate()`s but not an unused `alias()`. The model's limit, not the harness.
- **sympy-18199** (both in 1204c): the issue asks for one thing, and the
  hidden test also needs `solveset` changes. The model's limit.
- **sympy-16597**: mz solved it in all 4 runs on 4 Dec and the CLI in 2 of 4.
  But 2 mz runs sat on a hanging test until the cap (see 2 above).
- **Haiku django-11400 and -16560** (mz lost cells the CLI solved): -16560
  was the edit JSON failure above. In -11400 mz's failed cell changed 1 file
  where the fix needs 3; the CLI made the full change both times.

### Time

On the debug build (1204c) mz's median cell took 67 s against the CLI's
57 s. The parts:

- **Before the first step: 2.8 s** (median). That is the app building the
  repository map of a fresh checkout. It takes 0.3 s on pytest and 2.6–3.2 s
  on django and sympy. Timed through the API on a fresh django checkout,
  the first build took 6.1 s and later turns 0.13 s. The bench ran a debug
  build until 1204t. In everyday use a project's map is built once.
- **Two more steps** (median 12 against 10) **and five more tool calls**
  (14 against 9). mz reads, greps and edits with separate tools, where the
  CLI chains `sed`, `grep` and `python` in one `Bash` call. Time per step is
  the same (5.5 s against 5.2 s).
- **Not effort.** mz sends `--effort medium`. The CLI's default, measured
  by output tokens on the same prompt three times at each level, behaves
  like medium (621 tokens on average, against 668 at medium and 732 at high).
- **Long commands** dominate the means, not the medians: one hung sympy
  test costs mz 45 minutes and the CLI 10 (its `Bash` ceiling).

**On a release build the gap goes.** The app's time before the CLI starts
is 0.46 s on release against 2.8 s on debug. Round 1204r ran 19 tasks again
on release: mz solved 19 of 19 at a median 63 s and $0.16 a cell, the CLI
18 of 19 at 69 s and $0.14. The two more steps remain (13.6 tool calls
against 10.2), and they cost about as much time as the CLI's chained
commands take to run. No app change was needed for time beyond the cache
fix: the debug build was the bench's, not the users'.

**The bash ceiling (1204m).** To test whether a 10-minute ceiling like the
CLI's would have saved sympy-16597, round 1204m set the app's
`bashMaxTimeoutSecs` to 600 (default 3600; settable through
`PATCH /api/settings/app_settings`) and ran the pair twice.
mz solved both (1107 s and 841 s, $0.23 and $0.25) and
neither reached the bench's cap; the CLI solved 1 of 2 (1317 s and 713 s).
On the default 3600 s, 5 of mz's 8 runs of this task since 3 Dec sat on
a hung test until the cap (3 of them with a passing patch already in place). Two runs are too few to change the default, but
the setting is there for anyone running long unattended tasks. The w5
profile is back on 3600.

### Haiku: is there an intelligence cap?

Two paired rounds of 8 tasks (1204h, then 1204h2 on the build with the
edit wording above), `claude-haiku` on both harnesses:

| Harness | Tasks | Cells | Solved | Solve rate | Tasks solved ≥1 | Mean wall (s) | Median wall (s) | Mean $/cell | $/solved | Tool calls |
|---|---|---|---|---|---|---|---|---|---|---|
| mz | 8 | 16 | 11 | 69% | 6 | 104 | 83 | 0.02 | 0.02 | 16.6 |
| cli | 8 | 16 | 12 | 75% | 6 | 111 | 70 | 0.02 | 0.02 | 16.7 |

| Task | mz | cli | Better |
|---|---|---|---|
| django-11400 | 1/2 | 2/2 | cli |
| django-13128 | 2/2 | 2/2 | tie |
| django-15629 | 0/2 | 0/2 | neither |
| django-16560 | 0/2 | 2/2 | cli |
| django-11885 | 2/2 | 2/2 | tie |
| pytest-5787 | 2/2 | 2/2 | tie |
| pytest-10356 | 2/2 | 0/2 | mz |
| sympy-13878 | 2/2 | 2/2 | tie |

Yes, there is a cap, and it is the model's. Sonnet solved all 8 of these on
both harnesses; Haiku solved 69–75% of cells. Its losses are partial
fixes, not missing tools: django-15629 (both), django-16560 (mz changed 1
file of the 4–5 the fix needs, twice), pytest-10356 (the CLI, twice).
Haiku cells cost about a tenth of Sonnet's ($0.02 a cell on both
harnesses) and take more steps (17 tool calls against 11–14). The
harness moves Haiku's result by a cell or two either way; only mz has the
`edits` JSON fault (fix 3), which cost it django-16560 in 1204h.

### Local model (Ornith)

Unsloth Studio on this Mac already serves **Ornith-1.5-35B-A3B** (Q4_K_M
GGUF, 20 GB, plus a 0.9 GB vision projector) through its own
`llama-server` on 127.0.0.1, with a 64k context, 4 slots and a unified KV
cache. It answers both the OpenAI API (`/v1/chat/completions`) and the
Anthropic one (`/v1/messages`), so both harnesses could run on it, paired:
mz through an OpenAI-compatible provider, the CLI through
`ANTHROPIC_BASE_URL`. `run.mjs` takes `LOCAL_BASE` and `LOCAL_KEY` for that,
and a two-line probe through the CLI worked (18 s). The server needs Studio's
API key, and using it for the bench was blocked by the permission check,
so no Ornith cells have run. That needs the user's go-ahead. Nothing needs
downloading. Other Ornith copies in the Hugging Face cache (1.0-35B MLX
4/8/6-bit, 1.5 MLX 4-bit) hold only their READMEs.

### Compete mode (decision 10)

The same tasks on mz alone and on mz with `/agents compete` (armed through
`POST /api/chats/:id/compete`), Sonnet, one cell at a time so a pair's
candidates never share the machine with the other cell. The tasks are the
8 hardest for single-agent mz: the two it never solves (django-16263,
sympy-18199), the ones it lost or was slow on (sympy-13852, django-13344,
pytest-6197, sympy-13878, sympy-16597), and django-15629, which Haiku
missed.

**An app fix first** (8938da6). The first compete cell (1205k) ranked its
candidates and then waited on `compete_pick`. The pick names no path, so
under the bench project's edit boundary (`{project}`) it was always asked
about. Nobody answered, the lead gave up after 5 minutes, and no change
reached the project. The pick now counts as an edit in the project, and
under a deny list it still asks. That cell is marked `skip` and the round
was run again (1205c).

Round 1205c (8 tasks, one pair each, review on):

| Harness | Cells | Solved | Mean wall (s) | Median wall (s) | Mean $/cell | Tokens/cell | Tool calls |
|---|---|---|---|---|---|---|---|
| mz with compete | 8 | 6 (75%) | 457 | 215 | 0.81 | 1.35M | 40.9 |
| mz single | 8 | 6 (75%) | 123 | 95 | 0.22 | 0.53M | 16.1 |

| Task | compete | single |
|---|---|---|
| django-16263 | 0/1 · $1.03 · 210s | 0/1 · $0.31 · 123s |
| sympy-18199 | 0/1 · $0.32 · 95s | 0/1 · $0.05 · 24s |
| sympy-13852 | 1/1 · $0.55 · 210s | 1/1 · $0.25 · 57s |
| django-13344 | 1/1 · $0.44 · 486s | 1/1 · $0.11 · 111s |
| pytest-6197 | 1/1 · $0.69 · 220s | 1/1 · $0.23 · 79s |
| sympy-13878 | 1/1 · $1.03 · 375s | 1/1 · $0.30 · 261s |
| django-15629 | 1/1 · $0.73 · 175s | 1/1 · $0.22 · 72s |
| sympy-16597 | 1/1 · $0.71 · 1881s | 1/1 · $0.30 · 260s |

$ per task is what the CLI reported. The lead's CLI processes that ended
without a result line report no cost, so
the $0.81 mean adds those at prices fitted to the 326 Sonnet processes that
did report (within 3% on 80% of them); the per-task column leaves them out.
Every run used 2 candidates.

Compete solved the same 6 tasks as single-agent mz, at about 3.7× the
cost, 2.5× the tokens and 3.7× the mean time. On django-16263 and
sympy-18199 both candidates passed their own tests and missed what the
hidden test checks, as the single agent does, so the pick had nothing
better to choose from. On
these tasks the single agent was already right where it was going to be
right; compete would pay where one attempt sometimes misses (the tasks a
single agent solves in 1 of 2 runs), which this round had too few of to
show.

**Review off** (1205cn: the lead told to pass `review: false`, against
compete as before, on 3 tasks):

| Harness | Cells | Solved | Mean wall (s) | Mean $/cell | Tokens/cell |
|---|---|---|---|---|---|
| compete, review off | 3 | 3 | 305 | 0.65 | 1.00M |
| compete, review on | 3 | 2 | 290 | 0.59 | 1.05M |

Too few to tell what the review adds. The review-on cell that failed,
sympy-13852, has no review recorded either, and both of its candidates
failed the task's test command (in the review-off run the lead traced
that to old sympy's `collections.Iterable` on Python 3.9), so the lead
picked between two fixes with no test signal, and picked the wrong one. The review that did run found real things: on
pytest-6197 that a candidate had deleted `test_skip_package`, and on
django-13344 an unasked-for release note. Neither changed the grade.

### Not done

- Ornith cells (above).
- A second Sonnet run of the 10 tasks 1204c ran only once on the fixed
  build (19 others ran twice, sympy-16597 and -13878 three times).
- The team harnesses on the new tasks.
- Haiku's `edits` JSON fault in mz (fix 3): not recoverable (no `new_text` is ever sent), so since f8a5296 the refusal says where it broke and asks for the flat form. Round 1205e (HS=mz, w2): 13 refused calls in 3 of 8 cells, each cell changed course after the first refusal; see RELEASE_PLAN, 5 Dec. Round 1205f, Haiku, multi against flat `edit` (`edit_form`), 8 tasks ×2: 10/16 against 11/16 solved, 11 refusals against 0, $0.37 against $0.33.
- Bench files: `~/.claude/skills/multizone-harness/bench-cc/swe/` is not a
  git repository. Changed there: `pair.sh` (new: paired rounds, `HS` for any
  two harnesses, `SEQ` to run a pair's cells one after the other, the
  usage pause), `table.mjs` (paired and balanced report, per-task grid),
  `run.mjs` (`MODEL`, `PAIR`, `LOCAL_BASE`/`LOCAL_KEY`, the `compete` and
  `compete-norev` harnesses), `swe.py` (`TMPDIR` per test run), `batch.sh`
  (points at `pair.sh`). `ROUND=1204c,1204t,1204r node table.mjs` prints
  the main tables above; `H=mz,compete ROUND=1205k,1205c` the compete one.

## Hard tasks, mz vs cli (2026-12-06)

The 8 tasks of the compete eval (1205c): the two neither side has solved
(django-16263, sympy-18199) and the ones mz lost or was slow on
(sympy-13852, django-13344, pytest-6197, sympy-13878, sympy-16597), plus
django-15629, which Haiku missed. These are the 3–8 minute, several-approach
tasks the benchmark rule weighs above the quick ones.

**Method.** As above: `pair.sh`, mz and cli side by side, two cells at
once, launch order alternating, Sonnet (`claude-sonnet-5-5`, Claude Code
2.1.332). Two rounds, one cell a side each: 1206h, then 1206h2 (the same 8,
sympy-16597 first). Release build of feat/0.21 at 9f56c7f from the w3
worktree, w3 profile with w5's bench settings (bash ceiling 3600 s, review
off); the app started with the CLI shim first on `PATH`. A first attempt at
1206h started the app without the shim, so its mz cell had no metrics; that
pair (django-16263) is marked `skip` and was run again.

| Harness | Cells | Solved | Solve rate | Mean $/cell | $/solved | Median wall (s) | Max wall (s) | Mean wall (s) | Tool calls | Capped |
|---|---|---|---|---|---|---|---|---|---|---|
| mz | 16 | 11 | 69% | 0.23 | 0.34 | 222 | 2703 | 410 | 16.9 | 1 |
| cli | 16 | 10 | 63% | 0.20 | 0.32 | 142 | 763 | 203 | 13.3 | 0 |

By round: 1206h mz 5/8 ($0.24 a cell), cli 4/8 ($0.19); 1206h2 mz 6/8
($0.23), cli 6/8 ($0.21). Total spend $3.75 (mz) and $3.21 (cli).

| Task | mz | cli | Better |
|---|---|---|---|
| django-16263 | 0/2 · $0.51 · 557s | 0/2 · $0.33 · 401s | neither |
| sympy-18199 | 0/2 · $0.08 · 35s | 0/2 · $0.05 · 23s | neither |
| sympy-13852 | 1/2 · $0.14 · 98s | 1/2 · $0.17 · 150s | tie |
| django-13344 | 2/2 · $0.14 · 317s | 1/2 · $0.13 · 170s | mz |
| pytest-6197 | 2/2 · $0.19 · 105s | 2/2 · $0.14 · 85s | tie |
| sympy-13878 | 2/2 · $0.28 · 303s | 2/2 · $0.36 · 214s | tie |
| django-15629 | 2/2 · $0.33 · 83s | 2/2 · $0.23 · 68s | tie |
| sympy-16597 | 2/2 · $0.20 · 1783s (capped) | 2/2 · $0.19 · 514s | tie |

Cell pairs: only mz solved 1, only the CLI 0, both 10, neither 5.

**Where the sides differ.**
- **django-13344, 1206h: mz solved, the CLI didn't, with an empty patch.**
  The CLI had written the fix, then ran one Bash command that stashed it,
  ran the test suite for a baseline and meant to pop the stash afterwards.
  Claude Code moved that long command to the background, and the CLI ended
  its print-mode turn with "I'll wait for the background notification",
  which never comes in `-p`. The cell was graded with the change still
  stashed. A harness difference: mz's `bash` runs a long command in the
  foreground up to the ceiling, so the stash was popped. In 1206h2 both
  solved it.
- **sympy-16597: same result, 3.5× the time.** In 1206h2 mz asked for an
  1800 s timeout on `bin/test sympy/core sympy/assumptions sympy/functions`,
  which hangs with the change, waited the full 30 minutes, and its last test
  run then ran past the bench's 40-minute cap (2703 s, `fetch failed`; the
  fix was already in, so it passed). The CLI's `Bash` stops at 10 minutes.
  This is the "long commands" cost from *Time* above, now on a release
  build. Without that cell mz's mean wall is 257 s.
- **Same result every time:** both sides failed django-16263 and
  sympy-18199 in both rounds, the same hidden tests as before
  (`test_unused_aliased_aggregate_pruned`, `test_solve_modular`).
  sympy-13852 went the same way on both sides in each round: both missed
  `polylog(2, 2)` in 1206h (the hidden `test_polylog_values` checks a value
  the issue doesn't name) and both solved it in 1206h2.

**Weighted headline.** Counting these 16 hard cells a side double against
the 31-task fixed build (64 cells a side; the 8 tasks are in it too): mz
(59 + 2 × 11) / (64 + 2 × 16) = 81/96 = **84%**, the CLI (57 + 2 × 10) / 96 =
77/96 = **80%**. On the hard tasks alone: 69% against 63%, $0.23 against
$0.20 a cell. mz's lead on the hard set is one cell pair (the stash), so it
is within the noise of two runs. The CLI is faster on the median (142 s
against 222 s), and mz's long tail comes from its long-running commands.
That trade cut both ways in this round: it cost mz 40 minutes on
sympy-16597, and the CLI's background-and-stop lost it django-13344.

`ROUND=1206h,1206h2 node table.mjs` prints the tables.

## A local model: Qwen4-35B-A3B, mz vs cli (2026-12-08)

The user's local model (oMLX on the Mac mini, `mlx-community--Qwen4-35B-A3B-oQ4e-mtp`), the same for both sides: mz talks to its OpenAI endpoint, the CLI to its Anthropic one (`ANTHROPIC_BASE_URL`). No Claude plan use. Ten SWE-bench Verified tasks that Sonnet always solves or nearly always does (django-13837, -14007, -15503, -16631, -12708, -13449, -13128, -15629; sympy-12489; pytest-5787), each twice, paired and balanced as before (`pair.sh`). Graded the SWE-bench way. Cost columns mean nothing here: the CLI's figure is its own estimate for a model it doesn't know, and mz's is 0.

| Round | mz | cli | Median time, tasks both solved | Total time |
|---|---|---|---|---|
| 1208r: mz at its default 30 steps a turn | 12/20 | 20/20 | mz 326 s, cli 606 s | mz 156 min, cli 218 min |
| 1208t: mz at `maxToolSteps` 100 | 16/20 | 20/20 | mz 287 s, cli 420 s | mz 128 min, cli 221 min |

- **At 30 steps, every mz failure ran out of steps** (several said so: "I ran out of tool steps before applying the edit"). Sonnet fits a task in 30; this model doesn't. The CLI has no step cap.
- **At 100 steps, three of the four mz failures were the loop guard** (`llm::runaway`): the model re-ran an identical `grep` that had found nothing, and the turn was stopped ("I got stuck in a loop and the run was stopped"). The CLI lets the model carry on and it recovers.
- **The fourth (django-15629, run 1) waited on an edit approval that never came**, in a bench project that approves every category with `editAllow: ["{project}"]`. Explained 9 Dec: the model sent `edit` with one `edits[]` block and no `path` anywhere, and under an `editAllow` boundary a call whose path can't be read is asked about. Such a call is now refused as invalid arguments before approval.
- mz was faster on most tasks it solved (median about a third less), and needed up to 108 tool calls where the cap allowed it.

Questions for the user: raise the default step cap (or scale it by model), and have the loop guard warn first (tell the model it already ran that call and what came back) instead of ending the turn.

**The lean prompt, same model, both at 100 steps (1208s):** mz with the full prompt against `mzlean` (no skills catalog, no plan block, one-sentence tool descriptions; about 5k tokens lighter). Full 16/20, lean 13/20. Five tasks only the full prompt solved, two only the lean one. Where both solved, the time was the same (median 321 s vs 326 s) but the lean prompt took more tool calls (median 56 vs 34): the model used the tools worse with short descriptions. The three cuts were tested together, so which one costs the most isn't isolated; the tool descriptions are the likeliest. Across 1208t and 1208s, mz at 100 steps solved 32/40.

## System prompts: MultiZone vs Claude Code (2026-12-09)

What each actually sends on the first request of a coding task. MultiZone: `POST /api/first-request` on a seeded profile (32 skills) for the bench's zone (zone prompt `bench-cc/zone-prompt.txt`, the 14 bench tool groups). Claude Code 2.1.332: `claude -p "say hi" --setting-sources "" --strict-mcp-config --no-session-persistence` with `ANTHROPIC_BASE_URL` pointed at a recorder that saves the body and answers 400. Tokens are chars/4, the estimate `first-request` itself uses.

| | MultiZone (before) | Claude Code |
|---|---|---|
| System prompt | 5.7k: zone prompt 0.4k, loop rules 0.4k, trust 0.2k, plan offer 0.3k, skills catalog 4.4k, environment 0.1k | 1.7k system + 2.6k in two context messages (environment, agent types, skills list, git status) |
| Tools | 28 tools, 6.7k | 12 tools and a `ToolSearch` for 11 deferred ones, 8k; 21 tools, 15k when the model id is unknown and nothing is deferred |
| Search tools | `grep`, `glob` | none in this build: search goes through `Bash` (`grep`, `rg`) |

**Structure.** Claude Code's system prompt is short and general (harness, safety, privacy, memory, "act when you know enough"); the coding rules live in the tool descriptions, with every parameter described. Ours puts more in the system prompt: the loop rules, the trust rules, the plan offer and, before today, every skill's whole description, which was three quarters of it.

**Search.** Claude Code has no search tool here and its `Bash` says only to avoid `cat`/`head`/`sed`/`echo` "unless … a dedicated tool cannot accomplish your task"; the model greps in the shell. Ours forbade searching from the shell outright, and our `grep` takes a Rust regex, where `a\|b` (what a model used to GNU grep writes) is a literal pipe that matches nothing: one plausible source of the empty-grep repeats.

**Reading and editing.** Claude Code's `Read`: "When you already know which part of the file you need, only read that part" and "Do NOT re-read a file you just edited to verify". Its results are `cat -n`, so line numbers come with every read. Ours returns the text without line numbers, inside JSON that repeats the path twice and a citation instruction on every read. Claude Code's `Edit` requires `file_path` in the schema; ours requires nothing (a multi-file edit puts `path` on each block) and gave `path` no description at all, which is how the 15629 call went out with none.

**Tests and errors.** Claude Code: "Report outcomes faithfully: if tests fail, say so with the output". Ours says the same in the zone prompt and in `bash`'s `timeout` text ("Run the tests for the code you changed before a whole suite"). On a refusal both say "don't retry verbatim". On repeated failure Claude Code says nothing and has no guard; ours had a rule ("the turn is stopped if you repeat a call") and a guard that ended the turn on the first trip.

**What Claude Code says that ours lacked:** "When you have enough information to act, act. Do not re-derive facts already established in the conversation", which is the 12489 failure exactly (the same test run nine times to re-check a result it had). And "you don't need to wrap up early", where ours tells the model to write down what a fresh start would need "before it is lost". **What ours has that Claude Code doesn't:** the never-announce-without-acting rule, the batching rule, "finish with a written answer", and the trust block; all cheap and aimed at small models.

Recommendations, most useful first:

1. **Applied.** Say "act on what a result told you; don't re-run a search, read or test to check it again; an empty search is an answer" in the loop rules, beside the (now warn-first) repeat rule. Same size as the line it replaces.
2. **Applied.** Describe `edit`'s `path` (required unless every block has its own) and each block's `path`, and `read`'s `path`. The missing description is what let the 15629 call go out.
3. **Applied.** `grep`: no matches is an answer, change the pattern or path rather than re-running it; alternatives are `a|b`, not `a\|b`.
4. **Applied.** `read`: read just the lines you need when you know them; don't re-read a file to check an edit, its result is the diff. `bash`: no reading, writing or editing files from the shell, but a shell search is allowed for what `grep`/`glob` can't do.
5. **Applied (points 3 and 1 of the brief).** Skills catalog cut to triggers (see the table below) and the step cap made a backstop the model isn't told about.
6. **Not applied: line numbers in `read` results**, and dropping the citation instruction and the duplicate path from a code read. Probably worth more than any wording here for edit-heavy tasks, but it changes a result format the UI, the tests and `edit`'s lenient matching rely on. Next, with a bench pair.
7. **Not applied: the zone prompt's "Restate the problem and confirm assumptions before writing a lot of code"** (the Code Companion starter). In a run nobody answers, "confirm" invites a stop. It is the user's zone text once seeded; change the starter for new installs after a bench pair.
8. **Not applied: the context line** ("before it is lost") against Claude Code's "you don't need to wrap up early". Ours has no automatic compaction to promise, so the wording is true; revisit with rolling context on by default.

Sizes, same profile and zone, before and after this round:

| | Before | After |
|---|---|---|
| Skills catalog | 4,400 (32 skills, whole descriptions) | 1,181 (31 skills, triggers; `frontend-design` retired) |
| Loop rules | 405 | 443 |
| System prompt | 5,717 | 2,536 |
| Tools | 6,657 | 6,794 (`read` +53, `edit` +39, `grep` +30, `bash` +14) |
| First request, total | 12,378 | 9,334 |

Not yet benched: the next local-model pair should run with all of this (200-step backstop, warn-first loop guard, the trimmed catalog and the wording).


**After the 9 Dec changes (1209a):** the 200-step backstop, the loop guard that warns first, the trimmed skills catalog, the wording from the Claude Code comparison and the path-less edit fix (feat/0.21 at e7cf5fb), on the same tasks and model, four cells at once on the server (`run4.sh`). Each row now carries the server's tokens per second over the cell's window (`localTps`, all cells together); a time "at the median speed" is the wall time scaled by that over the round's median (19.8 tok/s, range 9.4–40.1).

| | mz | cli |
|---|---|---|
| Solved | **19/20** | 18/20 |
| Median time, both solved (17 pairs) | 351 s | 679 s |
| The same at the median server speed | 381 s | 779 s |
| Faster in | 12 of 17 pairs | 5 of 17 |
| Total time | 188 min | 290 min |

The CLI's two misses are the model's own (django-16631: it decided no change was needed; django-15629: half the fix). mz's one miss (django-13449, run 2) ran 45 minutes and 207 tool calls without settling: with the cap gone, a run that can't converge goes on until the backstop. From 12/20 at the old 30-step default to 19/20.

## Leader and worker: a Sonnet lead, local workers (2026-12-10)

A first, brief test of the user's idea (one rep, six tasks Sonnet found hard). `teamlocal`: the Code Team Lead on Sonnet through Claude Code, every specialist on the local Qwen4-35B-A3B (4-bit MLX), the lead told to plan, brief, check and send back, and to do as little reading, editing and testing itself as it can. Against mz on the local model alone (same round, 1210a, four cells at once) and Sonnet alone in mz (earlier rounds, same tasks).

| | Solved | Claude spend, 6 tasks | Typical time |
|---|---|---|---|
| Local alone | 5/6 | $0 | 11–45 min |
| Sonnet lead + local workers | 4/6 | $0.75 | 6 min once, otherwise at the 45-min cap |
| Sonnet alone (history) | about 5.5/6 | about $1.19 | 1–13 min |

- The lead's own planning and checking is most of what Sonnet costs, so the saving was about a third, not an order of magnitude. Cells cut off at the cap may be undercounted.
- It was worse and much slower than either side alone: the lead waits on slow local workers, re-briefs them, and five of six cells ran into the 45-minute cap.
- The one clear win: django-13449, which the local model failed alone, the lead got in 6 minutes for $0.09.
- These tasks weren't hard for the local model (5/6), so the test can't show the lead adding much. A fair test needs tasks the local model fails alone, and a lead that checks and steers rather than re-briefing everything.

## Sonnet speed: mz against the CLI on 3-8 minute tasks (2026-12-11, w1)

Question: is a Claude Code zone slower than the plain CLI on Sonnet at the same score, on the longer multi-step tasks? Round 1211w1a: 6 tasks, 3 reps each, mz and cli side by side per pair (`pair.sh`, order alternating), Sonnet, release build of feat/0.21 at fa6e0b5 (profile ww1, CLI shim first on `PATH`). Tasks: django-13344, sympy-13878 (the two 5-9 minute ones), django-14631, django-12325 and django-10554 (the ones where an earlier debug-build round had mz 3-6x slower), and sympy-17630 (a miss on both sides, kept out of the timings). 36 cells; spend $3.05 (mz) and $3.18 (cli) at list price for 18 cells each. Other workers' cells shared the machine, so absolute times are noisy; each pair shares its hour.

| Task | mz solved · wall s (3 reps) · median | cli solved · wall s · median |
|---|---|---|
| django-13344 | 3/3 · 108 / 301 / 282 · 282 | 3/3 · 288 / 281 / 277 · 281 |
| sympy-13878 | 2/3 · 532 / 347 / 547 · 532 | 3/3 · 554 / 287 / 644 · 554 |
| django-14631 | 3/3 · 131 / 94 / 97 · 97 | 3/3 · 118 / 103 / 96 · 103 |
| django-12325 | 3/3 · 88 / 70 / 372 · 88 | 3/3 · 121 / 71 / 79 · 79 |
| django-10554 | 3/3 · 40 / 43 / 50 · 43 | 3/3 · 46 / 61 / 47 · 47 |
| sympy-17630 | 1/3 (same hidden test) | 1/3 (same) |

Over the 12 cells a side on the four tasks both sides solved every time: median wall mz 97 s, cli 103 s; mean 140 against 132 s; steps 11 against 12; tool calls 14 against 11; $0.14 a cell on both. Over all 18 cells the tool mix is the one difference (mz: 152 `bash`, 37 `edit`, 32 `read`, 9 `grep`; cli: 212 `Bash`), with the same steps (12.7 against 13.0), the same cache read per cell (328k against 336k) and the same output tokens (5.7k against 5.8k).

**Finding: no speed gap on the release build.** Per pair the sign flips (mz faster in 9 of 15 pairs where both solved). The two cells that look slow are the model's choices, not the harness: django-12325 mz rep 3 (372 s, $0.30) ran the whole django suite serially, 247 s of one `bash` call, the cli did not in that pair; sympy-13878 mz rep 2 failed after 346 s with only 7 tool calls (a wrong fix, not a stall; the same task cost the cli 287-644 s). The one mz miss against a cli solve is that cell: 17 of 18 pairs solved the same on both sides, so 1 of 18 is within the noise of a 3-rep round and not a time effect.

**No app change was made.** The timings point at none: before the first step is about 2 s on both sides, time per step is the same, and the extra tool calls (mz batches reads and greps the CLI chains into one `Bash`) cost steps neither side. A prompt or wording change would have to beat a spread of 100-300 s per cell on these tasks, so detecting less than that would need 10+ reps a cell. The older 3-6x gaps (django-10554 337 s, django-12325 412 s in 1204r) did not reproduce in 3 reps each: they were one-off long commands, as the *Time* section found.

Not checked: Haiku or Opus; the local model (not used this round); the debug build; sympy-16597 (the hung-test task, the known 3600 s bash ceiling); a line-number or lean-prompt variant on Sonnet. The runner log is `bench-cc/swe/tmp/round-1211w1a.log`, `ROUND=1211w1a` in `swe/results.jsonl`.

## Leader and worker, the fair round (2026-12-11)

The 10 Dec test was too easy and the lead re-briefed to the cap. This round: seven SWE-bench Verified tasks, picked from earlier results and a screening run (nine more tasks, local alone, 1211scr), and a lead that steers. **What changed in the lead:** `build_leader_preamble` (context.rs) and the Code Team Lead prompt (defaultZones.ts) now say: when a sub-agent reports, read `git diff` and its test output; if wrong, send *that* sub-agent a one-to-three-sentence correction (file, function, what is wrong, the command that must pass) with `send_subchat_message`, never the whole brief and never a fresh agent; after three corrections make the last small edit yourself; and don't wait idle: poll `collect_subagents` with a 60-120 s `timeout_seconds` and inspect the diff and `team_status` between polls. Bench harness `teamsteer` (same zones as `teamlocal`: lead on Sonnet through Claude Code, specialists on the local Qwen4-35B-A3B; the ask no longer tells the lead to re-brief until the tests pass).

**The tasks.** The local model solved 10 of the 11 tasks screened in 1211scr on the first try, so tasks it "fails alone" are scarce: sympy-17630 (failed alone, and in an earlier round too) and django-13449 (it failed 6 of 11 earlier mz runs, and failed here); the other five are ones it solves only sometimes or slowly (django-15629 and -14007 failed 5 and 4 of 10 earlier mz runs; django-12325, sympy-13878 and django-13344 took 12-26 min alone). **None of the seven takes Sonnet 3-8 minutes**: Sonnet alone took 0.5-4.8 min (12 min for all seven). The tasks Sonnet needs that long for (sympy-13878's slow runs, sympy-16597) the local model solves too slowly to compare, and the ones Sonnet fails (django-16263, sympy-18199) can't show a lead helping.

| Cell (7 tasks) | Solved | Claude spend | Wall time, total | Longest cell |
|---|---|---|---|---|
| Local alone (1 rep; 1211scr + 1211la) | 5/7 (fails: sympy-17630, django-13449) | $0 | 87 min | 26 min |
| Sonnet lead + local workers, `teamsteer` (2 reps = 14 cells) | 13/14 (6/7 and 7/7) | $2.01 for 14, so $1.00 per rep of 7 | 135 min for 14, so 67 min per rep | 37 min |
| Sonnet alone in mz (1 rep) | 7/7 | $1.07 | 12 min | 4.8 min |

Per task, lead reps (solved, minutes, $): sympy-17630 yes 23 min $0.28 / **no** 2 min $0.09; django-13449 yes 10 $0.08 / yes 2 $0.09; django-12325 yes 5 $0.10 / yes 7 $0.11; django-13344 yes 4 $0.09 / yes 5 $0.10; django-15629 yes 37 $0.29 / yes 4 $0.19; django-14007 yes 15 $0.10 / yes 4 $0.08; sympy-13878 yes 6 $0.17 / yes 12 $0.23.

- **No cell hit the cap** (the 10 Dec round hit it 5 times of 6). Median lead cell 6 min. A lead cell spawned one or two specialists, polled `collect_subagents`, and finished with 5-27 tool calls of its own.
- **The lead steered rarely**: `send_subchat_message` appeared in 4 of 14 cells (sympy-17630 rep 1, django-15629 rep 1, sympy-13878 both reps). The rest accepted a worker's first report after a `bash` of its own. The one miss (sympy-17630 rep 2) was the lead accepting a wrong fix in 2 minutes: checking is only as good as the test it runs, and the issue's hidden test is the thing it can't run.
- **The lead rescued the two tasks local fails alone, 3 of 4 times** (sympy-17630 once of 2, django-13449 twice of 2), at $0.08-0.28 a cell.
- **Spend is the same as Sonnet alone, not a third**: $1.00 against $1.07 per seven tasks. The tasks are too small for the lead's planning and checking to cost less than just doing them. And a lead cell takes five times as long (67 min against 12 for seven).

**Verdict.** On tasks like these the lead+local mode isn't worth it for speed or money: Sonnet alone solves them in 1-5 minutes for about 15 cents. The local model alone is free and gets 5 of 7. The lead's value shows only on a task the local model fails and Sonnet solves, where it turned two failures into passes for under 30 cents (3 of 4 attempts). So: use it when you want to spend Claude's budget on the hard part but not the whole job, on a task big enough that Sonnet alone would be dearer than lead-plus-checks (this suite has none: Sonnet's dearest cell was $0.25) and when you can wait. It is a poor fit when the answer is needed quickly or the task is small. A fair test needs tasks that cost Sonnet $1+ and several minutes; this Verified subset has few, since the ones that long are the ones Sonnet itself fails. Two reps per cell is not enough to separate 13/14 from a flaky 12/14.

**Not checked:** the new lead wording against the old (`teamlocal`) on these same tasks (the 10 Dec cells are different tasks); one rep of local alone and of Sonnet alone; tasks that cost Sonnet $1+; a worker model slower or weaker than this one; whether the steering text, the ask or the smaller tasks caused the lack of cap hits.

## Local model: which tool descriptions and defaults help? (2026-12-11, w2)

Question: can a tool description or default make the local Qwen4-35B-A3B solve more or run faster? Method: its 40 default-config mz transcripts (rounds 1209a, 1210a, 1211scr, 1211la), then three A/Bs on django-13449, -15629 and -14007 (the tasks it fails or is slow on), 3 reps each, A and B side by side on the local server (two cells at once, `swe/ab-w2.sh`), debug build of feat/0.21 at b393a62.

**What the transcripts say.** Tool-call errors are rare: about 20 in 248 `edit` calls (7 missing `path`, 4 old_text not found, a few "Read X before changing it"), 3 bash timeouts. Wrong anchors and malformed calls are not what costs it. Wall time is 81% model generation (21.9k s of 27k s), 17% `bash`. Only 9% of steps carry more than one tool call, so steps are about equal to calls. The failures are loops: the same grep returning nothing 8 times (13449), the same `execute_code` call until the 45-minute cap. It also fetches upstream source and patches (`execute_code` with urllib, `curl`, `smart_fetch` on the ticket): 185 calls in one django-12325 cell. Nothing in the prompt forbids that; the bench zone prompt says "look things up instead of guessing".

| Round | A | B | Solved A / B (of 9) | Median wall A / B | Mean wall A / B |
|---|---|---|---|---|---|
| 1211w2t temperature | 0.3 | 0.7 | 8 / 7 | 296 / 332 s | 515 / 417 s |
| 1211w2c repeat note | baseline | a repeated identical call gets "you already ran this exact call, try something different" on its result, from the 2nd repeat | 6 / 5 | 557 / 567 s | 972 / 1100 s |
| 1211w2b batching | baseline | `read`, `grep`, `bash` descriptions say several calls can go in one reply | 7 / 6 | 532 / 407 s | 827 / 465 s |

**Verdict: nothing beats noise, nothing kept, no app change.**
- Temperature: the two misses of 0.7 and the one miss of 0.3 are inside the spread. Zone default stays 0.3.
- Repeat note: it did not stop the loops. Three of its cells still ran 190+ calls (two at the 2704 s cap) against two for the baseline; mean calls 116 against 80.
- Batching: calls per step were 1.10 against 1.09. The model did not batch more, so the wording does not engage it (the system prompt already has the rule). The lower mean wall time is two long baseline cells, not a mechanism.
- No Sonnet check was run, as nothing was kept.

Cells spread 200-2700 s on the same task, so a speed or solve change smaller than a few cells' worth needs far more than 3 reps. The loop failures look like the model's own repetition, not a tool-text gap; a fix would have to change what the model sees at the loop (retry with a different sampling, or hand it a fresh context), not the tool text.

**Not checked:** a prompt line against fetching the project's own upstream fix (not written: a real user may want that lookup; if wanted, keep it in the bench zone only); `top_p` or repetition penalty (the zone has no repetition-penalty setting); Sonnet or the CLI; any task but these three. Scripts: `ZONE_TEMP`, `ZONE_TOPP`, `ZONE_EXTRA` in `swe/run.mjs`, `swe/ab-w2.sh`; rounds `1211w2t`, `1211w2c`, `1211w2b` in `swe/results.jsonl`.

## Local model, harder tasks: mz against the CLI, and a looser loop guard (2026-12-12, w2)

Same local model both sides (Qwen4-35B-A3B on oMLX; mz via its OpenAI endpoint, the CLI via the Anthropic one), mz at `maxToolSteps` 100 and otherwise default, debug build of feat/0.21 at 2402d4f. Eleven SWE-bench Verified tasks not in the 8 Dec set, picked from `results.jsonl` as ones Sonnet takes 2-5 minutes or sometimes fails: django-13344, -11400, -15128, -14631, -11885, -12325, -14011; sympy-13878, -13852, -17630; pytest-10356. Two reps, paired and balanced (`pair.sh`, round `1212f`, 44 cells). CLI cost column is its own estimate for an unknown model; mz is 0.

| Round 1212f (22 cells each) | Solved | Median time, all | Median, 14 cells both solved | Total time |
|---|---|---|---|---|
| mz | 16/22 | 322 s | 301 s | 253 min |
| cli | 18/22 | 664 s | 638 s | 332 min |

sympy-17630 failed on both sides in both reps (the patch did not apply to the checkout, the CLI's too), so without it: mz 16/20, cli 18/20.

- **mz failures (6):** django-13344 twice (used its 100 steps; 99-112 calls, 2343 and 2704 s, one ended with `fetch failed` at the cap; the CLI solved both, in 1669 and 1900 s), sympy-13878 rep 1 (loop guard, `repeat`), django-14011 rep 1 (the model decided the folder was not a Django checkout and gave up; no guard involved), sympy-17630 twice (rep 1 a loop-guard `repeat`; both reps a patch that does not apply).
- **CLI failures (4):** sympy-17630 twice, django-11885 rep 1 (41/43 of the old tests, 2389 s), django-12325 rep 2 (hidden tests 0/2).
- **So this time the guard ended 2 of 22 mz cells, not 3 of 4 failures as on 8 Dec.** The step cap (django-13344) cost more.
- mz was about twice as fast on tasks both solved (301 s against 638 s), and used the same number of tool calls or a few more.

**Variant: a looser loop guard (1212v).** `LoopGuard` let the model carry on 16 more identical calls past the stop threshold (warn at 4 and stop at 8 became warn at 4 and stop at 24; error and oscillation rules the same, 16 more), keeping the stop. A/B on the two tasks where the guard ended a turn, 3 reps, baseline and variant side by side on the local server (`ab-w2.sh`, instances ww2 and ww2p):

| Task | Baseline | Variant |
|---|---|---|
| sympy-13878 | 3/3, 1552 / 2283 / 892 s | 3/3, 1077 / 802 / 912 s |
| sympy-17630 | 0/3 (patch does not apply) | 0/3 |

Nothing to separate: the baseline did not loop-fail on sympy-13878 in any of its three reps (the one guard stop in 1212f did not repeat), and sympy-17630 cannot pass either way. The variant's faster times are two long baseline cells (2283 s) against noise this wide. **Not kept**, reverted (8d0f0f7, then 9aecd1e); no app change, and the full checks were not run since nothing ships.

**Not checked:** the guard on a task where it reliably ends a turn (none found: 13878 recovered on its own in 5 of 6 cells); the step cap (django-13344 hit 100 steps twice, the CLI needed 64-107 calls: a higher default or a model-scaled one is the likelier gain, untested here); django-14011's give-up; sympy-17630's patch failure (the fix edits a file the patch builder cannot apply; the CLI hit it too); Sonnet on these tasks; more than 2 reps. Rounds `1212f`, `1212v` in `swe/results.jsonl`.

## Local model: step cap 100 against 250 (2026-12-12, w2)

The question: was the 100-step cap what cost mz its misses in 1212f, and should local models get a higher default? First, the setting itself: the app default is already `maxToolSteps` 200 (ceiling 1000, `continuity::DEFAULT_MAX_STEPS`, since 9 Dec); nothing scales it by model or zone. The 100 in the bench was set by hand on the bench instances (`PATCH /api/settings/app_settings`), so a real install on the default would not have hit the cap in 1212f.

A/B, round `1212s`: same local model, ww2 at `maxToolSteps` 100 against ww2p at 250, side by side, 6 tasks x 3 reps (`ab-w2.sh`).

| Task | 100: solved, median time, median calls | 250: solved, median time, median calls |
|---|---|---|
| django-13344 | 2/3, 877 s, 105 | 2/3, 947 s, 68 |
| sympy-13878 | 3/3, 652 s, 56 | 3/3, 1583 s, 106 |
| django-14011 | 3/3, 472 s, 53 | 3/3, 572 s, 59 |
| django-15128 | 2/3, 392 s, 48 | 3/3, 622 s, 80 |
| sympy-13852 | 3/3, 427 s, 37 | 3/3, 452 s, 45 |
| django-12325 | 3/3, 377 s, 71 | 2/3, 1108 s, 253 |
| **All 18** | **16/18, 198 min total, median 494 s** | **16/18, 314 min total, median 790 s** |

- Solved is level (16/18 each). The extra room bought nothing: django-13344 rep 1 and 2 both solved under 100 steps with the 100 cap (the earlier two failures were not repeated), and rep 3 failed on both arms (106 calls at 100, 253 at 250). The 250 arm's one extra solve (15128 rep 2) is noise; its one extra loss (12325 rep 2) spent all 253 calls.
- Time and calls go up with the cap: 250 took 59 % longer in total (314 min against 198), because the cells that would have stopped at 100 keep going without getting there.
- **Decision: no change to the default.** The default is 200 already, higher than the 100 tested, and a 250 arm did not beat 100. No per-model scaling was added.

**Not checked:** cap values between 100 and 250, other local models, whether a failing cell ever solves late (none did: all 250-arm failures ran to the cap with no progress); the 1212f django-13344 failures did not reproduce, so the 3-rep sample says the cap is not the main cause there. Round `1212s` in `swe/results.jsonl`.

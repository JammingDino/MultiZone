# Tool descriptions, schemas and tool-call reliability in small harnesses

Researched 2026-12-14 (web search/fetch; star counts from the GitHub search API). Part B (MultiZone's own research run) was skipped: see the last section.

## What alter-zero does

[linuztx/alter-zero](https://github.com/linuztx/alter-zero): Rust terminal coding agent, 190 stars, Apache-2.0, pushed 2026-12-13, v0.23.0. The "interesting thing with tool descriptions" is **v0.23.0 tool search** (changelog 2026-12-13, `docs/tools/tool-search.md`):

- Descriptions are held back, not the tools. Once MCP tool descriptions exceed min(5% of the context window, 10,000 tokens), the model sees only tool **names grouped by server** and loads the few it needs with one `toolsearch` call (`select:a,b`, BM25 keywords over name/server/description, or `+word` to require a name match). Claim: 133 tools go from about 22,000 to about 4,300 tokens per request.
- **A bad call returns the description.** If the model calls a still-deferred tool and omits a required argument, the reply is the missing argument names plus the schema, so it repairs the call in the next round with no search. A misspelled name returns the nearest names.
- **Built-in "companion" tools** (`bashsend`, `agentoutput`, `tasklist`...) are deferred too, until another tool's result loads them: about 900 tokens off every request with no MCP server. Core tools (bash, read, write, edit, agent, skill) stay loaded.
- **Wire-aware.** Anthropic gets native `defer_loading` and `tool_reference`; Responses gets native `tool_search`; Chat Completions gets loaded schemas as text and a single `toolcall` wrapper, unwrapped before hooks and permissions. If a gateway answers 400/422 it steps down Full, then SearchOnly, then Generic, and stays there.
- Related: xAI-refused schema keywords (`format`, `pattern`) are stripped on both wires (0.21.0); the file tools renamed `path` to `file_path` but still accept `path` so resumed chats replay.
- Evidence: self-reported token numbers only. The docs list per-server pins and a `/mcp` line as not yet built.

## Repo table

| Repo | Size / activity | Approach | Evidence | MultiZone has it? |
|---|---|---|---|---|
| [can1357/oh-my-pi](https://github.com/can1357/oh-my-pi) (fork of Pi) | 41k stars, daily | **Hashline edits**: `read` tags each line `LINE:HASH`; edits cite tags, whole patch rejected if stale, error returns fresh tags | Author's benchmark ("15 LLMs improved in an afternoon", only the harness changed): Grok Code Fast 1 edit success 6.7% to 68.3%, MiniMax about 2.1x, Gemini +5-14 pts, 50-60% fewer output tokens. Author-run; an independent single-model 30-task test found the fork lost to plain Pi (17 vs 20) | Partly: optional `cat -n` line numbers, stale-read refusal with closest region (`filesystem.rs`). No content-hash anchors |
| [antoinezambelli/forge](https://github.com/antoinezambelli/forge) | 2.3k stars, daily, MIT, Python proxy/library | Response validation vs the `tools` array; **rescue parsing** (JSON in fences, Mistral `[TOOL_CALLS]`, Qwen `<tool_call>` XML re-emitted as OpenAI calls); retry nudges tied to the error; opt-in step enforcement; synthetic `respond` tool to keep models in tool mode | 26-scenario eval: 8B local model from single digits to 84%; Sonnet 4.6 85% to 98%. A dev.to piece quotes ablation lifts (rescue +8-12 pts, nudges +6-9, steps +5-8) but its own 53 to 99 headline isn't supported by its body | Partly: `llm/repair.rs` (JSON, stringified args, type coercion, near-miss names). No text-embedded call rescue, no `respond` tool, no step enforcement |
| [Fangyuan025/Chaty](https://github.com/Fangyuan025/Chaty) | 60 stars, Tauri 2 + llama.cpp/MLX, MIT | One short doc line per tool, **full schemas in a deferred tier**; just-in-time workflow hints; per-tool **escalation ladder** (valid example, then alternatives + higher temperature, then disable the tool for the turn, then pause); no auto-completing a cut-off string; parser fixtures from real model output | Anecdotal: a page that took 10 regenerations finished in one 76 s write. Closest in shape to MultiZone | Partly: `load_tools` index + repair. No per-tool escalation ladder, no "valid example on first failure" |
| [kuroko1t/whet](https://github.com/kuroko1t/whet) | small (not found by search) | Rust agent for Ollama models, 9 tools. Fallback parser for tool JSON printed as text; a "question detector" that re-prompts a model that asks instead of acting; one prompt line "never repeat the same failing call" | 7 models, one task each: 4 pass; the one-line fix cut qwen3:14b from about 30k to 8.9k tokens and 10+ calls to 3. Single task, non-deterministic | Partly: `llm/runaway.rs` covers loops; no "asked instead of acted" detector |
| [dugleelabs/copair](https://github.com/dugleelabs/copair) | 3 stars, MIT | Tool-call **format is per-model config** (DSML, Qwen XML, fenced blocks), quirks in JSON not code; repair loop | None yet (benchmark designed, unpublished) | No per-model call format |
| agent-harness-rs (crate; source on [docs.rs](https://docs.rs/crate/agent-harness-rs/0.2.1/source/src/tool_repair.rs)) | tiny, several 0-1 star repos share the name | Two-layer repair: truncated-JSON closer; schema-guided alias renames (`filePath` to `path`, `cmd` to `command`), `"true"` to bool, stringified arrays, null optionals; **kept only if a second validation passes**; `example_for_schema` builds a sample call for error messages | None given | Mostly (repair.rs covers most). Missing: alias renames and example-in-error |
| [pydantic/pydantic-ai-harness](https://pydantic.dev/docs/ai/harness/repair-tool-arguments/) | 952 stars, last push 2026-10 | `RepairToolArguments` capability (trailing commas, single quotes, incomplete JSON), then normal validation and retry | Docs only; notes repair is heuristic | Yes, equivalent |
| [openclaw/openclaw](https://docs.openclaw.ai/tools/tool-search) | 396k stars | `tool_search` / `tool_describe` / `dispatch_action` over a name directory; BM25 on names, descriptions, first-party parameter names (remote schemas not indexed); **smaller result limits for local Ollama/LM Studio (5/10 vs 8/20)**; MCP server inline only if under 8,192 bytes; directory cut to 96-char descriptions; validation errors include the schema only if it fits 8 KB | No measured savings; warns small catalogues can get worse | Partly: `load_tools` by group, no search over individual tools |
| [NousResearch/hermes-agent](https://hermesagent.com/docs/user-guide/features/tool-search) | 272k stars | Tool-search feature (not read in detail; the docs page redirected and I did not follow it) | Unknown | See openclaw |
| [SWE-agent/mini-swe-agent](https://github.com/SWE-agent/mini-swe-agent) | 10.5k stars | The opposite pole: bash is the only tool, so there are no descriptions to get wrong | Strong SWE-bench results at about 100 lines | MultiZone has many tools; useful as a baseline for local models |
| ToolRet study via [dev.to write-up](https://dev.to/iamalvisng/your-agent-cant-find-the-tool-it-needs-1182) | blog, no repo | Reproduces Anthropic's BM25 tool search over name, description, argument names, argument descriptions | 1,100 queries: BM25 hit@5 is 100% at 5 tools, 93% at 100, 80% at 1,000, 57% at 10,000; near-duplicate tools drop it to 52% at 1,000; BGE-large 72% at 10k | Relevant to sizing: MultiZone's group index is fine at its current catalogue size |

Not verified: whet's stars; hermes details; hashline per-model table (only the author's blog and secondary summaries seen).

## Already in MultiZone (checked in src-tauri/src)

- `tools/load_tools.rs`: tools on demand by group, index-line text independent of what is loaded so the prompt-cache prefix is stable.
- `llm/repair.rs`: deterministic repair plus near-miss tool names; never closes a cut-off string.
- `tools/filesystem.rs`: optional line numbers with a "not part of the file" note; edit failures show the closest region with line numbers; stale-read refusal.
- `tools/mod.rs`: a byte budget test on tool definitions (35,000 bytes).
- `llm/runaway.rs`: loop and runaway guard.

## Top 5 ideas for MultiZone, ranked

1. **Hashline-style anchored edits as an opt-in edit mode.** Benefit: the largest published edit-success gain for weak models (Grok Code Fast 6.7% to 68.3%), fewer output tokens, and a clear stale-file story that fits the existing stale-read logic. Caveat: author-run benchmark, so test it on the local model first. Effort: medium (read formatting, new edit variant, error returning fresh tags; per-zone flag like `line_numbers`).
2. **Return the schema and a valid example when a call fails validation** (alter-zero's description-on-bad-call, agent-harness-rs `example_for_schema`, Chaty step 1). Benefit: one round trip fewer per bad call for local models, and it lets the descriptions of rarely used tools shrink. Effort: small (repair.rs `Invalid` message already exists; append the example).
3. **Rescue tool calls printed as text** (forge, whet, copair): JSON in a code fence, `<tool_call>` XML, `[TOOL_CALLS]`. Benefit: forge calls it the biggest lift for Mistral-family models; qwen2.5-coder printed zero real calls in whet's test. Effort: small to medium, only fires when the model sent no calls.
4. **Per-tool escalation ladder and an "asked instead of acted" re-prompt** (Chaty, whet). Benefit: stops local models looping on one failing tool; whet's one-line fix cut a run from about 30k to 8.9k tokens. Effort: small, extend runaway.rs; each step must add new information, since repeating the same correction did nothing.
5. **Search inside `load_tools` and smaller result limits for local models** (openclaw: 5/10 for local vs 8/20; alter-zero's name-only listing grouped by server). Benefit: scales to many MCP tools without a hand-written index line per group; the ToolRet numbers say BM25 is fine under about 100 tools. Effort: medium; lower priority until users attach big MCP servers. Add the alias rename layer (`filePath` to `path`) here as a cheap extra.

## MultiZone's own research run (part B): not run

The provider at http://100.67.198.76:8000 did not answer: `GET /v1/models` timed out after 10 s and a ping got 100% loss. This Mac mini has only the LAN address 192.168.1.3 and no Tailscale interface, so the Tailscale peer is unreachable from here. The debug binary exists (`src-tauri/target/debug/multizone`, built 14 Dec 05:30), so the run can be retried once the host is reachable. I did not start `wres` or any process, and I did not try other models (the free local oMLX model is off limits for this task). No MultiZone bugs or friction were observed because nothing was run. Usage at start: 36% of the week, below the linear line (about 49%).

## MultiZone's own run (part B, second attempt): blocked, no answer produced

Setup that worked: `mzh fresh wres` from the main worktree's debug build (MultiZone 0.23.8), bound to 127.0.0.1, `MULTIZONE_SECRETS=db`, `MULTIZONE_TAILSCALE` pointing at a script that exits 1, extraction turned off (`brain.extract=false`) before adding the provider. Provider `http://192.168.1.3:8000/v1`, key `ollama`, model `mlx-community--Qwen4-35B-A3B-oQ4e-mtp` (GET /v1/models answered at once, and a direct chat completion answered in under a second). A zone with `smart_search`, `smart_fetch`, `date_time` was created.

What happened: `POST /api/chats/:id/research` returned 201 and the run went `queued` to `running` within 3 s, then sat at 0 searches / 0 pages. After 17 minutes the chat held only the user message: no assistant message, no tool call, and no outbound connection from the app to port 8000 (checked with `lsof`). A second run with a headless Chromium page open on the UI behaved the same for 10 more minutes. I stopped both.

Isolation: a plain `POST /api/chats/:id/messages?wait=true` ("reply pong") on the same zone also never completed in 60 s, with debug logging on (`RUST_LOG=multizone_lib=debug`) and nothing logged about the turn. The same plain message through `mzh mock` (the mock provider on 127.0.0.1, zone Brainstormer) also hung for 40 s. So the fault is not Deep Research, the model server, or the 192.168 address: on this fresh profile and this binary, no turn starts at all through the API. I did not find the cause without editing or building, which the task forbids.

Not done: timing, link spot-check (5 links), comparison with the table above. There is no answer to judge.

Bugs and friction to look at (all from this run):
1. On a fresh profile, `POST /chats/:id/messages` and `POST /chats/:id/research` accept the request and then the turn never produces an assistant message, a tool call, an error or a log line. `start_research` and `start_compete` spawn the turn with `let _ = run_send_entry(...)` (src-tauri/src/api/mod.rs around lines 1440 and 1470), so a failed turn start is swallowed; the research run stays `running` forever. At minimum the run should go to `stopped`/`failed` with the error.
2. `GET /api/zones` is empty on a fresh profile until a page loads (starter zones are seeded by the page), so an API-only first run has to create its own zone. Creating a zone with an unknown tool group returns a helpful error that lists the valid groups (good), but `web` is a natural guess and is not one.
3. A fresh profile sets `defaultDirectory` to `/Users/ai/Downloads`, a folder the rules for this task say to avoid; research does not use it, but a first run points at it.
4. `mzh mock <name> <port>` wires the mock to the instance's first zone; on a fresh profile that was a starter zone that appeared only after my page-less API calls, so it was easy to wire the wrong zone.
5. Probably unrelated to the hang but worth a check: the chat the first run used still showed one `running` research run after `POST /research/:id/stop`; the stop returned the run but its status did not change within a minute, because no turn was there to notice the closed budget.

Cleanup: `mzh stop wres` (app and mock), the headless Chromium and the poll scripts were all stopped. Scratch files are in /private/tmp/wres (setup.mjs, run.mjs, rt.mjs, rt2.mjs). Week usage went from 36% to 37%.

## MultiZone's own run (retry, 14 Dec)

## MultiZone's own run (retry), 14 Dec 2026

Setup: `mzh fresh ww2` from the w2 worktree build (with the guarded-folder fix), 127.0.0.1, `MULTIZONE_SECRETS=db`, fake Tailscale script. `brain.extract=false` and `defaultDirectory=/private/tmp/w2/scratch` set BEFORE adding the provider (http://192.168.1.3:8000/v1, key `ollama`, model mlx-community--Qwen4-35B-A3B-oQ4e-mtp). Zone with `smart_search`, `smart_fetch`, `date_time`. `POST /api/chats/:id/research` with the question and default budget (20 searches, 15 pages), one request, nothing parallel.

Result: it worked. queued -> running in 3 s, first search about 1 minute in, first page read about 3 minutes in, done (`answered`) at **427 s (7 min 7 s)** with 20 searches, 15 pages, 15 sources. The earlier hang on a fresh profile is gone (it was the macOS-guarded default folder).

Answer: 12 numbered entries with links and a technique each, a closing "pattern" paragraph and a numbered source list. It also said honestly what it could not read (two JS-only pages, one 404 it dropped).

Spot-check (5 of 12, plus 2): all real and matching the claims: arXiv 2610.02001 (Mingbird, "local-first agent harness for small open models"), andreglegg/forge (local-first coding agent CLI for small models), SWE-agent/mini-swe-agent, badlogic/pi-mono (now redirects to earendil-works/pi), nexusflowai/NexusRaven, the gptme Grepository page. The MarkTechPost survey sits behind a bot wall (403) so I could not check it. No invented links.

Versus the manual report:
- Overlap: mini-swe-agent, Forge (but a different repo: it found andreglegg/forge, the manual report's forge is antoinezambelli/forge, the one with rescue parsing and the 2.3k stars), and the minimal-toolset idea.
- Found that the manual report missed: Mingbird (completion control), gptme multi-format tools, a Pi minimal-toolset angle.
- Missed that the manual report found: alter-zero (tool search with description-on-bad-call), oh-my-pi hashline edits, Chaty (escalation ladder), whet, copair, agent-harness-rs, pydantic-ai-harness, openclaw, the ToolRet numbers. These are the most useful items; the run never searched for the freshest (Dec 2026) repos.
- Quality: about half of its 12 are not "lesser-known harnesses": aider, SWE-agent, smolagents are well known, and Gorilla, NexusRaven, XGrammar, llama.cpp are models or serving layers, not harnesses. No star counts, activity dates or evidence figures beyond what the pages said, no comparison with MultiZone, no ranking of ideas. Source list has junk: [7] is an unrelated boostlets paper, [2] and [6] are listed but not cited in the text, and two sources are bare URLs.
- Verdict: a usable first pass for 7 minutes and no cost, good for breadth and honest about gaps; the manual report is better for recency and for what to do next.

Friction and bugs:
1. (fixed, bf3950fe) A failed turn start left the run open forever; the API start routes swallowed the error. Now the run ends `stopped` with `stop_reason: "failed: <error>"` (compete: status `failed`, `error`), announced to the window, and the strip shows "could not start: ...".
2. Stop on a run whose turn never began: a queued run already ended correctly ("cancelled"), and a running one with no live turn is closed as "interrupted"; I added a test for the queued case. I could not reproduce "stop does nothing" without the hang; with the failure now ending the run it should not recur.
3. `/api/zones` is empty on a fresh profile until the page loads (the page seeds starter zones, and only once a provider exists). Not cheap to seed server-side; documented in docs/CONNECTIVITY.md.
4. The first minute of a run shows 0 searches / 0 pages with no sign of life (the local model is thinking). The strip says "Researching" only; a "waiting for the model" hint would help.
5. Reading PDFs prints `Unicode mismatch` / `unknown glyph name` lines to app.log on every PDF (noise, harmless).
6. Default budget 20/15 was spent in full; the model chose searches for named projects (smolagents, gorilla, XGrammar) it already knew, not for new discoveries.

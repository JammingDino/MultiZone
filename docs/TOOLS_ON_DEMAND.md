# Tools on demand

Every request carries the schema of every tool the zone offers, ahead of the system prompt and the chat. With every group on (the "Everything" preset) that was 70 functions and 53 KB, sent on every step, and small local models choose worse from a long list. So the heavy, rarely used groups go out as one line each, and the model loads a group when the task needs it.

## What is sent

- **The core, in full:** files, shell, code, web search and fetch, memory, skills, plans, sub-agents, teamwork, compaction, context, tags, zones, ask_user, http, date.
- **On demand, one index line each** inside one small `load_tools` function (`{group}`): `render_graph` (charts and diagrams), `terminal`, `browser`, `boards`, `app_control`, `schedule`, `google`, `github` (comment and label, 13 Dec), `smart_crawl`. Only the groups the zone enables are listed (`tools::load_tools::summary` picks them).
- `load_tools("browser")` adds the group's full schemas from the model's next step, for the rest of the chat. The chat stores its loaded groups (`chats.loaded_tools`, in load order), so a resumed chat or a later turn keeps them. Calling a held-back function directly (a skill or the model's own priors name it) loads its group and asks the model to call again, instead of "not offered".

## Prompt caching

`load_tools`'s text depends only on the zone's groups, never on what is loaded, and loaded groups go after everything else in the tool list in load order. A load therefore changes the list once, by appending: every tool before it stays byte-identical (checked on `ww3`).

## Providers

The tool list is the same `Vec<Tool>` for both API paths the loop has (OpenAI-compatible chat completions, which is also how Anthropic, Gemini and local servers are reached, and the Responses API), so nothing is provider-specific. **Claude Code and Codex CLI zones** always get every tool: their MCP tool list is fixed when the CLI session starts.

## Sub-agents

Not inherited. A sub-agent is its own chat on its own zone and builds its own tool list, so it starts with the index and loads what it needs. Its loads do not reach the parent, nor the parent's it.

## Settings

- App: `toolsOnDemand` (Settings → Chat → Reading files → "Load heavy tools on demand"; `PATCH /api/settings/app_settings`), on by default. Off sends every schema in full, the list from before.
- Zone: tool_config `"tools_on_demand": true | false` overrides the app (`POST /api/zones`).

## Budget

`toolset_is_concise` measures what a zone with every group gets by default: the core plus `load_tools` (32,630 bytes, 39 functions; budget 35,000). `each_tool_group_stays_under_its_cap` holds every group, loaded or core, under 6,000 bytes. The full surface (send everything) is 52,999 bytes and is no longer capped as one number.

## Measured on ww3 (13 Dec, mock provider, a zone with all 28 groups)

| Request | Tools | Tool bytes | Body bytes |
|---|---|---|---|
| Send everything (before) | 70 | 54,180 | 68,105 |
| On demand, fresh chat | 40 | 33,815 | 47,168 |
| After `load_tools("browser")` | 52 | 36,616 | 50,651 |

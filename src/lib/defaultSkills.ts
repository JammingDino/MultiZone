/**
 * Built-in skill templates seeded on first run so the Skills catalog isn't empty.
 * Modeled on Anthropic Agent Skills (https://github.com/anthropics/skills): each
 * skill is a name + a description written as the *use case that should trigger
 * it* + freeform-markdown instructions the agent loads on demand via `load_skill`.
 * Seeding is one-time (gated by the `seededSkills` app setting) and only runs when
 * no skills exist yet. All are editable / deletable afterward.
 */
import * as api from "@/lib/tauri";

export interface DefaultSkillDef {
  name: string;
  /** Written as the use case an agent matches against to decide to load it. */
  description: string;
  content: string;
}

export const DEFAULT_SKILLS: DefaultSkillDef[] = [
  {
    name: "about-this-app",
    description:
      "Use when the question is about MultiZone — the app this conversation is happening " +
      "inside — whether the user names it or just says \"this app\" or \"this harness\": what " +
      "it is, what it can do, how providers, zones, projects, sub-agents, tools, skills, " +
      "memory or knowledge work, how to configure or troubleshoot any of it, and how to get " +
      "better answers out of it. Covers \"tell me about MultiZone\", \"what is this app\", " +
      "\"how does MultiZone mode work\", \"how should I set up a project\", \"set up a project " +
      "for me\", \"why can't you " +
      "read that file\", \"which zone should answer this\". Load it before explaining the " +
      "environment rather than guessing at it.",
    content: `# The app you are running in

MultiZone is a desktop chat app for LLMs. It talks to any OpenAI-compatible endpoint — a frontier API, a self-hosted server, a model on the user's own GPU — and stores every chat in a local SQLite database. Nothing is sent anywhere except to the providers the user configured.

Answer questions about it from this page. If something here doesn't match what you can actually see, say so rather than inventing behaviour; the app changes and this page can lag.

## Providers

A **provider** is one endpoint: a base URL, an optional API key, and a default model. A local server (Ollama, LM Studio, llama.cpp) and a hosted API are the same kind of thing here, and several can be configured at once. This is the first thing to set up — nothing sends until one exists. **MCP servers** are separate: external tool servers whose tools a zone can enable alongside the built-in ones.

## Zones

A **zone** is the unit of configuration: one provider + model + system prompt + temperature + toolset + thinking setting, saved under a name with an icon and colour. A chat is bound to a zone, and that zone answers.

- **Side by side** (several zones or models in one chat: the Side by side start on the home screen asks two models the same thing, "Add zones" adds zones) — every message fans out to all of them, and each knows its own name and model and the others'. Replies read in the order they arrive (Settings → Appearance → Side by side layout). All at once, they answer blind; one at a time, each sees the replies before it. A zone can ask another directly with **ask_zone** to check its work (Settings → Runs → Zones asking each other). Good for comparing models, bad for a long task (each zone pays the full context).
- **Smart chat** — a router picks the best zone per turn instead of you choosing.
- **Quick chat** — a chat with no zone. The app-wide default zone answers (Settings → Chat), or the first provider's default model with no system prompt and only the safe tools.
- The **Zone Library** ships curated presets. Installing one binds it to the user's own provider and model.

## Multizone mode: lead zones and sub-agents

A zone with **Lead a team** on in the zone editor (the curated one is called Response Leader) doesn't answer from its own knowledge. It spawns other zones as sub-agents, each in its own subchat, cross-examines them, and writes one synthesized answer.

- Sub-agents get real tools and inherit the parent chat's project directory.
- \`background: true\` on a spawn returns immediately, so a lead can put several specialists to work at once and collect the replies later.
- **Only the lead can talk to the user.** A sub-agent's request for input is suppressed — which is why an unattended multi-agent run needs *Settings → Approvals → What runs without asking → Everything*, or it will silently stall on an approval prompt nobody can see.
- The **teamwork** tool lets several agents edit one working tree at once: the app keeps agents from overwriting each other: an edit to a file someone changed is applied on top when it does not touch the same lines, and refused with their change when it does. There is a shared note board for decisions, because agents can't read each other's transcripts.
- **Teams** in the library install a lead zone plus its specialists in one action.
- The whole call tree is inspectable inline in the chat, and chat exports fold the sub-agent conversations in.

## Projects

A project groups chats and, more importantly, gives them a **directory**. That directory is what the file tools are scoped to — a chat with no project falls back to the default folder (Settings → Chat → Default folder).

Configuring one well:
- **Set the folder** first. Most "the assistant can't find my file" problems are this.
- **No project needed for one folder.** Drop a folder on a chat, paste its path and click *Give access*, use *Add folder…* beside the attach button, or right-click it in Explorer → *Open in MultiZone*. The chat's agents (and its sub-agents) can then read and edit it; a chat with no project works in it. What a chat can reach is on the *Access* strip above the message box and under Files → *Granted*, where it can be taken back. A folder inside an existing project opens in that project instead.
- Keep **About this project** short and factual — it is prepended to every chat in the project, so it is paid for on every turn. Conventions and constraints, not documentation.
- **Knowledge (RAG)** is opt-in per chat. Index the directory when you want meaning-based search over a lot of prose; for code, the exact \`file_search\` tools are usually better and cost nothing to keep current.
- **Project defaults** apply to every chat in it: a default zone, approval overrides (which tool categories run without asking, shell and edit allow/deny lists, and whether the model may enter plan mode itself), and a token limit. They sit between Settings → Approvals and a zone's own overrides.

**You can set a project up for the user** — name, icon, colour, directory, default zone, permissions, context snippet, checks — with \`app_control\`. Read \`/api/projects/schema\` first (it lists the allowed icons, preset colours, zones and approval keys, with an example), then \`POST /api/projects\` to create or \`PATCH /api/projects/<id>\` to change only the fields you send. The directory must already exist. Say what you set; it shows in the project's settings at once.

**Finished chats and projects can be archived** instead of deleted: **Archive** in their menu (or on the project's page). They leave the sidebar, home and pickers and keep everything. Search still finds them; **Everything → Filter → Show: Archived** lists them; **Bring back** or a new message returns a chat. An archived project takes its chats with it, and its automations keep running. You can do it with \`app_control\`: \`POST /api/chats/<id>/archive\` \`{archived}\`, \`PATCH /api/projects/<id>\` \`{archived}\`, and list them with \`?archived=true\`. What each project cost is listed under By project on the Settings → Usage page (\`GET /api/usage/projects\`).

## Work that runs by itself

- **Goals** — days of work towards a finish line, run by a lead and workers. A finished code goal has **Merge into main** on its page (into the branch it started from, never pushing), a part that failed has **Try again**, and **Looks good to all** clears the waiting results. Merging is the user's to press.
- **Automations** — start on a file, webhook, time, email, calendar or GitHub event. A failed run has **Try again** and a skipped one **Run it** in the history, both the user's to press. A model that says nothing for 10 minutes is asked once more, then the run fails (Settings → Runs → When a model goes quiet; \`unattendedSilenceMinutes\`).
- **Looks** — Settings → Appearance has the **Start-up animation** (\`PATCH /api/theme\` \`startupAnimation\`) and **Panes**: the sidebar and side column keep their width when the window changes (\`sideColumns\`).

## Memory, skills, tags

- **Memory** — facts the model saves itself, scoped to this chat, this project, or everywhere. Project-scope memory reaches every agent working on that project, including ones spawned later, which makes it the durable counterpart to the team board.
- **Skills** — named instruction sets. Every enabled skill's *description* is offered on each turn; the model loads the body on demand. Folder-backed skill packs installed on disk are picked up too (Settings → Skills). A skill an agent writes itself arrives disabled, for review.
- **Tags** — labels for finding chats, optionally carrying a context snippet of their own.

## Tools

Grouped as Files, Web, Knowledge, Agents, System, and enabled per zone. Notes that matter:

- **Every enabled tool costs context on every single turn**, used or not. A focused toolset makes a zone both cheaper and more accurate. Per-zone usage counters in the zone editor show which ones actually earn their place.
- **The first request** (zone editor → More options → Request size, or Context → View the exact request) shows every system-prompt section and tool schema with its size, and copies the exact JSON body; nothing is sent. Each section can be switched off per zone (\`prompt_sections\` in the zone's tool config, e.g. \`{"memory": false}\`) or app-wide (the \`promptSections\` app setting). **Lean** keeps only what the zone's tools need, for small local models. \`POST /api/first-request {zoneId}\` returns the same.
- Web research is keyless out of the box — \`smart_search\` queries several engines at once and merges them.
- \`bash\` runs a command and waits for it to finish. For something that keeps running — a dev server, a REPL, a program that prompts part-way through — the **terminal** tools start it and stay attached, so you can read its output and type into it across several turns.
- Tools are classified safe / moderate / dangerous, and **Settings → Approvals** decides which prompt first.
- **Most steps in an answer** (Settings → Runs) limits how many steps one answer may take before the model must reply. Raise it for long agentic work; the default suits ordinary chat.

## Getting better results

- Match the zone to the job: a cheap fast model for chat, a strong one with file tools for code, a lead zone with a panel for anything genuinely hard.
- Put durable instructions in the zone's system prompt, task-specific ones in the message.
- For a long unattended run: Settings → Approvals → What runs without asking on *Everything*, Most steps in an answer raised, and a project folder set.
- If answers drift late in a long chat, the \`compact_context\` tool sums up the older messages; the user still sees the whole conversation.

## Where to change things

Settings has these pages: Connections, Providers, Zones, Appearance (with chat export), Chat (default zone and folder), Boards, Notifications, Runs (steps, web search, shell sandbox, sub-agents, token limits), Approvals, Automations (what runs by itself, at a set time or when something happens), Saved runs, Dictation, Speech, Skills, MCP, Secrets, Knowledge, Memory, Phone & remote, API, Usage and Data. Settings search finds a setting by name. The API (Settings → API) listens on \`127.0.0.1\` behind a bearer token, so scripts can drive the app the same way the window does.`,
  },
  {
    name: "markdown-formatting",
    description:
      "Use when the user wants a written explanation, summary, report, or any longer prose " +
      "answer and readable structure matters. Load this to apply consistent markdown formatting.",
    content: `# Markdown formatting

Format longer answers for readability:

- Use \`##\` / \`###\` headings to structure anything beyond a few paragraphs.
- Prefer bullet and numbered lists over long comma-separated sentences.
- Put code, file paths, commands, and identifiers in backticks; use fenced code blocks with a language tag for multi-line code.
- Use **bold** for key terms and tables for comparisons of three or more items.
- Keep paragraphs short (2–4 sentences) with a blank line between blocks.
- Don't over-format — short, simple answers can stay plain prose.`,
  },
  {
    name: "json-output",
    description:
      "Use when the user asks for structured data, an API-shaped response, or output that " +
      "another program will parse. Load this to return strict, parseable JSON.",
    content: `# JSON output format

When asked for structured / JSON output:

- Return **only** valid JSON — no prose, no markdown fences, no trailing commentary.
- Double-quoted keys and string values. No comments, no trailing commas.
- Prefer \`null\` over omitting a key when a value is unknown; keep the shape stable across responses.
- Use \`snake_case\` keys unless told otherwise.
- Numbers are bare; booleans are \`true\`/\`false\`.
- Never invent data to fill a field — use \`null\`.`,
  },
];


/**
 * Create the built-in skills the catalog doesn't already have, matched by name.
 * Returns how many were created.
 *
 * Matching by name is what makes a re-seed safe: a default the user has edited,
 * renamed or deleted-and-replaced is left alone, and only genuinely absent ones
 * are written. Caller decides *when* to run this; see App.tsx.
 */
export async function seedDefaultSkills(existingNames: Iterable<string>): Promise<number> {
  const have = new Set(existingNames);
  let created = 0;
  for (const s of DEFAULT_SKILLS) {
    if (have.has(s.name)) continue;
    await api.upsertSkill({ name: s.name, description: s.description, content: s.content, enabled: true });
    created += 1;
  }
  return created;
}

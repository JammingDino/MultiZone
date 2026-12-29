import { fold } from "@/lib/foldText";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useId } from "react";
import { Terminal, FileText, Loader2, Sparkles, ClipboardList, Play } from "lucide-react";
import { useSkillCommands } from "./PromptHighlight";
import * as api from "@/lib/tauri";
import { useApp } from "@/store/app";
import { runParams, type McpPrompt, type McpResource, type SavedRun } from "@/lib/types";
import { nameRank, skillLine } from "@/lib/skillFile";
import { reportError } from "@/lib/reportError";
import { PRIMARY_ACTION } from "@/lib/chrome";

/**
 * MCP prompts and resources in the composer (0.15.3).
 *
 * We spoke `tools/list` and `tools/call` and nothing else, so a server offering
 * a dozen prompt templates and fifty documents offered this app none of them.
 * Two more protocol calls each buy a whole surface:
 *
 * - **Prompts are slash commands.** A server-authored prompt template is
 *   already the thing a slash command is; typing `/` lists them.
 * - **Resources are attachable context.** Picking one reads it and drops the
 *   text into the composer, *visibly* — a resource that arrived as a hidden
 *   part would be context the user is sending without being able to see it,
 *   which is the thing this app tries not to do elsewhere either.
 */

type Entry =
  | { kind: "builtin"; name: string; description: string }
  | { kind: "skill"; name: string; description: string }
  | { kind: "prompt"; serverId: string; serverName: string; prompt: McpPrompt }
  | { kind: "resource"; serverId: string; serverName: string; resource: McpResource }
  | { kind: "run"; run: SavedRun };

function entryKey(e: Entry): string {
  if (e.kind === "builtin") return `b:${e.name}`;
  if (e.kind === "skill") return `s:${e.name}`;
  if (e.kind === "run") return `run:${e.run.id}`;
  return e.kind === "prompt"
    ? `p:${e.serverId}:${e.prompt.name}`
    : `r:${e.serverId}:${e.resource.uri}`;
}

function entryLabel(e: Entry): string {
  if (e.kind === "builtin" || e.kind === "skill") return e.name;
  if (e.kind === "run") return e.run.name;
  return e.kind === "prompt" ? e.prompt.name : e.resource.name;
}

function entryDetail(e: Entry): string | null {
  if (e.kind === "builtin" || e.kind === "skill") return e.description || null;
  if (e.kind === "run") return e.run.description;
  return e.kind === "prompt" ? e.prompt.description : e.resource.description;
}

/** What a row says; the whole of a skill's model-facing description is its tooltip. */
const entryLine = (e: Entry) => (e.kind === "skill" ? skillLine(e.description) : entryDetail(e));

/** Above the box, or below it where the box is near the top (the home screen on a phone: the first blanks of a saved run
 *  were behind the tabs), and never taller than the room there. `most`: its height in rem where there is plenty, as its class has it. */
function useSide(menu: () => HTMLElement | null, most: number) {
  const [{ below, room }, setSide] = useState({ below: false, room: Infinity });
  const look = useCallback(() => {
    const box = menu()?.parentElement;
    if (!box) return;
    let top = 0, bottom = window.innerHeight;
    for (let p: HTMLElement | null = box; p; p = p.parentElement) {
      if (getComputedStyle(p).overflowY === "visible") continue;
      const r = p.getBoundingClientRect();
      top = Math.max(top, r.top); bottom = Math.min(bottom, r.bottom);
    }
    const r = box.getBoundingClientRect(), up = r.top - top - 16, down = bottom - r.bottom - 16;
    const next = up < 260 && down > up ? { below: true, room: down } : { below: false, room: up };
    setSide((was) => (was.below === next.below && was.room === next.room ? was : next));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useLayoutEffect(look); // the list and the form are two elements, and the box grows with its text
  useEffect(() => { window.addEventListener("resize", look); return () => window.removeEventListener("resize", look); }, [look]);
  return { className: below ? "top-full mt-2" : "bottom-full mb-2", style: room < 448 ? { maxHeight: `min(${most}rem, ${Math.max(room, 96)}px)` } : undefined };
}

export function SlashMenu({
  query,
  onPick,
  onClose,
  builtins = [],
  home,
}: {
  query: string;
  onPick: (text: string) => void;
  onClose: () => void;
  /** The app's own commands (`/plan`), listed before the skills. */
  builtins?: { name: string; description: string }[];
  /** The home screen's chosen project (null for none); see `useSkillCommands`. */
  home?: string | null;
}) {
  const servers = useApp((s) => s.mcpServers);
  const editorial = useApp((s) => s.theme.messageStyle === "editorial");
  // Skills first (0.20.1): picking one puts `/name` in the prompt, and it runs
  // when the message is sent. MCP prompts and resources expand where they are.
  const skills = useSkillCommands(home).list;
  const savedRuns = useApp((s) => s.savedRuns);
  const refreshSavedRuns = useApp((s) => s.refreshSavedRuns);
  useEffect(() => void refreshSavedRuns(), [refreshSavedRuns]);
  const [entries, setEntries] = useState<Entry[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [cursor, setCursor] = useState(0);
  // An MCP prompt that declares arguments asks for them first (0.22), in place
  // of the list; it used to be expanded with none, so a required one failed.
  const [form, setForm] = useState<{ e: Extract<Entry, { kind: "prompt" | "run" }>; values: Record<string, string> } | null>(null);

  // Only enabled servers, and only once per open — `prompts/list` and
  // `resources/list` reach a live process, so this is not something to do on
  // every keystroke.
  const enabledIds = useMemo(
    () => servers.filter((s) => s.enabled && s.trust?.state !== "needsComputer").map((s) => ({ id: s.id, name: s.name })),
    [servers],
  );

  useEffect(() => {
    let cancelled = false;
    setBusy(true);
    Promise.all(
      enabledIds.map(async ({ id, name }) => {
        const [prompts, resources] = await Promise.all([
          api.listMcpPrompts(id).catch(() => []),
          api.listMcpResources(id).catch(() => []),
        ]);
        return [
          ...prompts.map((prompt): Entry => ({ kind: "prompt", serverId: id, serverName: name, prompt })),
          ...resources.map((resource): Entry => ({ kind: "resource", serverId: id, serverName: name, resource })),
        ];
      }),
    )
      .then((lists) => {
        if (!cancelled) setEntries(lists.flat());
      })
      .finally(() => {
        if (!cancelled) setBusy(false);
      });
    return () => {
      cancelled = true;
    };
  }, [enabledIds]);

  const results = useMemo(() => {
    const all: Entry[] = [
      ...builtins.map((b): Entry => ({ kind: "builtin", ...b })),
      // A skill that shares a built-in's name is shadowed by it.
      ...skills
        .filter((k) => !builtins.some((b) => b.name === k.name.toLowerCase()))
        .map((k): Entry => ({ kind: "skill", name: k.name, description: k.description })),
      // Saved runs (0.20.1) expand like MCP prompts: the filled-in template,
      // with its defaults, visible in the composer before it is sent.
      ...savedRuns.map((run): Entry => ({ kind: "run", run })),
      ...(entries ?? []),
    ];
    const q = fold(query);
    if (!q) return all.slice(0, 30);
    return all
      .filter((e) => {
        const hay = fold(`${entryLabel(e)} ${entryDetail(e) ?? ""}`);
        return hay.includes(q);
      })
      .sort((a, b) => nameRank(entryLabel(a), q) - nameRank(entryLabel(b), q))
      .slice(0, 30);
  }, [entries, skills, savedRuns, query, builtins]);

  useEffect(() => setCursor(0), [query]);
  // The arrow keys walk past what is in sight: the list follows.
  const list = useRef<HTMLDivElement>(null);
  const rootRef = useRef<HTMLElement>(null); // where the list isn't the whole menu
  const side = useSide(() => rootRef.current ?? list.current, form ? 20 : 18);
  useEffect(() => { list.current?.querySelector("[data-selected]")?.scrollIntoView({ block: "nearest" }); }, [cursor]);
  // The focus stays in the message box, which says which row is picked.
  const id = useId();
  const open = !form && results.length > 0;
  useEffect(() => {
    const box = document.activeElement;
    if (!open || !(box instanceof HTMLTextAreaElement)) return;
    box.setAttribute("aria-controls", id);
    box.setAttribute("aria-activedescendant", `${id}-${cursor}`);
    return () => { box.removeAttribute("aria-controls"); box.removeAttribute("aria-activedescendant"); };
  }, [open, cursor, id]);

  async function choose(e: Entry, args?: Record<string, string>) {
    if (e.kind === "builtin" || e.kind === "skill") {
      onPick(`/${e.name} `);
      return;
    }
    if (e.kind === "prompt" && !args && e.prompt.arguments.length > 0) {
      setForm({ e, values: {} });
      return;
    }
    // A run with blanks asks for them, as the command palette does, rather than inserting holes.
    if (e.kind === "run" && !args && runParams(e.run).length > 0) {
      setForm({ e, values: Object.fromEntries(runParams(e.run).map((p) => [p.name, p.default ?? ""])) });
      return;
    }
    try {
      const text =
        e.kind === "run"
          ? (await api.renderSavedRun(e.run.id, args)).prompt
          : e.kind === "prompt"
          ? await api.getMcpPrompt(e.serverId, e.prompt.name, args)
          : await api.readMcpResource(e.serverId, e.resource.uri);
      onPick(text);
    } catch (err) {
      reportError(e.kind === "run" ? "Couldn't fill in that saved run" : "Couldn't fetch that from the MCP server")(err);
      toBox();
      onClose();
    }
  }

  // The blanks form takes the focus with it when it goes: back to the message box, where the list's keys are heard.
  const toBox = () => (rootRef.current ?? list.current)?.parentElement?.querySelector("textarea")?.focus();
  const back = () => { toBox(); setForm(null); };

  // Arrow keys and Enter are handled by the composer, which owns focus — it
  // calls back in through these. Exposed on the window-less element via data
  // attributes would be worse; a ref callback keeps it explicit.
  useEffect(() => {
    function onKey(ev: KeyboardEvent) {
      // Only its own box's keys: with a menu left open in one chat, Enter in another picked from it instead of sending.
      if (!(ev.target instanceof Node && (rootRef.current ?? list.current)?.parentElement?.contains(ev.target))) return;
      // The form's own fields take the keys; Escape goes back to the list.
      if (form) {
        if (ev.key === "Escape") {
          ev.preventDefault();
          back();
        }
        return;
      }
      if (results.length === 0) return;
      if (ev.key === "ArrowDown") {
        ev.preventDefault();
        setCursor((c) => (c + 1) % results.length);
      } else if (ev.key === "ArrowUp") {
        ev.preventDefault();
        setCursor((c) => (c - 1 + results.length) % results.length);
      } else if (ev.key === "Enter" || ev.key === "Tab") {
        ev.preventDefault();
        void choose(results[cursor]);
      } else if (ev.key === "Escape") {
        ev.preventDefault();
        onClose();
      }
    }
    // Capture, so it wins over the composer's own Enter-to-send.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  if (form) {
    const { e, values } = form;
    const args = e.kind === "prompt"
      ? e.prompt.arguments
      : runParams(e.run).map((p) => ({ name: p.name, required: !!p.required, description: p.description ?? p.label }));
    const title = e.kind === "prompt" ? e.prompt.name : e.run.name;
    const blank = args.filter((a) => a.required && !values[a.name]?.trim()).map((a) => a.name);
    const submit = (ev: React.FormEvent) => {
      ev.preventDefault();
      if (blank.length) return;
      // Blank optional fields are left out, not sent as "".
      void choose(e, Object.fromEntries(Object.entries(values).filter(([, v]) => v.trim())));
    };
    return (
      <form
        ref={(el) => { rootRef.current = el; }}
        onSubmit={submit}
        aria-label={`Arguments for ${title}`}
        style={side.style}
        className={`absolute left-0 z-50 flex max-h-80 w-full max-w-md flex-col gap-2 overflow-y-auto rounded-lg border border-[var(--color-border)] bg-[var(--color-panel)] p-3 shadow-xl ${side.className}`}
      >
        <div className="flex items-center gap-2 text-sm font-medium">
          {e.kind === "prompt" ? <Terminal size={13} className="text-[var(--color-text-muted)]" /> : <Play size={13} className="text-[var(--color-text-muted)]" />}
          <span className="min-w-0 flex-1 truncate">{title}</span>
          <span className="text-2xs font-normal text-[var(--color-text-muted)]">{e.kind === "prompt" ? e.serverName : "saved run"}</span>
        </div>
        {args.map((a, i) => (
          <label key={a.name} className="block">
            <span className="mb-0.5 block text-xs text-[var(--color-text-muted)]">{a.name}{a.required ? " *" : ""}</span>
            <input
              autoFocus={i === 0}
              name={a.name}
              value={values[a.name] ?? ""}
              placeholder={a.description ?? ""}
              onChange={(ev) => setForm({ e, values: { ...values, [a.name]: ev.target.value } })}
              className="w-full rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-2 py-1 text-sm outline-none focus:border-[var(--color-accent)]"
            />
          </label>
        ))}
        <div className="flex items-center gap-2">
          <span className="mr-auto text-2xs text-[var(--color-text-muted)]">{blank.length ? `Needs ${blank.join(", ")}` : "Expands into the prompt, not sent."}</span>
          <button type="button" onClick={back} className="rounded border border-[var(--color-border)] px-2.5 py-1 text-xs coarse:min-h-11 coarse:px-3.5">Back</button>
          <button type="submit" disabled={blank.length > 0} className={`rounded px-2.5 py-1 text-xs ${PRIMARY_ACTION}`}>Insert</button>
        </div>
      </form>
    );
  }

  if (results.length === 0 && (!busy || skills.length > 0)) return null;

  const asking = busy && entries === null && results.length === 0 && (
    <p className="flex items-center gap-2 px-3 py-2 text-xs text-[var(--color-text-muted)]">
      <Loader2 size={12} className="animate-spin" /> Asking your MCP servers…
    </p>
  );
  const kindOf = (e: Entry) =>
    e.kind === "builtin" ? "command" : e.kind === "skill" ? "skill" : e.kind === "run" ? "saved run" : e.serverName;
  // Built-ins and skills go in as `/name`; MCP entries expand where they are.
  const slashed = (e: Entry) => e.kind === "builtin" || e.kind === "skill";
  const row = (e: Entry, i: number, className: string, children: React.ReactNode) => (
    <button
      key={entryKey(e)}
      id={`${id}-${i}`}
      role="option"
      aria-selected={i === cursor}
      title={entryDetail(e) ?? undefined}
      onMouseMove={() => setCursor(i)}
      onClick={() => void choose(e)}
      data-selected={i === cursor || undefined}
      className={className}
    >
      {children}
    </button>
  );

  // Editorial (0.21.0): a command palette — the query and its match count on
  // top, mono rows with the match marked, and the keys in a footer.
  if (editorial) {
    return (
      <div ref={(el) => { rootRef.current = el; }} style={side.style} className={`mz-palette absolute left-0 z-50 flex max-h-72 w-full max-w-md flex-col ${side.className}`}>
        <div className="mz-palette-q">
          /{query}
          <span>{results.length} {results.length === 1 ? "match" : "matches"}</span>
        </div>
        <div ref={list} id={id} role="listbox" aria-label="Commands and skills" className="min-h-0 overflow-y-auto">
          {asking || results.map((e, i) => row(e, i, "mz-palette-row", (
            <>
              <span className="car" aria-hidden>›</span>
              <span className="nm"><Marked text={entryLabel(e)} query={query} /></span>
              <span className="ds">{entryLine(e)}</span>
              <span className="kind">{kindOf(e)}</span>
            </>
          )))}
        </div>
        <div className="mz-palette-foot">
          <span><kbd>↑</kbd><kbd>↓</kbd>move</span>
          <span><kbd>tab</kbd>complete</span>
          <span><kbd>esc</kbd>close</span>
        </div>
      </div>
    );
  }

  // Bubble: the selected row takes the message bubble's gradient.
  return (
    <div ref={list} id={id} role="listbox" aria-label="Commands and skills" style={side.style} className={`mz-slash mz-fade-end absolute left-0 z-50 max-h-72 w-full overflow-y-auto ${side.className}`}>
      {asking || results.map((e, i) => row(e, i, "mz-slash-row", (
        <>
          {e.kind === "builtin" ? <ClipboardList size={14} /> : e.kind === "skill" ? <Sparkles size={14} /> : e.kind === "run" ? <Play size={14} /> : e.kind === "prompt" ? <Terminal size={14} /> : <FileText size={14} />}
          <span className="nm">{slashed(e) ? "/" : ""}{entryLabel(e)}</span>
          <span className="ds">{entryLine(e)}</span>
          {!slashed(e) && <span className="src">{kindOf(e)}</span>}
          {i === cursor && <kbd className="enter" aria-hidden>↵</kbd>}
        </>
      )))}
    </div>
  );
}

/** The label with the first case-insensitive match of the query marked. */
function Marked({ text, query }: { text: string; query: string }) {
  const at = query ? text.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (at < 0) return <>{text}</>;
  return <>{text.slice(0, at)}<mark>{text.slice(at, at + query.length)}</mark>{text.slice(at + query.length)}</>;
}

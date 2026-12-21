// One message of a shared chat as its guests see it: what a person said, or an answer with its steps. The shared-chat page
// and the chats on a shared board (cardThread.tsx) both draw with it, so neither can show more than the other.
import { memo, useState } from "react";
import { Activity, BarChart3, ChevronDown, ChevronRight, Clock, Globe, LineChart, Loader2, PenLine, Workflow, Wrench, type LucideIcon } from "lucide-react";
import { PersonAvatar, whoStyle } from "@/components/Message/PersonAvatar";
import type { HostMsg } from "@/lib/hostAsk";
import { GuestMarkdown } from "./GuestMarkdown";
import { sameUnit, type Unit } from "./thread";

/** The guest reading, whose own messages stand apart. */
export interface Author { id: string; name: string }

/** The tools a guest is told of, in plain words (`GUEST_SAFE` in remote/share.rs, and a shared board's own). */
const STEPS = new Map<string, [LucideIcon, string, string]>(Object.entries({
  smart_search: [Globe, "Searched the web", "Searching the web"],
  web_search: [Globe, "Searched the web", "Searching the web"],
  get_current_datetime: [Clock, "Checked the date and time", "Checking the date and time"],
  render_chart: [BarChart3, "Made a chart", "Making a chart"],
  plot_function: [LineChart, "Plotted a function", "Plotting a function"],
  draw_diagram: [Workflow, "Drew a diagram", "Drawing a diagram"],
  board_write: [PenLine, "Drew on the board", "Drawing on the board"],
}));
const step = (name: string) => STEPS.get(name) ?? ([Wrench, "Used a tool", "Using a tool"] as [LucideIcon, string, string]);

const clock = (at?: number) => (at ? new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : "");

const RULE = <span className="h-px min-w-4 flex-1 bg-[var(--color-border)]" />;

function Steps({ names, running }: { names: string[]; running: boolean }) {
  const [open, setOpen] = useState(false);
  const last = step(names[names.length - 1]);
  const label = running ? `${last[2]}…` : names.length === 1 ? last[1] : `Worked through ${names.length} steps`;
  return (
    <div data-steps={names.length} className="text-sm">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2 rounded py-1 text-left text-[var(--color-text-muted)] transition-colors hover:text-[var(--color-text)] coarse:min-h-10">
        {running ? <Loader2 size={14} className="shrink-0 animate-spin text-[var(--color-accent)]" /> : <Activity size={14} className="shrink-0" />}
        <span className="truncate">{label}</span>
        {RULE}
        {open ? <ChevronDown size={14} className="shrink-0" /> : <ChevronRight size={14} className="shrink-0" />}
      </button>
      {open && (
        <div className="pb-1 pl-[1.375rem] pt-1">
          <ol className="flex flex-col gap-1.5">
            {names.map((n, i) => {
              const [Icon, did, doing] = step(n);
              const now = running && i === names.length - 1;
              return <li key={i} className="flex items-center gap-2"><Icon size={14} className="shrink-0 text-[var(--color-accent-ink)]" />{now ? `${doing}…` : did}</li>;
            })}
          </ol>
          <p className="mt-2 text-xs text-[var(--color-text-muted)]">Only the host can see what went in and came back.</p>
        </div>
      )}
    </div>
  );
}

function Person({ msg, mine }: { msg: HostMsg; mine: boolean }) {
  if (mine)
    return <div className="mz-user-bubble ml-auto w-fit max-w-[85%] whitespace-pre-wrap [overflow-wrap:anywhere]" data-mine title={clock(msg.at)}>{msg.text}</div>;
  const id = msg.authorId ?? msg.author ?? "";
  return (
    <div className="flex gap-3" style={msg.author ? whoStyle(id) : undefined}>
      <PersonAvatar kind={msg.author ? "guest" : "host"} id={id} icon={msg.icon} className="mt-0.5 h-8 w-8" />
      <div className="min-w-0 max-w-[85%]">
        <Name name={msg.author ?? "Host"} tag={msg.author && "guest"} at={msg.at} />
        <div className="mz-guest-bubble w-fit whitespace-pre-wrap [overflow-wrap:anywhere]">{msg.text}</div>
      </div>
    </div>
  );
}

function Name({ name, tag, at }: { name: string; tag?: string; at?: number }) {
  return (
    <div className="mb-1 flex items-baseline gap-2 text-xs text-[var(--color-text-muted)]">
      <span className="mz-who-name truncate text-[0.8125rem]">{name}</span>
      {tag && <span>{tag}</span>}
      <time className="shrink-0 tabular-nums">{clock(at)}</time>
    </div>
  );
}

export const UnitView = memo(function UnitView({ unit, me }: { unit: Unit; me: Author }) {
  if (unit.kind === "person") return <Person msg={unit.msg} mine={unit.msg.authorId ? unit.msg.authorId === me.id : unit.msg.author === me.name} />;
  return (
    <div className="flex gap-3" data-agent>
      <PersonAvatar kind="agent" className="mt-0.5 h-8 w-8" />
      <div className="min-w-0 flex-1">
        <Name name="Agent" at={unit.at} />
        <div className="flex flex-col gap-2">
          {unit.blocks.map((b, i) => (b.kind === "text" ? <GuestMarkdown key={b.id} source={b.text} /> : <Steps key={b.id} names={b.names} running={unit.running && i === unit.blocks.length - 1} />))}
          {unit.thinking && <div className="flex items-center gap-2 py-1 text-sm text-[var(--color-text-muted)]" data-thinking><Loader2 size={14} className="animate-spin text-[var(--color-accent)]" />Thinking…</div>}
        </div>
      </div>
    </div>
  );
}, (a, b) => a.me.id === b.me.id && a.me.name === b.me.name && sameUnit(a.unit, b.unit));

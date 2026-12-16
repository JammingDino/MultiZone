/**
 * What MultiZone used while it was open, added up by the state it was in (in front, behind another window, covered, hidden;
 * answering or not): processor time of its processes, memory, what moved on its own and what was asked of the app again and
 * again. For the speed report (lib/speed.ts), so that a slow laptop can say itself what keeps it busy. It looks when the state
 * changes and once a minute, which costs next to nothing.
 */
export interface ProcessUse { kind: "app" | "page" | "drawing" | "rest"; cpu: number; mb: number }
export interface UseSource {
  /** "In front, answering" */
  state: () => string;
  /** Each process's use since it started; empty where the system can't say. */
  processes: () => Promise<ProcessUse[]>;
  /** How often each command was sent to the app so far. */
  asked: () => ReadonlyMap<string, number>;
  moving: () => string[];
  now?: () => number;
}
interface Spent { ms: number; known: number; cpu: Map<string, number>; mb: number; asked: Map<string, number>; moved: Set<string> }

/** Longer than this between two looks and the computer was asleep. */
const ASLEEP_MS = 180_000;

export function idleUse(src: UseSource) {
  const now = src.now ?? (() => performance.now());
  const states = new Map<string, Spent>();
  let was: { state: string; at: number; cpu: Map<string, number>; asked: Map<string, number> } | null = null;

  const look = async () => {
    const list = await src.processes().catch(() => [] as ProcessUse[]);
    const cpu = new Map<string, number>();
    for (const p of list) cpu.set(p.kind, (cpu.get(p.kind) ?? 0) + p.cpu);
    const at = now(), asked = new Map(src.asked()), before = was;
    was = { state: src.state(), at, cpu, asked };
    if (!before || at - before.at > ASLEEP_MS || at <= before.at) return;
    const s = states.get(before.state) ?? { ms: 0, known: 0, cpu: new Map(), mb: 0, asked: new Map(), moved: new Set() };
    states.set(before.state, s);
    s.ms += at - before.at;
    for (const [k, n] of asked) { const more = n - (before.asked.get(k) ?? 0); if (more) s.asked.set(k, (s.asked.get(k) ?? 0) + more); }
    if (before.state === was.state) for (const m of src.moving()) s.moved.add(m);
    if (!cpu.size || !before.cpu.size) return;
    s.known += at - before.at;
    s.mb = list.reduce((n, p) => n + p.mb, 0);
    // A process that ended took its time with it.
    for (const [k, ms] of cpu) s.cpu.set(k, (s.cpu.get(k) ?? 0) + Math.max(0, ms - (before.cpu.get(k) ?? 0)));
  };
  let last = Promise.resolve();
  return {
    /** Add up to here. One at a time, in order. */
    look: () => (last = last.then(look)),
    /** "In front, quiet: 42 min, processor 0.6% (page 0.4%, drawing 0.2%, …), 412 MB; moving: a spinner; asked: list_terminals 15 a minute". `threads`: the share is of the whole processor, as Task Manager has it. */
    lines: (threads: number): string[] => [...states].filter(([, s]) => s.ms >= 1000).sort((a, b) => b[1].ms - a[1].ms).map(([state, s]) => {
      const share = (ms: number) => `${((100 * ms) / s.known / threads).toFixed(1)}%`, all = [...s.cpu.values()].reduce((n, x) => n + x, 0);
      const often = [...s.asked].map(([k, n]) => [k, (n * 60_000) / s.ms] as const).filter(([, n]) => n >= 1).sort((a, b) => b[1] - a[1]).slice(0, 4);
      return [
        `${state}: ${s.ms < 90_000 ? `${Math.round(s.ms / 1000)} s` : `${Math.round(s.ms / 60_000)} min`}`,
        s.known ? `, processor ${share(all)} (${[...s.cpu].map(([k, ms]) => `${k} ${share(ms)}`).join(", ")}), ${Math.round(s.mb)} MB` : "",
        `; moving: ${[...s.moved].join(", ") || "nothing"}`,
        `; asked: ${often.map(([k, n]) => `${k} ${Math.round(n)} a minute`).join(", ") || "nothing"}`,
      ].join("");
    }),
  };
}

// What one open flow holds: its steps and their undo, what is picked and open, its last runs, and what waits for a yes. One for
// each automation frame on a board, and one for a phone's list. Its steps are saved into the automation itself, a moment after
// each change; where they lie is saved on the board's frame.
import { createContext, useContext } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import * as api from "@/lib/tauri";
import { rawError } from "@/lib/errors";
import type { Trigger, TriggerInput, TriggerRun } from "@/lib/types";
import { autoFor, autoWatch, readAutos } from "../chatCards";
import { connect, fromTrigger, full, landing, missing, move, nameOf, put, stepOf, take, toInput, type Flow, type Port, type Spot, type Step } from "./model";
import { didOf, type Did } from "./run";

/** A line being drawn: by hand (`keys` false) or with the keyboard, where `to` is stepped through. `chat`: a card of the board under it. */
export interface Link { from: string; port: Port; to: string | null; keys: boolean; chat?: { id: string; title: string } | null }
/** The list of steps to add is open at screen point (x, y); `at`: where on the frame it was let go. */
export interface Adding { spot: Spot; x: number; y: number; at?: [number, number] }
/** What the board does for the flow on it. None: a phone's list. */
export interface FlowBoard {
  /** The places put by hand and how big the frame is: saved on it, with the arrows that start from a step (all of them at `pos`). */
  fit: (np: Record<string, [number, number]>, size: [number, number], pos: Record<string, [number, number]>) => void;
  /** A chat gets step `id`'s answer: chat `chat`'s card (`null`: the one at screen point `at`), put on the board if it isn't there. */
  hand: (id: string, chat: string) => void;
  chatAt: (x: number, y: number) => { id: string; title: string } | null;
  /** Brings a box of the frame into sight, big enough to read. */
  look: (b: { x: number; y: number; w: number; h: number }, read: boolean) => void;
  pan: (dx: number, dy: number) => void;
  /** Whether the board takes this press, whatever it is on (its tool draws, or a finger moves it). */
  takes: (e: PointerEvent, grip: boolean) => boolean;
  /** Passes an event on to the board. */
  pass: (e: PointerEvent | WheelEvent | MouseEvent) => void;
  /** Gives the keys back to the board. */
  leave: () => void;
}
export interface FlowState {
  t: Trigger | null; gone: boolean; runs: TriggerRun[];
  flow: Flow; back: Flow[]; fwd: Flow[]; key: string; keyAt: number;
  sel: string | null; open: string | null; adding: Adding | null; link: Link | null; drop: string | null;
  /** The run it shows; "": the last one, null: none. */
  shown: string | null;
  ask: { words: string; yes: string; run: () => void; also?: { label: string; run: () => void } } | null;
  note: { text: string; undo?: boolean; n: number } | null;
  /** What "Run once" runs with again. */
  test: { label: string; event: Record<string, unknown> } | null;
}
const EMPTY: Flow = { name: "", on: "webhook", config: {}, zone: null, retries: 0, steps: [{ id: "on", kind: "on", name: "" }], lines: [], at: {} };
/** What of an automation the flow shows: another write to the rest of it leaves the steps alone. */
const sigOf = (t: Trigger) => JSON.stringify([t.name, t.config, t.prompt, t.runName ?? "", t.steps, t.zoneId, t.retries]);
const OFF = "Off. Nothing runs until you turn it on";
const needsPassword = (t: Trigger) => (t.kind === "imap" || t.kind === "github") && !t.hasPassword;

export function makeFlow(id: string, board: FlowBoard | null, openChat: (chat: string) => void) {
  const store = createStore<FlowState>(() => ({ t: null, gone: false, runs: [], flow: EMPTY, back: [], fwd: [], key: "", keyAt: 0, sel: null, open: null, adding: null, link: null, drop: null, shown: "", ask: null, note: null, test: null }));
  const get = store.getState, set = store.setState;
  const sent: string[] = [];
  let sig = "", stamp = 0, dirty = false, timer = 0, going: Promise<unknown> = Promise.resolve(), over = false;

  /** The automation as last read; steps changed here and not saved yet stay as they are here. */
  const sync = () => {
    const { t, gone, runs } = autoFor(id);
    if (!t) { set({ gone, runs, t: gone ? null : get().t }); return; }
    if (t.updatedAt < stamp) return; // read before the last save here
    const s = sigOf(t);
    set((x) => ({ t, gone: false, runs, ...(!dirty && s !== sig ? { flow: fromTrigger(t, x.flow.at) } : {}) }));
    if (!dirty) sig = s;
  };
  const say = (text: string, undo = false) => set({ note: { text, undo, n: Date.now() } });
  const failed = (what: string) => (e: unknown) => say(`${what}: ${rawError(e).replace(/^(Invalid|Error|invalid input): /i, "")}`);

  const save = (more: Partial<TriggerInput> = {}): Promise<unknown> => {
    window.clearTimeout(timer);
    if (!dirty && !Object.keys(more).length) return going;
    dirty = false;
    return (going = going.then(async () => {
      const { t, flow } = get();
      if (!t) return;
      const input = { ...toInput(flow, t), ...more };
      if (needsPassword(t) && !more.password) input.unfinished = true;
      try {
        const now = await api.upsertTrigger(input);
        stamp = now.updatedAt; sig = sigOf(now);
        if (over) return;
        set({ t: now });
        if (t.enabled && !now.enabled) say(`It is off until this is done: ${now.missing ?? "it needs something"}`);
      } catch (e) { dirty = true; if (!over) failed("Not saved")(e); }
    }));
  };
  /** Saved as it is shown here, or an error: what is started or turned on must be what you see. */
  const saved = () => save().then(() => { if (dirty) throw new Error("its last change isn't saved"); });
  const later = () => { dirty = true; window.clearTimeout(timer); timer = window.setTimeout(() => void save(), get().t?.enabled && get().open ? 3000 : 500); }; // on, and a step open: a run meanwhile shouldn't get half a sentence

  /** Changes the flow. Changes to the same thing (`key`) in quick succession are one step of undo. */
  function change(fn: (f: Flow) => Flow, key = "") {
    const s = get(), next = fn(s.flow), now = Date.now();
    if (next === s.flow || !s.t) return;
    const same = !!key && key === s.key && now - s.keyAt < 1500;
    set({ flow: next, back: same ? s.back : [...s.back.slice(-99), s.flow], fwd: [], key, keyAt: now });
    if (next.steps !== s.flow.steps || next.lines !== s.flow.lines || next.name !== s.flow.name || next.config !== s.flow.config || next.zone !== s.flow.zone) later();
  }
  const travel = (from: "back" | "fwd", to: "back" | "fwd") => {
    const s = get(), f = s[from].at(-1); if (!f) return;
    const has = (x: string | null) => (x && stepOf(f, x) ? x : null);
    set({ flow: f, [from]: s[from].slice(0, -1), [to]: [...s[to], s.flow], key: "", note: null, link: null, adding: null, open: has(s.open), sel: has(s.sel) } as Partial<FlowState>);
    later();
  };
  const undo = () => travel("back", "fwd"), redo = () => travel("fwd", "back");
  const setStep = (step: string, part: Partial<Step>, key = "") => change((f) => ({ ...f, steps: f.steps.map((s) => (s.id === step ? { ...s, ...part } : s)) }), key && `${step}:${key}`);

  /** A change that makes the flow do more: while it is on, that spends, so it asks first. */
  function costly(words: string, fn: () => void) {
    if (!get().t?.enabled) return fn();
    set({ adding: null, link: null, ask: { words: `This automation is on. ${words}`, yes: "Yes, do it", run: () => { set({ ask: null }); fn(); }, also: { label: "Turn it off, then do it", run: () => { set({ ask: null }); setOn(false).then(() => { say(OFF); fn(); }, failed("Nothing was changed, it couldn't be turned off")); } } } });
  }
  function join(from: string, port: Port, to: string) {
    const f = get().flow, v = landing(f, from, port, to), b = nameOf(f, stepOf(f, to));
    if (!v.ok) return say(v.says);
    costly(v.how === "read" ? `${b} will get one more answer to read with every run, which costs a little more.` : `${b} will run with it, which spends.`,
      () => { change((x) => connect(x, from, port, to)); set({ sel: to }); say(v.how === "read" ? `${b} now gets it too` : "Connected", true); });
  }
  /** Step `from`'s answer goes into a chat of the board. The arrow is the board's, and so is its undo. */
  function hand(from: string, chat: { id: string; title: string }) {
    const s = stepOf(get().flow, from);
    set({ adding: null, link: null, drop: null });
    if (s?.kind !== "run") return say("Only a step that gives an answer can hand one to a chat");
    costly(`With every run, ${nameOf(get().flow, s)}'s answer will go into "${chat.title}" and that chat will answer it, which spends.`, () => { saved().then(() => { board?.hand(from, chat.id); say(`"${chat.title}" gets its answer with each run`); }).catch(failed(`"${chat.title}" doesn't get it`)); });
  }
  function addStep(s: Step, spot: Spot, at?: [number, number]) {
    const no = full(get().flow, s.kind);
    set({ adding: null, link: null, drop: null });
    if (no) return say(no);
    costly("A new step runs each time, which spends.", () => { change((f) => { const n = put(f, s, spot); return at ? { ...n, at: { ...n.at, [s.id]: at } } : n; }); set({ sel: s.id, open: s.id }); say(`Added: ${nameOf(get().flow, s)}`, true); });
  }
  function moveStep(step: string, spot: Spot) { const f = get().flow, next = move(f, step, spot); if (next !== f) { change(() => next); say(`Moved: ${nameOf(next, stepOf(next, step))}`, true); } }
  function takeOut(step: string) { const f = get().flow, s = stepOf(f, step); if (!s || s.kind === "on") return; change((x) => take(x, step)); set({ open: null, sel: null }); say(`Taken out: ${nameOf(f, s)}`, true); }
  /** Nothing extra runs when a line goes, so it doesn't ask; a flow left in pieces can't stay on (the save says so). */
  function cut(line: string) { change((f) => ({ ...f, lines: f.lines.filter((l) => l.id !== line) })); say("Line taken away", true); }

  // ── On, off and runs: only ever your own press ──
  const wrong = () => { const s = get(); return [...missing(s.flow), ...(s.t && needsPassword(s.t) ? [{ id: "on", says: s.t.kind === "imap" ? "It needs the mail account's app password" : "It needs a GitHub token" }] : [])]; };
  const notYet = () => { const w = wrong().find((m) => !("soft" in m && m.soft)); if (w) { set({ sel: w.id ?? null }); say(`Not yet: ${w.says.replace(/^It /, "it ")}`); } return !!w; };
  const setOn = (on: boolean) => (on ? saved() : save()).then(() => api.setTriggerEnabled(id, on)).then((t) => { stamp = t.updatedAt; set({ t }); readAutos([id]); });
  const turnOff = () => setOn(false).then(() => say(OFF), failed("Couldn't turn it off"));
  function turn(on: boolean, when: string) {
    if (!on) return void turnOff();
    if (notYet()) return;
    const t = get().t!, cap = t.dailyCapUsd != null ? `, up to $${t.dailyCapUsd.toFixed(2)} a day` : ", with no cap on a day's spend";
    set({ ask: { words: `Turn it on? ${when}, it runs by itself and spends${cap} and ${t.maxPerHour} runs an hour.`, yes: "Turn it on", run: () => { set({ ask: null }); setOn(true).then(() => say("On"), failed("Couldn't turn it on")); } } });
  }
  /** Runs it once now, for real, on `event`; it asks before anything that sends, writes or runs a command. */
  function runOnce(event?: Record<string, unknown>) {
    if (notYet()) return;
    set({ shown: "", ask: null });
    saved().then(() => api.fireTrigger(id, event, true)).then(() => readAutos([id])).catch(failed("It didn't run"));
  }
  const shownRun = (s = get()) => (s.shown === null ? undefined : s.runs.find((r) => r.id === s.shown) ?? s.runs[0]);
  const act = (what: string, go: Promise<unknown>) => { go.then(() => readAutos([id])).catch(failed(what)); };
  const retry = () => { const r = shownRun(); if (r) act("Couldn't try again", saved().then(() => api.retryTriggerRun(r.id))); };
  const answer = (d: Did, yes: boolean, again = false) => { const r = shownRun(); if (r) act("Couldn't answer", api.answerTriggerApproval(r.id, yes, undefined, again, d.n)); };
  const stop = () => { const r = shownRun(), chats = r ? Object.values(didOf(r)).flatMap((d) => (d.state === "working" && d.chat ? [d.chat] : [])) : []; act("Couldn't stop it", Promise.all(chats.map((c) => api.cancelStream(c)))); };

  sync();
  return {
    id, board, openChat, store, get, set, root: null as HTMLElement | null,
    say, change, undo, redo, setStep, join, hand, addStep, moveStep, takeOut, cut, turn, runOnce, retry, answer, stop, shownRun, wrong, save,
    fit(np: Record<string, [number, number]>, size: [number, number], pos: Record<string, [number, number]>) {
      if (!get().t) return;
      const now = JSON.stringify(np); if (now !== sent.at(-1)) sent.push(now);
      board?.fit(np, size, pos);
    },
    /** The frame says where the steps are: what was put there from here, or (another window, the board's own undo) somewhere new. */
    placed(at: Record<string, [number, number]>) {
      const now = JSON.stringify(at), i = sent.indexOf(now);
      if (i >= 0) { sent.splice(0, i); return; }
      if (now !== JSON.stringify(get().flow.at)) set((s) => ({ flow: { ...s.flow, at } }));
    },
    /** On screen: follows the automation until what it gives back is called. */
    live() { over = false; autoWatch.add(sync); sync(); return () => { void save(); over = true; autoWatch.delete(sync); }; },
  };
}
export type FlowApi = ReturnType<typeof makeFlow>;
export const FlowCtx = createContext<FlowApi>(null as unknown as FlowApi);
export const useF = () => useContext(FlowCtx);
export function useFlow<T>(pick: (s: FlowState) => T): T { return useStore(useF().store as StoreApi<FlowState>, pick); }

const dids = new WeakMap<TriggerRun, Record<string, Did>>();
export const didsOf = (r: TriggerRun) => { let d = dids.get(r); if (!d) dids.set(r, (d = didOf(r))); return d; };
/** The step's result in the run that is shown. */
export const useDid = (step: string) => { const f = useF(); return useFlow((s) => { const r = f.shownRun(s); return r && didsOf(r)[step]; }); };
export const useRun = () => { const f = useF(); return useFlow((s) => f.shownRun(s)); };

// What one open flow holds: its steps and their undo, what is picked and open, its last runs, and what waits for a yes. One for
// each automation frame on a board, and one for a phone's list. Its steps are saved into the automation itself, a moment after
// each change; where they lie is saved on the board's frame.
import { createContext, useContext } from "react";
import { createStore, useStore, type StoreApi } from "zustand";
import * as api from "@/lib/tauri";
import { rawError } from "@/lib/errors";
import { isStale, keyOf } from "@/lib/boardLive";
import { reportError } from "@/lib/reportError";
import type { Trigger, TriggerInput, TriggerRun } from "@/lib/types";
import { autoFor, autoWatch, readAutos } from "../chatCards";
import { connect, fromTrigger, full, landing, missing, move, nameOf, onWords, put, stepOf, take, toInput, type Flow, type Port, type Spot, type Step } from "./model";
import { didOf, type Did } from "./run";

/** A line being drawn: by hand (`keys` false) or with the keyboard, where `to` is stepped through. `chat`: a card of the board under it. */
export interface Link { from: string; port: Port; to: string | null; keys: boolean; chat?: { id: string; title: string } | null }
/** The list of steps to add is open at screen point (x, y); `at`: where on the frame it was let go. */
export interface Adding { spot: Spot; x: number; y: number; at?: [number, number] }
/** What the board does for the flow on it. None: a phone's list. */
export interface FlowBoard {
  /** The places put by hand and how big the frame is: saved on it, with the arrows that start from a step (all of them at `pos`). `grow`: it is not made smaller. */
  fit: (np: Record<string, [number, number]>, size: [number, number], pos: Record<string, [number, number]>, grow: boolean) => void;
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
  /** Deleted elsewhere while it was open here: as it last was. */
  was: Trigger | null;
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
/** Does the automation already hold flow `f`? */
const holds = (t: Trigger, f: Flow) => keyOf(toInput(f, t)) === keyOf(toInput(fromTrigger(t, {}), t));
const THEIRS = "it was changed in another window meanwhile, and shows that now. Undo brings yours back";
const OFF = "Off. Nothing runs until you turn it on";
const needsPassword = (t: Trigger) => (t.kind === "imap" || t.kind === "github") && !t.hasPassword;

/** `renewed`: a deleted automation was saved as a new one, which takes its place. */
export function makeFlow(id: string, board: FlowBoard | null, openChat: (chat: string) => void, renewed: (from: string, to: Trigger) => void = () => {}) {
  const store = createStore<FlowState>(() => ({ t: null, gone: false, was: null, runs: [], flow: EMPTY, back: [], fwd: [], key: "", keyAt: 0, sel: null, open: null, adding: null, link: null, drop: null, shown: "", ask: null, note: null, test: null }));
  const get = store.getState, set = store.setState;
  const sent: string[] = [];
  /** `sig` and `base`: the version what is here comes from; `stamp`: the newest one seen. `saving`: writes that are on their way. */
  let sig = "", base = 0, stamp = 0, dirty = false, saving = 0, lost = false, wasOn = false, timer = 0, going: Promise<unknown> = Promise.resolve(), over = false;
  /** What isn't saved yet, on this device: for when the page goes, or a save fails. shortcut: one copy for each automation, so of two windows that both close unsaved the last one's stays; a key for each window, as boards have, when that is met. */
  const KEPT = `mz.flow.unsaved.${id}`;
  let kept = false;
  /** What was sent since `base` and not heard to be saved: found on the automation, it is this window's own, not another's. */
  let tried: Flow[] = [];
  const mineLanded = (t: Trigger) => tried.some((f) => holds(t, f));
  /** The flow as it was here when its frame came from elsewhere at another size. */
  let older: Flow | null = null;
  const keep = () => {
    const want = dirty || saving > 0;
    if (!want && !kept) return;
    try { if (want) localStorage.setItem(KEPT, JSON.stringify({ base, flow: get().flow, tried })); else localStorage.removeItem(KEPT); kept = want; } catch { /* no room, or a private window */ }
  };

  /** What is shown is now `t`'s, and `mine` (none: nothing of yours was lost) is one Undo away. */
  const show = (t: Trigger, mine?: Flow) => set((x) => {
    const flow = fromTrigger(t, x.flow.at), has = (s: string | null) => (s && stepOf(flow, s) ? s : null);
    return { flow, back: mine ? [mine] : [], fwd: [], key: "", open: has(x.open), sel: has(x.sel), adding: null, link: null, drop: null, ask: null }; // a place picked, or a yes asked for, was about the flow as it was (its lines are told apart by where they come)
  });
  /** The automation as it is now. Steps changed here and not saved yet stay as they are here. */
  const came = (t: Trigger) => {
    const s = sigOf(t), first = !stamp;
    stamp = t.updatedAt;
    set({ t, gone: false, was: null });
    if (s === sig) { base = t.updatedAt; return; }
    if (dirty || saving) return; // changed elsewhere meanwhile: the save finds out
    sig = s; base = t.updatedAt;
    show(t);
    if (first) bringBack(t);
  };
  /** What a page that closed, or a save that failed, left on this device. */
  const bringBack = (t: Trigger) => {
    let was: { base: number; flow: Flow; tried?: Flow[] } | null = null;
    try { was = JSON.parse(localStorage.getItem(KEPT) ?? "null"); if (was && !(Array.isArray(was.flow.steps) && Array.isArray(was.flow.lines))) was = null; } catch { return; }
    if (!was) return;
    kept = true;
    const mine = { ...was.flow, at: get().flow.at };
    if (holds(t, mine)) return keep(); // it did land
    if (was.base !== t.updatedAt && !was.tried?.some((f) => holds(t, f))) { set({ back: [mine] }); keep(); return say("It was changed since. Undo brings back what you had not saved", true); }
    set((x) => ({ flow: mine, back: [x.flow] }));
    later();
    say("What wasn't saved before is back", true);
  };
  /** It was deleted elsewhere: what is here stays, and makes a new automation only when that is asked for. */
  const left = () => {
    window.clearTimeout(timer);
    dirty = false;
    try { localStorage.removeItem(KEPT); kept = false; } catch { /* a private window */ }
    set((x) => ({ gone: true, t: null, was: x.t ?? x.was, open: null, adding: null, link: null, ask: null }));
  };
  const asNew = () => {
    const { was, flow } = get();
    if (!was) return;
    set({ was: null }); // one press, one automation
    api.upsertTrigger({ ...toInput(flow, was), id: undefined, enabled: false, unfinished: true }).then((t) => renewed(id, t), (e) => { set({ was }); failed("Not saved")(e); });
  };
  const sync = () => {
    const { t, gone, runs } = autoFor(id);
    set({ runs });
    if (!t) { if (gone) left(); return; }
    if (t.updatedAt >= stamp) came(t); // else read before the last save here
  };
  const say = (text: string, undo = false) => set({ note: { text, undo, n: Date.now() } });
  const failed = (what: string) => (e: unknown) => say(`${what}: ${rawError(e).replace(/^(Invalid|Error|invalid input): /i, "")}`);

  const save = (more: Partial<TriggerInput> = {}): Promise<unknown> => {
    window.clearTimeout(timer);
    if (!dirty && !Object.keys(more).length) return going;
    const mine = dirty;
    let took = false;
    dirty = false; saving++;
    const write = () => { const { t, flow } = get(); tried = [...tried.slice(-20), flow]; return api.upsertTrigger({ ...toInput(flow, t!), ...more, updatedAt: base, ...(needsPassword(t!) && !more.password ? { unfinished: true } : {}) }); };
    return (going = going.then(async () => {
      const { t } = get();
      if (!t) { saving--; dirty = mine && !get().gone; return; }
      let now: Trigger;
      try {
        now = await write().catch(async (e) => {
          if (!isStale(e)) throw e;
          const t = (await api.listTriggers(true)).find((x) => x.id === id), flow = get().flow;
          if (!t) { left(); throw e; }
          if ((mine || dirty) && sigOf(t) !== sig && !holds(t, flow) && !mineLanded(t)) {
            if (over) throw e;
            window.clearTimeout(timer);
            dirty = false; took = lost = true; sig = sigOf(t); base = t.updatedAt; show(t, flow);
            return t;
          }
          if (!mine && !dirty && sigOf(t) !== sig) { sig = sigOf(t); show(t); }
          base = t.updatedAt; set({ t }); // the same steps with another cap or switch: mine go on top of that
          return write();
        });
      } catch (e) {
        saving--;
        if (get().gone) { keep(); return; }
        dirty = true; keep();
        if (over) reportError(`The last change to "${get().flow.name || "an automation"}" isn't saved. It is kept on this device and is back when you open it`)(e); else failed("Not saved")(e);
        return;
      }
      saving--;
      const off = t.enabled && !now.enabled && !!now.missing;
      stamp = base = now.updatedAt; sig = sigOf(now); tried = [];
      keep();
      if (over) return;
      if (off) wasOn = true;
      if (took) say(THEIRS[0]!.toUpperCase() + THEIRS.slice(1), true);
      else if (off) say(`Turned off, because it isn't finished: ${now.missing}`);
      set({ t: now });
    }));
  };
  /** Saved as it is shown here, or an error: what is started or turned on must be what you see. */
  const saved = () => { lost = false; return save().then(() => { if (dirty || lost) throw new Error(lost ? THEIRS : "its last change isn't saved"); }); };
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
    costly(`With every run, the answer of "${nameOf(get().flow, s)}" will go into "${chat.title}" and that chat will answer it, which spends.`, () => { saved().then(() => { board?.hand(from, chat.id); say(`"${chat.title}" gets its answer with each run`); }).catch(failed(`"${chat.title}" doesn't get it`)); });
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
  const setOn = (on: boolean) => (on ? saved() : save()).then(() => api.setTriggerEnabled(id, on)).then((t) => { wasOn = false; came(t); readAutos([id]); });
  /** What a step left unfinished switched off is offered back on once it is finished: not while you are still in a step. */
  store.subscribe((s) => {
    if (!wasOn || !s.t || s.ask || s.open || dirty || saving || s.t.missing || wrong().some((m) => !("soft" in m && m.soft))) return;
    wasOn = false;
    if (!s.t.enabled) askOn("It is finished again. Turn it back on?", onWords(s.flow));
  });
  const turnOff = () => setOn(false).then(() => say(OFF), failed("Couldn't turn it off"));
  function turn(on: boolean, when: string) {
    if (!on) return void turnOff();
    if (!notYet()) askOn("Turn it on?", when);
  }
  function askOn(words: string, when: string) {
    const t = get().t!, cap = t.dailyCapUsd != null ? `, up to $${t.dailyCapUsd.toFixed(2)} a day` : ", with no limit on a day's spend";
    set({ ask: { words: `${words} ${when}, it runs by itself and spends${cap} and ${t.maxPerHour} runs an hour.`, yes: "Turn it on", run: () => { set({ ask: null }); setOn(true).then(() => say("On"), failed("Couldn't turn it on")); } } });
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
  const answer = (d: Did, yes: boolean, again = false) => { const r = shownRun(); if (r) act("Couldn't answer", (yes ? saved() : Promise.resolve()).then(() => api.answerTriggerApproval(r.id, yes, undefined, again, d.n))); }; // yes: it goes on with what you see
  const stop = () => { const r = shownRun(); if (r) act("Couldn't stop it", api.stopTriggerRun(r.id)); };

  sync();
  return {
    id, board, openChat, store, get, set, root: null as HTMLElement | null,
    say, change, undo, redo, setStep, join, hand, addStep, moveStep, takeOut, cut, asNew, turn, runOnce, retry, answer, stop, shownRun, wrong, save,
    fit(np: Record<string, [number, number]>, size: [number, number], pos: Record<string, [number, number]>) {
      if (!get().t) return;
      const now = keyOf(np); if (now !== sent.at(-1)) sent.push(now);
      board?.fit(np, size, pos, older === get().flow);
    },
    /** The frame says where the steps are: what was put there from here, or (another window, the board's own undo) somewhere new. */
    placed(at: Record<string, [number, number]>) {
      const now = keyOf(at), i = sent.indexOf(now); // told by what it says: the app gives the steps back in another order
      if (i >= 0) { sent.splice(0, i); return; }
      if (now !== keyOf(get().flow.at)) set((s) => ({ flow: { ...s.flow, at } }));
    },
    /** Another window changed the frame. Its places hold here at once: a window out of sight draws nothing, so `placed` never comes,
     * and its next `fit` would put the old ones back. It may know steps that this one doesn't yet: until they come, or something
     * is changed here, the frame may only grow. */
    elsewhere(at: Record<string, [number, number]>) {
      const now = keyOf(at);
      sent.splice(0, sent.length, ...sent.filter((x) => x !== now), now);
      if (now !== keyOf(get().flow.at)) set((s) => ({ flow: { ...s.flow, at } }));
      older = get().flow;
    },
    /** On screen: follows the automation until what it gives back is called. */
    live() {
      const leaving = () => { keep(); void save(); };
      over = false; autoWatch.add(sync); sync(); if (dirty) later();
      window.addEventListener("pagehide", leaving);
      return () => { leaving(); over = true; autoWatch.delete(sync); window.removeEventListener("pagehide", leaving); };
    },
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

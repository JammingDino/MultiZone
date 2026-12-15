import { inlineTex, moveItem } from "./board.ts";
import type { BoardItem } from "./types.ts";

/** Items on their way somewhere, all by the same amount. */
export interface Carry { from: BoardItem[]; ids: Set<number>; dx: number; dy: number; /** the list with them moved, once someone has asked for it */ made?: BoardItem[] }

/**
 * The items of the page in front. `current` is always the list as it stands. While many are dragged together it is worked
 * out only when someone asks for it (a save, the hand letting go): a frame needs `carry` alone, the list the drag began
 * from and how far it has come.
 */
export class Held {
  carry: Carry | null = null;
  /** The last one, put down. Whoever asks holds its list against the one there is now: letting go sets the list twice. */
  landed: Carry | null = null;
  private list: BoardItem[] | null = [];
  get current(): BoardItem[] {
    const c = this.carry;
    return (this.list ??= c!.made = c!.from.map((it, i) => (c!.ids.has(i) ? moveItem(it, c!.dx, c!.dy) : it)));
  }
  set current(l: BoardItem[]) { this.list = l; if (this.carry?.made) this.landed = this.carry; this.carry = null; }
  move(from: BoardItem[], ids: Set<number>, dx: number, dy: number) { this.carry = { from, ids, dx, dy }; this.list = null; }
}

const MANY = 40; // fewer are as quick one by one
/** Whether moving `ids` only moves them: nothing is tied to or from anything, and none is set in type over the canvas or wears a link's badge. */
export const carries = (items: BoardItem[], ids: Set<number>): boolean =>
  ids.size > MANY && !items.some((it, i) => (it.t === "shape" && (!!(it.a || it.b) || it.r === "elbow")) || (it.t === "dim" && !!(it.ar || it.br)) || it.t === "symbol" || (ids.has(i) && (!!it.ln || it.t === "math" || it.t === "dim" || it.t === "ruler" || (it.t !== "stroke" && !!inlineTex(it)))));

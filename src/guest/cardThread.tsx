// A shared chat close up on a shared board: its end, drawn by the shared-chat page's own messages (units.tsx), still and
// not to be clicked, as the owner's cards are (components/Board/CardThread.tsx). Loaded for the first card that is close.
import { startTransition } from "react";
import { createRoot } from "react-dom/client";
import { firstTurns, turnHeight } from "@/lib/threadWindow";
import type { Unit } from "./thread";
import { UnitView, type Author } from "./units";

export function CardThread({ units, me, h }: { units: Unit[]; me: Author; h: number }) {
  const from = units.length - firstTurns(h, units.length, (i) => { const u = units[units.length - 1 - i]; return turnHeight(u.kind === "person" ? u.msg.text.length : u.blocks.reduce((n, b) => n + (b.kind === "text" ? b.text.length : 200), 0)); });
  return (
    <div className="mz-thread mz-card-thread px-3 text-sm">
      <div className="mx-auto flex w-full max-w-[49.5rem] flex-col gap-7 py-4">
        {units.length === 0 && <p className="py-6 text-center text-[var(--color-text-muted)]">Nothing here yet.</p>}
        {units.map((u, i) => i >= from && <UnitView key={u.kind === "agent" ? u.id : u.msg.id} unit={u} me={me} />)}
      </div>
    </div>
  );
}

export function threadIn(el: HTMLElement) {
  const root = createRoot(el);
  return { draw: (units: Unit[], me: Author, h: number) => startTransition(() => root.render(<CardThread units={units} me={me} h={h} />)), drop: () => root.unmount() };
}

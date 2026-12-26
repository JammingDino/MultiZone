import { useEffect, useRef } from "react";
import { keyOf } from "./boardLive.ts";
import { maker } from "./rebase.ts";

/** The id a Create form was sent under when no answer came, and what it said then. Kept with the form's words, and let go of with them. */
export type Makes = { id: string; sent: string };

/**
 * `maker` for a component. `form` is read as it stands at that moment, not as it was when Create was pressed; null while what is
 * shown is made already. A create whose answer was lost may be in `list` all the same: when nothing was typed since, there is
 * nothing left to create, and `made` hears of it as if it had been answered.
 */
export function useMaker<F, T extends { id: string }>(
  form: (() => F) | null, write: (form: F, id: string) => Promise<T>, [makes, keep]: readonly [Makes | null | undefined, (m: Makes) => void, ...unknown[]], list: T[], made: (it: T) => void,
): () => Promise<T> {
  const latest = useRef(form), busy = useRef(false);
  latest.current = form;
  const it = (makes && form && list.find((t) => t.id === makes.id)) || null;
  const landed = !!it && keyOf(form!()) === makes!.sent;
  useEffect(() => { if (landed && !busy.current) made(it!); }, [landed, makes]); // eslint-disable-line react-hooks/exhaustive-deps
  return async () => {
    let last = form!();
    busy.current = true;
    try {
      return await maker<F, T>(makes?.id)(() => (last = latest.current?.() ?? last), (f, id) => write(f, id).catch((e) => { busy.current = false; keep({ id, sent: keyOf(f) }); throw e; }));
    } finally { busy.current = false; }
  };
}

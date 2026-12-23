/**
 * For a button or a box that adds something: a second press while the first is still being saved does nothing, where it
 * added the same thing twice. `const [one] = useState(oneAtATime)`, then `one(add)`.
 */
export function oneAtATime() {
  let busy = false;
  return async (run: () => Promise<unknown>): Promise<void> => {
    if (busy) return;
    busy = true;
    try { await run(); } finally { busy = false; }
  };
}

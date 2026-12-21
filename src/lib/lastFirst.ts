/** Runs `job` for each key asked for: one at a time, the last asked for first, and never twice for a key that is waiting or running. */
export function lastFirst(job: (key: string) => Promise<void>): (key: string) => void {
  const waiting: string[] = [];
  let on: string | null = null;
  const next = () => {
    on = waiting.pop() ?? null;
    if (on !== null) void job(on).catch(() => {}).then(next);
  };
  return (key) => {
    if (key === on || waiting.includes(key)) return;
    waiting.push(key);
    if (on === null) next();
  };
}

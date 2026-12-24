/** What decides which socket the API listens on: one restart applies them all. */
export type ApiChange = { apiEnabled?: boolean; apiPort?: number; apiToken?: string; apiLan?: boolean; apiBindAddress?: string; apiDiscovery?: boolean };
type ApiSettings = Required<ApiChange>;

/**
 * Restarts the API with a change, and saves the change only once it runs. Refused (a port in use, an address that is gone),
 * the settings stay as they were and the API runs with them again: the restart had already stopped it.
 * An empty `apiToken` in the change asks for a new one. One at a time, each on top of the one before.
 */
export function apiApplier(deps: { now: () => ApiSettings; save: (s: ApiSettings) => Promise<void>; token: () => Promise<string>; run: (s: ApiSettings) => Promise<void> }) {
  let last: Promise<unknown> = Promise.resolve();
  const apply = async (change: ApiChange) => {
    const { apiEnabled, apiPort, apiToken, apiLan, apiBindAddress, apiDiscovery } = deps.now();
    const was = { apiEnabled, apiPort, apiToken, apiLan, apiBindAddress, apiDiscovery }, next = { ...was, ...change };
    // Made even where only this computer connects: the server refuses to start without one.
    if (!next.apiToken && (next.apiEnabled || "apiToken" in change)) next.apiToken = await deps.token();
    try {
      await deps.run(next);
    } catch (e) {
      if (was.apiEnabled) await deps.run(was).catch(() => {});
      throw e;
    }
    await deps.save(next);
    return next;
  };
  return (change: ApiChange) => {
    const done = last.then(() => apply(change));
    last = done.catch(() => {});
    return done;
  };
}

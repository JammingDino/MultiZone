/**
 * Whether first-run setup shows. `started` is true once it has shown this
 * session, or setup got as far as Connect before a reload (`onboardingStarted`): Connect saves a provider with no default model yet, and over the
 * HTTP API (browser, phone) that write refreshes the provider list, which
 * closed setup before its model step. Latched, it stays until a provider has a
 * default model (Start chatting, or an import) or the user skips.
 */
export function setupOpen(
  started: boolean,
  ready: boolean,
  providers: { defaultModel: string | null }[],
  skipped: boolean,
): boolean {
  if (!ready || skipped) return false;
  if (providers.length === 0) return true;
  return started && !providers.some((p) => p.defaultModel);
}

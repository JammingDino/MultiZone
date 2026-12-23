/**
 * Reads that are never older than this window's own writes. `read` waits for
 * the writes of its key already sent, and is made again if another is sent while
 * it is out. So every "it changed" can be read, ours or not, without a slider or
 * a field being dragged jumping back.
 */
export function ownWrites() {
  /** Per key, the newest promise: it settles when that write and every earlier one have. */
  const writing = new Map<string, Promise<unknown>>();
  return {
    write<T>(key: string, sent: Promise<T>): Promise<T> {
      writing.set(key, Promise.allSettled([writing.get(key), sent]));
      return sent;
    },
    async read<T>(key: string, ask: () => Promise<T>): Promise<T> {
      for (;;) {
        const mine = writing.get(key);
        await mine;
        const value = await ask();
        if (writing.get(key) === mine) return value;
      }
    },
  };
}

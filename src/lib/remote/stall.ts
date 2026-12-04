/**
 * A read off the event stream that gives up after `ms` of silence.
 *
 * The desktop sends a keep-alive at least every 15 s, so a stream that says
 * nothing for much longer is half-open: a laptop that slept or a Wi-Fi drop
 * that never reset the socket. Without a limit the phone read "live" for as
 * long as the OS kept the dead socket, and nothing reconnected it.
 */
export function readWithin<T>(reader: ReadableStreamDefaultReader<T>, ms: number): Promise<ReadableStreamReadResult<T>> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stalled = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      reject(new Error("events: stalled"));
      void reader.cancel().catch(() => {});
    }, ms);
  });
  return Promise.race([reader.read(), stalled]).finally(() => clearTimeout(timer));
}

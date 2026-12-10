/**
 * Messages a phone could not hand to its computer (0.21). One per chat is
 * enough: the composer is disabled-looking while one waits. `flush` takes the
 * item out BEFORE sending, so a second flush (the `online` event and the
 * visibility event firing together, or Retry tapped meanwhile) finds nothing
 * and cannot send it twice; a failed send puts it back.
 */
export function createOutbox<T>(send: (chatId: string, item: T) => Promise<void>, onChange: (items: Record<string, T>) => void) {
  let items: Record<string, T> = {};
  const emit = () => onChange({ ...items });
  return {
    hold(chatId: string, item: T) { items[chatId] = item; emit(); },
    drop(chatId: string) { delete items[chatId]; emit(); },
    async flush(chatId: string): Promise<boolean> {
      const item = items[chatId];
      if (item === undefined) return false;
      delete items[chatId];
      emit();
      try {
        await send(chatId, item);
        return true;
      } catch (e) {
        items[chatId] = item;
        emit();
        throw e;
      }
    },
  };
}

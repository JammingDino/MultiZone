import { useEffect, useState } from "react";
import { Modal, ModalTitle } from "@/components/common/Modal";
import { PRIMARY_ACTION } from "@/lib/chrome";
import { reportError } from "@/lib/reportError";
import { phoneStandalone } from "@/lib/remote/phone";
import * as api from "@/lib/tauri";

const count = (n: number, one: string, many: string) => (n ? [`${n} ${n === 1 ? one : many}`] : []);

/** "2 chats and 1 board (“Trip”, “Budget” and more)" */
function heldText({ chats, boards, other, names }: api.SyncStatus["held"]): string {
  const parts = [...count(chats, "chat", "chats"), ...count(boards, "board", "boards"), ...count(other, "other thing", "other things")];
  const what = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}` : parts[0] ?? "";
  if (!names.length) return what;
  return `${what} (${names.map((n) => `“${n}”`).join(", ")}${names.length < chats + boards + other ? " and more" : ""})`;
}

/** What the computer no longer has after going back to an earlier copy of its data, and the two answers. */
export function GiveBack({ st, onDone }: { st: api.SyncStatus; onDone: (st: api.SyncStatus) => void }) {
  const [busy, setBusy] = useState(false);
  const say = (give: boolean) => {
    setBusy(true);
    void api.syncGiveBack(give).then(onDone).catch(reportError("Couldn't save your answer")).finally(() => setBusy(false));
  };
  return (
    <div data-testid="sync-give-back" className="text-sm">
      <p>Your computer went back to an earlier copy of its data. This phone still has what it lost: {heldText(st.held)}.</p>
      <p className="mt-2 text-xs text-[var(--color-text-muted)]">Giving them back deletes nothing. If a chat changed on both, both versions are kept.{st.ask && " If you keep them only here, you can give them back later in Settings → Phone & remote."}</p>
      <div className="mt-3 flex flex-wrap justify-end gap-2">
        {st.ask && (
          <button disabled={busy} onClick={() => say(false)} className="mz-tap rounded border border-[var(--color-border)] px-3 py-1.5 text-sm">
            Keep only on this phone
          </button>
        )}
        <button disabled={busy} onClick={() => say(true)} className={`mz-tap rounded px-3 py-1.5 text-sm ${PRIMARY_ACTION}`}>
          Give them back
        </button>
      </div>
    </div>
  );
}

/** Asks on the phone, as soon as a sync finds that the computer went back. Closing it asks again next time. */
export function SyncGiveBack() {
  const [st, setSt] = useState<api.SyncStatus | null>(null);
  useEffect(() => {
    if (!phoneStandalone()) return;
    const load = () => void api.syncStatus().then(setSt).catch(() => {});
    load();
    const off = api.onSyncStatus(load);
    return () => void off.then((f) => f());
  }, []);
  const [closed, setClosed] = useState(false);
  if (!st?.ask || closed) return null;
  return (
    <Modal size="dialog" className="w-[28rem]" onClose={() => setClosed(true)} header={<ModalTitle>Give newer chats back?</ModalTitle>}>
      <div className="p-4"><GiveBack st={st} onDone={setSt} /></div>
    </Modal>
  );
}

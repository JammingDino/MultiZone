// What records while its card is out of sight: how long, and Stop. At the corner of its board, or in the app's title bar with
// another tab in front. Pressed, it goes to the card.
import { useEffect, useState } from "react";
import { Pause, Square } from "lucide-react";
import { plainError } from "@/lib/errors";
import { pageRecs, stopRec, usePageRecs } from "@/lib/notebookRec";
import { pause, playState, usePlay } from "@/lib/notebookPlayer";
import { useBoardUp, useSeen, watchNotes } from "@/lib/notebooks";
import { placeWanted } from "@/lib/boardPages";
import { openBoard } from "@/components/Sidebar/BoardList";
import { reportError } from "@/lib/reportError";
import type { Notebook } from "@/lib/types";
import { COMPUTER, Elapsed, STATUS, busy, isRec } from "./shared";
import "./now.css";

function Now({ nb, onGo, say }: { nb: Notebook; onGo: (id: string) => void; say: (m: string) => void }) {
  const recs = usePageRecs(), seen = useSeen(nb.id), mine = recs.get(nb.id), on = isRec(nb, recs), playing = usePlay(() => playState(nb.id) === "playing");
  if (seen || !(on || mine?.src || busy(nb.status) || playing)) return null;
  return (
    <div role="group" aria-label={on ? "Recording now" : "Notebook"} className="nb-now mz-ink">
      <button type="button" onClick={() => onGo(nb.id)} title={`${nb.title}: go to its card`}>
        {on ? <><i /><b>Recording</b><Elapsed from={nb.recStartedAt} /></> : mine?.src ? <b className="nb-now-bad">Not saved yet</b> : playing ? <b>{nb.title}</b> : <span role="status">{STATUS[nb.status]}…</span>}
      </button>
      {on ? <button type="button" className="nb-now-stop" aria-label="Stop recording" onClick={() => void stopRec(nb, COMPUTER()).catch((e) => say(plainError(e)))}><Square size={11} fill="currentColor" />Stop</button>
        : playing && <button type="button" aria-label="Pause" title="Pause" onClick={() => pause(nb.id)}><Pause size={13} fill="currentColor" /></button>}
    </div>
  );
}

/** On the board they are on. */
export function NotebookNow({ notes, style, onGo, say }: { notes: Notebook[]; style: React.CSSProperties; onGo: (id: string) => void; say: (m: string) => void }) {
  return <div className="nb-nows" style={style}>{notes.map((nb) => <Now key={nb.id} nb={nb} onGo={onGo} say={say} />)}</div>;
}

function Away({ nb }: { nb: Notebook }) {
  const here = useBoardUp(nb.boardId), recs = usePageRecs();
  if (here || !(isRec(nb, recs) || recs.get(nb.id)?.src)) return null;
  return <Now nb={nb} onGo={() => { placeWanted.set(nb.boardId, { item: `nb:${nb.id}:` }); openBoard(nb.boardId); }} say={(m) => reportError("Couldn't stop the recording")(new Error(m))} />;
}
/** Over the whole app: a recording whose board is not in view. */
export function NotebookElsewhere() {
  const [notes, setNotes] = useState<Notebook[]>([]);
  useEffect(() => { let off = () => {}; const t = window.setTimeout(() => { off = watchNotes(undefined, (all) => setNotes(all.filter((n) => n.status === "recording" || pageRecs().has(n.id)))); }, 3000); return () => { window.clearTimeout(t); off(); }; }, []); // once the app is up
  return notes.length ? <div className="nb-nows nb-away">{notes.map((nb) => <Away key={nb.id} nb={nb} />)}</div> : null;
}

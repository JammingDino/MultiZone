import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { OptionCards, SliderRow } from "../controls";
import { PEN_COLOURS } from "@/lib/ink";

/**
 * Boards (Settings → Boards): what a right click does, how a pen feels, and how a new board starts.
 * Each is an app setting (`board…`), so an agent can read and change them over the API too.
 */
export function BoardsTab() {
  const s = useApp((x) => x.appSettings);
  const set = useApp((x) => x.setAppSettings);
  return (
    <div className="flex flex-col gap-6">
      <section>
        <h3 className="mb-1 text-sm font-medium">Right click</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          What the right mouse button does on a board, and a pen&apos;s barrel button. The middle button always pans, and the pen&apos;s eraser end always erases.
        </p>
        <OptionCards
          value={s.boardRightClick}
          onChange={(boardRightClick) => set({ boardRightClick })}
          options={[
            ["erase", "Erase", "Drag over drawing to rub it out, whatever tool is out."],
            ["pan", "Pan", "Drag to move the board."],
            ["select", "Select", "Drag a box around items."],
            ["menu", "Open a menu", "Undo, paste, select all, fit to content."],
            ["none", "Nothing"],
          ]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Pen</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">How a board opens, and how a line is drawn.</p>
        <div className="flex flex-col gap-3">
          <OptionCards
            value={s.boardTool}
            onChange={(boardTool) => set({ boardTool })}
            options={[["pen", "Pen"], ["highlighter", "Highlighter"], ["eraser", "Eraser"], ["select", "Select"], ["pan", "Pan"]]}
          />
          <div className="flex items-center gap-2" role="radiogroup" aria-label="Pen colour">
            {PEN_COLOURS.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={s.boardColour === c}
                aria-label={c === "ink" ? "Ink (follows the theme)" : c}
                onClick={() => set({ boardColour: c })}
                className={`h-6 w-6 rounded-full border ${s.boardColour === c ? "ring-2 ring-[var(--color-accent)] ring-offset-1 ring-offset-[var(--color-bg)]" : "border-[var(--color-border)]"}`}
                style={{ background: c === "ink" ? "var(--color-text)" : c }}
              />
            ))}
          </div>
          <OptionCards
            value={s.boardSize}
            onChange={(boardSize) => set({ boardSize })}
            options={[[0, "Thin"], [1, "Medium"], [2, "Thick"]]}
          />
          <ToggleRow label="Pen pressure" description="A harder press draws a wider line. Off draws one width." checked={s.boardPressure} onChange={(boardPressure) => set({ boardPressure })} />
          <SliderRow
            label="Smoothing"
            value={s.boardSmoothing}
            min={0} max={1} step={0.05}
            display={s.boardSmoothing === 0 ? "Least" : `${Math.round(s.boardSmoothing * 100)}%`}
            onChange={(boardSmoothing) => set({ boardSmoothing })}
          />
          <SliderRow
            label="Hold to snap to a shape"
            value={s.boardHoldMs}
            min={0} max={1500} step={50}
            display={s.boardHoldMs === 0 ? "Off" : `${s.boardHoldMs} ms`}
            onChange={(boardHoldMs) => set({ boardHoldMs })}
          />
          <ToggleRow label="Scribble to erase" description="Scrubbing over drawing rubs it out." checked={s.boardScribbleErase} onChange={(boardScribbleErase) => set({ boardScribbleErase })} />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Eraser</h3>
        <OptionCards
          value={s.boardEraser}
          onChange={(boardEraser) => set({ boardEraser })}
          options={[["object", "Takes the whole stroke"], ["partial", "Rubs out only what it touches"]]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Selection</h3>
        <div className="flex flex-col gap-3">
          <ToggleRow label="Smart guides" description="Dragging lines up with the edges and middles of what is near, and draws a line to show it." checked={s.boardGuides} onChange={(boardGuides) => set({ boardGuides })} />
          <ToggleRow label="Snap to grid" description="Dragging puts the corner on the grid or dots of the paper. Plain and lined paper have no grid." checked={s.boardSnapGrid} onChange={(boardSnapGrid) => set({ boardSnapGrid })} />
          <ToggleRow label="Tap to undo" description="On touch, two fingers tapped together undo and three redo." checked={s.boardTapUndo} onChange={(boardTapUndo) => set({ boardTapUndo })} />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Moving around</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Ctrl with the wheel, or a pinch, always zooms.</p>
        <OptionCards
          value={s.boardWheel}
          onChange={(boardWheel) => set({ boardWheel })}
          options={[["pan", "The wheel pans"], ["zoom", "The wheel zooms"]]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">New boards</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Each board can still be changed from its own toolbar.</p>
        <div className="flex flex-col gap-3">
          <OptionCards
            value={s.boardPaper}
            onChange={(boardPaper) => set({ boardPaper })}
            options={[["plain", "Plain"], ["lined", "Lined"], ["grid", "Grid"], ["dots", "Dots"]]}
          />
          <OptionCards
            value={s.boardTouch}
            onChange={(boardTouch) => set({ boardTouch })}
            options={[["draw", "One finger draws", "Two fingers pan and zoom."], ["pan", "One finger pans", "A pen still draws."]]}
          />
        </div>
      </section>
    </div>
  );
}

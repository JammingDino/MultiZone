import { useApp } from "@/store/app";
import { ToggleRow } from "@/components/common/Toggle";
import { OptionCards, SliderRow } from "../controls";
import { PEN_COLOURS } from "@/lib/ink";
import { cleanPens } from "@/lib/boardPens";
import { percentOr, pressureAmount, pressurePatch } from "@/lib/boardFeel";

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
        <h3 className="mb-1 text-sm font-medium">One finger</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">On every board, at once. Two fingers always pan and zoom, a pen always draws, and a resting palm does nothing. The same switch is in a board&apos;s zoom bar on a touch screen.</p>
        <OptionCards
          value={s.boardTouch}
          onChange={(boardTouch) => set({ boardTouch })}
          options={[["auto", "Draws, or pans once you use a pen", "Until a pen has touched a board on this device, a finger draws."], ["pan", "One finger pans", "A pen still draws."], ["draw", "One finger draws"]]}
        />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Panels</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Each folds away by the handle on its edge, on the board. Ctrl+\ (Cmd+\ on a Mac) clears them all, and brings them back.</p>
        <ToggleRow label="Clear the board" description="No panels at all: only the board, and one small button to bring them back." checked={s.boardClear} onChange={(boardClear) => set({ boardClear })} />
        <ToggleRow label="Tools" description="Down the left side." checked={s.boardToolsShown} onChange={(boardToolsShown) => set({ boardToolsShown })} />
        <ToggleRow label="Colour and style" description="On the right side. Starts folded on a phone, where it would cover the board." checked={s.boardStyleShown} onChange={(boardStyleShown) => set({ boardStyleShown })} />
        <ToggleRow label="Actions" description="Undo, send to a chat, share, export and the rest, along the top." checked={s.boardTopShown} onChange={(boardTopShown) => set({ boardTopShown })} />
        <ToggleRow label="Zoom and pages" description="Along the bottom." checked={s.boardBottomShown} onChange={(boardBottomShown) => set({ boardBottomShown })} />
        <ToggleRow label="Notebook" description="On a board with a recording or a transcript." checked={s.boardNotebookShown} onChange={(boardNotebookShown) => set({ boardNotebookShown })} />
        <OptionCards value={s.boardNotebookSide} onChange={(boardNotebookSide) => set({ boardNotebookSide })} options={[["right", "Notebook on the right"], ["left", "Notebook on the left"]]} />
        <div className="mt-3"><OptionCards value={s.boardControlSize} onChange={(boardControlSize) => set({ boardControlSize })} options={[[0, "Control size: automatic", "Bigger on a large screen with small pixels, such as 4K at 100%."], [1, "100%"], [1.25, "125%"], [1.5, "150%"], [2, "200%"]]} /></div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Right click</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          What the right mouse button does on a board, and a pen&apos;s barrel button. The middle button always pans, and the pen&apos;s eraser end always erases.
        </p>
        <OptionCards
          value={s.boardRightClick}
          onChange={(boardRightClick) => set({ boardRightClick })}
          options={[
            ["menu", "Open a menu", "Click for a menu that suits what is under it, or hold, slide to an item and let go on it. Drag at once to draw a selection."],
            ["erase", "Erase", "Drag over drawing to rub it out, whatever tool is out."],
            ["pan", "Pan", "Drag to move the board."],
            ["select", "Select", "Drag a box around items."],
            ["none", "Nothing"],
          ]}
        />
        <div className="mt-3">
          <ToggleRow label="Hold for the menu" description="Hold a finger still on the board and the same menu opens there. Slide to an item and let go to pick it, or let go at once and tap. A ring fills while you hold." checked={s.boardHoldMenu} onChange={(boardHoldMenu) => set({ boardHoldMenu })} />
          <ToggleRow label="Hold the pen for the menu" description="A pen held still where it landed opens the menu too, and slides to an item the same way. Holding still at the end of a stroke is the shape snap, never the menu." checked={s.boardHoldPen} onChange={(boardHoldPen) => set({ boardHoldPen })} />
          <SliderRow label="Hold for" value={s.boardHoldDelay} min={200} max={1500} step={50} display={`${s.boardHoldDelay} ms`} onChange={(boardHoldDelay) => set({ boardHoldDelay })} />
          <ToggleRow label="Keep the tool" description="After drawing a shape, the tool stays in hand and nothing is selected. Off, what you drew is selected and the select tool comes out." checked={s.boardStickyTools} onChange={(boardStickyTools) => set({ boardStickyTools })} />
        </div>
      </section>
      <PenSetups />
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
            options={[[0, "Fine"], [1, "Medium"], [2, "Thick"], [3, "Bold"], [4, "Marker"]]}
          />
          <OptionCards value={s.boardNib} onChange={(boardNib) => set({ boardNib })} options={[["round", "Round nib"], ["chisel", "Chisel nib", "Thick across the nib, thin along it, like a calligraphy pen."]]} />
          <SliderRow label="Opacity" value={s.boardOpacity} min={0.1} max={1} step={0.05} display={`${Math.round(s.boardOpacity * 100)}%`} onChange={(boardOpacity) => set({ boardOpacity })} />
          <SliderRow label="Highlighter opacity" value={s.boardHighlighterOpacity} min={0.1} max={1} step={0.05} display={`${Math.round(s.boardHighlighterOpacity * 100)}%`} onChange={(boardHighlighterOpacity) => set({ boardHighlighterOpacity })} />
          <SliderRow label="Pressure" value={pressureAmount(s)} min={0} max={0.95} step={0.05} display={percentOr(pressureAmount(s), "Off")} onChange={(v) => set(pressurePatch(v))} />
          <SliderRow
            label="Smoothing"
            value={s.boardSmoothing}
            min={0} max={1} step={0.05}
            display={percentOr(s.boardSmoothing, "Off")}
            onChange={(boardSmoothing) => set({ boardSmoothing })}
          />
          <SliderRow
            label="Hold to snap shapes"
            value={s.boardHoldMs}
            min={0} max={1500} step={50}
            display={s.boardHoldMs === 0 ? "Off" : `${s.boardHoldMs} ms`}
            onChange={(boardHoldMs) => set({ boardHoldMs })}
          />
          <ToggleRow label="Fast ink" description="Draws the line under the pen without redrawing the board. Turn it off if the line flickers as you write." checked={s.boardFastInk} onChange={(boardFastInk) => set({ boardFastInk })} />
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
          <OptionCards value={s.boardActionBar} onChange={(boardActionBar) => set({ boardActionBar })} options={[["touch", "Action bar on touch", "Copy, delete, arrange and edit, just over what is selected, on a phone or tablet."], ["always", "Action bar always"], ["off", "No action bar"]]} />
          <ToggleRow label="Snap to grid" description="Dragging puts the corner on the grid or dots of the paper. Plain and lined paper have no grid." checked={s.boardSnapGrid} onChange={(boardSnapGrid) => set({ boardSnapGrid })} />
          <ToggleRow label="Snap to points" description="Lines, arrows, boxes, ellipses, polygons, arcs, parts, wires, dimensions, measuring, rulers and protractors start and end on the ends, corners, middles and edges of what is near; a marker shows what it caught as the pen or mouse moves. A pen stroke begun on a ruler edge or protractor arm runs along it." checked={s.boardSnapPoints} onChange={(boardSnapPoints) => set({ boardSnapPoints })} />
          <ToggleRow label="Tap to undo" description="On touch, two fingers tapped together undo and three redo." checked={s.boardTapUndo} onChange={(boardTapUndo) => set({ boardTapUndo })} />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Export</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">What a board&apos;s Export dialog starts with. Changing a choice there changes it here too.</p>
        <div className="flex flex-col gap-3">
          <OptionCards value={s.boardExportTheme} onChange={(boardExportTheme) => set({ boardExportTheme })} options={[["auto", "Match the app", "Ink and paper of a PNG or SVG as the app shows them now."], ["light", "Light"], ["dark", "Dark"]]} />
          <OptionCards value={s.boardExportClear ? 1 : 0} onChange={(v) => set({ boardExportClear: v === 1 })} options={[[1, "Transparent background", "Only what is on the board, ready for a slide of any colour."], [0, "Paper colour"]]} />
          <OptionCards value={s.boardExportScale} onChange={(boardExportScale) => set({ boardExportScale })} options={[[1, "PNG 1×"], [2, "PNG 2×", "192 dpi at the board's size: sharp on most screens."], [3, "PNG 3×"], [4, "PNG 4×"]]} />
          <OptionCards value={s.boardExportMargin} onChange={(boardExportMargin) => set({ boardExportMargin })} options={[[0, "No margin"], [24, "Margin S"], [48, "Margin M"], [96, "Margin L"]]} />
          <OptionCards value={s.boardExportPaper} onChange={(boardExportPaper) => set({ boardExportPaper })} options={[["actual", "PDF at actual size"], ["a4", "Fitted to A4"], ["a3", "Fitted to A3"], ["letter", "Fitted to Letter"]]} />
          <OptionCards value={s.boardExportDpi} onChange={(boardExportDpi) => set({ boardExportDpi })} options={[[150, "PDF pictures 150 dpi"], [200, "200 dpi"], [300, "300 dpi"]]} />
        </div>
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">Moving around</h3>
        <div className="mb-3"><OptionCards value={s.boardZoomPad} onChange={(boardZoomPad) => set({ boardZoomPad })} options={[["touch", "Zoom pad on touch", "A round pad in the corner: drag up to zoom in, down to zoom out."], ["always", "Zoom pad always"], ["off", "No zoom pad"]]} /></div>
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
        </div>
      </section>
    </div>
  );
}

/** Pen setups: saved pens, picked from a board's toolbar or right-click menu, or with Alt+1 to Alt+8. */
function PenSetups() {
  const raw = useApp((x) => x.appSettings.boardPens);
  const set = useApp((x) => x.setAppSettings);
  const pens = cleanPens(raw);
  const put = (id: string, patch: Partial<(typeof pens)[number]>) => set({ boardPens: pens.map((p) => (p.id === id ? { ...p, ...patch } : p)) });
  return (
    <section>
      <h3 className="mb-1 text-sm font-medium">Pen setups</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Pens kept to come back to (up to eight): the tool, colour and width, and how the line is steadied. Keep the pen in hand from a board&apos;s right-click menu or its pen setups button, then switch between them there or with Alt+1 to Alt+8.
      </p>
      {pens.length === 0 && <p className="text-xs text-[var(--color-text-muted)]">None yet.</p>}
      <ul className="flex flex-col gap-2">
        {pens.map((p, n) => (
          <li key={p.id} className="flex flex-wrap items-center gap-2 rounded-md border border-[var(--color-border)] px-2 py-1.5 text-xs">
            <span className="w-8 text-[var(--color-text-muted)]">Alt+{n + 1}</span>
            <span className="h-4 w-4 rounded-full border border-[var(--color-border)]" style={{ background: p.colour === "ink" ? "var(--color-text)" : p.colour }} />
            <input aria-label={`Name of pen ${n + 1}`} value={p.name} maxLength={40} onChange={(e) => put(p.id, { name: e.target.value })}
              className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
            <span className="text-[var(--color-text-muted)]">{p.tool === "pen" ? "Pen" : "Highlighter"}, {["thin", "medium", "thick"][p.size]}{p.nib === "chisel" ? ", chisel" : ""}{p.pressure === false || p.pressure === 0 ? ", no pressure" : ""}</span>
            <button type="button" aria-label={`Forget ${p.name}`} onClick={() => set({ boardPens: pens.filter((q) => q.id !== p.id) })} className="rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">Forget</button>
          </li>
        ))}
      </ul>
    </section>
  );
}

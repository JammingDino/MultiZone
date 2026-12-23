import { useEffect, useState } from "react";
import { useApp } from "@/store/app";
import * as api from "@/lib/tauri";
import { mb } from "@/lib/boardRoom";
import { ToggleRow } from "@/components/common/Toggle";
import { ChoiceRow, OptionCards, SliderRow } from "../controls";
import { PEN_COLOURS } from "@/lib/ink";
import { rovingKeyDown, rovingTab } from "@/lib/keyboard";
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
      <section data-search="palm|touch screen|zoom bar">
        <h3 className="mb-1 text-sm font-medium">One finger</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Applies to every board. Two fingers always pan and zoom; a pen always draws.</p>
        <OptionCards
          value={s.boardTouch}
          onChange={(boardTouch) => set({ boardTouch })}
          options={[["auto", "Draws, then pans after a pen", "A finger draws until a pen is used here."], ["pan", "One finger pans", "A pen still draws."], ["draw", "One finger draws"]]}
        />
      </section>
      <section data-search="handle|small button|notebook|phone|control size|clear the board|only the board|notebook on the right|notebook on the left|control size: automatic|same size as the rest">
        <h3 className="mb-1 text-sm font-medium">Panels</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">What shows around a board. Ctrl+\ (Cmd+\ on a Mac) hides or shows all of them.</p>
        <ToggleRow label="Hide all panels" description="Only the board, and one button to bring them back." checked={s.boardClear} onChange={(boardClear) => set({ boardClear })} />
        <ToggleRow label="Tools" description="Along the bottom." checked={s.boardToolsShown} onChange={(boardToolsShown) => set({ boardToolsShown })} />
        <ToggleRow label="Colour and style" description="On the right, when there is something to style. On a phone, the colour button beside the tools." checked={s.boardStyleShown} onChange={(boardStyleShown) => set({ boardStyleShown })} />
        <ToggleRow label="Style details" description="Opacity, pressure, fill, arrange and the rest, beside the colours." checked={s.boardStyleMore} onChange={(boardStyleMore) => set({ boardStyleMore })} />
        <ToggleRow label="Actions" description="Undo, share, export and more, along the top." checked={s.boardTopShown} onChange={(boardTopShown) => set({ boardTopShown })} />
        <ToggleRow label="Zoom and pages" description="Along the bottom." checked={s.boardBottomShown} onChange={(boardBottomShown) => set({ boardBottomShown })} />
        <ToggleRow label="Notebook" description="For boards with a recording." checked={s.boardNotebookShown} onChange={(boardNotebookShown) => set({ boardNotebookShown })} />
        <ToggleRow label="Add panel at the side" description="Everything you can put on a board, beside it to drag from. Off, the Add button opens it over the tools." checked={s.boardAddDocked} onChange={(boardAddDocked) => set({ boardAddDocked, boardAddShown: boardAddDocked })} />
        <ChoiceRow label="Notebook side" value={s.boardNotebookSide} onChange={(boardNotebookSide) => set({ boardNotebookSide })} options={[["left", "Left"], ["right", "Right"]]} />
        <ChoiceRow label="Button size" description="Automatic: the same as the rest of the app." value={s.boardControlSize} onChange={(boardControlSize) => set({ boardControlSize })} options={[[0, "Automatic"], [1, "100%"], [1.25, "125%"], [1.5, "150%"], [2, "200%"]]} />
      </section>
      <section data-search="long press|barrel button|eraser|hold|rub it out">
        <h3 className="mb-1 text-sm font-medium">Right click</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">
          The right mouse button and the pen's barrel button.
        </p>
        <OptionCards
          value={s.boardRightClick}
          onChange={(boardRightClick) => set({ boardRightClick })}
          options={[
            ["menu", "Open a menu", "Click for a menu; drag to select."],
            ["erase", "Erase", "Drag over a drawing to erase it."],
            ["pan", "Pan", "Drag to move the board."],
            ["select", "Select", "Drag a box around items."],
            ["none", "Nothing"],
          ]}
        />
        <div className="mt-3">
          <ToggleRow label="Hold for the menu" description="Hold a finger still to open the menu. Slide to an item and let go." checked={s.boardHoldMenu} onChange={(boardHoldMenu) => set({ boardHoldMenu })} />
          <ToggleRow label="Hold the pen for the menu" description="Hold the pen still to open it. Holding at the end of a line still snaps the shape." checked={s.boardHoldPen} onChange={(boardHoldPen) => set({ boardHoldPen })} />
          <div className="py-1.5"><SliderRow label="Hold for" value={s.boardHoldDelay} min={200} max={1500} step={50} display={`${s.boardHoldDelay} ms`} onChange={(boardHoldDelay) => set({ boardHoldDelay })} /></div>
          <ToggleRow label="Keep the tool" description="Off: the shape you drew is selected after drawing." checked={s.boardStickyTools} onChange={(boardStickyTools) => set({ boardStickyTools })} />
        </div>
      </section>
      <PenSetups />
      <section data-search="round nib|chisel nib|fast ink|scrub over a drawing">
        <h3 className="mb-1 text-sm font-medium">Pen</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">The tool a board opens with, and how a line is drawn.</p>
        <div className="flex flex-col gap-2">
          <ChoiceRow
            label="Opens with"
            description="Pen becomes Select on a board with chats, goals or widgets, and on a phone once a board has something on it."
            value={s.boardTool}
            onChange={(boardTool) => set({ boardTool })}
            options={[["pen", "Pen"], ["highlighter", "Highlighter"], ["eraser", "Eraser"], ["select", "Select"], ["pan", "Pan"]]}
          />
          <div className="flex flex-wrap items-center justify-between gap-3 py-1.5">
          <div className="text-sm">Colour</div>
          <div className="flex items-center gap-2" role="radiogroup" aria-label="Pen colour" onKeyDown={(e) => rovingKeyDown(e, "[role=radio]", { select: true })}>
            {PEN_COLOURS.map((c, i) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={s.boardColour === c}
                tabIndex={rovingTab(s.boardColour === c, i, PEN_COLOURS.some((x) => x === s.boardColour))}
                aria-label={c === "ink" ? "Ink (follows the theme)" : c}
                onClick={() => set({ boardColour: c })}
                className={`h-6 w-6 rounded-full border ${s.boardColour === c ? "ring-2 ring-[var(--color-accent)] ring-offset-1 ring-offset-[var(--color-bg)]" : "border-[var(--color-border)]"}`}
                style={{ background: c === "ink" ? "var(--color-text)" : c }}
              />
            ))}
          </div>
          </div>
          <ChoiceRow
            label="Thickness"
            value={s.boardSize}
            onChange={(boardSize) => set({ boardSize })}
            options={[[0, "Fine"], [1, "Medium"], [2, "Thick"], [3, "Bold"], [4, "Marker"]]}
          />
          <ChoiceRow label="Nib" description="Chisel: thick across, thin along, like a calligraphy pen." value={s.boardNib} onChange={(boardNib) => set({ boardNib })} options={[["round", "Round"], ["chisel", "Chisel"]]} />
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
          <ToggleRow label="Faster ink" description="Turn off if the line flickers as you write." checked={s.boardFastInk} onChange={(boardFastInk) => set({ boardFastInk })} />
          <ToggleRow label="Scribble to erase" description="Scribble over a drawing to erase it." checked={s.boardScribbleErase} onChange={(boardScribbleErase) => set({ boardScribbleErase })} />
        </div>
      </section>
      <section data-search="rubs out only what it touches">
        <h3 className="mb-2 text-sm font-medium">Eraser</h3>
        <OptionCards
          value={s.boardEraser}
          onChange={(boardEraser) => set({ boardEraser })}
          options={[["object", "Takes the whole stroke"], ["partial", "Erases only what it touches"]]}
        />
      </section>
      <section data-search="snap|guides|grid|dots|undo|ruler|protractor|smart guides|action bar on touch|action bar always|no action bar|lines up with nearby edges">
        <h3 className="mb-1 text-sm font-medium">Selection</h3>
        <div className="flex flex-col">
          <ToggleRow label="Line things up" description="Shows when an edge or middle meets a nearby one." checked={s.boardGuides} onChange={(boardGuides) => set({ boardGuides })} />
          <ChoiceRow label="Action bar" description="Copy, delete and arrange, over what you select." value={s.boardActionBar} onChange={(boardActionBar) => set({ boardActionBar })} options={[["touch", "On touch"], ["always", "Always"], ["off", "Off"]]} />
          <ToggleRow label="Snap to grid" description="Plain and lined paper have no grid." checked={s.boardSnapGrid} onChange={(boardSnapGrid) => set({ boardSnapGrid })} />
          <ToggleRow label="Snap to points" description="Starts and ends on the ends, corners and middles of nearby shapes." checked={s.boardSnapPoints} onChange={(boardSnapPoints) => set({ boardSnapPoints })} />
          <ToggleRow label="Tap to undo" description="Two fingers undo, three redo." checked={s.boardTapUndo} onChange={(boardTapUndo) => set({ boardTapUndo })} />
        </div>
      </section>
      <section data-search="dpi|200 dpi|300 dpi|fitted to a4|fitted to a3|letter|png 1×|png 3×|png 4×|pdf at actual size|pdf pictures|transparent background|png 2×|192 dpi|no margin|margin s|margin m|margin l|fitted to letter|pdf pictures 150 dpi|ink and paper">
        <h3 className="mb-1 text-sm font-medium">Export</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Where a board's Export window starts.</p>
        <div className="flex flex-col">
          <ChoiceRow label="Look" description="Match the app: ink and paper as you see them." value={s.boardExportTheme} onChange={(boardExportTheme) => set({ boardExportTheme })} options={[["auto", "Match the app"], ["light", "Light"], ["dark", "Dark"]]} />
          <ChoiceRow label="Background" description="Transparent: only what is on the board." value={s.boardExportClear ? 1 : 0} onChange={(v) => set({ boardExportClear: v === 1 })} options={[[1, "Transparent"], [0, "Paper colour"]]} />
          <ChoiceRow label="PNG size" description="2× is sharp on most screens." value={s.boardExportScale} onChange={(boardExportScale) => set({ boardExportScale })} options={[[1, "1×"], [2, "2×"], [3, "3×"], [4, "4×"]]} />
          <ChoiceRow label="Margin" value={s.boardExportMargin} onChange={(boardExportMargin) => set({ boardExportMargin })} options={[[0, "None"], [24, "Small"], [48, "Medium"], [96, "Large"]]} />
          <ChoiceRow label="PDF page" value={s.boardExportPaper} onChange={(boardExportPaper) => set({ boardExportPaper })} options={[["actual", "Actual size"], ["a4", "A4"], ["a3", "A3"], ["letter", "Letter"]]} />
          <ChoiceRow label="Pictures in a PDF" description="More dots an inch are sharper and make a bigger file." value={s.boardExportDpi} onChange={(boardExportDpi) => set({ boardExportDpi })} options={[[150, "150"], [200, "200"], [300, "300"]]} />
        </div>
      </section>
      <section data-search="zoom pad on touch|zoom pad always|no zoom pad|wheel pans|wheel zooms">
        <h3 className="mb-1 text-sm font-medium">Moving around</h3>
        <ChoiceRow label="Wheel" description="Ctrl with the wheel, or a pinch, always zooms." value={s.boardWheel} onChange={(boardWheel) => set({ boardWheel })} options={[["pan", "Pans"], ["zoom", "Zooms"]]} />
        <ChoiceRow label="Zoom pad" description="A round pad in the corner: drag up to zoom in." value={s.boardZoomPad} onChange={(boardZoomPad) => set({ boardZoomPad })} options={[["touch", "On touch"], ["always", "Always"], ["off", "Off"]]} />
      </section>
      <section>
        <h3 className="mb-1 text-sm font-medium">New boards</h3>
        <p className="mb-3 text-xs text-[var(--color-text-muted)]">Each board can still be changed from its own toolbar.</p>
        <ChoiceRow label="Paper" value={s.boardPaper} onChange={(boardPaper) => set({ boardPaper })} options={[["plain", "Plain"], ["lined", "Lined"], ["grid", "Grid"], ["dots", "Dots"]]} />
      </section>
      <Limits />
      <section data-search="chat cards|grid|live|updates a second|battery|ready|real chat">
        <h3 className="mb-1 text-sm font-medium">Chat cards</h3>
        <ChoiceRow label="Updates a second" description="New words on a board chat. Fewer saves battery." value={s.gridCardUpdatesPerSecond} onChange={(gridCardUpdatesPerSecond) => set({ gridCardUpdatesPerSecond })} options={[2, 4, 10].concat([2, 4, 10].includes(s.gridCardUpdatesPerSecond) ? [] : [s.gridCardUpdatesPerSecond]).map((n): [number, string] => [n, `${n}${n === 4 ? " (usual)" : ""}`])} />
        <ChoiceRow label="Live at once" description="Cards and windows. The rest are still pictures, which use almost nothing." value={s.gridLiveWindows ?? 4} onChange={(gridLiveWindows) => set({ gridLiveWindows })} options={[2, 4, 8].concat([2, 4, 8].includes(s.gridLiveWindows ?? 4) ? [] : [s.gridLiveWindows]).map((n): [number, string] => [n, `${n}${n === 4 ? " (usual)" : ""}`])} />
      </section>
    </div>
  );
}

/** Settings → Boards → Limits: what a board may weigh, how many pages it has and how far undo goes (the 0 of each is no limit). */
function Limits() {
  const s = useApp((x) => x.appSettings);
  const set = useApp((x) => x.setAppSettings);
  const [biggest, setBiggest] = useState<number | null>(null);
  useEffect(() => { void api.listBoards().then((l) => setBiggest(Math.max(0, ...l.map((b) => b.size?.bytes ?? 0)))).catch(() => setBiggest(null)); }, []);
  const choice = (v: number, steps: number[]) => (steps.includes(v) ? steps : [...steps, v].sort((a, b) => (a || Infinity) - (b || Infinity)));
  return (
    <section data-search="limit|size|megabytes|pages|undo steps|full|raise">
      <h3 className="mb-1 text-sm font-medium">Limits</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">Big boards open and save more slowly.{biggest ? ` Your biggest board is ${mb(biggest)} MB.` : ""} A board already over a limit you lower keeps what it has; it just stops growing.</p>
      <div className="flex flex-col">
        <ChoiceRow label="Board size" value={s.boardMaxMb} onChange={(boardMaxMb) => set({ boardMaxMb })} options={choice(s.boardMaxMb, [24, 48, 96, 200, 0]).map((n): [number, string] => [n, n ? `${n} MB` : "No limit"])} />
        <ChoiceRow label="Pages a board" value={s.boardMaxPages} onChange={(boardMaxPages) => set({ boardMaxPages })} options={choice(s.boardMaxPages, [100, 500, 0]).map((n): [number, string] => [n, n ? `${n}` : "No limit"])} />
        <ChoiceRow label="Undo steps" value={s.boardUndo} onChange={(boardUndo) => set({ boardUndo })} options={choice(s.boardUndo, [200, 1000]).map((n): [number, string] => [n, n ? n.toLocaleString() : "No limit"])} />
      </div>
    </section>
  );
}

/** Pen setups: saved pens, picked from a board's toolbar or right-click menu, or with Alt+1 to Alt+8. */
function PenSetups() {
  const raw = useApp((x) => x.appSettings.boardPens);
  const set = useApp((x) => x.setAppSettings);
  const pens = cleanPens(raw);
  const put = (id: string, patch: Partial<(typeof pens)[number]>) => set({ boardPens: pens.map((p) => (p.id === id ? { ...p, ...patch } : p)) });
  return (
    <section data-search="alt+1|steadied|tool colour width">
      <h3 className="mb-1 text-sm font-medium">Pen setups</h3>
      <p className="mb-3 text-xs text-[var(--color-text-muted)]">
        Up to eight saved pens. Save from a board's right-click menu; switch with Alt+1 to Alt+8.
      </p>
      {pens.length === 0 && <p className="text-xs text-[var(--color-text-muted)]">None yet.</p>}
      <ul className="flex flex-col gap-2">
        {pens.map((p, n) => (
          <li key={p.id} className="flex flex-wrap items-center gap-2 rounded-md border border-[var(--color-border)] px-2 py-1.5 text-xs">
            <span className="w-8 text-[var(--color-text-muted)]">Alt+{n + 1}</span>
            <span className="h-4 w-4 rounded-full border border-[var(--color-border)]" style={{ background: p.colour === "ink" ? "var(--color-text)" : p.colour }} />
            <input aria-label={`Name of pen ${n + 1}`} value={p.name} maxLength={40} onChange={(e) => put(p.id, { name: e.target.value })}
              className="min-w-0 flex-1 rounded border border-[var(--color-border)] bg-[var(--color-bg)] px-1.5 py-0.5 outline-none focus:border-[var(--color-accent)]" />
            <span className="text-[var(--color-text-muted)]">{p.tool === "pen" ? "Pen" : "Highlighter"}, {["fine", "medium", "thick", "bold", "marker"][p.size]}{p.nib === "chisel" ? ", chisel" : ""}{p.pressure === false || p.pressure === 0 ? ", no pressure" : ""}</span>
            <button type="button" aria-label={`Remove ${p.name}`} onClick={() => set({ boardPens: pens.filter((q) => q.id !== p.id) })} className="rounded px-1.5 py-0.5 text-[var(--color-text-muted)] hover:text-[var(--color-text)]">Remove</button>
          </li>
        ))}
      </ul>
    </section>
  );
}

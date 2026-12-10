# Several native windows

Plan item "Floating windows" (CD). Desktop only; the phone keeps its one window.

## Design

- **Which window am I.** Every window loads the same bundle. The main window is
  `main`; an extra window is labelled `w-<8 hex>` and opened at
  `index.html?window=<label>`. The page reads `WINDOW` (`src/lib/tauri.ts`): the
  `?window=` parameter, else the native window's label, else `main`. A browser
  tab is `main` unless the URL says otherwise.
- **Where a layout lives.** Each window has its own Trellis `TabLayout` in its own
  store. The main window keeps persisting it in `localStorage` (`ui.tabLayout`),
  as before. An extra window does not touch `localStorage` (all windows share
  it); the backend holds its layout. `commands/layout.rs` keeps every window's last
  report (`report_layout` now names its window) and writes the extra windows,
  with their bounds in logical pixels, to `<data dir>/windows.json`, on each
  report and each move or resize. At launch (not in browser mode) each saved window
  is opened again where it was. A new extra window starts from `GET /api/layout?window=`,
  and it reports nothing until that has loaded, so its empty start cannot overwrite
  the saved layout.
- **What is shared.** Everything but the layout: one backend, one database,
  one event bridge. Every event reaches every window, so a chat streams in step
  wherever it is open. The two layout events (`show-tab`, `layout-set`) carry
  `window`; a window acts only on its own, and one without `window` is the main
  window's (sub-agents, boards, older callers).
- **Moving.** Opening a window with tabs, or moving a tab, sends `show-tab close`
  to the window that holds the tab (found from the reports) and `show-tab tab`
  to the target. Each window carries the change out itself, as for any API layout change.
- **Closing an extra window returns its tabs to the main window.** Closing must
  not make chats, files and boards vanish without a word. Returning them can be
  undone with one close; losing them would mean finding each again.
- **API.** `GET /api/layout[?window=]` (now with `window` and `windows: [{window,
  tabs, bounds}]`), `PUT /api/layout` and `POST /api/layout/show` take
  `{window}`, `POST /api/layout/windows {tabs}` → `{window}`, `POST
  /api/layout/move {tab, window: main|<label>|new}`, `DELETE /api/layout/windows/:window`.
- **UI.** The pane menu has "Move tab to new window", "Move pane to new window"
  (more than one tab), and in an extra window "Move tab to main window".
  Dragging a tab out of the window is not built: Trellis ends a drag at the
  window's edge and reports no drop outside it.

## Needs the native window to verify

Opening, placing and closing real windows; the `w-*` capability letting an extra
window call commands; bounds saved and restored; that quitting (Cmd+Q, the tray's Quit) keeps the
extra windows: `ExitRequested` sets a flag so a close during the quit does not
return their tabs; dragging an extra window by its
title bar.

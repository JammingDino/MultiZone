# The sidebar (23 Dec 2026)

The user: "the sidebar feels like it is getting cramped", and it shrank first when a window did. Two changes: it keeps
its width (docs/designs/panes-feel.md), and one long column of everything became three short lists. The user picked the
layout from drawings, and a blind review of those drawings set the details below.

## The layout

- **Top.** New chat, filled and always readable. Beside it New board, Side by side and New notebook as icons. Each says
  its name and what it is for in a tooltip, and in a card when it is held.
- **Tabs.** Recent, Projects, Boards. The tab is remembered (`sidebarTab`), and opening a chat or board never changes
  it. The search button puts the search field in the tabs' place; Escape puts the tabs back. The tag filter is beside
  the field, and while one is on, a line under the tabs says which, with a press to end it.
- **Recent.** Chats and boards in one list, newest first, under Pinned, Today, This week and Earlier.
- **Projects.** By last use, then "New project" as a row, then "Not in a project". The project of the chat or board in
  front is open and the others are folded, unless the user folded or unfolded one by hand (`collapsedProjects`,
  `openProjects`). A project shows its five latest, then "Show more". Pinned ones come first.
- **Boards.** Pictures of the real boards, two across, the pinned ones first, and New board as the last tile. A Workings
  file is imported from the command palette or a pane's menu.
- **Foot.** Everything, Goals, Automations, Zones, Settings, each with its name. Help is in Settings and the palette.

## What the marks mean

| Mark | Meaning |
|---|---|
| Pencil in front of a name | A board, in its project's colour if it has one |
| Small rounded square | The chat's project, by colour. The name is in the row's tooltip, its menu and what a screen reader says |
| Round dot | The chat is writing |
| Other icons before the time | It waits for an answer or an approval, it was cut off, it is locked, or an automation writes in it |
| Small pin by the time | It is pinned, in the lists with no Pinned heading |
| Short bars | Its tags |

The colours of squares, folders and pencils are moved until they stand 3:1 against the row (`markInk` in
`src/lib/gridTheme.ts`), whatever colour was picked and in every theme.

A square and not a folder, because a folder on a chat's row reads as "this is a folder". A dot is kept for things that
are happening now.

## Rules that are easy to break

- **Rows hold still.** While the pointer is over the list or a finger is on it, the order stays as it was and only the
  rows' own contents change (`holdStill` in `src/lib/sideList.ts`). A row that is gone is taken out, and a new one waits until the
  pointer leaves. A pin or a move to a project is the user's own doing and shows at once.
- **Archived** chats and projects are left out through `src/lib/archive.ts`. One that is writing or waits for an answer
  is listed until it is done, as on Home.
- **Boards are not read to list them.** A tile's picture is made when the tile is on screen, one at a time, from the
  same drawing code as a board's snapshot, and kept in the browser's own store until the board or the colours change
  (`src/lib/boardThumbs.ts`). The board in front keeps its picture until it is left. A notebook is drawn as its card with
  its strip (`tileNote`).
- **Pins** have their own table (`pins`), so pinning a board doesn't send its ink to the other devices or clash with
  someone drawing on it. A pin on a locked chat stays on its device, like everything about that chat.
- **One time style.** 9:40 today, Tue since Monday (and yesterday), 18 Dec before that, with the year when it is not this one. The
  hours follow the system's clock.
- **Nothing only on hover.** With a mouse the menu button takes the time's place; by touch it is always there, 44 px.

- **By keyboard** the list is one Tab stop, on the open row. The arrows go through it, Tab goes on to that row's menu
  button, and Shift+Tab leaves it upwards. Menus have menu roles. In Windows' contrast themes the whole chosen row is
  filled (`[data-row-box]` in `src/styles.css`).

## What it costs

Production builds in Chromium on the Mac mini, 244 chats, 15 projects and 30 boards, slowed twice, nine runs in turn with
the old sidebar: opening a chat 56 ms from the press to the picture for both (54 ms of work, was 53). Scrolling the list
takes 3.6 ms of work a frame, was 3.1, as each row now has its time and mark. No frame was late in either.

## Over the API

`PATCH /api/settings/ui` takes `sidebarTab`, `openProjects` and `collapsedProjects`. `POST /api/chats/:id/pin` and
`POST /api/boards/:id/pin` take `{"pinned": true|false}`.

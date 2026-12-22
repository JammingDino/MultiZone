/** The panels a board opens over itself. With little room one is out at a time, so what is being worked on stays in sight. */
export interface BoardPanels { style: boolean; paper: boolean; pdf: boolean; flowchart: boolean; calc: boolean; side: boolean; notebook: boolean; add: boolean; find: boolean; more: boolean }

/** Which of the panels `now` go away because another has just been opened (it was not out `before`). More is a list to pick from: it puts nothing away, what is picked in it does. */
export function giveWay(before: BoardPanels, now: BoardPanels): (keyof BoardPanels)[] {
  const all = Object.keys(now) as (keyof BoardPanels)[], opened = all.find((k) => now[k] && !before[k]);
  return opened && opened !== "more" ? all.filter((k) => k !== opened && now[k]) : [];
}

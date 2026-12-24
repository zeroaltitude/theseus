// Where a thing is listed (GitHub issue 166): now, or in which drawer. The daemon says it of each view, and no page works
// it out again: this holds only the words and the order, the protocol's own (`work::shelf`), and what a row of drawers
// counts. Pure: `npm test` runs it (test/shelf.test.ts).
import type { Shelf } from '../protocol.gen/index.ts'
import { DRAWERS, SHELF_NAME } from '../protocol.gen/Shelves.ts'

export { DRAWERS, SHELF_NAME }
export const SHELVES = Object.keys(SHELF_NAME) as Shelf[]
export const isDrawer = (s: Shelf | undefined): boolean => !!s && DRAWERS.includes(s)

/** What is in each drawer, in a sentence, for the button that opens it. */
export const DRAWER_SAYS: Readonly<Record<string, string>> = {
  done: 'what ended well, the newest first', failed: 'what ended badly and asks nothing of you', dismissed: 'failures you dismissed',
  dropped: 'what was cancelled, or won’t be done', agents: 'conversations and tasks no person takes part in', quiet: 'your conversations with nothing in the last days',
}

/** The drawers an address or a pin names, in the order they are offered; a word that names none is left out. */
export const readDrawers = (raw: string | null | undefined): Shelf[] => {
  const asked = new Set((raw ?? '').split(','))
  return DRAWERS.filter((d) => asked.has(d))
}
export const writeDrawers = (d: readonly Shelf[]): string => DRAWERS.filter((x) => d.includes(x)).join(',')
export const toggled = (d: readonly Shelf[], s: Shelf): Shelf[] => (d.includes(s) ? d.filter((x) => x !== s) : DRAWERS.filter((x) => x === s || d.includes(x)))

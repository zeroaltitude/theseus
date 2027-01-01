// How much of a stream a session's page reads. A place's stream never ends (his DM: 32 MB and growing), and the page once asked for all
// of it every three seconds, so it never opened. It reads the newest messages; `?n=` in the address says how many, and one press reads
// more. The drawers beside the page read the same, so what is in sight can be inspected. Pure; `test/deckread.test.ts`.
export const DECK_STEPS = [300, 1000, 3000] as const
const MOST = DECK_STEPS[DECK_STEPS.length - 1]

/** What to read: as the address says; a link to one turn, and a moment of the past, need more than the newest. */
export function deckReads(q: URLSearchParams, past = false): number {
  const n = Number(q.get('n'))
  if (Number.isInteger(n) && n > 0) return Math.min(n, MOST)
  return past || q.get('turn') ? MOST : DECK_STEPS[0]
}

/** What one press more reads; none where the page reads all there is, or as much as it ever does. */
export const readsMore = (n: number, got: number): number | null => (got < n ? null : DECK_STEPS.find((s) => s > n) ?? null)

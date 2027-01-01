// How far back a copy of the ledger reads (`history.ts`), and how what it read joins it. Pure, so `npm test` runs it
// (test/walk.test.ts).
import type { LedgerEntry } from '@protocol'

/** What a reader of a copy asks for: every row since a time (unix ms; 0: from the first), and at least so many. */
export interface Ask { since: number; least: number }

/** Whether `n` rows, the oldest written at `oldest`, are all that is asked for. */
export const enough = (asks: Iterable<Ask>, n: number, oldest = Infinity): boolean => {
  for (const a of asks) if (n < a.least || oldest > a.since) return false
  return true
}

/** The copy with the pages read before it, which came the newest first. */
export const joined = (pages: readonly LedgerEntry[][], rows: LedgerEntry[]): LedgerEntry[] => (pages.length ? [...pages].reverse().flat().concat(rows) : rows)

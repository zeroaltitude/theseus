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

/** Things made by key and kept while somebody uses them, and `ms` after: a page that is open all day lets them go. */
export class Shelf<T> {
  private readonly all = new Map<string, { it: T; users: number; going?: ReturnType<typeof setTimeout> }>()
  private readonly make: (key: string) => T
  private readonly ms: number
  constructor(make: (key: string) => T, ms: number) { this.make = make; this.ms = ms }
  private entry(key: string, more: number) {
    const e = this.all.get(key) ?? { it: this.make(key), users: 0 }
    this.all.set(key, e)
    e.users += more
    clearTimeout(e.going)
    if (!e.users) e.going = setTimeout(() => this.all.delete(key), this.ms)
    return e
  }
  get(key: string): T { return this.entry(key, 0).it }
  /** Use it, until the returned call. */
  use(key: string): () => void { this.entry(key, 1); return () => { this.entry(key, -1) } }
  values(): T[] { return [...this.all.values()].map((e) => e.it) }
}

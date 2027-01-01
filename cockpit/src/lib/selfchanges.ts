// The "What Theseus changed about itself" card's pure parts (theseus-pw1q.4): a row's numbers in a line, and how its kind reads.
import type { SelfLogRow } from '@protocol'

/** A row's numbers in one line: `cost_usd 1.25 · fixed 4`; empty when it carries none. */
export function numbersLine(n: unknown): string {
  if (n === null || n === undefined) return ''
  if (typeof n !== 'object') return String(n)
  return Object.entries(n as Record<string, unknown>)
    .map(([k, v]) => `${k} ${typeof v === 'object' ? JSON.stringify(v) : String(v)}`)
    .join(' · ')
}

/** A row's kind without its family's prefix when it is a self step's: `joined`, `pack.mode`. */
export function kindWords(r: Pick<SelfLogRow, 'kind'>): string {
  return r.kind.startsWith('self.') ? r.kind.slice('self.'.length) : r.kind
}

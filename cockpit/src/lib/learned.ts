// The "What Theseus learned" card's pure part (theseus-pw1q.4): a row's numbers in a line.

/** A row's numbers in one line: `cost_usd 1.25 · fixed 4`; empty when it carries none. */
export function numbersLine(n: unknown): string {
  if (n === null || n === undefined) return ''
  if (typeof n !== 'object') return String(n)
  return Object.entries(n as Record<string, unknown>)
    .map(([k, v]) => `${k} ${typeof v === 'object' ? JSON.stringify(v) : String(v)}`)
    .join(' · ')
}

// What a typed budget means before it is sent (issue 40): the figure, and what it does to a task that has spent some already.
// The daemon decides; this only says. Pure: test/budget-form.test.ts.
import { usd } from '../lib/figures.ts'

/** The least and the most the daemon takes. */
const LEAST = 0.01
const MOST = 10_000

/** The figure in `text`, when it is one the daemon would take and a change; and the words under the field. */
export function budgetAsked(text: string, spent: number, limit: number): { usd?: number; words?: string } {
  const t = text.trim().replace(/^\$/, '')
  if (!t) return {}
  if (!/^\d+(\.\d{0,2})?$/.test(t)) return { words: 'Dollars and cents, as 3 or 3.50.' }
  const n = Number(t)
  if (n < LEAST || n > MOST) return { words: `From ${usd(LEAST)} to ${usd(MOST)}.` }
  if (n === limit) return { words: 'That is its budget now.' }
  if (n < spent) return { usd: n, words: `It has spent ${usd(spent)} already: at its next check it says so, or asks.` }
  return { usd: n, words: `${usd(n - spent)} more to spend, where it had ${usd(Math.max(0, limit - spent))}.` }
}

// Reviewing finished work (issue 156): one list, one key to the next, one key that marks it reviewed. The mark is the
// daemon's `list.clear` (issue 139), the same on every surface; there is no second one. Pure: test/review.test.ts.
import { folds, tasksOf } from '../lib/panel.ts'
import type { OpsRow, RowGroup } from './board.ts'

/** The execution a row clears by. */
const exeOf = (r: OpsRow): string | undefined => r.view?.id ?? r.task?.info?.execution_id

/** The one call that marks `r` reviewed, and the rows it takes: a panel goes as one, once it is over. Null for what works,
 *  waits for the owner, or is cleared already: the daemon would refuse it. */
export function reviewOf(r: OpsRow, groups: readonly RowGroup[]): { method: 'list.clear'; params: { executions: string[] }; ids: string[] } | null {
  const g = groups.find((x) => tasksOf(x).some((t) => t.row.id === r.id))
  const rows = g ? tasksOf(g).map((t) => t.row) : [r]
  if (g && !folds(g)) return null
  if (rows.some((x) => x.kind !== 'task' || x.bucket !== 'ended') || rows.every((x) => x.clearedMs != null)) return null
  const executions = rows.map(exeOf).filter((x): x is string => !!x)
  return executions.length ? { method: 'list.clear', params: { executions }, ids: rows.map((x) => x.id) } : null
}

/** What to look at after `at`: the next to review below it, past the rows that just went, else the first; null when none is left. */
export function nextReview(review: readonly OpsRow[], at: string | null, gone: readonly string[]): string | null {
  const i = review.findIndex((r) => r.id === at)
  const left = (r: OpsRow) => r.id !== at && !gone.includes(r.id)
  return (review.slice(i + 1).find(left) ?? review.find(left))?.id ?? null
}

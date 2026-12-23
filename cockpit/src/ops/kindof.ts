// What kind of thing a row of the Operations page is, in the one table's words (`lib/kinds.ts`): a task the daemon runs
// is a run (or a role of a panel), a step of a plan is a task (or a subtask under one). Pure: test/ops-kindof.test.ts.
import type { Kind } from '../lib/kinds.ts'
import type { OpsRow } from './board.ts'
import { rowFor } from './sections.ts'

export function kindOfRow(r: OpsRow | undefined, rows: readonly OpsRow[]): Kind {
  switch (r?.kind) {
    case 'task': return r.panel ? 'role' : 'run'
    case 'job': return 'job'
    case 'wake': return 'reminder'
    case 'routine': return 'routine'
    case 'watch': return 'watch'
    case 'step': {
      const at = r.record
      if (at?.kind === 'project' || at?.kind === 'milestone') return at.kind
      const above = at?.parent ? rowFor(rows, at.parent) : undefined
      return above?.kind === 'step' && above.record?.kind !== 'project' && above.record?.kind !== 'milestone' ? 'subtask' : 'task'
    }
    default: return 'conversation'
  }
}

/** How ended work ended, from every word the daemon has for it: its state, its report's outcome, its record's. "Done" is
 *  said only of what is told to be done; a run that ended blocked or out of its budget, dismissed or not, is not. */
export function endOf(r: OpsRow): { stand: 'done' | 'failed' | 'stopped'; word?: string } {
  const outcome = r.view?.report?.outcome
  const said = [outcome, r.view?.state, r.state, r.task?.info?.state, r.record?.state].filter((x): x is string => !!x)
  const any = (...words: string[]) => said.some((x) => words.includes(x))
  if (any('budget_exhausted')) return { stand: 'failed', word: 'Out of budget' }
  if (outcome === 'blocked') return { stand: 'failed', word: 'Ended blocked' }
  if (any('failed', 'expired')) return { stand: 'failed' }
  if (any('cancelled', 'abandoned')) return { stand: 'stopped' }
  if (any('done', 'complete')) return { stand: 'done' }
  return { stand: 'stopped', word: 'Ended' }
}

// The tasks one conversation or task started, as one group under it (issue 156), as a panel's roles are. A family has at
// least two tasks in the list being drawn, or one whose parent is drawn there too; a panel's roles are its panel's, never a
// family's. Pure: test/family.test.ts.
import type { OpsRow } from './board.ts'
import { rowFor } from './sections.ts'

export interface Family {
  /** What started them: a conversation's row, or a task's. */
  head: OpsRow
  tasks: OpsRow[]
  state: 'needs_you' | 'working' | 'waiting' | 'ended'
  /** What the tasks cost together, their head's own not in it. */
  spentUsd: number
}

const spentOf = (r: OpsRow): number => r.view?.cost?.spent_usd ?? r.task?.info?.spent_usd ?? 0
const needs = (r: OpsRow) => r.bucket === 'needs'
const works = (r: OpsRow) => r.bucket === 'working' && !r.paused

export function familyOf(head: OpsRow, tasks: OpsRow[]): Family {
  const state = tasks.some(needs) ? 'needs_you' : tasks.some(works) ? 'working' : tasks.every((r) => r.bucket === 'ended') ? 'ended' : 'waiting'
  return { head, tasks, state, spentUsd: tasks.reduce((n, r) => n + spentOf(r), 0) }
}

/** `3 tasks · 1 needs you · 2 work`. */
export function standingOf(f: Family): string {
  const n = (of: OpsRow[], one: string, many: string) => (of.length ? [`${of.length} ${of.length === 1 ? one : many}`] : [])
  const rest = f.tasks.filter((r) => !needs(r) && !works(r) && r.bucket !== 'ended')
  return [`${f.tasks.length} ${f.tasks.length === 1 ? 'task' : 'tasks'}`, ...n(f.tasks.filter(needs), 'needs you', 'need you'), ...n(f.tasks.filter(works), 'works', 'work'),
    ...n(rest, 'waits', 'wait'), ...n(f.tasks.filter((r) => r.bucket === 'ended'), 'finished', 'finished')].join(' · ')
}

/** What a list draws, top to bottom: a row alone, or a family, each task of it drawn the same way. */
export interface Drawn {
  /** The row itself; absent where the list does not hold what started the family. */
  row?: OpsRow
  family?: Family
  under: Drawn[]
}

/** `rows` as they are drawn: a family where the first of it stands, everything else alone, in the order given. `all` is every
 *  row of the page, for a parent this list does not hold. The rows a panel draws are not given here. */
export function families(rows: readonly OpsRow[], all: readonly OpsRow[]): Drawn[] {
  const parentOf = (r: OpsRow): OpsRow | undefined => {
    const p = r.kind === 'task' && r.parent ? rowFor(all, r.parent) : undefined
    return p && p.id !== r.id && (p.kind === 'conversation' || p.kind === 'task') ? p : undefined
  }
  const kids = new Map<string, OpsRow[]>()
  for (const r of rows) { const p = parentOf(r); if (p) kids.set(p.id, [...(kids.get(p.id) ?? []), r]) }
  const listed = new Map(rows.map((r) => [r.id, r]))
  // Two of one parent are a family wherever that parent is; a single one only beside its parent.
  const headOf = (r: OpsRow): OpsRow | undefined => { const p = parentOf(r); return p && (listed.has(p.id) || kids.get(p.id)!.length > 1) ? p : undefined }
  const told = new Set<string>()
  const draw = (r: OpsRow): Drawn => {
    told.add(r.id)
    const under = (kids.get(r.id) ?? []).filter((k) => !told.has(k.id)).map(draw)
    return under.length ? { row: r, family: familyOf(r, kids.get(r.id)!), under } : { row: r, under }
  }
  const out: Drawn[] = []
  for (const r of rows) {
    if (told.has(r.id)) continue
    // Up to the highest row of this list it stands under; a loop in what the daemon says ends the climb.
    let top = r
    for (let i = 0; i < 32; i++) { const p = headOf(top); if (!p || !listed.has(p.id) || told.has(p.id)) break; top = p }
    const outside = headOf(top)
    if (outside && !listed.has(outside.id) && !told.has(outside.id)) {
      told.add(outside.id)
      const tasks = kids.get(outside.id)!
      out.push({ family: familyOf(outside, tasks), under: tasks.filter((k) => !told.has(k.id)).map(draw) })
    } else out.push(draw(top))
  }
  return out
}

/** The rows a list so drawn shows, top to bottom: the cursor `j` and `k` walk. */
export const walked = (all: readonly Drawn[]): OpsRow[] => all.flatMap((d) => [...(d.row ? [d.row] : []), ...walked(d.under)])

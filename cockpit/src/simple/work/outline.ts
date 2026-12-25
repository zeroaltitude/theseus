// One project as an outline (GitHub issue 157, step 1; the owner's choice of 2026-12-22): its milestones in the order of
// their dates, under each the items and the tasks that hang there, a panel as one thing, and at the end the work that was
// started for the project and hangs nowhere in it. From `project.show`'s records and tasks; the states are the book's.
// Pure: test/simple-work.test.ts.
import type { ProjectShowResult, TaskRecord } from '../../protocol.gen/index.ts'
import type { PanelGroup, PanelTask } from '../../lib/panel.ts'
import { rankOf, type Rank } from '../../lib/plans.ts'
import { isOver, type Book, type Entry, type Stand } from './model.ts'

export type Panel = PanelGroup<PanelTask & { entry: Entry }>
export type Row =
  | { kind: 'entry'; key: string; depth: number; /** how the lines that tie it to what it is under run */ ties?: Tie[]; entry: Entry; /** what it waits on, open */ after: Entry[] }
  /** The ended runs of the task above it: they are no tasks, and lie behind one line. */
  | { kind: 'runs'; key: string; depth: number; ties?: Tie[]; of: string; runs: Entry[] }
  | { kind: 'panel'; key: string; depth: number; ties?: Tie[]; panel: Panel; /** its runs this project does not list: another project's, or older than the list goes */ outside: ReadonlySet<string> }

/** One level of a row's indent: a line that passes on to a sibling below, the last corner, or nothing. */
export type Tie = 'on' | 'last' | 'none' | 'pass'

export interface Group {
  id: string
  title: string
  /** A milestone's own record: its date and whether it is done. */
  record?: TaskRecord
  /** It succeeded. */
  done: boolean
  /** It is over, whichever way: such a group starts folded. */
  over: boolean
  /** The milestone's own state. */
  stand?: Stand
  dueMs?: number
  late: boolean
  items: number
  itemsDone: number
  /** What is open, in the plan's order, each finished branch taken out. */
  rows: Row[]
  /** The finished branches, the last touched first: behind one line. */
  finished: Row[]
}

const closed = (r: TaskRecord) => r.state === 'done' || r.state === 'failed' || r.state === 'abandoned'

/** `stays` keeps a line that an act of this visit would send behind "finished". */
export function outlineOf(show: ProjectShowResult, book: Book, now: number, stays: (id: string) => boolean = () => false, rank: Rank = rankOf(undefined)): Group[] {
  const records = show.records.filter((r) => r.id !== show.project.id)
  const known = new Map(show.records.map((r) => [r.id, r]))
  const kids = new Map<string, TaskRecord[]>()
  for (const r of records) {
    const p = r.parent && known.has(r.parent) ? r.parent : show.project.id
    kids.set(p, [...(kids.get(p) ?? []), r])
  }
  // What is open stands in the daemon's order, over what it does not order (runs, what has ended), which keeps the plan's.
  for (const l of kids.values()) l.sort((a, b) => rank(a.id) - rank(b.id) || 0)
  const here = new Set([...records.flatMap((r) => (r.session ? [r.session] : [])), ...(show.tasks ?? []).map((t) => t.task_id)])
  const shown = new Set<string>()
  const drawn = new Set<string>()
  /** A record's branch: itself, then what hangs under it. Milestones inside are groups of their own. */
  const branch = (r: TaskRecord, depth: number, seen: Set<string>): Row[] => {
    if (seen.has(r.id) || r.kind === 'milestone') return []
    seen.add(r.id)
    const e = book.byRecord.get(r.id)
    const below = () => (kids.get(r.id) ?? []).flatMap((k) => branch(k, depth + (e ? 1 : 0), seen))
    if (!e) return below()
    shown.add(e.id)
    const own = one(e, depth)
    const under = below()
    // What its runs came to is told by the task: the ended ones step back behind one line.
    const ran = e.task ? [] : under.filter((x) => x.depth === depth + 1 && x.kind === 'entry' && x.entry.task && isOver(x.entry.stand) && !under.some((y) => y.kind === 'entry' && y.entry.record?.parent === (x.entry as Entry).record?.id))
    const runs: Row[] = ran.length ? [{ kind: 'runs', key: `runs:${r.id}`, depth: depth + 1, of: r.id, runs: ran.flatMap((x) => (x.kind === 'entry' ? [x.entry] : [])) }] : []
    return [...own, ...under.filter((x) => !ran.includes(x)), ...runs]
  }
  /** An entry as a row, or the panel it is a role of, once. */
  const one = (e: Entry, depth: number): Row[] => {
    const p = book.panelOf.get(e.id)
    if (p) {
      if (drawn.has(p.id)) return []
      drawn.add(p.id)
      const all = p.roles.flatMap((r) => [r.newest, ...r.earlier])
      for (const t of all) shown.add(t.id)
      return [{ kind: 'panel', key: `panel:${p.id}`, depth, panel: p, outside: new Set(all.filter((t) => !here.has(t.id)).map((t) => t.id)) }]
    }
    const after = (e.record?.deps ?? []).map((d) => book.byRecord.get(d)).filter((d): d is Entry => !!d && !isOver(d.stand))
    return [{ kind: 'entry', key: e.id, depth, entry: e, after }]
  }
  const over = (row: Row) => (row.kind === 'entry' ? isOver(row.entry.stand) && !stays(row.entry.id) : row.kind === 'runs' || row.panel.state === 'ended')
  const at = (b: Row[]) => (b[0].kind === 'entry' ? b[0].entry.updatedMs : b[0].kind === 'runs' ? 0 : Math.max(...b[0].panel.roles.map((r) => r.newest.entry.updatedMs)))
  const group = (g: Omit<Group, 'rows' | 'finished' | 'items' | 'itemsDone'>, branches: Row[][]): Group => {
    const live = branches.filter((b) => b.length && !b.every(over))
    const gone = branches.filter((b) => b.length && b.every(over)).sort((a, b) => at(b) - at(a))
    const entries = branches.flat().filter((r): r is Extract<Row, { kind: 'entry' }> => r.kind === 'entry' && r.entry.stand !== 'stopped' && !!r.entry.record && !r.entry.task)
    return { ...g, rows: tied(live.flat()), finished: tied(gone.flat()), items: entries.length, itemsDone: entries.filter((r) => r.entry.stand === 'done').length }
  }
  const seen = new Set<string>()
  const stones = records.filter((r) => r.kind === 'milestone').sort((a, b) => (a.due_at_ms ?? Infinity) - (b.due_at_ms ?? Infinity) || a.created_at_ms - b.created_at_ms || (a.id < b.id ? -1 : 1))
  const out = stones.map((m) => group(
    { id: m.id, title: m.title, record: m, stand: book.byId.get(m.id)?.stand, done: m.state === 'done', over: closed(m), dueMs: m.due_at_ms, late: !closed(m) && m.due_at_ms != null && m.due_at_ms < now },
    (kids.get(m.id) ?? []).map((k) => branch(k, 0, seen)),
  ))
  const plain = (id: string, title: string, branches: Row[][]) => { const g = group({ id, title, done: false, over: false, late: false }, branches); if (g.rows.length || g.finished.length) out.push(g) }
  const loose = (kids.get(show.project.id) ?? []).filter((r) => r.kind !== 'milestone').map((k) => branch(k, 0, seen))
  // Records that hang only from each other are reached from nowhere: they are drawn too, the first of them on top.
  for (const r of records) if (!seen.has(r.id)) loose.push(branch(r, 0, seen))
  plain('none', stones.length ? 'Under no milestone' : 'Items', loose)
  const rest = (show.tasks ?? []).filter((t) => !shown.has(t.task_id))
  const as = (how: (h: string) => boolean) => rest.filter((t) => how(t.how)).flatMap((t) => { const e = book.byId.get(t.task_id); return e ? [e] : [] }).map((e) => one(e, 0))
  // Each by the daemon's own reason: a run that only holds one of its tasks was not started for it.
  plain('started', 'Started for this project', as((h) => h === 'started for it'))
  plain('holds', 'Started elsewhere, holding a task in it', as((h) => h === 'holds a step'))
  plain('involved', 'Involved in it', as((h) => !['started for it', 'holds a step', 'weekly review'].includes(h)))
  plain('reviews', 'Weekly reviews', as((h) => h === 'weekly review'))
  return out
}

/** Each row with its lines: at its own level a corner (`last`) or a tee (`on`), at the levels above a line that passes by
 *  where something more hangs there. */
export function tied(rows: readonly Row[]): Row[] {
  const more = (i: number, level: number): boolean => { for (let j = i + 1; j < rows.length && rows[j].depth >= level; j++) if (rows[j].depth === level) return true; return false }
  return rows.map((r, i) => (r.depth === 0 ? r : { ...r, ties: Array.from({ length: r.depth }, (_, k): Tie => (k + 1 === r.depth ? (more(i, k + 1) ? 'on' : 'last') : more(i, k + 1) ? 'pass' : 'none')) }))
}

/** What opens beside a project when nothing was chosen: what waits for the owner, else what works, else what is open,
 *  else what finished last. */
export function firstOf(groups: readonly Group[]): Entry | undefined {
  const all = groups.flatMap((g) => [...g.rows, ...g.finished]).flatMap((r) => (r.kind === 'entry' ? [r.entry] : r.kind === 'runs' ? [] : r.panel.roles.map((x) => x.newest.entry)))
  return all.find((e) => e.stand === 'needs') ?? all.find((e) => e.stand === 'working') ?? all.find((e) => !isOver(e.stand)) ?? all[0]
}

/** The order `j` and `k` walk: the outline as it is drawn, folded groups left out. */
export const walkOf = (groups: readonly Group[], isOpen: (id: string) => boolean, showsOver: (id: string) => boolean): string[] =>
  groups.filter((g) => isOpen(g.id)).flatMap((g) => [...g.rows, ...(showsOver(g.id) ? g.finished : [])]).flatMap((r) => (r.kind === 'entry' ? [r.entry.id] : r.kind === 'runs' ? [] : r.panel.roles.map((x) => x.newest.id)))

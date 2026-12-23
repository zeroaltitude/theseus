// The Work page's one reading of what Theseus holds (GitHub issue 157, step 1): every piece of work once, joined from
// `task.list` (its task records and its tasks) and the board's views (`work.watch`). It only reads. What it cannot know
// it says: who started a task is "not known" unless the daemon says or marks it, when it ended is told only where there
// is an end time, and whether it was reviewed only where the daemon holds the mark. Pure: test/simple-work.test.ts.
import type { ProjectInfo, ProjectShowResult, ProjectTask, TaskInfo, TaskRecord, WorkView } from '../../protocol.gen/index.ts'
import type { Kind } from '../../lib/kinds.ts'
import { bucketOf } from '../../ops/state.ts'
import { named, panelGroups, type PanelGroup, type PanelTask } from '../../lib/panel.ts'

/** How a piece of work stands, and the shape and tone that say it (`parts.tsx`). */
export type Stand = 'needs' | 'working' | 'paused' | 'waiting' | 'open' | 'blocked' | 'proposed' | 'done' | 'failed' | 'stopped'
export const STAND_WORDS: Readonly<Record<Stand, string>> = {
  needs: 'Needs you', working: 'Working', paused: 'Paused', waiting: 'Waiting', open: 'Not started', blocked: 'Blocked', proposed: 'Proposed', done: 'Done', failed: 'Failed', stopped: 'Stopped',
}
export const isOver = (s: Stand): boolean => s === 'done' || s === 'failed' || s === 'stopped'

/** Who started it, as far as the daemon says. `unknown` is never read as "not Theseus": an old record carries no mark. */
export type Starter = 'owner' | 'conversation' | 'agent' | 'theseus' | 'unknown'
export const STARTER_WORDS: Readonly<Record<Starter, string>> = {
  owner: 'You', conversation: 'A conversation', agent: 'An agent', theseus: 'Theseus', unknown: 'Not known',
}
/** The same in a sentence: what the daemon marked is said as a mark. */
export const starterLine = (e: Pick<Entry, 'starter' | 'agent'>): string =>
  e.starter === 'theseus' ? 'marked as started by Theseus' : e.starter === 'unknown' ? 'who started it is not known' : e.starter === 'agent' && e.agent ? `started by an agent (${e.agent})` : `started by ${STARTER_WORDS[e.starter].toLowerCase()}`

/** The same as a fact's value. */
export const starterFact = (e: Pick<Entry, 'starter' | 'agent'>): string => (e.starter === 'theseus' ? 'Theseus, by its mark' : e.starter === 'agent' && e.agent ? `An agent (${e.agent})` : STARTER_WORDS[e.starter])

export interface Entry {
  /** What the address and the Ops page call it: a task's session (`ses_…`), else its record (`tsk_…`). */
  id: string
  title: string
  /** What kind of thing it is: a planned item is a task, or a subtask under another; what has a session is a run. */
  kind: Kind
  stand: Stand
  /** It has a task: Ops can open it, and its session has a page. */
  task?: TaskInfo
  record?: TaskRecord
  view?: WorkView
  /** The project it is filed under now: its record's place in the tree, else the one it was started for. */
  project?: string
  /** A task's worker: the run or the conversation that holds it. */
  by?: string
  /** What of it waits for the owner whatever its run is doing: a change to say yes to, or a task marked blocked. */
  waits?: string
  /** What it says for itself: what it is doing, waits for or came to. One line. */
  line?: string
  starter: Starter
  agent?: string
  startedMs?: number
  /** Only where the daemon gives an end time. */
  endedMs?: number
  updatedMs: number
  /** What its session cost in all; absent for an item with no task. */
  costUsd?: number
  /** When the owner reviewed it, where the daemon holds the mark. */
  reviewedMs?: number
}

export interface Book {
  entries: Entry[]
  /** The projects' and milestones' own records: in no list of work, but found by a search, opened, and told when they wait. */
  holders: Entry[]
  byId: ReadonlyMap<string, Entry>
  /** A record's entry, by the record's id: a task's record is its task's entry. */
  byRecord: ReadonlyMap<string, Entry>
  panels: PanelGroup<PanelTask & { entry: Entry }>[]
  /** The panel an entry is a role of. */
  panelOf: ReadonlyMap<string, PanelGroup<PanelTask & { entry: Entry }>>
}

const ENDED: Readonly<Record<string, Stand>> = { complete: 'done', done: 'done', failed: 'failed', blocked: 'failed', budget_exhausted: 'failed', expired: 'failed', cancelled: 'stopped' }
const RECORD: Readonly<Record<string, Stand>> = {
  proposed: 'proposed', accepted: 'open', in_progress: 'working', blocked: 'blocked', waiting_human: 'needs', suspended: 'paused', done: 'done', failed: 'failed', abandoned: 'stopped',
}

/** The endings a report calls by another name than done. */
const BADLY: ReadonlySet<string> = new Set(['failed', 'blocked', 'budget_exhausted'])

/** An execution's stand is read from the execution: its record maps a cancellation to "suspended". */
function standOfTask(t: TaskInfo, v: WorkView | undefined): Stand {
  const ended = ENDED[v?.state ?? t.state] ?? ENDED[t.state]
  // A task can end blocked or out of its budget: its execution is over, and what it came to is not "done".
  const over = ended === 'done' && BADLY.has(v?.report?.outcome ?? '') ? 'failed' : ended
  const asks = !v?.dismissed && ((v?.attention ?? t.attention)?.level === 'needs_you' || (!over && t.pending_confirms > 0))
  if (asks) return 'needs'
  if (over) return over
  if (v?.paused) return 'paused'
  if ((t.starts_at_ms != null && t.turns === 0) || (v?.state ?? t.state) === 'queued') return 'waiting'
  return 'working'
}

const starterOf = (t: TaskInfo | undefined, v: WorkView | undefined, r: TaskRecord | undefined): Pick<Entry, 'starter' | 'agent'> => {
  const s = v?.started ?? t?.started
  if (s) return { starter: s.by, agent: s.name }
  return { starter: r?.origin.self_started ? 'theseus' : 'unknown' }
}

/** What a pending change to a record says. */
export const CHANGE = 'a change to it waits for your yes'
/** What a record says waits for a person. Ops lists the same under "Needs you", also when its run has ended. */
const waitsOf = (r: TaskRecord): string | undefined => (r.proposal ? CHANGE : r.state === 'blocked' ? 'it is marked blocked' : r.state === 'waiting_human' ? 'it is marked as waiting for a person' : undefined)

const first = (s: string | undefined): string | undefined => s?.split('\n', 1)[0].trim() || undefined

function lineOf(stand: Stand, t: TaskInfo, v: WorkView | undefined): string | undefined {
  if (stand === 'needs') return first(v?.question?.prompt) ?? v?.attention.label ?? t.attention?.label
  if (isOver(stand)) return first((v?.card ?? t.card)?.outcome ?? v?.report?.first_line ?? v?.report?.reason ?? t.ended_reason)
  return v?.doing?.label ?? first(v?.progress?.current) ?? (t.waiting_on ? `waits on ${t.waiting_on}` : undefined)
}

export interface BookInput {
  tasks: readonly TaskInfo[]
  records: readonly TaskRecord[]
  /** The records the daemon keeps out of any plan. */
  apart?: readonly string[]
  views: readonly WorkView[]
  /** The projects, whose weekly reviews are told apart from other runs. */
  projects?: readonly ProjectInfo[]
  /** The runs the chosen project lists: they carry an end time the board may no longer hold. */
  involved?: readonly ProjectTask[]
  now?: number
}

/** Every piece of work, once, the last touched first. A task with no record and a record with no task are both kept. */
export function bookOf({ tasks, records, apart = [], views, projects = [], involved = [], now = Date.now() }: BookInput): Book {
  const ends = new Map(involved.map((t) => [t.task_id, t.ended_at_ms]))
  const reviews = new Set(projects.flatMap((p) => (p.review ? [p.review] : [])))
  const viewOf = new Map(views.filter((v) => v.kind === 'task' && v.session_id).map((v) => [v.session_id as string, v]))
  const recordOf = new Map(records.filter((r) => r.session).map((r) => [r.session as string, r]))
  const records_ = new Map(records.map((r) => [r.id, r]))
  const projectOf = (r: TaskRecord | undefined): string | undefined => {
    let at = r
    for (let i = 0; at && i < 64; i++) {
      if (at.kind === 'project') return at.id
      at = at.parent ? records_.get(at.parent) : undefined
    }
    return r?.origin.project
  }
  const entries: Entry[] = []
  const holders: Entry[] = []
  const byRecord = new Map<string, Entry>()
  const add = (e: Entry) => { entries.push(e); if (e.record) byRecord.set(e.record.id, e) }
  for (const t of tasks) {
    const v = viewOf.get(t.task_id)
    const r = recordOf.get(t.task_id)
    const stand = standOfTask(t, v)
    add({
      id: t.task_id, title: v?.title || t.title || r?.title || `run ${t.short}`, stand, kind: v?.panel ?? t.panel ? 'role' : reviews.has(t.parent_session_id) ? 'review' : 'run', task: t, record: r, view: v, project: projectOf(r), line: lineOf(stand, t, v),
      ...starterOf(t, v, r), startedMs: v?.started_at_ms || t.created_at_ms, endedMs: isOver(stand) ? v?.ended_at_ms ?? ends.get(t.task_id) : undefined,
      updatedMs: t.updated_at_ms, costUsd: t.cost_usd, waits: r && waitsOf(r), reviewedMs: v?.cleared_at_ms ?? t.cleared_at_ms,
    })
  }
  const told = new Set(tasks.map((t) => t.task_id))
  // A task that was begun works only while the one who holds it does: its claim's session, else the run of the nearest
  // task above it, else the conversation it came from (Ops's rule, `carrierOf` in `ops/board.ts`). Beyond that rule, one
  // whose holder rests is still at work while a run under it is.
  const runs = new Map(entries.map((e) => [e.id, e]))
  const talks = new Map(views.filter((v) => v.kind === 'conversation' && v.session_id && !runs.has(v.session_id)).map((v) => [v.session_id as string, v]))
  const under = new Map<string, string>()
  for (const e of entries) {
    if (e.stand !== 'working') continue
    let up = e.record?.parent ? records_.get(e.record.parent) : undefined
    for (let i = 0; up && !under.has(up.id) && i < 64; i++) { under.set(up.id, e.id); up = up.parent ? records_.get(up.parent) : undefined }
  }
  const holderOf = (r: TaskRecord): string => {
    if (r.claim && (runs.has(r.claim.session) || talks.has(r.claim.session))) return r.claim.session
    let up = r.parent ? records_.get(r.parent) : undefined
    for (let i = 0; up && i < 64; i++) {
      if (up.session && runs.has(up.session)) return up.session
      up = up.parent ? records_.get(up.parent) : undefined
    }
    return r.origin.session
  }
  const atWork = (sid: string) => runs.get(sid)?.stand === 'working' || (talks.has(sid) && bucketOf(talks.get(sid)!, now) === 'working')
  const kept = new Set(apart)
  for (const r of records) {
    if (kept.has(r.id) || (r.session && told.has(r.session))) continue
    const holder = r.state === 'in_progress' && r.kind !== 'project' && r.kind !== 'milestone' ? holderOf(r) : undefined
    const by = holder && !atWork(holder) ? under.get(r.id) ?? holder : holder
    const left = !!by && !r.proposal && !atWork(by)
    const stand = r.proposal ? 'needs' : left ? 'paused' : RECORD[r.state] ?? 'open'
    const waits = waitsOf(r)
    const line = waits ? (stand === 'blocked' ? undefined : waits) : left ? 'begun, and nobody works on it now' : undefined
    if (r.kind === 'project' || r.kind === 'milestone') {
      const e: Entry = { id: r.id, title: r.title, kind: r.kind, stand, record: r, project: projectOf(r), line, waits, starter: 'unknown', startedMs: r.created_at_ms, updatedMs: r.updated_at_ms }
      holders.push(e)
      byRecord.set(r.id, e)
      continue
    }
    const above = r.parent ? records_.get(r.parent) : undefined
    add({ id: r.id, title: r.title, kind: above && above.kind !== 'project' && above.kind !== 'milestone' && !kept.has(above.id) ? 'subtask' : 'task', stand, by, record: r, project: projectOf(r), line, waits, ...starterOf(undefined, undefined, r), startedMs: r.created_at_ms, updatedMs: r.updated_at_ms })
  }
  entries.sort((a, b) => b.updatedMs - a.updatedMs || (a.id < b.id ? -1 : 1))
  const panels = panelGroups(entries.filter((e) => e.view?.panel ?? e.task?.panel).map((e) => ({
    id: e.id, title: e.title, panel: e.view?.panel ?? e.task?.panel, state: e.task?.state, needs: e.stand === 'needs', works: e.stand === 'working' || e.stand === 'waiting' || e.stand === 'paused',
    paused: e.stand === 'paused', spentUsd: e.costUsd, startedMs: e.startedMs, position: e.view?.position, card: e.view?.card ?? e.task?.card, entry: e,
  })))
  const panelOf = new Map(panels.flatMap((g) => g.roles.flatMap((r) => [r.newest, ...r.earlier]).map((t) => [t.id, g] as const)))
  return { entries, holders, byId: new Map([...entries, ...holders].map((e) => [e.id, e])), byRecord, panels, panelOf }
}

/** An entry's name in a list: a panel's role leads with the role. */
export const nameOf = (e: Entry): string => named({ title: e.title, panel: e.view?.panel ?? e.task?.panel }).lead

// ---------------------------------------------------------------- the lists

/** When it finished, or was last touched where the daemon gives no end. */
export const overAt = (e: Entry): { at: number; ended: boolean } => (e.endedMs != null ? { at: e.endedMs, ended: true } : { at: e.updatedMs, ended: false })

/** Finished work, the newest first by its end where it has one, else by its last update; a role goes with its panel. */
export const finishedOf = (b: Book): Entry[] => b.entries.filter((e) => isOver(e.stand)).sort((x, y) => overAt(y).at - overAt(x).at || (x.id < y.id ? -1 : 1))

/** Every finished run of the panel an entry is a role of; itself where it is in none. */
const together = (e: Entry, b: Book): Entry[] => { const p = b.panelOf.get(e.id); return p ? p.roles.flatMap((r) => [r.newest, ...r.earlier]).map((t) => t.entry).filter((x) => isOver(x.stand)) : [e] }
/** Marked reviewed: for a panel, every finished run of it. One role's mark says nothing of the others. */
export const isReviewed = (e: Entry, b: Book): boolean => together(e, b).every((x) => x.reviewedMs != null)

/** A panel once: of its roles in `list` the first (the newest) stands for it, or the first with no mark while one has none. */
export function panelsOnce(list: readonly Entry[], b: Book): Entry[] {
  const seen = new Set<string>()
  return list.flatMap((e) => {
    const p = b.panelOf.get(e.id)
    if (!p) return [e]
    if (seen.has(p.id)) return []
    seen.add(p.id)
    return [e.reviewedMs == null ? e : list.find((x) => b.panelOf.get(x.id) === p && x.reviewedMs == null) ?? e]
  })
}

/** What waits for the owner: an ask, a change to say yes to, and what is marked blocked. What Ops lists as needing him. */
export const waitingOf = (b: Book): Entry[] => [...b.entries, ...b.holders].filter((e) => e.stand === 'needs' || !!e.waits).sort((x, y) => (x.view?.attention.since_ms ?? x.updatedMs) - (y.view?.attention.since_ms ?? y.updatedMs))

/** What works now. What waits for the owner is told there and not here, as on Ops; a task that a run listed here holds is
 *  that run's work, and is not counted a second time. */
export const workingOf = (b: Book): Entry[] => b.entries.filter((e) => e.stand === 'working' && !e.waits && !(e.by && b.byId.get(e.by)?.stand === 'working'))

/** Work that is in no project, open first. The self loop's own items hang under a record kept apart: they are not loose. */
export function looseOf(b: Book, records: readonly TaskRecord[], apart: readonly string[] = []): Entry[] {
  const kept = new Set(apart)
  const by = new Map(records.map((r) => [r.id, r]))
  const under = (r: TaskRecord | undefined): boolean => { let at = r; for (let i = 0; at && i < 64; i++) { if (kept.has(at.id)) return true; at = at.parent ? by.get(at.parent) : undefined } return false }
  return b.entries.filter((e) => !e.project && !under(e.record)).sort((x, y) => Number(isOver(x.stand)) - Number(isOver(y.stand)) || y.updatedMs - x.updatedMs)
}

/** The first moment of the last seven days: today and the six before it, by the clock on the wall. The number at the top of
 *  the page and the headings of the list it opens are both counted from here. */
export function weekFrom(now: number): number { const d = new Date(now); return new Date(d.getFullYear(), d.getMonth(), d.getDate() - 6).getTime() }
export const lastWeek = (list: readonly Entry[], now: number): Entry[] => list.filter((e) => overAt(e).at >= weekFrom(now))

/** The days finished work is told by. */
export interface Span { label: string; entries: Entry[] }
export function byDay(list: readonly Entry[], now: number): Span[] {
  const d = new Date(now)
  const day = (back: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - back).getTime()
  const edges: Array<[string, number]> = [['Today', day(0)], ['Yesterday', day(1)], ['Earlier this week', weekFrom(now)], ['Before that', -Infinity]]
  const out: Span[] = edges.map(([label]) => ({ label, entries: [] }))
  for (const e of list) out[edges.findIndex(([, from]) => overAt(e).at >= from)].entries.push(e)
  return out.filter((s) => s.entries.length > 0)
}

/** The open projects' next dates, the soonest first: dates the projects carry, never a guess at what is ready. */
export const datesOf = (projects: readonly ProjectInfo[]): Array<{ id: string; title: string; what?: string; at: number }> =>
  projects.filter((p) => !['done', 'failed', 'abandoned'].includes(p.state) && p.progress.next_due_ms != null)
    .map((p) => ({ id: p.id, title: p.title, what: p.next_title, at: p.progress.next_due_ms! })).sort((a, b) => a.at - b.at || (a.id < b.id ? -1 : 1))

// ---------------------------------------------------------------- the search

const textOf = (e: Entry): string => [
  e.title, e.record?.title, e.record?.objective, ...(e.record?.acceptance ?? []), ...(e.record?.evidence.map((x) => x.note ?? '') ?? []), e.line,
  e.view?.card?.asked ?? e.task?.card?.asked, e.view?.card?.outcome ?? e.task?.card?.outcome, e.view?.card?.left ?? e.task?.card?.left, e.id, e.record?.id,
].filter(Boolean).join('\n').toLowerCase()

/** Every entry whose words hold all of `q`'s, open first, then the last touched: over everything the page read, in the
 *  page. The daemon's own filtered read leaves out an item that has no task. */
export function searchBook(b: Book, projects: readonly ProjectInfo[], q: string): { projects: ProjectInfo[]; entries: Entry[] } {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return { projects: [], entries: [] }
  const has = (text: string) => words.every((w) => text.includes(w))
  const whole = (id: string) => { const e = b.byId.get(id); return e ? textOf(e) : '' }
  return {
    projects: projects.filter((p) => has(`${p.title}\n${p.objective}\n${p.id}`.toLowerCase() + whole(p.id))),
    entries: [...b.entries, ...b.holders.filter((e) => e.kind === 'milestone')].filter((e) => has(textOf(e))).sort((x, y) => Number(isOver(x.stand)) - Number(isOver(y.stand)) || y.updatedMs - x.updatedMs),
  }
}

// ---------------------------------------------------------------- what a project cost, honestly

export interface ListedCost {
  /** Null where the join does not hold, for one listed run or for all: then no number is shown. */
  usd: number | null
  /** Of that, the project's own weekly reviews. */
  reviewUsd: number
  counted: number
  listed: number
  /** Involved in the project and not listed, so not counted. */
  more: number
  /** Listed, and the daemon's list of tasks has no cost for them. */
  missing: number
  /** Counted here, and filed under another project now: the two sums overlap. */
  elsewhere: number
}

/** The recorded session cost of the tasks `project.show` lists, each session once. Never "what the project cost". */
export function costOf(show: ProjectShowResult, b: Book): ListedCost {
  const ids = new Map((show.tasks ?? []).map((t) => [t.task_id, t]))
  let usd = 0, reviewUsd = 0, counted = 0, elsewhere = 0
  for (const [id, t] of ids) {
    const e = b.byId.get(id)
    if (e?.costUsd == null) continue
    counted++
    usd += e.costUsd
    if (t.how === 'weekly review') reviewUsd += e.costUsd
    if (e.project && e.project !== show.project.id) elsewhere++
  }
  return { usd: counted < ids.size ? null : usd, reviewUsd, counted, listed: ids.size, more: show.tasks_more ?? 0, missing: ids.size - counted, elsewhere }
}

/** What the number leaves out, in words; empty when it leaves out nothing. */
export function costNotes(c: ListedCost): string[] {
  const n = (k: number, one: string, many: string) => `${k} ${k === 1 ? one : many}`
  return [
    c.more > 0 && `${n(c.more, 'older run is', 'older runs are')} not listed and not counted`,
    c.elsewhere > 0 && `${n(c.elsewhere, 'of them is', 'of them are')} filed under another project now`,
  ].filter((x): x is string => !!x)
}

// ---------------------------------------------------------------- dates

const DAY = 86_400_000
/** Whole days from today's midnight to that day's: 0 today, -1 yesterday. */
export function daysTo(at: number, now: number): number {
  const m = (t: number) => { const d = new Date(t); return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() }
  return Math.round((m(at) - m(now)) / DAY)
}
export function dayWords(at: number, now: number): string {
  const d = daysTo(at, now)
  if (d === 0) return at < now ? 'today, passed' : 'today'
  if (d === 1) return 'tomorrow'
  if (d === -1) return 'passed yesterday'
  return d > 0 ? `in ${d} days` : `passed ${-d} days ago`
}

export interface NextDate { title: string; at: number; past: boolean }
/** The next open dated milestone, which may be past. Never "ready", never a computed next step. */
export function nextOf(records: readonly TaskRecord[], now: number): NextDate | null {
  const open = records.filter((r) => r.kind === 'milestone' && r.due_at_ms != null && !['done', 'failed', 'abandoned'].includes(r.state))
  if (!open.length) return null
  const r = open.reduce((a, b) => (b.due_at_ms! < a.due_at_ms! ? b : a))
  return { title: r.title, at: r.due_at_ms!, past: r.due_at_ms! < now }
}

// The Work page's one reading of what Theseus holds (GitHub issue 157, step 1): every piece of work once, joined from
// `task.list` (its task records and its tasks) and the board's views (`work.watch`). It only reads. What it cannot know
// it says: who started a task is "not known" unless the daemon says or marks it, when it ended is told only where there
// is an end time, and whether it was reviewed only where the daemon holds the mark. Pure: test/simple-work.test.ts.
import type { AtWork, Pill, PlanMore, PlanPlace, ProjectInfo, ProjectShowResult, ProjectTask, Shelf, Stage, TaskInfo, TaskRecord, TaskStage, WorkView } from '../../protocol.gen/index.ts'
import { PILL_WORD } from '../../protocol.gen/PlanWords.ts'
import { isDrawer } from '../../lib/shelf.ts'
import type { Kind } from '../../lib/kinds.ts'
import { leftBy, placeOf, rankOf, type Rank } from '../../lib/plans.ts'
import { bucketOf } from '../../ops/state.ts'
import { INBOX } from '../../lib/plans.ts'
import { named, panelGroups, type PanelGroup, type PanelTask } from '../../lib/panel.ts'

/** How a piece of work stands, and the shape and tone that say it (`parts.tsx`). */
export type Stand = 'needs' | 'working' | 'ready' | 'scheduled' | 'paused' | 'yours' | 'open' | 'blocked' | 'done' | 'failed' | 'stopped'
/** The pill of each, where the daemon says no more of it (`theseus_protocol::stage::Pill`). */
export const PILL_OF: Readonly<Record<Stand, Pill>> = {
  needs: 'waiting_for_you', working: 'working', ready: 'not_started', scheduled: 'waits_for', paused: 'paused', yours: 'not_started', open: 'not_started', blocked: 'stuck', done: 'done', failed: 'stuck', stopped: 'wont_do',
}
/** What a pill says: its word, and of one that waits, what for. */
export const pillWords = (p: Pill, beside?: string): string => (p === 'waits_for' ? `${PILL_WORD[p]} ${beside || 'its time'}` : PILL_WORD[p])
/** What stands beside the pill: nothing that it says already. */
export const besideOf = (e: Pick<Entry, 'pill' | 'beside'>): string | undefined => (e.pill === 'waits_for' ? undefined : e.beside || undefined)
const STANDS: Readonly<Record<Stage, Stand>> = {
  in_progress: 'working', ready: 'ready', blocked: 'blocked', scheduled: 'scheduled', paused: 'paused', with_you: 'yours', done: 'done', failed: 'failed', wont_do: 'stopped',
}
/** The shape and tone of a stage: what asks him looks so, whatever it is. */
const standOfStage = (s: TaskStage): Stand => (s.asks ? 'needs' : STANDS[s.stage])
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
  /** The word on its pill, and what stands beside it; none for a conversation at rest. */
  pill?: Pill
  beside?: string
  /** The conversation it is, or that called for this landing: its session. */
  talk?: string
  /** Finished work that nobody landed: its run, its worktree and commit, and what his press for it would pass. */
  left?: AtWork
  /** It has a task: Ops can open it, and its session has a page. */
  task?: TaskInfo
  record?: TaskRecord
  view?: WorkView
  /** The project it is filed under now: its record's place in the tree, else the one it was started for. */
  project?: string
  /** A task's worker: the run or the conversation that holds it. */
  by?: string
  /** What of it waits for the owner whatever its run is doing: a change to say yes to. */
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
  /** Where Theseus lists it: now, or a drawer (issue 166). Absent for what is told inside something else. */
  shelf?: Shelf
  /** Where it is: its project and what is right over it, or the Inbox. None for a project, and for a run of no task. */
  place?: PlanPlace
  /** How a task of his stands, by the daemon's one answer (`theseus_protocol::stage`). */
  stage?: TaskStage
  /** Of one that was begun and that nobody is on: who had it, by name, and since when nobody has (issue 164). */
  had?: { by: string; at: number }
  /** Where a task came from: `you wrote it`, `from Harbour notes`. */
  from?: string
  /** What a task of his has beside its record: how soon he wants it, when it starts, its notes and links. */
  more?: PlanMore
  /** Open, and the day it was due on is over, by the daemon's word. */
  late?: boolean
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
  proposed: 'open', accepted: 'open', in_progress: 'working', blocked: 'blocked', waiting_human: 'paused', suspended: 'paused', done: 'done', failed: 'failed', abandoned: 'stopped',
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
  if (t.turns === 0 && (t.starts_at_ms != null || (v?.shelf ?? t.shelf) === 'scheduled')) return 'scheduled'
  if ((v?.state ?? t.state) === 'queued') return 'ready'
  return 'working'
}

const starterOf = (t: TaskInfo | undefined, v: WorkView | undefined, r: TaskRecord | undefined): Pick<Entry, 'starter' | 'agent'> => {
  const s = v?.started ?? t?.started
  if (s) return { starter: s.by, agent: s.name }
  return { starter: r?.origin.self_started ? 'theseus' : 'unknown' }
}

/** What a pending change to a record says. */
export const CHANGE = 'a change to it waits for your yes'
/** Whether the change that is proposed to a record can still be answered: its card is open. */
const asked = (r: TaskRecord, open: ReadonlySet<string>): boolean => !!r.proposal && open.has(r.proposal.card)

const first = (s: string | undefined): string | undefined => s?.split('\n', 1)[0].trim() || undefined

function lineOf(stand: Stand, t: TaskInfo, v: WorkView | undefined): string | undefined {
  if (stand === 'needs') return first(v?.question?.prompt) ?? v?.attention.label ?? t.attention?.label
  if (isOver(stand)) return first((v?.card ?? t.card)?.outcome ?? v?.report?.first_line ?? v?.report?.reason ?? t.ended_reason)
  return v?.doing?.label ?? first(v?.progress?.current) ?? (t.waiting_on ? `waits on ${t.waiting_on}` : undefined)
}

export interface BookInput {
  tasks: readonly TaskInfo[]
  records: readonly TaskRecord[]
  views: readonly WorkView[]
  /** The projects, whose weekly reviews are told apart from other runs. */
  projects?: readonly ProjectInfo[]
  /** The questions that are open, by their ids: a change to a task waits only while its own is. */
  open?: ReadonlySet<string>
  /** The runs the chosen project lists: they carry an end time the board may no longer hold. */
  involved?: readonly ProjectTask[]
  /** Where each planned record is listed, by its id: the daemon's one rule (issue 166). */
  shelves?: Readonly<Record<string, Shelf | undefined>>
  /** How each of them stands, by its id (`stage`). */
  stages?: Readonly<Record<string, TaskStage | undefined>>
  /** What each has beside its record, by its id, and which are late (`task.list`). */
  more?: Readonly<Record<string, PlanMore | undefined>>
  late?: readonly string[]
  /** What works now, and how far it is: the daemon's one answer (`task.list`'s `at_work`). */
  working?: readonly AtWork[]
  /** Finished runs whose work nobody landed, each with its worktree (`task.list`'s `not_landed`). */
  notLanded?: readonly AtWork[]
  /** What the conversations are called, by their session. */
  talksBy?: ReadonlyMap<string, string>
  now?: number
}

/** Every piece of work, once, the last touched first. A task with no record and a record with no task are both kept. */
export function bookOf({ tasks, records, views, projects = [], involved = [], shelves = {}, stages = {}, more = {}, late = [], working = [], notLanded = [], talksBy = new Map(), open = new Set(), now = Date.now() }: BookInput): Book {
  const isLate = new Set(late)
  const far = new Map([...notLanded, ...working].map((w) => [w.id, w.pill]))
  const lefts = new Map(notLanded.map((w) => [w.id, w]))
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
    // What lands is at work, though its run has ended.
    const pill = far.get(t.task_id)
    const stand = pill === 'landing' ? 'working' : standOfTask(t, v)
    add({
      id: t.task_id, title: v?.title || t.title || r?.title || `run ${t.short}`, stand, left: lefts.get(t.task_id), pill: ((stand === 'working' || stand === 'ready' || pill === 'not_landed') && pill) || (stand === 'scheduled' && t.starts_at_ms == null ? 'not_started' : PILL_OF[stand]), kind: v?.panel ?? t.panel ? 'role' : reviews.has(t.parent_session_id) ? 'review' : 'run', task: t, record: r, view: v, project: projectOf(r), place: r?.parent && records_.has(r.parent) ? placeOf(r.parent, records_) : undefined, line: lineOf(stand, t, v),
      ...starterOf(t, v, r), startedMs: v?.started_at_ms || t.created_at_ms, endedMs: isOver(stand) ? v?.ended_at_ms ?? ends.get(t.task_id) : undefined,
      updatedMs: t.updated_at_ms, costUsd: t.cost_usd, waits: r && asked(r, open) ? CHANGE : undefined, shelf: v?.shelf ?? t.shelf, reviewedMs: v?.cleared_at_ms ?? t.cleared_at_ms,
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
  const called = (s: string) => talksBy.get(s) ?? talks.get(s)?.title ?? runs.get(s)?.title
  const fromOf = (r: TaskRecord): string => {
    if (!r.origin.by_model) return 'you noted it'
    const name = called(r.origin.session)
    return `Theseus noted it in ${name ?? 'a conversation'}`
  }
  for (const r of records) {
    if (r.session && told.has(r.session)) continue
    const plain = r.kind !== 'project' && r.kind !== 'milestone'
    const listed = shelves[r.id]
    const stage = stages[r.id]
    // By the daemon's word where it gives one: what somebody holds is at work, whether its holder rests or not; and of what
    // is there to be begun nobody has it, whatever the conversation that wrote it down does now. A run at work under it is.
    const changes = asked(r, open)
    const known = plain && !changes && (listed === 'in_flight' || ((listed === 'open' || listed === 'scheduled') && !r.claim))
    const holder = r.state === 'in_progress' && plain ? (known ? r.claim?.session : holderOf(r)) : undefined
    // A run of Theseus's at work on it is what works, and is listed once.
    const by = stage?.run && runs.get(stage.run)?.stand === 'working' ? stage.run : holder && atWork(holder) ? holder : r.state === 'in_progress' && plain ? under.get(r.id) ?? holder : undefined
    const left = !known && !!by && !changes && !atWork(by)
    const free = (known ? listed !== 'in_flight' : stage?.unsaid) && !under.has(r.id) ? leftBy(r) : null
    const had = free ? { by: called(free.session) ?? 'a conversation', at: free.at } : undefined
    const stand = changes ? 'needs' : stage?.pill === 'landing' ? 'working' : stage ? standOfStage(stage) : had ? 'open' : left ? 'paused' : RECORD[r.state] ?? 'open'
    const [pill, beside]: [Pill, string?] = changes ? ['waiting_for_you', CHANGE] : stage ? [stage.pill, stage.beside] : [had || left ? 'stuck' : PILL_OF[stand]]
    // Its stage says it whole; only a change that waits is answered elsewhere.
    const waits = changes ? CHANGE : undefined
    const line = stage && !waits ? had && `${had.by} had it` : waits ? waits : had ? `${had.by} had it` : left ? 'begun, and nobody works on it now' : undefined
    if (r.kind === 'project' || r.kind === 'milestone') {
      const e: Entry = { id: r.id, title: r.title, kind: r.kind, stand, pill, beside, record: r, project: projectOf(r), place: r.kind === 'milestone' ? placeOf(r.parent, records_, r, shelves[r.id]) : undefined, line, waits, shelf: shelves[r.id], from: fromOf(r), starter: 'unknown', startedMs: r.created_at_ms, updatedMs: r.updated_at_ms }
      holders.push(e)
      byRecord.set(r.id, e)
      continue
    }
    const above = r.parent ? records_.get(r.parent) : undefined
    const mine = lefts.get(stage?.run ?? '')
    add({ id: r.id, title: r.title, kind: above && above.kind !== 'project' && above.kind !== 'milestone' ? 'subtask' : 'task', stand, pill: mine ? 'not_landed' : pill, beside, left: mine, reviewedMs: runs.get(stage?.run ?? '')?.reviewedMs, by, record: r, project: projectOf(r), place: placeOf(r.parent, records_, r, shelves[r.id]), line, waits, shelf: shelves[r.id], had, stage, more: more[r.id], late: isLate.has(r.id), from: fromOf(r), ...starterOf(undefined, undefined, r), startedMs: r.created_at_ms, updatedMs: r.updated_at_ms, costUsd: r.cost_usd })
  }
  // A conversation at work is work like any other, and so is what it lands; one at rest is in no list, and is only opened.
  const talkOf = (id: string, v: WorkView | undefined): Entry => ({ id, talk: id, title: called(id) || 'A conversation', kind: 'conversation', stand: 'open', view: v, line: 'nothing works in it now', starter: 'unknown', startedMs: v?.state_since_ms, updatedMs: v?.at_ms ?? now })
  for (const w of working) {
    if (runs.has(w.id)) continue
    const v = talks.get(w.session)
    const at = { stand: 'working', pill: w.pill, beside: w.beside } as const
    entries.push(w.title ? { ...talkOf(w.session, v), ...at, id: w.id, title: w.title, kind: 'task', line: `from ${called(w.session) ?? 'a conversation'}`, startedMs: w.since_ms } : { ...talkOf(w.session, v), ...at, line: v?.doing?.label ?? v?.attention.label })
  }
  for (const [id, v] of talks) if (!far.has(id)) holders.push(talkOf(id, v))
  entries.sort((a, b) => b.updatedMs - a.updatedMs || (a.id < b.id ? -1 : 1))
  const panels = panelGroups(entries.filter((e) => e.view?.panel ?? e.task?.panel).map((e) => ({
    id: e.id, title: e.title, panel: e.view?.panel ?? e.task?.panel, state: e.task?.state, needs: e.stand === 'needs', works: e.stand === 'working' || e.stand === 'ready' || e.stand === 'scheduled' || e.stand === 'paused',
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

/** Finished work, the newest first by its end where it has one, else by its last update; a role goes with its panel, and the run of a
 *  planned task with that task. */
export const finishedOf = (b: Book): Entry[] => b.entries.filter((e) => {
  const up = e.task && e.record?.parent ? b.byRecord.get(e.record.parent) : undefined
  return isOver(e.stand) && !(up && !up.task && (up.kind === 'task' || up.kind === 'subtask') && isOver(up.stand))
}).sort((x, y) => overAt(y).at - overAt(x).at || (x.id < y.id ? -1 : 1))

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

/** Whether it stands under what needs him. Which things those are, and how many, is the daemon's list (`ops/waits.ts`). */
const needsHim = (e: Entry): boolean => e.stand === 'needs' || e.shelf === 'needs_you'

/** What works now: tasks, conversations and landings. What waits for the owner is told there and not here, as on Ops; a task that a run listed here holds is
 *  that run's work, and is not counted a second time. */
export const workingOf = (b: Book): Entry[] => b.entries.filter((e) => {
  const run = e.by ? b.byId.get(e.by) : undefined
  // A task that only waits for a free place is not worked on yet.
  return (e.pill === 'landing' || (!e.task && e.pill === 'not_started' ? false : e.shelf ? e.shelf === 'in_flight' : e.stand === 'working')) && !needsHim(e) && !(run?.task && run.stand === 'working')
})
/** The runs that are shown now and do not work: how many wait for their time, and how many are held. Ops lists them. */
export const restingRuns = (b: Book): { scheduled: number; paused: number } => {
  const n = (s: Shelf) => b.entries.filter((e) => e.task && e.shelf === s).length
  return { scheduled: n('scheduled'), paused: n('paused') }
}
/** How many of what works no person takes part in: they are in their drawer, on Ops. */
export const agentsWorking = (b: Book): number => b.entries.filter((e) => e.task && e.shelf === 'agents' && e.stand === 'working').length

/** Now, by the daemon's rule (`theseus_protocol::work::shelf`), which every list on every surface asks. */
export const isNow = (e: Entry): boolean => (e.shelf ? !isDrawer(e.shelf) : !isOver(e.stand))

export interface InboxOf {
  /** What is open, each part after what it is part of, the newest first; how deep each lies. */
  rows: Array<{ e: Entry; depth: number; /** an act of this visit put it into a project: its line stays, and it is not counted */ away?: boolean }>
  /** How many open tasks are in it. */
  n: number
  /** What ended, by how: the drawers. */
  done: Entry[]
  dropped: Entry[]
}
/** The Inbox: the tasks that are in no project. No run is in it (a run is told under its task, or in the lists of what
 *  works and what is finished), and no run's own step. `stays` keeps a line that an
 *  act of this visit would take away. */
export function inboxOf(b: Book, records: readonly TaskRecord[], stays: (id: string) => boolean = () => false, rank: Rank = rankOf(undefined)): InboxOf {
  const by = new Map(records.map((r) => [r.id, r]))
  const outside = (r: TaskRecord): boolean => { for (let at: TaskRecord | undefined = r, i = 0; at && i < 64; i++) { if (at.session) return false; at = at.parent ? by.get(at.parent) : undefined } return true }
  // In the daemon's order (his own, then priority, then dates); what it does not order, the newest first.
  // What has no place in any list is told by its run: a step it wrote for itself.
  const inIt = (e: Entry): boolean => !!e.shelf && !e.project && outside(e.record!)
  const all = b.entries.filter((e) => e.record && !e.task && (stays(e.id) || inIt(e))).sort((x, y) => rank(x.id) - rank(y.id) || (y.startedMs ?? 0) - (x.startedMs ?? 0) || (x.id < y.id ? -1 : 1))
  const open = all.filter((e) => isNow(e) || stays(e.id))
  const here = new Set(open.map((e) => e.id))
  const rows: InboxOf['rows'] = []
  const put = (e: Entry, depth: number) => { if (rows.some((r) => r.e === e)) return; rows.push(inIt(e) ? { e, depth } : { e, depth, away: true }); if (depth < 8) for (const c of open) if (c.record!.parent === e.id) put(c, depth + 1) }
  for (const e of open) if (!e.record!.parent || e.record!.parent === INBOX || !here.has(e.record!.parent)) put(e, 0)
  const over = all.filter((e) => !here.has(e.id))
  const last = (l: Entry[]) => l.sort((x, y) => y.updatedMs - x.updatedMs)
  return { rows, n: rows.filter((r) => !r.away && !isOver(r.e.stand)).length, done: last(over.filter((e) => e.shelf === 'done')), dropped: last(over.filter((e) => e.shelf === 'dropped')) }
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
  // How soon, late, what Theseus does about it and what it links to are words he can look for too.
  e.stage?.helps, e.more?.priority && `priority ${e.more.priority}`, e.late && 'late', e.more?.notes, ...(e.more?.links ?? []).flatMap((l) => [l.title, l.url]),
].filter(Boolean).join('\n').toLowerCase()

/** Every entry whose words hold all of `q`'s, open first, then the last touched: over everything the page read, in the
 *  page. The daemon's own filtered read leaves out an item that has no task. */
export function searchBook(b: Book, projects: readonly ProjectInfo[], q: string, /** what is on today: found by that word too */ today: ReadonlySet<string> = new Set()): { projects: ProjectInfo[]; entries: Entry[] } {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return { projects: [], entries: [] }
  const has = (text: string) => words.every((w) => text.includes(w))
  const whole = (id: string) => { const e = b.byId.get(id); return e ? textOf(e) : '' }
  return {
    projects: projects.filter((p) => has(`${p.title}\n${p.objective}\n${p.id}`.toLowerCase() + whole(p.id))),
    entries: [...b.entries, ...b.holders.filter((e) => e.kind === 'milestone')].filter((e) => has(e.record && today.has(e.record.id) ? `${textOf(e)}\ntoday` : textOf(e))).sort((x, y) => Number(isOver(x.stand)) - Number(isOver(y.stand)) || y.updatedMs - x.updatedMs),
  }
}

// ---------------------------------------------------------------- finished work, looked at

/** The executions that "Reviewed" marks for an entry: its own, or, of a panel that has ended, every run of it. None where the
 *  daemon would clear nothing: it still works, it failed and he has not dismissed that, it is marked already, or it is a
 *  task that no run was at (which ends in its drawer by itself). */
export function toReview(e: Entry, b: Book): string[] {
  const all = b.panelOf.get(e.id)?.roles.flatMap((r) => [r.newest, ...r.earlier]).map((t) => t.entry) ?? [e.task ? e : b.byId.get(e.stage?.run ?? '') ?? e]
  if (!all.every((x) => isOver(x.stand) && x.shelf !== 'needs_you')) return []
  return all.flatMap((x) => (x.task && x.reviewedMs == null ? [x.task.execution_id] : []))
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

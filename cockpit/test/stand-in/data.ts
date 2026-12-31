// A made-up Theseus to look at (GitHub issue 158): invented projects, tasks, a panel and conversations, in the wire
// types' own shapes, all at times relative to `now`. Nothing here is from anyone's store. `server.ts` answers with it.
import { readFileSync } from 'node:fs'
import type { ConfirmRequest, Habit, NeedsReason, PanelPart, PlanChange, PlanMore, PlanLine, ProjectInfo, ProjectShowResult, SessionInfo, Shelf, StartedBy, TaskCard, Stage, TaskInfo, TaskStage, TaskKind, TaskRecord, TaskState, WorkView } from '../../src/protocol.gen/index.ts'
import { stagesOf } from './plans.ts'
import { shelved } from '../shelve.ts'

const MIN = 60_000
const HOUR = 60 * MIN
const DAY = 24 * HOUR

export interface Made { /** the questions that wait */ confirms?: ConfirmRequest[]; /** why each thing that waits for him does (`task.list`'s `needs`) */ needs: Record<string, NeedsReason>; /** why each thing on the self loop's list stands still, which waits for nobody */ held?: Record<string, NeedsReason>; /** his own order, a list for each place: the Inbox and each project */ order: Record<string, string[]>; /** what is open, in the daemon's order */ next: string[]; /** what a task has beside its record */ more: Record<string, PlanMore>; /** what is assumed of a kind of thing */ habits: Habit[]; /** open, and its day is over */ late: string[]; /** the projects Theseus takes the next task of by itself */ takes: Record<string, ProjectInfo['takes']>; projects: ProjectInfo[]; shows: Record<string, ProjectShowResult>; records: TaskRecord[]; tasks: TaskInfo[]; views: WorkView[]; sessions: SessionInfo[]; apart: string[]; shelves: Record<string, Shelf | undefined>; /** how each task of his stands */ stages: Record<string, TaskStage>; /** what Theseus changed, for him to read */ changes: PlanChange[]; /** the projects read from the records again, after an act changed them */ again: () => void }

interface RecordSpec { parent?: string; kind?: TaskKind; state?: TaskState; due?: number; objective?: string; accept?: string[]; deps?: string[]; owner?: string; session?: string; notes?: Array<[number, string]>; self?: boolean; /** a model worded it, in this conversation */ from?: string; project?: string; review?: string; old?: number; touched?: number }
interface TaskSpec {
  state: string; cost: number; ago: number; took?: number; card?: TaskCard; by?: StartedBy; agent?: string; panel?: PanelPart; doing?: string; asks?: string; detail?: string; choices?: string[]; turns?: number; reviewed?: boolean; end?: boolean; ended?: string; paused?: boolean; under?: string; record?: Omit<RecordSpec, 'session'>
}

/** Builds a world a piece at a time; every id is made from its key, so a link in a test is stable. */
export class World {
  records: TaskRecord[] = []
  tasks: TaskInfo[] = []
  views: WorkView[] = []
  sessions: SessionInfo[] = []
  involved = new Map<string, Array<{ id: string; how: string }>>()
  apart: string[] = []
  /** His own order: a list for each place. */
  order: Record<string, string[]> = {}
  more: Record<string, PlanMore> = {}
  takes: Record<string, ProjectInfo['takes']> = {}
  habits: Habit[] = []
  needs: Record<string, NeedsReason> = {}
  changes: PlanChange[] = []
  /** What the daemon would say of a task that this world's own rule does not know. */
  says: Record<string, Pick<TaskStage, 'line'> & Partial<TaskStage>> = {}
  readonly now: number
  constructor(now: number) { this.now = now }

  record(key: string, title: string, s: RecordSpec = {}): string {
    const id = `tsk_${key}`
    const made = this.now - (s.old ?? 20 * DAY)
    this.records.push({
      id, version: 1, title, objective: s.objective ?? '', acceptance: s.accept ?? [], state: s.state ?? 'accepted', parent: s.parent, deps: s.deps ?? [], owner: s.owner ?? (s.from || s.session || s.self ? 'agent' : 'owner'), session: s.session,
      origin: { session: s.from ?? 'ses_talk1', principal: 'owner', ...(s.from ? { by_model: true } : {}), ...(s.self ? { self_started: true } : {}), ...(s.project ? { project: s.project } : {}) },
      evidence: (s.notes ?? []).map(([ago, note]) => ({ identity: 'note', note, by: 'agent', at_ms: this.now - ago })), ...(s.kind ? { kind: s.kind } : {}), ...(s.due != null ? { due_at_ms: s.due } : {}), ...(s.review ? { review: s.review } : {}),
      created_at_ms: made, updated_at_ms: this.now - (s.touched ?? s.notes?.[0]?.[0] ?? (s.old ?? 20 * DAY) / 2),
    })
    return id
  }

  task(key: string, title: string, s: TaskSpec): string {
    const id = `ses_${key}`
    const over = ['complete', 'failed', 'cancelled'].includes(s.state)
    const start = this.now - s.ago - (s.took ?? 20 * MIN)
    const at = this.now - s.ago
    const needs = !!s.asks
    const attention = { level: needs ? 'needs_you' as const : over ? 'ready' as const : 'working' as const, label: needs ? 'asks you' : over ? 'done' : s.doing ?? 'working', since_ms: at }
    const started = s.by ? { by: s.by, name: s.agent } : undefined
    this.tasks.push({
      task_id: id, short: key.slice(-6), execution_id: `exe_${key}`, parent_session_id: s.under ?? 'ses_talk1', parent_execution_id: 'exe_talk1', title, state: needs ? 'waiting' : s.state, spent_usd: s.cost, limit_usd: 10, cost_usd: s.cost, turns: s.turns ?? 4,
      pending_confirms: needs ? 1 : 0, created_at_ms: start, updated_at_ms: at, attention, started, card: over ? s.card : undefined, panel: s.panel, cleared_at_ms: s.reviewed ? at + 5 * MIN : undefined, ended_reason: s.ended, target: 'web',
    })
    if (!s.reviewed && s.end !== false) this.views.push({
      id: `exe_${key}`, kind: 'task', position: 1000 + this.views.length, at_ms: at, parent: s.under ?? 'exe_talk1', root: 'ses_talk1', session_id: id, title, place: 'web', state: needs ? 'needs_you' : s.state === 'complete' ? 'done' : s.state as WorkView['state'], attention, started_at_ms: start, state_since_ms: at,
      ended_at_ms: over ? at : undefined, doing: s.doing ? { what: 'model', label: s.doing, since_ms: at, turn: 3, loop_index: 2 } : undefined, cost: { spent_usd: s.cost, limit_usd: 10 }, panel: s.panel, started, card: over ? s.card : undefined, paused: s.paused,
      question: s.asks ? { id: `act_${key}`, kind: 'question', asked_by: { id: `exe_${key}`, kind: 'task', title }, prompt: s.asks, detail: s.detail, options: [], floor: false, may_answer: true, asked_at_ms: at } as unknown as WorkView['question'] : undefined,
      report: over ? { outcome: s.state === 'complete' ? 'done' : s.state, first_line: s.card?.outcome } : undefined,
    })
    if (s.asks) this.ask(key, id, title, s.asks, at, s.choices ?? [])
    this.session(id, title, { cost: s.cost, turns: s.turns ?? 4, ago: s.ago, kind: 'task', running: !over && !needs })
    if (s.record) this.record(key, title, { ...s.record, session: id, state: s.record.state ?? (over ? s.state === 'complete' ? 'done' : 'failed' : needs ? 'waiting_human' : 'in_progress'), old: s.ago + (s.took ?? 0) + HOUR, touched: s.ago })
    return id
  }

  /** A question of a session's own, as the board tells it: a view beside the asker's. */
  ask(key: string, session: string, title: string, prompt: string, at: number, choices: string[]) {
    this.views.push({
      id: `act_${key}`, kind: 'question', position: 1000 + this.views.length, at_ms: at, parent: `exe_${key}`, root: 'ses_talk1', session_id: session, title: prompt, place: 'web', state: 'needs_you', attention: { level: 'needs_you', label: 'asks you', since_ms: at }, started_at_ms: at, state_since_ms: at,
      question: { id: `act_${key}`, kind: 'ask', asked_by: { id: `exe_${key}`, kind: 'task', title }, prompt, options: [], choices, floor: false, may_answer: true, asked_at_ms: at } as unknown as WorkView['question'],
    })
  }

  session(id: string, title: string, s: { cost: number; turns: number; ago: number; kind?: 'task' | 'conversation'; running?: boolean; model?: string; agent?: string }) {
    this.sessions.push({
      session_id: id, kind: s.kind ?? 'conversation', label: null, created_at_unix_ms: this.now - s.ago - 3 * HOUR, turns: s.turns, usage: { input_tokens: 41_200 * s.turns, output_tokens: 1_900 * s.turns, cache_read_tokens: 380_000, cache_write_tokens: 52_000 },
      ...(s.agent ? { started: { by: 'agent', name: s.agent, others: true } } : {}),
      execution_id: id.replace('ses_', 'exe_'), execution_state: s.running ? 'running' : 'waiting', last_active_ms: this.now - s.ago, cost_usd: s.cost, tool_calls: s.turns * 3, profile: 'deep', model: s.model ?? 'opus-5.6', title, pending_confirms: 0, limit_usd: 25, state: s.running ? 'live' : 'quiet',
    } as unknown as SessionInfo)
  }

  involve(project: string, id: string, how: string) { this.involved.set(project, [...(this.involved.get(project) ?? []), { id, how }]) }

  /** What Theseus changed with nobody there: one turn's line. */
  changed(key: string, lines: PlanLine[], ago: number) { this.changes.push({ id: `und_${key}`, by: 'Theseus', lines, acts: lines.length, session: 'ses_talk1', at_ms: this.now - ago, told: false }) }

  done(): Made {
    const out: Made = { ...this.read(), needs: this.needs, order: this.order, more: this.more, takes: this.takes, habits: this.habits, changes: this.changes, again: () => { const r = this.read(); out.projects = r.projects; out.shows = r.shows; out.shelves = r.shelves; out.stages = r.stages; out.next = r.next; out.late = r.late } }
    return out
  }

  /** The daemon's order, small (`theseus_protocol::next::order`, tested there): inside a place his own, then what is due sooner,
   *  then what was written down last, as this world's lists were before he ordered any. */
  private next(): string[] {
    const open = this.records.filter((r) => !r.kind && !r.session && !['done', 'failed', 'abandoned'].includes(r.state) && !this.apart.includes(r.parent ?? ''))
    const by = new Map(this.records.map((r) => [r.id, r]))
    const at = (r: TaskRecord): string => { let x: TaskRecord | undefined = r; for (let i = 0; x && x.kind !== 'project' && i < 64; i++) x = x.parent ? by.get(x.parent) : undefined; return x?.id ?? 'tsk_inbox' }
    const rank = (r: TaskRecord) => { const i = (this.order[at(r)] ?? []).indexOf(r.id); return i < 0 ? Infinity : i }
    return open.sort((a, b) => (at(a) < at(b) ? -1 : at(a) > at(b) ? 1 : (rank(a) - rank(b) || 0) || (at(a) === 'tsk_inbox' ? b.created_at_ms - a.created_at_ms : 0))).map((r) => r.id)
  }

  private read(): Omit<Made, 'changes' | 'needs' | 'again' | 'order' | 'more' | 'takes' | 'habits'> {
    const projects: ProjectInfo[] = []
    const next = this.next()
    const shows: Record<string, ProjectShowResult> = {}
    for (const p of this.records.filter((r) => r.kind === 'project')) {
      const under: TaskRecord[] = []
      const walk = (id: string) => { for (const r of this.records) if (r.parent === id) { under.push(r); walk(r.id) } }
      walk(p.id)
      const stones = under.filter((r) => r.kind === 'milestone')
      const steps = under.filter((r) => r.kind == null && !r.session && r.state !== 'abandoned')
      const open = stones.filter((r) => r.state !== 'done').sort((a, b) => (a.due_at_ms ?? Infinity) - (b.due_at_ms ?? Infinity))
      const list = [...new Map([...under.filter((r) => r.session).map((r) => ({ id: r.session!, how: 'under it' })), ...(this.involved.get(p.id) ?? [])].map((x) => [x.id, x])).values()].flatMap(({ id, how }) => {
        const t = this.tasks.find((x) => x.task_id === id)
        const v = this.views.find((x) => x.session_id === id)
        return t ? [{ task_id: id, short: t.short, title: t.title ?? '', state: t.state, ended: ['complete', 'failed', 'cancelled'].includes(t.state), how, started_at_ms: t.created_at_ms, ended_at_ms: v?.ended_at_ms }] : []
      }).sort((a, b) => Number(a.ended) - Number(b.ended) || b.started_at_ms - a.started_at_ms)
      const info: ProjectInfo = {
        id: p.id, title: p.title, objective: p.objective, acceptance: p.acceptance, state: p.state, review: p.review, takes: this.takes[p.id], next_title: open[0]?.title, next_task: next.flatMap((id) => { const r = steps.find((x) => x.id === id && x.state !== 'blocked' && !x.deps.some((d) => this.records.find((y) => y.id === d)?.state !== 'done')); return r ? [{ id: r.id, title: r.title }] : [] })[0], tasks: list.length, tasks_running: list.filter((t) => !t.ended).length,
        progress: { steps_done: steps.filter((r) => r.state === 'done').length, steps_total: steps.length, milestones_done: stones.filter((r) => r.state === 'done').length, milestones_total: stones.length, next_due_ms: open.find((r) => r.due_at_ms != null)?.due_at_ms, overdue: open.filter((r) => r.due_at_ms != null && r.due_at_ms < this.now).length },
      }
      projects.push(info)
      shows[p.id] = { project: info, records: [p, ...under], tasks: list.slice(0, 50), tasks_more: Math.max(0, list.length - 50) }
    }
    const b = shelved({ records: this.records, tasks: this.tasks, views: this.views, sessions: this.sessions, now: this.now })
    const stages = stagesOf(this.records, this.tasks, this.apart, this.now, this.says)
    const shelves = { ...b.shelves }
    for (const [id, s] of Object.entries(stages)) {
      const over: Partial<Record<Stage, Shelf>> = { done: 'done', failed: 'failed', wont_do: 'dropped', in_progress: 'in_flight', ready: 'in_flight', scheduled: 'scheduled', with_you: 'open', blocked: 'paused', paused: 'paused' }
      if (shelves[id]) shelves[id] = s.asks ? 'needs_you' : over[s.stage]
    }
    return { projects, shows, records: this.records, tasks: b.tasks, views: b.views, sessions: b.sessions, apart: this.apart, shelves, stages, next: this.next(), late: this.records.filter((r) => stages[r.id] && !stages[r.id].stage.match(/done|failed|wont_do/) && r.due_at_ms != null && r.due_at_ms < new Date(this.now).setHours(0, 0, 0, 0)).map((r) => r.id) }
  }
}

/** One task for each stage a task can have, beside the rest of the world: what the first look is of. */
export function oneOfEach(w: World): void {
  const box = 'tsk_inbox'
  const at = (days: number, hour: number) => { const d = new Date(w.now); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + days, hour).getTime() }
  const run = (key: string, title: string, of: string, s: Partial<TaskSpec> & Pick<TaskSpec, 'state'>) => w.task(key, title, { cost: 0.84, ago: 9 * MIN, took: 14 * MIN, by: 'theseus', ...s, record: { parent: of, self: true } })
  const buoys = w.record('buoys', 'Look into who may service the outer buoys', { parent: box, owner: 'theseus', from: 'ses_talk1', old: 40 * MIN, touched: 9 * MIN, accept: ['Three names, each with what they charge'] })
  run('buoysrun', 'Look into who may service the outer buoys', buoys, { state: 'running', doing: 'reading the harbour office’s list' })
  const lens = w.record('lens', 'Compare the two makers of the small lens', { parent: box, owner: 'theseus', old: 2 * DAY, touched: 3 * HOUR })
  run('lensrun', 'Compare the two makers of the small lens', lens, { state: 'complete', ago: 3 * HOUR, card: { asked: 'Which of the two makers fits the lamp room?', outcome: 'Both fit; the northern one sends within a week.', left: 'Which of the two, and whether the brass ring is wanted.', changed: 'Nothing: an answer' } })
  w.says[lens] = { stage: 'blocked', line: 'Theseus is back: is it done?', asks: true, run: 'ses_lensrun', offers: ['done', 'start', 'mine', 'pause', 'drop'] }
  const boat = w.record('boathouse', 'Clear the boathouse before the storm', { parent: box, owner: 'theseus', old: 1 * DAY, touched: 5 * HOUR })
  run('boatrun', 'Clear the boathouse before the storm', boat, { state: 'complete', ago: 5 * HOUR, card: { outcome: 'The door is locked, so nothing was moved.', left: 'The key to the boathouse.', changed: 'Nothing' } })
  w.says[boat] = { stage: 'blocked', line: 'Blocked: it needs the key to the boathouse', asks: true, run: 'ses_boatrun', offers: ['start', 'mine', 'done', 'pause', 'drop'] }
  const lanes = w.record('lanes', 'Take down the old channel marks that were approved', { from: 'ses_talk2', old: 22 * DAY, touched: 22 * DAY })
  w.says[lanes] = { stage: 'blocked', line: 'You asked for this on Tue 1 Dec. Shall Theseus still do it?', asks: true, offers: ['start', 'mine', 'done', 'pause', 'drop'] }
  const museum = w.record('museum', 'Ask the museum for the 1911 drawings', { parent: box, owner: 'theseus', state: 'failed', old: 4 * DAY, touched: 20 * HOUR })
  run('museumrun', 'Ask the museum for the 1911 drawings', museum, { state: 'failed', ago: 20 * HOUR, card: { outcome: 'The museum’s site did not answer.', changed: 'Nothing' } })
  w.record('milk', 'Buy milk', { parent: box, owner: 'owner', from: 'ses_talk1', old: 3 * HOUR, touched: 3 * HOUR })
  w.record('dentist', 'Ring the dentist', { parent: box, owner: 'owner', old: 1 * DAY, due: at(1, 9) })
  w.record('fuel', 'Order the winter fuel', { parent: box, owner: 'owner', state: 'suspended', old: 9 * DAY, touched: 5 * DAY })
  w.record('paint', 'Paint the pier rail', { parent: box, owner: 'owner', old: 6 * DAY, deps: [lens] })
  w.record('gutter', 'Clean the gutters of the keeper’s house', { parent: box, owner: 'owner', old: 12 * DAY, due: at(-2, 9) })
  w.record('invoice', 'Pay the chandler', { parent: box, owner: 'owner', old: 2 * DAY, due: at(0, 15) })
  w.record('chandler', 'Ask three chandlers what they charge for rope', { parent: box, owner: 'theseus', old: 1 * DAY, due: at(0, 14) })
  w.more = { tsk_milk: { priority: 'later' }, tsk_invoice: { priority: 'first' }, tsk_paint: { start_at_ms: at(3, 9) } }
}

/** The rows of Dec 28, and one of each other kind that waits for him, with the words the daemon's own rules give them
 *  (`fixtures/needs.json`, held to those rules by `needs_reason`'s tests). */
export const NEEDS = JSON.parse(readFileSync(new URL('../fixtures/needs.json', import.meta.url), 'utf8')) as Record<string, NeedsReason>
export function whyEach(w: World): void {
  const flaky = 'Flaky test: theseusd::serve::tests::a_slow_reader_is_let_go'
  const waits = (key: string, title: string, need: string, self: boolean) => {
    const id = w.record(key, title, self ? { self: true, state: 'waiting_human', owner: 'agent', old: 6 * DAY, touched: 5 * DAY } : { parent: 'tsk_inbox', owner: 'agent', old: 3 * DAY, touched: 3 * DAY })
    w.needs[id] = NEEDS[need]
    if (need.startsWith('root_')) w.records.find((r) => r.id === id)!.evidence = [{ identity: 'at-root:https://example.com/harbour/pull/4', at_ms: w.now - 5 * DAY, by: 'self-backlog', note: 'made up' }]
  }
  waits('park1', flaky, 'root_has_it', true)
  waits('park2', 'Flaky test: theseus_core::outbox::tests::it_sends_once', 'root_offered', true)
  waits('park3', 'A wake is lost when the clock steps back', 'root_declined', true)
  waits('park4', 'Mint a tool: read, then search', 'mint', true)
  waits('todo1', 'Tar the moorings', 'stopped', false)
  waits('todo2', 'Book the slip for the spring', 'back', false)
  waits('todo3', flaky, 'needs', false)
  w.task('fell', 'Redraw the harbour chart', { state: 'failed', cost: 0.4, ago: 2 * HOUR, by: 'theseus', ended: 'the drawings have no known size' })
  const v = w.views.find((x) => x.id === 'exe_fell')!
  v.attention = { ...v.attention, level: 'needs_you', label: 'failed' }
  w.needs.exe_fell = NEEDS.failed
}

/** The world the pictures show; `more` adds to it before it is closed. */
export function made(now: number, more?: (w: World) => void): Made {
  const w = new World(now)
  const midnight = new Date(new Date(now).setHours(12, 0, 0, 0)).getTime()
  const on = (days: number) => midnight + days * DAY
  w.session('ses_talk1', 'The tide table', { cost: 6.42, turns: 38, ago: 12 * MIN })
  w.session('ses_talk2', 'Which lens for the lamp room', { cost: 1.18, turns: 9, ago: 5 * HOUR, model: 'sonnet-5.6' })
  w.session('ses_talk3', 'Winter reading', { cost: 0.44, turns: 6, ago: 26 * HOUR, model: 'sonnet-5.6' })

  // Two an agent opened from the command line, one of them at work, and one of his own from last month.
  w.session('ses_agent1', 'Check the links on the harbour page', { cost: 0.21, turns: 2, ago: 6 * HOUR, agent: 'claude' })
  w.session('ses_agent2', 'Sort the photographs of the pier', { cost: 0.34, turns: 1, ago: 3 * MIN, agent: 'claude', running: true })
  w.session('ses_talk4', 'The name of the old lifeboat', { cost: 0.12, turns: 4, ago: 31 * DAY })

  // ---- a tide table anyone can read
  const tide = w.record('tide', 'A tide table anyone can read', { kind: 'project', review: 'ses_monday', state: 'in_progress', old: 34 * DAY, objective: 'One page a month for the harbour wall that a child and a pilot can both read, right to the minute, and that makes next month’s page by itself.', accept: ['The heights agree with the published ones to within five centimetres', 'It reads from two metres away', 'Next month’s page is on the wall before the month begins'] })
  const right = w.record('tide_m1', 'The numbers are right', { kind: 'milestone', parent: tide, state: 'done', due: on(-9), old: 30 * DAY })
  const page = w.record('tide_m2', 'One page a month', { kind: 'milestone', parent: tide, due: on(4), old: 30 * DAY })
  const wall = w.record('tide_m3', 'It hangs on the wall', { kind: 'milestone', parent: tide, due: on(16), old: 30 * DAY })
  const renew = w.record('tide_m4', 'It renews itself', { kind: 'milestone', parent: tide, due: on(39), old: 30 * DAY })
  w.task('constituents', 'Find the harbour’s tidal constituents', { state: 'complete', cost: 2.31, ago: 13 * DAY, took: 55 * MIN, by: 'owner', reviewed: true, record: { parent: right }, card: { asked: 'Which constituents matter for this harbour, and from what source?', outcome: 'Eleven constituents explain all but two centimetres of the heights.', changed: 'A table of eleven rows' } })
  w.task('checkyear', 'Check a whole year against the published heights', { state: 'complete', cost: 1.07, ago: 10 * DAY, took: 31 * MIN, by: 'conversation', reviewed: true, record: { parent: right }, card: { asked: 'Compare a year of predictions with the published table.', outcome: 'The largest difference is four centimetres, on two days in March.', changed: 'Nothing: it only compared' } })
  w.task('leapday', 'Work out why one February day was an hour off', { state: 'complete', cost: 0.62, ago: 9 * DAY, took: 12 * MIN, by: 'theseus', end: false, record: { parent: right, self: true }, card: { outcome: 'The day was read in local time; it is read in universal time now.', changed: '1 file, 1 commit' } })
  const sheet = w.record('sheet', 'Draw the month as one sheet', { parent: page, state: 'in_progress', old: 8 * DAY, objective: 'The page itself: thirty curves, one for each day, that line up so the spring and neap tides can be seen across the whole month.\n\nNo legend. If it needs a legend it is not finished.', accept: ['Every high water has its time beside it', 'The curves line up by the hour, so the month reads down the page', 'It prints in one ink'], notes: [[3 * HOUR, 'The second drawing drops the grid and keeps only the noon line.'], [26 * HOUR, 'The first drawing was a table with curves in it: two things at once.'], [7 * DAY, 'Asked for: something to read while holding a rope.']] })
  const pp = (role: string, order: number, round: number, more: Partial<PanelPart> = {}): PanelPart => ({ id: 'pnl_tide', title: 'How a tide reads at a glance', role, order, round, at_round: 2, rounds: 3, ended: 'every check passed in round 2', ...more })
  w.task('arch01', 'architect ⧉ How a tide reads at a glance', { state: 'complete', cost: 1.45, ago: 5 * HOUR, took: 14 * MIN, by: 'conversation', panel: pp('architect', 1, 1), record: { parent: sheet }, card: { asked: 'Settle what a person looks for first, and shape the page around it.', outcome: 'People look for the next high water, then for how high. The curve comes first, the figures sit on it.', changed: 'A one-page note' } })
  w.task('writ01', 'writer ⧉ How a tide reads at a glance', { state: 'complete', cost: 0.38, ago: 4.6 * HOUR, took: 9 * MIN, by: 'conversation', panel: pp('writer', 2, 1), record: { parent: sheet }, card: { asked: 'Draw the page the note describes.', outcome: 'A first page with a grid, a legend and thirty curves.', changed: '1 file' } })
  w.task('revi01', 'reviewer ⧉ How a tide reads at a glance', { state: 'complete', cost: 1.06, ago: 4.3 * HOUR, took: 6 * MIN, by: 'conversation', panel: pp('reviewer', 3, 1, { check_of: 'writer', verdict: 'did not pass', passed: false, finding: 'the legend must be read before the page can be' }), record: { parent: sheet }, card: { asked: 'Read the page as a pilot would, knowing nothing of the note.', outcome: 'It fails: the legend must be read before the page can be.', changed: 'Nothing: it only read' } })
  w.task('writ02', 'writer · round 2 ⧉ How a tide reads at a glance', { state: 'complete', cost: 0.59, ago: 3.6 * HOUR, took: 11 * MIN, by: 'conversation', panel: pp('writer', 2, 2), record: { parent: sheet }, card: { asked: 'Take the legend away and let the curve explain itself.', outcome: 'No legend and no grid. Each high water carries its own time and height.', after_review: 'the legend is gone; each high water carries its own time', changed: '1 file' } })
  w.task('revi02', 'reviewer · round 2 ⧉ How a tide reads at a glance', { state: 'complete', cost: 0.57, ago: 3.4 * HOUR, took: 5 * MIN, by: 'conversation', panel: pp('reviewer', 3, 2, { check_of: 'writer', verdict: 'passed', passed: true }), record: { parent: sheet }, card: { asked: 'Read the new page the same way.', outcome: 'It passes. The next high water is found in under a second.', left: 'Choose the paper: matt reads better in low sun, gloss lasts longer in salt air.', changed: 'Nothing: it only read' } })
  w.task('typeface', 'Set the figures so they read from two metres', { state: 'running', cost: 0.84, ago: 2 * MIN, took: 18 * MIN, by: 'owner', doing: 'Trying the third size on a printed strip', record: { parent: page } })
  w.task('paper', 'Choose the paper for salt air', { state: 'waiting', cost: 0.31, ago: 41 * MIN, took: 8 * MIN, by: 'owner', asks: 'Matt or gloss for the wall?', choices: ['Matt', 'Gloss'], detail: 'Matt is easier to read in low sun. Gloss lasts about twice as long in salt air, by the maker’s own figures.\nBoth cost the same.', record: { parent: wall } })
  const frameIt = w.record('frameit', 'A frame that opens with one hand', { parent: wall, state: 'blocked', old: 6 * DAY, deps: ['tsk_paper'], objective: 'Whoever changes the page has the other hand on the rail.' })
  w.record('height', 'Hang it at the height of a child’s eyes', { parent: frameIt, old: 5 * DAY, owner: 'owner' })
  w.record('proof', 'Print one month and live with it', { parent: wall, old: 5 * DAY, deps: ['tsk_sheet', 'tsk_paper'] })
  w.record('nextmonth', 'Make next month’s page on the twentieth', { parent: renew, old: 5 * DAY, deps: ['tsk_proof'] })
  w.record('clockchange', 'Say what happens when the clocks change', { parent: renew, from: 'ses_talk1', old: 3 * DAY })
  for (const [k, t, d, c] of [['review3', 'Weekly review: a tide table anyone can read', 1.2, 0.21], ['review2', 'Weekly review: a tide table anyone can read', 8.2, 0.24]] as const) {
    w.task(k, t, { state: 'complete', cost: c, ago: d * DAY, took: 3 * MIN, by: 'theseus', under: 'ses_monday', reviewed: d > 2, record: { project: tide }, card: { outcome: d > 2 ? 'The numbers are settled; the drawing begins.' : 'The page has its shape. The paper waits for a choice.', changed: 'Nothing: it only read' } })
    w.involve(tide, `ses_${k}`, 'weekly review')
  }
  w.task('gauge', 'Read the old gauge book for storm heights', { state: 'complete', cost: 0.73, ago: 30 * HOUR, took: 22 * MIN, by: 'agent', agent: 'claude', record: { project: tide }, card: { asked: 'Which storms went over the wall, and by how much?', outcome: 'Four in sixty years. The highest was 71 centimetres over.', left: 'Say if the page should carry a storm line.', changed: 'A list of four dates' } })
  w.involve(tide, 'ses_gauge', 'started for it')

  // ---- shore birds, late
  const birds = w.record('birds', 'Field guide to the shore birds', { kind: 'project', state: 'in_progress', old: 60 * DAY, objective: 'Forty birds, one page each, told apart by how they move and not by colour.' })
  const b1 = w.record('birds_m1', 'Twelve pages to try outdoors', { kind: 'milestone', parent: birds, due: on(-3), old: 50 * DAY })
  const b2 = w.record('birds_m2', 'All forty', { kind: 'milestone', parent: birds, due: on(48), old: 50 * DAY })
  w.task('waders', 'Tell the small waders apart by their walk', { state: 'complete', cost: 1.92, ago: 20 * HOUR, took: 48 * MIN, by: 'conversation', record: { parent: b1 }, card: { asked: 'Six small waders look alike at a distance. What tells them apart?', outcome: 'Five can be told by their walk alone. The sixth needs its call.', left: 'Decide whether a page may ask the reader to listen.', changed: '6 pages' } })
  w.task('plates', 'Redraw the plates at one scale', { state: 'failed', cost: 0.48, ago: 27 * HOUR, took: 7 * MIN, by: 'conversation', record: { parent: b1 }, card: { asked: 'Every bird at the same scale, so size can be compared.', outcome: 'It stopped: two of the drawings have no known size.', left: 'Measure those two, or leave them out.', changed: 'Nothing' } })
  w.record('tryout', 'Take twelve pages to the shore', { parent: b1, owner: 'owner', old: 12 * DAY })
  for (let i = 0; i < 9; i++) w.record(`bird${i}`, ['The turnstone', 'The knot', 'The curlew', 'The oystercatcher', 'The dunlin', 'The redshank', 'The sanderling', 'The godwit', 'The plover'][i], { parent: i < 6 ? b1 : b2, state: i < 5 ? 'done' : 'accepted', old: (30 - i) * DAY, touched: (12 - i) * DAY })

  // ---- the lamp room
  const lamp = w.record('lamp', 'The lamp room, rewired', { kind: 'project', state: 'in_progress', old: 18 * DAY, objective: 'New wiring, the old lens, and a light that can be tended from the kitchen.' })
  const l1 = w.record('lamp_m1', 'Safe to switch on', { kind: 'milestone', parent: lamp, due: on(11), old: 15 * DAY })
  w.task('loads', 'Add up what each circuit carries', { state: 'running', cost: 0.52, ago: 40_000, took: 9 * MIN, by: 'conversation', doing: 'Reading the third panel’s labels', record: { parent: l1 } })
  w.task('lens', 'Compare three ways to mount the lens', { state: 'complete', cost: 1.36, ago: 44 * HOUR, took: 26 * MIN, by: 'owner', record: { parent: l1 }, card: { asked: 'Brass ring, steel ring or a sling: which lets the lens be cleaned in place?', outcome: 'The steel ring. It turns a quarter and lifts away.', changed: 'A comparison of three' } })
  w.record('kitchen', 'A switch in the kitchen', { parent: l1, deps: ['tsk_loads'], old: 9 * DAY })

  // ---- a talk, a catalogue, two that are over
  const talk = w.record('talk', 'A talk on how lighthouses speak', { kind: 'project', state: 'in_progress', old: 11 * DAY, objective: 'Twenty minutes on flashes, colours and silence, for people who have never seen one lit.' })
  const t1 = w.record('talk_m1', 'A version to say aloud', { kind: 'milestone', parent: talk, due: on(25), old: 10 * DAY })
  w.task('openings', 'Write five openings', { state: 'complete', cost: 0.66, ago: 3.1 * DAY, took: 12 * MIN, by: 'conversation', record: { parent: t1 }, card: { asked: 'Five ways to begin, one paragraph each.', outcome: 'Five openings. The one that begins in the dark is the strongest.', left: 'Pick one, or none.', changed: 'A page of text' } })
  w.record('silence', 'Find where to be silent', { parent: t1, owner: 'owner', old: 9 * DAY })
  const maps = w.record('maps', 'The map room’s catalogue', { kind: 'project', state: 'accepted', old: 90 * DAY, objective: 'Every chart in the room, with where it lies.' })
  for (let i = 0; i < 7; i++) w.record(`drawer${i}`, `Drawer ${i + 1}`, { parent: maps, state: i < 6 ? 'done' : 'accepted', old: (80 - i) * DAY, touched: (40 - i) * DAY })
  const log = w.record('winter', 'The first winter’s logbook', { kind: 'project', state: 'done', old: 200 * DAY, objective: 'The handwriting made readable.' })
  for (let i = 0; i < 4; i++) w.record(`log${i}`, ['November', 'December', 'January', 'February'][i], { parent: log, state: 'done', old: 180 * DAY, touched: 120 * DAY })
  w.record('kite', 'A kite that reads the wind', { kind: 'project', state: 'abandoned', old: 150 * DAY, objective: 'It flew once.' })

  // ---- what waits for his Keep or No
  w.changed('night', [{ what: 'done', titles: ['Draw the month as one sheet'], ids: ['tsk_sheet'] }, { what: 'added to “Field guide to the shore birds”', titles: ['A page on telling young gulls apart', 'The plover'], ids: ['tsk_gulls', 'tsk_bird8'] }], 5 * HOUR)
  w.record('salt', 'Rub salt in the hinges', { from: 'ses_talk1', old: 8 * MIN })
  w.changed('now', [{ what: 'added to the Inbox', titles: ['Rub salt in the hinges'], ids: ['tsk_salt'] }], 8 * MIN)
  w.changed('noon', [{ what: 'called “Find where to be silent” now', titles: ['Silence?'], ids: ['tsk_silence'] }], 40 * MIN)
  w.record('gulls', 'A page on telling young gulls apart', { owner: 'owner', parent: b2, from: 'ses_talk3', old: 26 * HOUR })

  // ---- the Inbox: his own, and what conversations left behind
  w.record('oars', 'Varnish the oars before the frost', { parent: 'tsk_inbox', old: 1 * HOUR, touched: 1 * HOUR })
  const bell = w.record('bell', 'Find out who tunes the fog bell', { parent: 'tsk_inbox', old: 5 * DAY, due: on(6), objective: 'It has been a quarter tone flat since the summer. Someone in the village did it last time.' })
  w.record('bellask', 'Ask at the chandlery', { parent: bell, old: 5 * DAY })
  w.record('leftlist', 'List the lenses that would fit', { from: 'ses_talk2', old: 16 * DAY })
  w.record('leftprice', 'Compare what they cost to ship', { from: 'ses_talk2', owner: 'owner', old: 16 * DAY })
  w.record('leftwrite', 'Write to the two makers', { from: 'ses_talk2', old: 16 * DAY, state: 'in_progress' })
  w.record('leftread', 'Pick five books for the long evenings', { from: 'ses_talk3', owner: 'owner', old: 41 * DAY })
  for (const [i, t] of ['Measure the lamp room', 'Photograph the old wiring', 'Find the glazier’s number', 'Empty the rain gauge', 'Return the borrowed sextant', 'Label the spare fuses'].entries()) w.record(`was${i}`, t, { from: i % 2 ? 'ses_talk2' : 'ses_talk3', old: (30 + i) * DAY, touched: (12 + i) * DAY, state: i % 3 === 2 ? 'abandoned' : 'done' })

  // ---- in no project
  w.task('rope', 'Which rope for the dinghy', { state: 'complete', cost: 0.29, ago: 7 * HOUR, took: 6 * MIN, by: 'owner', card: { asked: 'Something that floats and does not mind the sun.', outcome: 'Eight-millimetre polypropylene, changed every second summer.', changed: 'Nothing: an answer' } })
  w.task('bread', 'Scale the bread for the small oven', { state: 'complete', cost: 0.12, ago: 5.2 * DAY, took: 2 * MIN, end: false, card: { outcome: 'Six hundred grams of flour, and ten minutes less.', changed: 'Nothing: an answer' } })
  w.task('letters', 'Sort the letters by year', { state: 'cancelled', cost: 0.09, ago: 6 * DAY, took: 4 * MIN, by: 'owner', ended: 'stopped by you' })
  w.record('compass', 'Ask about the compass repair', { owner: 'owner', old: 2 * DAY })
  const self = w.record('selflist', 'Self-improvement', { old: 90 * DAY })
  w.apart.push(self)
  w.record('selfitem', 'Shorten the start-up words', { parent: self, self: true, old: 4 * DAY })
  more?.(w)
  return w.done()
}

/** A big made-up graph, to time the page with: `n` items over twenty projects, every third with a task. */
export function big(n: number, now: number): Made {
  const w = new World(now)
  const projects = Array.from({ length: 20 }, (_, i) => w.record(`big${i}`, `Voyage ${i + 1}`, { kind: 'project', state: 'in_progress', objective: 'A long one.' }))
  const stones = projects.flatMap((p, i) => Array.from({ length: 5 }, (_, j) => w.record(`big${i}m${j}`, `Leg ${j + 1}`, { kind: 'milestone', parent: p, due: now + (j - 2) * 9 * DAY, state: j === 0 ? 'done' : 'accepted' })))
  for (let i = 0; i < n; i++) {
    const parent = stones[i % stones.length]
    if (i % 3 === 0) w.task(`bigt${i}`, `Sounding ${i}`, { state: i % 9 === 0 ? 'running' : 'complete', cost: 0.1, ago: i * MIN, by: 'conversation', end: i < 180, record: { parent }, card: { outcome: `Depth ${i} fathoms`, changed: 'Nothing' } })
    else w.record(`bigr${i}`, `Bearing ${i}`, { parent, state: i % 2 ? 'done' : 'accepted', old: (i % 50) * DAY })
  }
  return w.done()
}

// The simple Ops page's work set, as one pure function (GitHub issue 17): the Operations page's own steps (`queueOf`,
// `boardRows`, `columnsOf`, `allCounters`, `spendToday`) over what the page has read, and nothing of its own but the
// lists' order and the places. `test/simple-ops-parity.test.ts` runs it and the Ship's pipeline over the
// same fixtures and holds that every number here is the Ship's. Pure: `npm test` runs it.
import type { ConfirmRequest, PlaceSaid, SessionInfo, Shelf, TaskInfo, TaskRecord, WorkView } from '../../protocol.gen/index.ts'
import { allCounters, boardRows, byFamily, columnsOf, rowGroups, spendToday, toReview, unaskedCards, type AllCounters, type BoardColumns, type OpsRow, type RowGroup } from '../../ops/board.ts'
import { families, walked } from '../../ops/family.ts'
import { queueOf, type QueueItem } from '../../ops/queue.ts'
import { waitingOf, type Needs } from '../../ops/needs.ts'
import { rowFor } from '../../ops/sections.ts'
import { folds, shelfOfPanel, tasksOf } from '../../lib/panel.ts'
import { DRAWERS as ALL } from '../../lib/shelf.ts'
import { rankOf } from '../../lib/plans.ts'

/** The drawers of this page: every one but his quiet conversations, which the places stand for. */
export const DRAWERS: readonly Shelf[] = ALL.filter((d) => d !== 'quiet')

export interface WorkSetInput {
  views: readonly WorkView[]
  tasks: readonly TaskInfo[]
  sessions: readonly SessionInfo[]
  records: readonly TaskRecord[]
  /** Where each planned record is listed (`task.list`'s `shelves`). */
  shelves?: Readonly<Record<string, Shelf | undefined>>
  /** The daemon's one order of what is open (`task.list`'s `next`). */
  next?: readonly string[]
  /** What waits for him, by the daemon's one list (`task.list`'s `needs`). */
  needs?: Needs
  confirms: readonly ConfirmRequest[]
  /** Where he and Theseus talk (`place.list`). */
  places?: readonly PlaceSaid[]
  /** The ledger's rows, for today's spend. */
  history: ReadonlyArray<{ kind: string; at_unix_ms: number; session_id?: string | null; data?: unknown }>
  now: number
}

export interface WorkSet {
  queue: QueueItem[]
  rows: OpsRow[]
  cols: BoardColumns
  counts: AllCounters
  spendUsd: number
  /** Cards that wait on the owner with no ask to answer, listed after the asks. */
  waiting: OpsRow[]
  /** In flight: what runs or waits on its own work, whose the owner's or a person's. A job, or a step an agent already
   *  counts, is working too, and is one click inside the card that carries it. */
  flight: OpsRow[]
  /** A job of a turn that has ended, whose card is not in flight: listed after `flight`, so it is not out of reach. */
  loose: OpsRow[]
  /** Planned and not started: the steps no one has begun, those under running work first. */
  next: OpsRow[]
  /** What is on the clock, the soonest first, and what is held. */
  scheduled: OpsRow[]
  paused: OpsRow[]
  /** Where he and Theseus talk, the one spoken in last first. */
  places: readonly PlaceSaid[]
  /** What each drawer holds (issue 166), the newest first: pieces of work, and conversations. */
  drawers: Readonly<Partial<Record<Shelf, Drawer>>>
  /** Planned: the steps not begun, what is on the clock, what is held. */
  planned: number
  /** The panels, each a group (issue 156). */
  groups: RowGroup[]
  /** Those that live, and those that ended and wait to be reviewed. */
  liveGroups: RowGroup[]
  /** Those that ended with a failure that still asks him: drawn under it, and no line of its own. */
  needsGroups: RowGroup[]
  /** Those that wait for nothing but to be let go on: with what is paused. */
  pausedGroups: RowGroup[]
  reviewGroups: RowGroup[]
  /** What finished and he has not looked at, by the drawer it is in: the lines "n finished since you looked" counts. */
  unseen: { n: number; drawers: Shelf[]; has: (r: OpsRow) => boolean; hasGroup: (g: RowGroup) => boolean }
  /** Finished work of the owner's he has not reviewed, the newest first: one short list. */
  review: OpsRow[]
  /** What the lists show, top to bottom: the cursor `j` and `k` walk. A queue item's key, a row's id, a session's id. */
  order: string[]
}

/** One drawer's content. */
export interface Drawer { rows: OpsRow[]; sessions: SessionInfo[]; groups: RowGroup[]; /** its number: a panel is one */ n: number; /** how many of them run now */ working: number }

/** The rows a panel's group draws, top to bottom: each role's newest round, and the earlier ones that stay in sight. */
export const rolesOf = (of: readonly RowGroup[]): OpsRow[] => of.flatMap((g) => g.roles.flatMap((r) => [r.newest.row, ...r.inSight.map((t) => t.row)]))

export function workSetOf(i: WorkSetInput): WorkSet {
  const titleOf = (sid: string) => { const s = i.sessions.find((x) => x.session_id === sid); return s?.title || s?.label || sid.slice(-6) }
  const queue = queueOf({ confirms: [...i.confirms], views: [...i.views], records: [...i.records], tasks: [...i.tasks], needs: i.needs, past: false, titleOf })
  const rows = boardRows({ views: [...i.views], tasks: [...i.tasks], sessions: [...i.sessions], records: [...i.records], shelves: i.shelves, queue, now: i.now, past: false })
  const cols = columnsOf(rows, i.now)
  const spendUsd = spendToday(i.history, i.now).usd
  const counts = allCounters(rows, i.now, spendUsd)
  // What is blocked is shown with what is paused, and says what it waits for (issue 166).
  // Everything the daemon says needs him is here: an ask, or its card.
  const cards = unaskedCards(rows).filter((r) => r.shelf !== 'paused')
  const waiting = waitingOf([...cards, ...rows.filter((r) => r.shelf === 'needs_you' && r.asks === 0 && r.kind !== 'ask' && !r.panel && !cards.includes(r))], rows, queue, i.needs)
  // Each list is the daemon's own word for each row (`shelf`, issue 166): what is shown now, and what is in a drawer.
  // A task of his and its run are one line: the run while it works or waits for its time, the task where it is held. A look into
  // a task is no work of the task's own: both stand.
  const over = new Map(i.records.flatMap((x) => (x.session && x.parent ? [[x.session, x.parent] as const] : [])))
  const taskOf = (r: OpsRow) => (r.kind === 'task' ? over.get(r.sessionId ?? '') : undefined)
  const ran = new Set(rows.flatMap((r) => (r.shelf === 'in_flight' || r.shelf === 'scheduled' ? taskOf(r) ?? [] : [])))
  const held = new Set(rows.flatMap((r) => (r.shelf === 'paused' && r.kind === 'step' ? r.recordId ?? [] : [])))
  const twice = (r: OpsRow) => (r.shelf === 'paused' ? held.has(taskOf(r) ?? '') : r.kind === 'step' && (r.shelf === 'in_flight' || r.shelf === 'scheduled') && ran.has(r.recordId ?? ''))
  const on = (of: Shelf) => rows.filter((r) => r.shelf === of && !(r.record?.kind === 'project') && !twice(r))
  const flight = byFamily(on('in_flight').filter((r) => r.kind !== 'job'), rows)
  // A job of a turn that has ended has no card in flight to be inside, so it is listed on its own.
  const loose = on('in_flight').filter((r) => r.kind === 'job')
  // Planned and not yet started: those whose plan is in flight first (the nodes that come after the running ones in the
  // graph), then the rest in the daemon's order, else the newest first.
  const inFlight = new Set(cols.working.map((r) => r.id))
  const after = (r: OpsRow) => (r.carrier && inFlight.has(r.carrier)) || (r.parent && inFlight.has(rowFor(rows, r.parent)?.id ?? '')) ? 0 : 1
  const rank = rankOf(i.next)
  const next = on('open').sort((a, b) => after(a) - after(b) || rank(a.record?.id ?? '') - rank(b.record?.id ?? '') || b.activityMs - a.activityMs || (a.id < b.id ? -1 : 1))
  const due = (r: OpsRow) => r.dueMs ?? r.record?.due_at_ms ?? Infinity
  const scheduled = on('scheduled').sort((a, b) => due(a) - due(b) || (a.id < b.id ? -1 : 1))
  const groups = rowGroups(rows, i.views)
  const member = new Set(groups.flatMap((g) => tasksOf(g).map((t) => t.row)))
  const alone = (r: OpsRow) => !member.has(r)
  const some = (g: RowGroup, is: (r: OpsRow) => boolean) => tasksOf(g).some((t) => is(t.row))
  const paused = on('paused').filter(alone)
  const byLast = (a: SessionInfo, b: SessionInfo) => b.last_active_ms - a.last_active_ms || (a.session_id < b.session_id ? -1 : 1)
  const talks = i.sessions.filter((x) => x.kind === 'conversation')
  const review = [...cols.done, ...cols.older].filter((r) => toReview(r, i.now) && r.shelf !== 'agents')
  const place = (g: RowGroup) => shelfOfPanel(g, (t) => t.row.shelf)
  // One that ended with a failure he has not dismissed is no work under way: it stands with its failure.
  const needsGroups = groups.filter((g) => place(g) === 'needs_you' && !!g.ended && g.works.length === 0)
  const liveGroups = groups.filter((g) => !folds(g) && (place(g) === 'in_flight' || place(g) === 'needs_you') && !needsGroups.includes(g) && some(g, (r) => r.clearedMs == null))
  const pausedGroups = groups.filter((g) => place(g) === 'paused')
  const planned = next.length + scheduled.length + pausedGroups.length + paused.length
  const reviewGroups = groups.filter((g) => folds(g) && some(g, (r) => review.includes(r)))
  const drawers = Object.fromEntries(DRAWERS.map((d) => [d, drawerOf(d, { rows: on(d).filter(alone), talks: talks.filter((x) => x.shelf === d).sort(byLast), groups: groups.filter((g) => place(g) === d) })]))
  const fresh = new Set(review.filter(alone))
  const freshGroups = new Set(reviewGroups)
  const unseen = { n: fresh.size + freshGroups.size, drawers: DRAWERS.filter((d) => [...fresh].some((r) => r.shelf === d) || reviewGroups.some((g) => place(g) === d)), has: (r: OpsRow) => fresh.has(r), hasGroup: (g: RowGroup) => freshGroups.has(g) }
  const w = { queue, rows, cols, counts, spendUsd, waiting, flight: flight.filter((r) => alone(r)), loose, next, scheduled, paused, places: i.places ?? [], planned, drawers, groups, needsGroups, liveGroups, pausedGroups, reviewGroups, review, unseen }
  return { ...w, order: orderOf(w, []) }
}

const RUNS = new Set(['running', 'queued'])
function drawerOf(d: Shelf, of: { rows: OpsRow[]; talks: SessionInfo[]; groups: RowGroup[] }): Drawer {
  // A conversation is `session.list`'s, once: the board's own row of it is left out.
  const rows = of.rows.filter((r) => r.kind !== 'conversation').sort((a, b) => (b.endedMs ?? b.activityMs) - (a.endedMs ?? a.activityMs) || (a.id < b.id ? -1 : 1))
  const working = rows.filter((r) => r.bucket === 'working').length + of.groups.filter((g) => !folds(g)).length + of.talks.filter((x) => RUNS.has(x.execution_state ?? '')).length
  return { rows, sessions: of.talks, groups: of.groups, n: rows.length + of.talks.length + of.groups.length, working: d === 'agents' ? working : 0 }
}

/** What the page draws, top to bottom: what waits for him and the places always, then what is shown now, or the drawers that
 *  are open. Where the places have a column of their own (`apart`), it comes after the lists. */
export function orderOf(w: Omit<WorkSet, 'order'>, open: readonly Shelf[], apart = false): string[] {
  const needs = [...w.queue.map((q) => q.key), ...w.waiting.map((r) => r.id), ...rolesOf(w.needsGroups).map((r) => r.id)]
  const places = w.places.map((p) => p.session)
  // A place at work stands in a list too: the keys meet it once.
  const whole = (lists: string[]) => [...new Set(apart ? [...needs, ...lists, ...places] : [...needs, ...places, ...lists])]
  const ids = (rs: readonly OpsRow[]) => rs.map((r) => r.id)
  if (open.length) return whole(open.flatMap((d) => { const x = w.drawers[d]; if (!x) return []; const first = <T>(of: readonly T[], is: (t: T) => boolean) => [of.filter(is), of.filter((t) => !is(t))]; const [ng, og] = first(x.groups, w.unseen.hasGroup); const [nr, or] = first(x.rows, w.unseen.has); return [...ids(rolesOf(ng)), ...ids(nr), ...ids(rolesOf(og)), ...ids(or), ...x.sessions.map((s) => s.session_id)] }))
  return whole(ids([...rolesOf(w.liveGroups), ...walked(families([...w.flight, ...w.loose], w.rows)), ...w.next, ...w.scheduled, ...rolesOf(w.pausedGroups), ...w.paused]))
}

/** What an address's `sel` names: a queue item, else a row of the work set, else a conversation. */
export function selectedOf(w: WorkSet, sessions: readonly SessionInfo[], sel: string | null): { item?: QueueItem; row?: OpsRow; session?: SessionInfo } {
  const item = sel ? w.queue.find((q) => q.key === sel) : undefined
  if (item) return { item }
  const row = rowFor(w.rows, sel)
  if (row) return { row }
  return { session: sel ? sessions.find((x) => x.session_id === sel) : undefined }
}

/** What is open when the address names nothing: the first that waits, else the newest work in flight, else the
 *  place last spoken in. */
export const defaultSel = (w: WorkSet): string | null => w.queue[0]?.key ?? w.waiting[0]?.id ?? w.flight[0]?.id ?? w.loose[0]?.id ?? w.places[0]?.session ?? null

/** The entry `by` places on from `at` in the order the lists show (`j` is 1, `k` is -1), stopping at either end; from
 *  nothing, the first or the last. */
export function stepBy(order: readonly string[], at: string | null, by: 1 | -1): string | null {
  if (order.length === 0) return null
  const i = at == null ? -1 : order.indexOf(at)
  if (i < 0) return order[by > 0 ? 0 : order.length - 1]
  return order[Math.max(0, Math.min(order.length - 1, i + by))]
}

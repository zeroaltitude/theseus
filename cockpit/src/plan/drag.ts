// A task taken in the hand (GitHub issue 157): what may be taken, where it can go, what a drop there says and what it
// sends. A drop is the act a button sends: a move, or a place in his own order. Pure: test/plan-drag.test.ts; the
// hand itself is `Drag.tsx`.
import type { PlanAct, TaskRecord } from '../protocol.gen/index.ts'
import { INBOX, isEnded, offersOf, placeOf, tops, type Target } from '../lib/plans.ts'

/** Where the pointer is, as the page marks it: onto a place or a task, or between two lines. */
export interface Spot { kind: 'into' | 'before' | 'after'; id: string }

/** What a drop does, in the words shown while he holds it, and the act, with every record it was decided by as the page
 *  showed it (what he holds, where it goes, and all above that): the daemon refuses it where one has changed. Or why it does
 *  nothing (`no` empty: he is where he began, and nothing is said). */
export type Drop = { act: PlanAct; words: string; seen: readonly TaskRecord[] } | { no: string }

export type Records = ReadonlyMap<string, TaskRecord>

/** The deepest a task hangs: the daemon's limit (`project/acts.rs`). */
export const DEEPEST = 8

/** What the daemon counts as his: it says how each such task stands (`TaskListResult.stages`), and of nothing else. */
export type His = Readonly<Record<string, unknown>>
/** A task that can be taken: his, open, no run, no project and no milestone. */
export const canTake = (r: TaskRecord | undefined, his: His): r is TaskRecord => !!r && r.id in his && offersOf(r).includes('move')

/** What a task is right under: the record over it, else the Inbox. */
export const overOf = (r: Pick<TaskRecord, 'parent'>, by: Records): string => (r.parent && by.has(r.parent) ? r.parent : INBOX)

/** Whether `id` is one of `held`, or hangs under one. */
function inside(id: string, held: readonly TaskRecord[], by: Records): boolean {
  const ids = new Set(held.map((r) => r.id))
  for (let at = by.get(id), i = 0; at && i < 64; at = at.parent ? by.get(at.parent) : undefined, i++) if (ids.has(at.id)) return true
  return false
}

/** `id` and everything it hangs under. */
export function above(id: string, by: Records): TaskRecord[] {
  const out: TaskRecord[] = []
  for (let at = by.get(id); at && out.length < 64 && !out.includes(at); at = at.parent ? by.get(at.parent) : undefined) out.push(at)
  return out
}

/** Whether `r`, and all that it is drawn under in `drawn`, is as `known` has it now: what a drop there says is then what it does. */
export function sameWay(r: TaskRecord, drawn: Records, known: Records): boolean {
  const way = above(r.id, drawn)
  return !known.has(r.id) || (way.length ? way : [r]).every((x) => known.get(x.id)?.version === x.version)
}

/** How many tasks stand over what hangs under `id`: none in a project, under a milestone and in the Inbox. */
function depthUnder(id: string, by: Records): number {
  let n = 0
  for (let at = by.get(id), i = 0; at && i < 64; at = at.parent ? by.get(at.parent) : undefined, i++) if ((at.kind ?? 'item') === 'item') n++
  return n
}

/** How deep what hangs under it goes, itself counted. */
function heightOf(r: TaskRecord, by: Records): number {
  const under = [...by.values()].filter((x) => x.parent === r.id && !x.session && !isEnded(x))
  return 1 + Math.max(0, ...under.map((x) => heightOf(x, by)))
}

const quoted = (r: TaskRecord) => `“${r.title}”`
const called = (held: readonly TaskRecord[]) => (held.length === 1 ? quoted(held[0]) : `${held.length} tasks`)

/** What letting go of `chosen` at `spot` does. */
export function dropOn(chosen: readonly TaskRecord[], spot: Spot, by: Records, his: His): Drop {
  const held = tops(chosen, [...by.values()])
  if (!held.length) return { no: '' }
  const at = by.get(spot.id)
  if (spot.id !== INBOX && !at) return { no: 'that is not here any more' }
  if (at && (at.session || isEnded(at))) return { no: at.session ? 'a run holds no tasks of yours' : 'it has ended' }
  if (at && (at.kind ?? 'item') === 'item' && !(at.id in his)) return { no: 'that is an agent’s own list' }
  if (inside(spot.id, held, by)) return { no: held.some((r) => r.id === spot.id) ? '' : 'it hangs under what you hold' }
  // One that he chose under another goes with it, for as long as it still hangs there: the way from each to the top one.
  const ways = chosen.flatMap((r) => { const up = above(r.id, by); return up.slice(0, up.findIndex((x) => held.some((h) => h.id === x.id)) + 1) })
  const seen = [...new Set([...held, ...ways, ...above(spot.id, by)])]
  const deep = (over: string) => depthUnder(over, by) + Math.max(...held.map((r) => heightOf(r, by))) > DEEPEST
  if (spot.kind === 'into') {
    if (held.every((r) => overOf(r, by) === spot.id)) return { no: 'it is there already' }
    if (deep(spot.id)) return { no: `tasks hang at most ${DEEPEST} deep` }
    const words = at && (at.kind ?? 'item') === 'item' ? `under ${quoted(at)}` : `into ${placeOf(spot.id, by).words}`
    return { act: { do: 'move', ids: held.map((r) => r.id), to: spot.id === INBOX ? 'inbox' : spot.id }, words, seen }
  }
  // Between two lines: his own order. The daemon puts it into what that line is in, so one act both moves and places it.
  if (!at || (at.kind ?? 'item') !== 'item') return { no: 'an order is among tasks' }
  if (held.length > 1) return { no: 'one task at a time is put in order' }
  if (deep(overOf(at, by))) return { no: `tasks hang at most ${DEEPEST} deep` }
  return { act: orderAct(held[0].id, spot.kind, at.id), words: `${spot.kind} ${quoted(at)}`, seen }
}

export const orderAct = (id: string, side: 'before' | 'after', of: string): PlanAct => ({ do: 'order', id, [side]: of }) as unknown as PlanAct

/** What the open tasks beside `r` are, in the order the page draws them: those right under the same thing. `next` is the
 *  daemon's order of everything (`TaskListResult.next`); one it does not name goes last, as it stands in the list. */
export function besides(r: TaskRecord, by: Records, next: readonly string[], his: His): TaskRecord[] {
  const at = new Map(next.map((id, i) => [id, i]))
  const over = overOf(r, by)
  return [...by.values()].filter((x) => canTake(x, his) && overOf(x, by) === over).sort((a, b) => (at.get(a.id) ?? Infinity) - (at.get(b.id) ?? Infinity) || 0)
}

export type Step = 'earlier' | 'later' | 'first'
/** The act that moves a task one place among those beside it, or to their head, with what it was decided by; null where it
 *  stands there already. */
export function stepAct(r: TaskRecord, step: Step, by: Records, next: readonly string[], his: His): { act: PlanAct; seen: TaskRecord[] } | null {
  const list = besides(r, by, next, his)
  const i = list.findIndex((x) => x.id === r.id)
  if (i < 0) return null
  const to = step === 'first' ? (i > 0 ? list[0] : undefined) : list[step === 'earlier' ? i - 1 : i + 1]
  return to ? { act: orderAct(r.id, step === 'later' ? 'after' : 'before', to.id), seen: [r, ...above(to.id, by)] } : null
}

/** Which part of a line the pointer is over: its edges put a task beside it, its middle under it. `edges`: whether the
 *  page draws that list in his order, so that beside means something. */
export function partOf(y: number, top: number, height: number, edges = true): 'before' | 'into' | 'after' {
  const at = height > 0 ? (y - top) / height : 0.5
  if (!edges) return 'into'
  return at < 0.28 ? 'before' : at > 0.72 ? 'after' : 'into'
}

/** What a held task is offered where no place is in sight: the Inbox, the open projects, and the milestones of the one that
 *  is looked at. */
export interface Offered { id: string; title: string; kind: 'inbox' | 'project' | 'milestone' }
export function offered(held: readonly TaskRecord[], projects: readonly { id: string; title: string; state: string }[], by: Records, looked: string | null, his: His): Offered[] {
  const out: Offered[] = [{ id: INBOX, title: 'Inbox', kind: 'inbox' }]
  for (const p of projects.filter((x) => !isEnded(x))) {
    out.push({ id: p.id, title: p.title, kind: 'project' })
    if (p.id === looked) for (const m of [...by.values()].filter((x) => x.kind === 'milestone' && x.parent === p.id && !isEnded(x)).sort((a, b) => (a.due_at_ms ?? Infinity) - (b.due_at_ms ?? Infinity))) out.push({ id: m.id, title: m.title, kind: 'milestone' })
  }
  return out.filter((o) => 'act' in dropOn(held, { kind: 'into', id: o.id }, by, his))
}

/** The tasks that have these words and that `moved` can hang under, by the rule of a drop: the few best, those that begin so first. */
export function tasksToGoUnder(moved: readonly TaskRecord[], records: readonly TaskRecord[], his: His, words: string, most = 6): Target[] {
  const by = new Map(records.map((r) => [r.id, r]))
  const found = records.filter((r) => canTake(r, his) && r.title.toLowerCase().includes(words))
  found.sort((a, b) => Number(b.title.toLowerCase().startsWith(words)) - Number(a.title.toLowerCase().startsWith(words)))
  const goes = found.filter((r) => 'act' in dropOn(moved, { kind: 'into', id: r.id }, by, his))
  return goes.slice(0, most).map((r) => ({ id: r.id, title: r.title, kind: 'task', of: placeOf(overOf(r, by), by).words, here: false }))
}

export const heldWords = called

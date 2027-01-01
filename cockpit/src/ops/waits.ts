// What waits for him, the same on every page (build 318): the daemon's one list (`task.list`'s `needs`), and nothing that a page
// worked out for itself. The badge counts it, Ops and Work list it, and each entry is answered where it is shown. Pure:
// test/waits.test.ts.
import type { ConfirmRequest, NeedsReason, TaskRecord, WorkView } from '@protocol'
import { idsOfItem, type Needs } from './needs.ts'
import type { QueueItem } from './queue.ts'

/** The ids of all that is counted as waiting: what the daemon lists but its failures, and a question that came since that list
 *  was read. From a daemon that sends no list, the questions alone. */
export const waitingIds = (needs: Needs, confirms: ReadonlyArray<Pick<ConfirmRequest, 'correlation_id'>>): string[] =>
  [...new Set([...confirms.map((c) => c.correlation_id), ...Object.keys(needs ?? {}).filter((id) => !needs?.[id].failed)])]

/** One thing that waits: a question or a failure (`item`), other work that failed (`view`), or a task of his that asks. */
export interface Wait {
  id: string
  /** What the address calls it: an item's key, else its id. */
  key: string
  since: number
  need?: NeedsReason
  item?: QueueItem
  view?: WorkView
  /** The task it is, or is about: the task a change is to, a run's own. */
  record?: TaskRecord
}

/** How many of them are counted: a failure is listed and is not one. */
export const owedOf = (waits: readonly Wait[]): number => waits.filter((w) => !w.need?.failed).length

const recordOf = (i: QueueItem, by: ReadonlyMap<string, TaskRecord>, runs: ReadonlyMap<string, TaskRecord>): TaskRecord | undefined => {
  const named = i.confirm?.change?.task
  return (named ? by.get(named) : undefined) ?? i.proposal?.record ?? (i.sessionId ? runs.get(i.sessionId) : undefined)
}

/** Every one of them, the longest first; `queue` is what `queueOf` made of the same list. */
export function waitsOf(needs: Needs, queue: readonly QueueItem[], records: readonly TaskRecord[], views: readonly WorkView[] = []): Wait[] {
  const by = new Map(records.map((r) => [r.id, r]))
  const runs = new Map(records.flatMap((r) => (r.session ? [[r.session, r] as const] : [])))
  const out: Wait[] = queue.map((i) => {
    const ids = idsOfItem(i)
    const id = ids.find((x) => needs?.[x]) ?? ids[0] ?? i.key
    return { id, key: i.key, since: i.since, need: needs?.[id], item: i, record: recordOf(i, by, runs) }
  })
  const told = new Set(queue.flatMap(idsOfItem))
  const seen = new Map(views.map((v) => [v.id, v]))
  for (const [id, need] of Object.entries(needs ?? {})) {
    if (told.has(id)) continue
    const [record, view] = [by.get(id), seen.get(id)]
    if (record || view) out.push({ id, key: id, since: view?.attention.since_ms ?? record!.updated_at_ms, need, record, view })
  }
  return out.sort((a, b) => a.since - b.since || (a.key < b.key ? -1 : 1))
}

/** What asks about the entry `id`: a record's or a run's. */
export const asksOf = (waits: readonly Wait[], record: string | undefined, session: string | undefined): Wait[] =>
  waits.filter((w) => w.item && ((!!record && w.record?.id === record) || (!!session && w.item.sessionId === session)))

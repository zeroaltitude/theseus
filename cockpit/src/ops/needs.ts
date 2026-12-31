// Why each row under "Needs you" is there, and what Theseus suggests: the daemon's one answer (`task.list`'s `needs`,
// `theseus_protocol::needs_reason`), found for a queue item or a card. Pure: `npm test` runs it (test/ops-needs.test.ts).
// Nothing is worked out here.
import type { NeedsAct, NeedsReason, OwnEnd, PlanAct, StageOffer, TaskListResult, TaskRecord } from '@protocol'
import type { OpsRow } from './board.ts'
import type { QueueItem } from './queue.ts'

export type Needs = TaskListResult['needs']

const first = (needs: Needs, ids: ReadonlyArray<string | null | undefined>): NeedsReason | undefined => {
  for (const id of ids) if (id && needs?.[id]) return needs[id]
  return undefined
}

/** An item's: by its question, its proposal's card or its failed run. Never by its session, which may have another. */
export const needOfItem = (needs: Needs, i: QueueItem): NeedsReason | undefined => first(needs, idsOfItem(i))
const known = (ids: ReadonlyArray<string | null | undefined>): string[] => ids.filter((x): x is string => !!x)
/** Why each thing that is opened stands as it does: what waits for him, and what the self loop holds, which waits for nobody. */
export const whysOf = (tl: { needs?: Needs; held?: Needs } | undefined): Needs | undefined => (tl?.held ? { ...tl.held, ...tl.needs } : tl?.needs)
/** The ids an item is told by. */
export const idsOfItem = (i: QueueItem): string[] => known([i.confirm?.correlation_id, i.proposal?.record.proposal?.card, i.view?.question?.id, i.view?.id, i.execution?.execution_id, i.task?.execution_id])
const idsOfRow = (r: OpsRow): string[] => known([r.recordId, r.record?.id, r.view?.id, r.task?.info?.execution_id, r.id])

/** A card's: by its record or its run. */
export const needOfRow = (needs: Needs, r: OpsRow): NeedsReason | undefined => first(needs, idsOfRow(r))

/** The answers a task's own buttons give (`TaskActs`); the others are one call each (`callOf`). */
export const OF_TASK: Readonly<Partial<Record<NeedsAct, StageOffer | 'edit'>>> = { start: 'start', look: 'look', done: 'done', drop: 'drop', edit: 'edit' }

/** Done or Won't do on an item of Theseus's own list, as he sees it. Only what draws the words of that press (`p.does`,
 *  which say that there is no Undo) may send it. */
export const ownAct = (r: Pick<TaskRecord, 'id' | 'version'>, how: OwnEnd): PlanAct => ({ do: 'own_settle', id: r.id, how, version: r.version, no_undo_shown: true })

/** What a press is about: a record at the version he sees, or a run. */
export interface Of { record?: string; version?: number; run?: string; name?: string }

/** What a press sends, for the acts that are one call: about the record `record`, or the run `run`. Null where there is
 *  nothing to send it about, and then no button is drawn. */
export function callOf(act: NeedsAct, of: Of): { method: string; params: Record<string, unknown>; ask?: string } | null {
  switch (act) {
    // The item as he sees it, and only while it is set aside: the retry behind it would also open a held join again.
    case 'bring_back': return of.record && of.version != null ? { method: 'self.retry', params: { item: of.record, bring_back: true, version: of.version } } : null
    case 'dismiss': return of.run ? { method: 'execution.dismiss', params: { execution_id: of.run } } : null
    case 'retry': return of.run ? { method: 'task.retry', params: { execution_id: of.run }, ask: `Try ${of.name ?? 'it'} again? A new task starts from its brief.` } : null
    default: return null
  }
}

/** The cards that wait with no ask to answer: of `cards`, those the daemon says wait (`task.list`'s `needs`), and of the other
 *  rows any that it says waits and that no item names, so that nothing it names is left out. Without that list,
 *  `cards` as they are. */
export function waitingOf(cards: readonly OpsRow[], rows: readonly OpsRow[], queue: readonly QueueItem[], needs: Needs): OpsRow[] {
  if (!needs) return [...cards]
  const told = new Set(queue.flatMap(idsOfItem))
  const waits = (r: OpsRow) => idsOfRow(r).some((id) => needs[id] && !told.has(id))
  return [...cards.filter(waits), ...rows.filter((r) => !cards.includes(r) && !r.panel && r.kind !== 'ask' && waits(r))]
}

/** The run an item or a card is about. */
export const runOfItem = (i: QueueItem): string | undefined => i.view?.id ?? i.execution?.execution_id ?? i.task?.execution_id
export const runOfRow = (r: OpsRow): string | undefined => r.view?.id ?? r.task?.info?.execution_id

/** The suggestion in as few words as a row has room for: its button's word, else its first sentence. */
export const shortSuggest = (n: NeedsReason): string => n.press?.word ?? n.suggest.split(/(?<=[.!?])\s/, 1)[0]

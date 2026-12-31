// The needs-you queue (theseus-jid7t.3): one list of everything waiting on the owner, the longest waiting first (the
// TUI's tab order), each item answered in place. Pure: `npm test` runs it (test/ops-queue.test.ts). The page passes in
// what it already holds: `confirm.list`'s questions, the work board's views and the task records.
//
// - A tool approval, a budget ask and a task change are `confirm.list`'s; each is one card, answered by `work.answer`.
// - A task change proposed and not yet in the list (its record's `proposal`) is a change too, by its card's id.
// - A question with choices is the board's `question` view (`kind: ask`); an approval's question view is the same
//   question as its confirm, so it is not listed twice.
// - A failure is a task's or conversation's view that failed and still asks for someone (`execution.dismiss` clears
//   it): retry, dismiss or open. Under the time machine it is an execution that ended failed, blocked or out of budget.
// The cursor is an item's key, never an index: a new item slides in where its age puts it and the cursor stays on the
// item it was on (`keepCursor`).
import { usd } from '../lib/figures.ts'
import type { ConfirmRequest, ExecutionInfo, TaskInfo, TaskRecord, WorkView } from '@protocol'
import { deadlineOf } from '../lib/heldquestion.ts'
import { fullName } from '../lib/panel.ts'
import { isFailure } from './state.ts'

export type ItemKind = 'approval' | 'budget' | 'change' | 'question' | 'failure'

export interface QueueItem {
  key: string
  kind: ItemKind
  /** When it came to need the owner: the queue's order, longest first. */
  since: number
  /** The verb and what it does, in a phrase. */
  title: string
  /** Whose it is: the session or task it belongs to. */
  owner: string
  sessionId?: string
  /** When a question that expires does (epoch ms). None for a held call: its `expires_at_ms` is its first notice's time, not a deadline (`deadlineOf`, theseus-lrc3m). */
  expiresAt?: number
  confirm?: ConfirmRequest
  view?: WorkView
  execution?: ExecutionInfo
  proposal?: { record: TaskRecord }
  /** The failed task, where the board holds no view of it. */
  task?: TaskInfo
}

export interface QueueInput {
  confirms: readonly ConfirmRequest[]
  views: readonly WorkView[]
  records?: readonly TaskRecord[]
  /** `task.list`'s tasks: a failure the board holds no view of is still one to dismiss (issue 155). */
  tasks?: readonly TaskInfo[]
  /** What waits for him, by the daemon's one list (`task.list`'s `needs`): a failure and a
   *  question of the board's that it does not name wait no more. Absent (the past, an unread list), nothing is left out. */
  needs?: Readonly<Record<string, unknown>>
  /** Under the time machine: the executions as they stood (the board holds no views then). */
  executions?: readonly ExecutionInfo[]
  /** The time machine shows the past (`world != null`). Absent, it is guessed from the views, as before the page passed it. */
  past?: boolean
  /** A session's title, for the owner column. */
  titleOf?: (sessionId: string) => string
}

const FAILED_EXEC = ['failed', 'blocked', 'budget_exhausted']

/** A settings question (a change, an undo, a server, a restart, an install) carries the daemon's own whole words as
 *  `plain.detail`. It is answered only on its whole card: no compact approve, no bulk approve, for a yes is never
 *  taken under a line of its summary. */
export const settingsQuestion = (c?: Pick<ConfirmRequest, 'plain'> | null): boolean => !!c?.plain?.detail

/** Theseus's own card about a change or a report: theseus-protocol's `OWN_CARD`. */
const OWN_CARD = 'self.contribute.ack'

/** Answered on its whole card and nowhere else: a settings question, and a card of Theseus's own whose numbered answers say something
 *  in public or move main (issue 180), also where only the board's view of it is known. An `owner_ask` is answered anywhere. */
export const wholeCardOnly = (i: Pick<QueueItem, 'confirm' | 'view'>): boolean =>
  settingsQuestion(i.confirm) || i.confirm?.tool === OWN_CARD || i.view?.question?.tool === OWN_CARD

/** The words a settings question is drawn with: the change in one line, and the daemon's card whole, never cut. */
export const settingsWords = (c?: Pick<ConfirmRequest, 'plain'> | null): { what: string; detail: string } | null =>
  c?.plain?.detail ? { what: c.plain.what, detail: c.plain.detail } : null

function confirmKind(c: ConfirmRequest): ItemKind {
  return c.budget ? 'budget' : c.change ? 'change' : 'approval'
}

/** Every item waiting on the owner, longest first; on a tie, by key, so the order is the same on every read. */
export function queueOf(q: QueueInput): QueueItem[] {
  const title = q.titleOf ?? ((s: string) => s.slice(-6))
  const out: QueueItem[] = []
  const waits = (id: string) => !q.needs || !!q.needs[id]
  const asked = new Set<string>()
  // An `owner_ask` is in the list too: its board view carries the choices, and it is a question, not an approval.
  const choosing = new Map(q.views.flatMap((v) => (v.kind === 'question' && v.question?.kind === 'ask' ? [[v.question.id, v] as const] : [])))
  for (const c of q.confirms) {
    asked.add(c.correlation_id)
    const ask = choosing.get(c.correlation_id)
    const kind = ask ? 'question' : confirmKind(c)
    out.push({
      key: `q:${c.correlation_id}`, kind, since: c.requested_at_ms, owner: c.task ? `task ${c.task.title ?? c.task.short}` : title(c.session_id),
      title: ask?.question?.prompt ?? c.plain?.what ?? (kind === 'budget' ? c.budget?.go_on_usd != null ? `Go on, up to ${usd(c.budget.go_on_usd)}` : 'Reset its spend to $0 and go on' : kind === 'change' ? 'Accept the task change' : `Approve ${c.tool}`),
      sessionId: c.session_id, expiresAt: deadlineOf(c) || undefined, confirm: c, view: ask,
    })
  }
  for (const t of q.records ?? []) {
    const p = t.proposal
    // One whose card is over has nothing to answer, whatever the record still holds.
    if (!p || asked.has(p.card) || !waits(p.card)) continue
    asked.add(p.card)
    out.push({
      key: `q:${p.card}`, kind: 'change', since: p.at_ms, owner: t.title, sessionId: t.session,
      title: p.abandon ? `Abandon ${t.title}` : p.objective != null ? 'Change its objective' : 'Change its acceptance', proposal: { record: t },
    })
  }
  for (const v of q.views) {
    if (v.kind === 'question' && v.question) {
      if (asked.has(v.question.id) || v.question.kind !== 'ask' || !waits(v.question.id)) continue
      asked.add(v.question.id)
      out.push({
        key: `q:${v.question.id}`, kind: 'question', since: v.attention.since_ms || v.question.asked_at_ms, owner: v.session_id ? title(v.session_id) : v.root,
        title: v.question.prompt, sessionId: v.session_id, expiresAt: v.question.expires_at_ms, view: v,
      })
    } else if (isFailure(v) && v.attention.level === 'needs_you' && waits(v.id)) {
      out.push({
        key: `f:${v.id}`, kind: 'failure', since: v.attention.since_ms || v.state_since_ms, owner: fullName(v) || (v.session_id ? title(v.session_id) : v.id),
        title: v.report?.reason ?? v.attention.label ?? 'it failed', sessionId: v.session_id, view: v,
      })
    }
  }
  const viewed = new Set(q.views.map((v) => v.id))
  for (const t of q.past ? [] : q.tasks ?? []) {
    if (viewed.has(t.execution_id) || !FAILED_EXEC.includes(t.state) || t.attention?.level !== 'needs_you' || !waits(t.execution_id)) continue
    out.push({
      key: `f:${t.execution_id}`, kind: 'failure', since: t.attention.since_ms || t.updated_at_ms, owner: fullName({ title: t.title ?? `task ${t.short}`, panel: t.panel }),
      title: t.ended_reason ?? t.attention.label ?? 'it failed', sessionId: t.task_id, task: t,
    })
  }
  if (q.past ?? (q.views.length === 0 && !q.tasks?.length)) {
    for (const e of q.executions ?? []) {
      if (!FAILED_EXEC.includes(e.state)) continue
      out.push({
        key: `f:${e.execution_id}`, kind: 'failure', since: e.attention?.since_ms ?? e.updated_at_ms, owner: title(e.session_id),
        title: e.ended_reason ?? e.state.replace('_', ' '), sessionId: e.session_id, execution: e,
      })
    }
  }
  return out.sort((a, b) => a.since - b.since || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0))
}

/** The ids a card may be named by that an item belongs to, most specific first: what the item is about (its question's
 *  parent, its failed execution, its proposed record, its approval's execution or task), then its session. The Board's one work set maps each item to the first card these name (theseus-odj0m);
 *  an item no card is named by is a row of its own. */
export function askKeysOf(i: QueueItem): string[] {
  // A question's view hangs from who asked it; a failure's view is the failed work itself, never what it hangs from.
  const keys = [i.kind === 'failure' ? undefined : i.view?.parent, i.proposal?.record.id, i.confirm?.task?.task_id, i.sessionId, i.view?.id, i.confirm?.execution_id, i.execution?.execution_id, i.task?.execution_id]
  return keys.filter((k): k is string => !!k)
}

/** The Needs-you list's count in its own words: asks, not cards. The counter above it counts pieces of work (Q1 A), so
 *  the two numbers never claim to be the same thing. */
export const asksWord = (n: number): string => `${n} ${n === 1 ? 'ask' : 'asks'}`

/** The cursor after the queue changed: on the item it was on while that item is there (a new item never moves it);
 *  when its item left, the one that took its place, else the last; none on an empty queue. */
export function keepCursor(before: readonly string[], after: readonly QueueItem[], cursor: string | null): string | null {
  if (!after.length) return null
  if (cursor == null) return null
  if (after.some((i) => i.key === cursor)) return cursor
  // The items that were after it, in their old order: the first still here takes its place.
  const at = before.indexOf(cursor)
  const keys = new Set(after.map((i) => i.key))
  for (const k of at < 0 ? [] : before.slice(at + 1)) if (keys.has(k)) return k
  return after[after.length - 1].key
}

/** `tab` and `⇧tab`: the next or the previous item, round the end. */
export function step(items: readonly QueueItem[], cursor: string | null, by: 1 | -1): string | null {
  if (!items.length) return null
  const i = items.findIndex((x) => x.key === cursor)
  if (i < 0) return items[by > 0 ? 0 : items.length - 1].key
  return items[(i + by + items.length) % items.length].key
}

/** The keys new since `before`: the counter pulses once when the queue rises. */
export function arrived(before: readonly string[], after: readonly QueueItem[]): string[] {
  const was = new Set(before)
  return after.filter((i) => !was.has(i.key)).map((i) => i.key)
}

/** The work.answer params of a question's numbered choice (`1`-`6`): the choice's option id, `choice:N`, counted
 *  from one on the key and from zero on the wire. Null when the question has no such choice. */
export function choiceOption(item: QueueItem, n: number): string | null {
  const choices = item.view?.question?.choices ?? []
  return n >= 1 && n <= Math.min(6, choices.length) ? `choice:${n - 1}` : null
}

/** What is due in the next three hours, soonest first: the wakes, routine runs, watches' checks and deferred starts
 *  the board holds (the calendar's events join it in a later row). */
export function comingUp(views: readonly WorkView[], now: number, within = 3 * 3_600_000): WorkView[] {
  return views.filter((v) => v.next_at_ms != null && v.next_at_ms >= now && v.next_at_ms <= now + within && !v.paused)
    .sort((a, b) => (a.next_at_ms ?? 0) - (b.next_at_ms ?? 0) || (a.id < b.id ? -1 : 1))
}

/** The item a selection names: by its key, its question, its view or its session. */
export function itemFor(items: readonly QueueItem[], sel: string | null): QueueItem | undefined {
  if (!sel) return undefined
  return items.find((i) => i.key === sel || i.key.slice(2) === sel || i.view?.id === sel)
    ?? items.find((i) => i.sessionId === sel)
}

/** The grant's key, as the TUI reads it (`GrantOffer::key`): `e` for edits and a mode, `a` for a command. */
export const grantKey = (c: Pick<ConfirmRequest, 'grant_offer'>): 'a' | 'e' | null =>
  !c.grant_offer ? null : c.grant_offer.kind === 'edits' || c.grant_offer.kind === 'mode' ? 'e' : 'a'

export type Answer =
  | { verb: 'approve' | 'grant' }
  | { verb: 'decline'; note?: string }
  /** A task's raise: its No ends the task (`noOf`). Only what says so before the press sends it. */
  | { verb: 'stop' }
  | { verb: 'choice'; n: number; note?: string }
  | { verb: 'retry' | 'dismiss' }

/** A budget question's own No, where it is not a plain decline: a task's raise is stopped, and the task ends. */
export const noOf = (i: QueueItem) => (i.confirm?.budget ? i.confirm.options?.find((o) => o.id === 'stop') : undefined)

/** One answer to an item as the one protocol call that makes it, with the question to confirm first where the page
 *  asks one; null when the item has no such answer (a retry of a conversation). Every question is `work.answer`, as every surface answers it. */
export function answerOf(i: QueueItem, a: Answer): { method: string; params: Record<string, unknown>; ask?: string } | null {
  const qid = i.confirm?.correlation_id ?? i.proposal?.record.proposal?.card ?? i.view?.question?.id
  switch (a.verb) {
    case 'approve': {
      if (!qid || i.kind === 'question' || settingsQuestion(i.confirm)) return null
      const yes = i.confirm ? (i.confirm.options?.[0]?.id ?? (i.confirm.budget ? 'reset' : i.confirm.change ? 'accept' : i.confirm.tool === 'extend.ack' ? 'ack' : 'approve')) : 'accept'
      return { method: 'work.answer', params: { question_id: qid, option: yes } }
    }
    case 'grant':
      return i.confirm?.grant_offer && !settingsQuestion(i.confirm) ? { method: 'work.answer', params: { question_id: qid, option: 'approve_grant' } } : null
    case 'decline':
      // One whose No ends the task takes no decline, from here or from a list of several.
      if (!qid || i.kind === 'question' || noOf(i)) return null
      return { method: 'work.answer', params: { question_id: qid, option: 'decline', note: a.note?.trim() || undefined } }
    case 'stop':
      return qid && noOf(i) ? { method: 'work.answer', params: { question_id: qid, option: 'stop' } } : null
    case 'choice': {
      if (wholeCardOnly(i)) return null
      const option = a.n === 0 ? 'choice:other' : choiceOption(i, a.n)
      if (!option || !qid) return null
      return { method: 'work.answer', params: { question_id: qid, option, note: a.n === 0 ? a.note?.trim() || undefined : undefined } }
    }
    case 'retry': {
      const exe = i.view?.id ?? i.execution?.execution_id ?? i.task?.execution_id
      return i.kind === 'failure' && exe && (i.view?.kind ?? i.execution?.kind ?? 'task') === 'task'
        ? { method: 'task.retry', params: { execution_id: exe }, ask: `Try ${i.owner} again? A new task starts from its brief.` } : null
    }
    case 'dismiss': {
      const exe = i.view?.id ?? i.execution?.execution_id ?? i.task?.execution_id
      return i.kind === 'failure' && exe ? { method: 'execution.dismiss', params: { execution_id: exe } } : null
    }
  }
}

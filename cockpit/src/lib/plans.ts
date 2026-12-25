// What the owner plans, acted on (GitHub issue 157, step 2): which acts a task offers, where it can go, what a proposal
// says and what to send. One call does them all, `project.act`; the daemon judges it and says what came of it, in the
// words every surface shows. What was not done by his own hand is told him (`project.changes`), with Undo.
// Pure: test/plans.test.ts.
import type { PlanAct, PlanActParams, PlanAsk, PlanChange, PlanPlace, ProjectInfo, Shelf, StageOffer, TaskListResult, TaskRecord, TaskStage } from '../protocol.gen/index.ts'

/** The word for ending a task that is not done: the daemon's one line (`theseus_protocol::plan::DROP`). */
import { DROP, OFFER_WORD } from '../protocol.gen/PlanWords.ts'
export { DROP, OFFER_WORD }

/** The parent of a task in the Inbox: no record has it (`theseus_protocol::plan::INBOX`). */
export const INBOX = 'tsk_inbox'

/** **Where a task is**: its project and the milestone or the task right over it, else the Inbox, in the words every surface
 *  uses (`theseus_protocol::plan::place`, held to the same cases); and what a press on them opens. */
export function placeOf(parent: string | null | undefined, by: ReadonlyMap<string, TaskRecord>, r?: { state: string }, shelf?: Shelf): PlanPlace {
  const over = parent ? by.get(parent) : undefined
  let top = over
  for (let i = 0; top && top.kind !== 'project' && i < 64; i++) top = top.parent ? by.get(top.parent) : undefined
  // One of his projects can be called that too.
  const name = top?.title.trim() === 'Inbox' ? 'Inbox (a project)' : top?.title
  const names = [name ?? 'Inbox', ...(over && over !== top ? [over.title] : [])]
  // What has ended is in no list of its place any more: it lies in a drawer (`PlanPlace::of`).
  const drawer = r && isEnded(r) && shelf && LIES_IN.has(shelf) ? shelf : undefined
  return { id: over?.id ?? INBOX, words: names.join(' › '), ...(drawer ? { drawer } : {}) }
}
/** The drawers of what has ended. */
const LIES_IN: ReadonlySet<Shelf> = new Set<Shelf>(['done', 'failed', 'dismissed', 'dropped'])
/** As a line says it: `in Harbour survey › Drawings`, `Inbox`; of what has ended, `from Harbour survey`, `from the Inbox`. */
export const placeWords = (p: Pick<PlanPlace, 'words' | 'drawer'>): string => {
  const inbox = /^Inbox( ›|$)/.test(p.words)
  return p.drawer ? `from ${inbox ? 'the ' : ''}${p.words}` : inbox ? p.words : `in ${p.words}`
}

/** How a task that was begun and that nobody is on stands, in words (`TaskRecord::stands`). */
export const LEFT = 'Started, nobody on it'
/** Who had it last, by session, and since when nobody has: of a task that was begun and that nobody holds now; null for any
 *  other (`TaskRecord::left`, held to the same cases). */
export function leftBy(r: Pick<TaskRecord, 'state' | 'claim' | 'evidence' | 'origin' | 'updated_at_ms'>): { session: string; at: number } | null {
  if (r.claim || (r.state !== 'in_progress' && r.state !== 'accepted')) return null
  const says = (e: { identity: string } | undefined) => e?.identity === 'let go'
  const last = r.state === 'accepted' ? r.evidence.slice(-1).find(says) : [...r.evidence].reverse().find(says)
  if (last) return { session: last.by, at: last.at_ms }
  return r.state === 'accepted' ? null : { session: r.origin.session, at: r.updated_at_ms }
}

const ENDED: ReadonlySet<string> = new Set(['done', 'failed', 'abandoned'])
export const isEnded = (r: { state: string }): boolean => ENDED.has(r.state)

/** What the owner can do to a record here. A run is none of it: its own controls are on Ops. */
export type Offer = 'done' | 'drop' | 'reopen' | 'edit' | 'move' | 'add' | 'close'

export function offersOf(r: TaskRecord): Offer[] {
  if (r.session) return []
  const project = r.kind === 'project'
  if (isEnded(r)) return project ? [] : ['reopen']
  if (project) return ['edit', 'close']
  return r.kind === 'milestone' ? ['done', 'add', 'edit', 'drop'] : ['done', 'move', 'edit', 'drop', 'add']
}

/** The answers a task's stage offers first, in the daemon's order; without one, what a task has had before. */
export const answersOf = (r: TaskRecord, stage: TaskStage | undefined): readonly StageOffer[] =>
  r.session || (r.kind ?? 'item') === 'project' ? [] : stage?.offers ?? (isEnded(r) ? [] : ['done', 'drop'])

/** What a press on an answer sends, for the ones that need nothing more. */
export const answerAct = (o: Exclude<StageOffer, 'start' | 'drop' | 'remind'>, ids: string[]): PlanAct => (o === 'look' ? helpAct(ids[0], 'look') : { do: o, ids })
/** What Theseus does about a task of his: `keep`, `look`, or `remind` with a time (`due`: at its own date). */
export const helpAct = (id: string, help: 'keep' | 'look' | 'remind', remind?: string): PlanAct => ({ do: 'edit', id, patch: { help, ...(remind ? { remind } : {}) } })
/** His answer to the question about a new task (`theseus_protocol::help::PlanAsk`), by the place of its choice. */
export const askAct = (change: string, task: string, choice: number): PlanAct => ({ do: 'answer', id: change, task, choice })
/** What is asked under what changed (`theseus_protocol::help::asked`): of one thing, or of several together. */
export function askedOf(asks: readonly PlanAsk[] | undefined): Array<{ ask: PlanAsk; question: string }> {
  const Q = { keep: 'Shall I do anything about it?', remind: 'Shall I remind you?', look: 'Shall I look into it?', do: 'Shall I do it?' } as const
  return (asks ?? []).filter((a) => !a.answered && a.choices.length > 0).map((ask) => ({ ask, question: Q[ask.choices[0].how] }))
}
export const startAct = (ids: string[], budget: number | undefined, say?: string, /** what it goes on without, where he was asked that */ without?: string): PlanAct => ({ do: 'start', ids, ...(budget ? { budget_usd: budget } : {}), ...(say?.trim() ? { say: say.trim() } : {}), ...(without ? { without } : {}) })

/** When a reminder is set for with one press, in this browser's days: this evening, tomorrow morning, Monday morning. */
export function remindTimes(now: number): Array<{ label: string; at: string }> {
  const day = (add: number, hour: number) => { const d = new Date(now); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + add, hour) }
  const monday = ((8 - new Date(now).getDay()) % 7) || 7
  const words = (d: Date) => `${dateField(d.getTime())} ${String(d.getHours()).padStart(2, '0')}:00`
  return [
    ...(new Date(now).getHours() < 17 ? [{ label: 'This evening', at: words(day(0, 18)) }] : []),
    { label: 'Tomorrow morning', at: words(day(1, 9)) },
    ...(monday > 1 ? [{ label: 'Monday morning', at: words(day(monday, 9)) }] : []),
  ]
}

/** The longest a title may be: the daemon's own limit. */
export const TITLE_MAX = 200
/** One line as the act that adds it; null for a line that says nothing, or more than a title may. */
export function addAct(to: string, line: string, milestone = false, owner?: 'owner' | 'theseus'): PlanAct | null {
  const title = line.trim()
  if (!title || [...title].length > TITLE_MAX) return null
  return { do: 'add', to, title, ...(milestone ? { milestone: true } : {}), ...(owner ? { owner } : {}) } as unknown as PlanAct
}

/** Whether a task that is nobody's is taken by Theseus itself in its turn: its project lets it. */
export function takenBy(r: TaskRecord, more: TaskListResult['more'], records: readonly TaskRecord[]): boolean {
  // The daemon leaves `kind` out for a plain task.
  if (r.owner !== 'agent' || (r.kind ?? 'item') !== 'item') return false
  const by = new Map(records.map((x) => [x.id, x]))
  let at = r.parent
  for (let i = 0; at && i < 64; i++) {
    if (more?.[at]?.takes) return true
    at = by.get(at)?.parent
  }
  return false
}

/** The call for an act: with the version of each task it names as this page shows it, so that one that has moved on
 *  refuses it. */
export function actCall(act: PlanAct, seen: readonly Pick<TaskRecord, 'id' | 'version'>[], key?: string): PlanActParams {
  const versions = Object.fromEntries(seen.map((r) => [r.id, r.version]))
  return { act, ...(seen.length ? { versions } : {}), ...(key ? { key } : {}) } as PlanActParams
}

/** The daemon's one order of what is open (`TaskListResult.next`), as a place in it: what it does not name goes last. No page
 *  sorts tasks by a rule of its own. */
export type Rank = (id: string) => number
export function rankOf(next: readonly string[] | undefined): Rank {
  const at = new Map((next ?? []).map((id, i) => [id, i]))
  return (id) => at.get(id) ?? Number.MAX_SAFE_INTEGER
}

/** `next` with what stood in `was` and is in it no more, each where it stood: right after what stood before it. A line that he
 *  has just ended stays where he sees it. */
export function keepPlaces(was: readonly string[], next: readonly string[]): string[] {
  const out = [...next]
  const has = new Set(next)
  was.forEach((id, i) => {
    if (has.has(id)) return
    let j = i - 1
    while (j >= 0 && !has.has(was[j])) j--
    out.splice(j < 0 ? 0 : out.indexOf(was[j]) + 1, 0, id)
    has.add(id)
  })
  return out
}

/** What hangs under `id` and is open, and is no run: what a drop takes with it, shown before it is asked. */
export function openParts(id: string, records: readonly TaskRecord[]): TaskRecord[] {
  const out: TaskRecord[] = []
  const walk = (at: string, deep: number) => { for (const r of records) if (r.parent === at && !r.session && !isEnded(r) && !out.includes(r) && deep < 32) { out.push(r); walk(r.id, deep + 1) } }
  walk(id, 0)
  return out
}

/** `chosen` and every open part of them: the exact list a bulk drop shows and sends. */
export function withParts(chosen: readonly TaskRecord[], records: readonly TaskRecord[]): TaskRecord[] {
  const out = new Map<string, TaskRecord>()
  for (const r of chosen) { out.set(r.id, r); for (const p of openParts(r.id, records)) out.set(p.id, p) }
  return [...out.values()]
}

/** Of the chosen, those that nothing else chosen holds: a move takes each with what hangs under it. */
export function tops(chosen: readonly TaskRecord[], records: readonly TaskRecord[]): TaskRecord[] {
  const ids = new Set(chosen.map((r) => r.id))
  const by = new Map(records.map((r) => [r.id, r]))
  return chosen.filter((r) => { for (let at = r.parent, i = 0; at && i < 64; at = by.get(at)?.parent, i++) if (ids.has(at)) return false; return true })
}

export interface Target { id: string; title: string; kind: 'inbox' | 'project' | 'milestone' | 'task'; /** its project, for a milestone; what it is in, for a task */ of?: string; here: boolean }
/** Where tasks can go: the Inbox, then each open project with its open milestones in the order of their dates. */
export function targetsOf(moved: readonly TaskRecord[], projects: readonly Pick<ProjectInfo, 'id' | 'title' | 'state'>[], records: readonly TaskRecord[]): Target[] {
  const here = (id: string) => moved.length > 0 && moved.every((r) => r.parent === id)
  const out: Target[] = [{ id: INBOX, title: 'Inbox', kind: 'inbox', here: here(INBOX) }]
  for (const p of projects) {
    if (isEnded(p)) continue
    out.push({ id: p.id, title: p.title, kind: 'project', here: here(p.id) })
    const stones = records.filter((r) => r.kind === 'milestone' && r.parent === p.id && !isEnded(r))
    for (const m of stones.sort((a, b) => (a.due_at_ms ?? Infinity) - (b.due_at_ms ?? Infinity) || a.created_at_ms - b.created_at_ms)) out.push({ id: m.id, title: m.title, kind: 'milestone', of: p.title, here: here(m.id) })
  }
  return out
}

/** What a turn of Theseus's changed, in a sentence for each kind of change (`theseus_protocol::plan::PlanChange::said`). */
export const changeSaid = (c: Pick<PlanChange, 'lines'>): string => c.lines.map(({ what, titles: t }) => {
  // The one that is a sentence's own verb (`plan::said`).
  const own = what.startsWith(DROP.past)
  if (t.length === 1) return `“${t[0]}” ${own ? '' : 'is '}${what}.`
  const named = t.slice(0, 5).map((x) => `“${x}”`)
  return `${t.length} tasks ${own ? '' : 'are '}${what}: ${[...named, ...(t.length > 5 ? [`${t.length - 5} more`] : [])].join(', ')}.`
}).join(' ')

/** What says he has seen these, as he saw them: one that has more to it by now is still news. */
export const seenCall = (l: readonly PlanChange[]): PlanAct => ({ do: 'seen', changes: Object.fromEntries(l.map((c) => [c.id, c.acts])) })
export const undoCall = (c: Pick<PlanChange, 'id' | 'acts'>): PlanAct => ({ do: 'undo', id: `${c.id}:${c.acts}` })

/** A date as a field takes it (`2026-11-03`), in this browser's days; empty for none. */
export function dateField(ms: number | undefined): string {
  if (ms == null) return ''
  const d = new Date(ms)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

export interface Draft { title: string; objective: string; acceptance: string; due: string }
export const draftOf = (r: TaskRecord): Draft => ({ title: r.title, objective: r.objective.trim() === r.title.trim() ? '' : r.objective, acceptance: r.acceptance.join('\n'), due: dateField(r.due_at_ms) })

/** What an edit changed, and nothing else: a field that was left alone is not sent. Null when nothing was. */
export function patchOf(r: TaskRecord, d: Draft): Extract<PlanAct, { do: 'edit' }>['patch'] | null {
  const was = draftOf(r)
  const p: Extract<PlanAct, { do: 'edit' }>['patch'] = {}
  if (d.title.trim() !== was.title.trim()) p.title = d.title.trim()
  if (d.objective.trim() !== was.objective.trim()) p.objective = d.objective.trim()
  if (d.acceptance.trim() !== was.acceptance.trim()) p.acceptance = linesOf(d.acceptance)
  if (d.due !== was.due) p.due = d.due || 'none'
  return Object.keys(p).length ? p : null
}
export const linesOf = (text: string): string[] => text.split('\n').map((l) => l.trim()).filter(Boolean)

/** How long a task has stood, said from a week on in the largest unit that fits: `3 weeks old`. */
export function ageWords(from: number, now: number): string {
  const days = Math.floor((now - from) / 86_400_000)
  const n = (k: number, unit: string) => `${k} ${unit}${k === 1 ? '' : 's'} old`
  if (days < 1) return 'new today'
  if (days < 14) return n(days, 'day')
  if (days < 60) return n(Math.floor(days / 7), 'week')
  return n(Math.floor(days / 30), 'month')
}

/** Text as it was written, line by line, with each web address in it apart; what ends a sentence is no part of one. */
export const linesWithLinks = (text: string): Array<Array<{ text: string; url?: string }>> => text.split('\n').filter((l) => l.trim()).map((line) => {
  const out: Array<{ text: string; url?: string }> = []
  let at = 0
  for (const m of line.matchAll(/https?:\/\/[^\s<>"'`]+/g)) {
    let url = m[0].replace(/[.,;:!?\]*]+$/, '')
    // A bracket that was opened before the address closes after it.
    while (url.endsWith(')') && !url.includes('(')) url = url.slice(0, -1).replace(/[.,;:!?]+$/, '')
    if (m.index > at) out.push({ text: line.slice(at, m.index) })
    out.push({ text: url.replace(/^https?:\/\/(www\.)?/, ''), url })
    at = m.index + url.length
  }
  if (at < line.length) out.push({ text: line.slice(at) })
  return out
})

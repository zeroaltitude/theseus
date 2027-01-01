// The simple Ops page and the Ship's Operations page read one store (GitHub issue 17, "Ops, first cut"): every number on
// the simple page is the number on the Ship's page, and an ask can be answered and a running turn steered from it.
// Both pages are React, which this runner does not render, so the proof is two halves: the pipeline each page runs
// over the SAME fixtures, compared number by number (the Ship's, written here exactly as `views/Ops.tsx` runs it), and
// the pages' sources, read as text, to hold that each page still runs what the test runs and the simple page draws the
// Ship's own pieces to answer and to steer.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { allCounters, boardRows, columnsOf, spendToday, unaskedCards } from '../src/ops/board.ts'
import { answerOf, queueOf } from '../src/ops/queue.ts'
import { composerStep } from '../src/ops/composer.ts'
import { orderOf, workSetOf, type WorkSetInput } from '../src/simple/ops/workset.ts'
import { DRAWERS } from '../src/lib/shelf.ts'
import { store } from './simple-ops-fixtures.ts'
import { view } from './ops-fixtures.ts'

const src = (f: string) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8')

/** The Ship's Operations page, step by step, as `views/Ops.tsx` runs it on the present: its queue, its rows, its
 *  columns, its counters, its spend. */
function ship(i: WorkSetInput) {
  const views = [...i.views]
  const titleOf = (sid: string) => { const s = i.sessions.find((x) => x.session_id === sid); return s?.title || s?.label || sid.slice(-6) }
  const queue = queueOf({ confirms: [...i.confirms], views, records: [...i.records], executions: undefined, past: false, titleOf })
  const rows = boardRows({ views, tasks: [...i.tasks], sessions: [...i.sessions], records: [...i.records], lines: {}, queue, now: i.now, past: false })
  const spend = spendToday(i.history, i.now)
  return { queue, rows, cols: columnsOf(rows, i.now), counts: allCounters(rows, i.now, spend.usd), waiting: unaskedCards(rows), spent: spend.usd }
}

test('the simple page’s counts are the Ship’s, number for number, on the same store', () => {
  const i = store()
  const s = ship(i)
  const w = workSetOf(i)
  assert.deepEqual(w.counts, s.counts, 'needs you, working, paused·queued, still today, done today, spent today')
  assert.equal(w.spendUsd, s.spent)
  assert.deepEqual(w.queue.map((q) => q.key), s.queue.map((q) => q.key), 'the same asks, in the same order')
  const look = (rs: typeof s.rows) => rs.map((r) => [r.id, r.bucket, r.column, r.counted, r.asks])
  assert.deepEqual(look(w.rows), look(s.rows), 'the same work set: every card, its bucket, its column, whether it counts')
  // The fixture is a real board: every number above is not zero by accident.
  assert.ok(s.counts.needs > 0 && s.counts.working > 0 && s.counts.paused > 0 && s.counts.still > 0 && s.counts.done > 0 && s.counts.spent > 0, JSON.stringify(s.counts))
})

test('each list on the simple page holds what its number says, and its number is the Ship’s counter', () => {
  const i = store()
  const s = ship(i)
  const w = workSetOf(i)
  assert.equal(w.flight.length, s.counts.working, 'in flight: the counted working cards')
  assert.equal(w.cols.scheduled.length, s.counts.still, 'on the clock: the Ship’s still-today counter')
  assert.ok(w.cols.scheduled.every((r) => w.scheduled.includes(r)), 'and the list has them, with what comes later (issue 166)')
  assert.deepEqual(w.paused.map((r) => r.id).filter((id) => !w.cols.paused.some((r) => r.id === id)), ['tsk_blk'], 'held, and what is blocked with it (issue 166)')
  assert.equal(w.cols.paused.length, s.counts.paused, 'paused: the Ship’s paused·queued counter')
  assert.equal(w.cols.done.length, s.counts.done, 'done today')
  // Needs you: the cards that wait, once each: the asks' cards, then the cards no ask names.
  const cards = new Set([...w.cols.needs.filter((r) => r.counted).map((r) => r.id)])
  assert.equal(cards.size, s.counts.needs, 'needs you: pieces of work that wait on the owner')
  assert.deepEqual(s.waiting.filter((r) => !w.waiting.some((x) => x.id === r.id)).map((r) => r.id), ['tsk_blk'])
  // Planned: the steps no one has begun, what is on the clock and what is held, each from the Ship's rows.
  assert.ok(s.rows.filter((r) => r.bucket === 'todo').every((r) => w.next.some((x) => x.id === r.id)))
  assert.equal(w.planned, w.next.length + w.scheduled.length + w.paused.length)
  assert.deepEqual(w.next.filter((r) => r.bucket !== 'todo').map((r) => r.id), ['tsk_plan'], 'steps not begun, and a plan that was begun and that no run works on')
})

test('a job is working on the Ship’s Board and is inside its card on the simple page, never a second count', () => {
  const i = store()
  const s = ship(i)
  const w = workSetOf(i)
  const jobs = s.cols.working.filter((r) => r.kind === 'job')
  assert.ok(jobs.length >= 2, 'the fixture has running jobs')
  assert.ok(jobs.every((r) => !r.counted), 'the Ship’s counter leaves a job out')
  assert.ok(w.flight.every((r) => r.kind !== 'job'), 'so does the simple list')
  assert.equal(s.cols.working.length - jobs.length, w.flight.length + s.cols.working.filter((r) => r.kind !== 'job' && !r.counted).length)
})

test('a running job whose conversation is at rest is listed on its own: the counter is the Ship’s, and nothing the Board shows under Working is out of reach', () => {
  const i = store()
  // The daemon lists a job on its own once its turn is over.
  const bg: WorkSetInput = { ...i, views: [...i.views, view('act_bg', 'job', 'running', { session_id: 'ses_rest', title: 'a long build', shelf: 'in_flight' })] }
  const s = ship(bg)
  const w = workSetOf(bg)
  assert.deepEqual(w.counts, s.counts, 'the job is no second count')
  assert.ok(s.cols.working.some((r) => r.id === 'act_bg'), 'the Ship’s Board shows it under Working')
  assert.deepEqual(w.loose.map((r) => r.id), ['act_bg'], 'only the job whose card is not in flight')
  assert.ok(w.order.includes('act_bg'), 'j and k reach it, and Details can stop it')
  assert.ok(!w.flight.some((r) => r.id === 'act_bg'), 'the counted list is still the counter')
  assert.ok(w.loose.every((r) => !r.counted), 'what is loose is what no counter counts')
  // The same job under a conversation in flight stays inside its card.
  assert.ok(!workSetOf(i).loose.some((r) => r.id === 'act_j2'), 'a job under running work is one click inside it')
})

test('the order j and k walk is every entry of every list once, top to bottom', () => {
  const w = workSetOf(store())
  assert.equal(new Set(w.order).size, w.order.length, 'no entry twice')
  const shown = [...w.queue.map((q) => q.key), ...w.waiting.map((r) => r.id), ...w.flight.map((r) => r.id), ...w.loose.map((r) => r.id), ...w.next.map((r) => r.id), ...w.scheduled.map((r) => r.id), ...w.paused.map((r) => r.id)]
  assert.deepEqual(w.order, shown)
  const ended = orderOf(w, DRAWERS)
  for (const r of w.cols.done) assert.ok(ended.includes(r.id) && !w.order.includes(r.id), `${r.id} ended: it is in a drawer, not in what is shown now`)
  const said = (session: string) => ({ place: session, name: session, session, yours: true, line: 'x', at_ms: 1 })
  const talked = workSetOf({ ...store(), places: [said('ses_rest'), said(w.flight[0].id)] })
  const needs = w.queue.length + w.waiting.length
  const lists = w.order.slice(needs)
  assert.deepEqual(talked.order, [...w.order.slice(0, needs), 'ses_rest', w.flight[0].id, ...lists.filter((id) => id !== w.flight[0].id)], 'the places stand right under what needs him (349), and one at work is met once')
  assert.deepEqual(orderOf(talked, [], true), [...w.order, 'ses_rest'], 'in a column of their own they come after the lists')
  assert.deepEqual(orderOf(talked, DRAWERS).slice(needs, needs + 2), ['ses_rest', w.flight[0].id], 'and a drawer that opens leaves them in sight')
})

test('each page still runs the steps this test runs: the simple page one work set, the Ship’s its own pipeline', () => {
  const ops = src('views/Ops.tsx')
  assert.match(ops, /const queue = useMemo\(\(\) => queueOf\(\{\n\s+confirms, views, records: world \? \[\] : records, executions: world\?\.executions, past: !!world, titleOf,/)
  assert.match(ops, /const rows = useMemo\(\(\) => boardRows\(\{ views, tasks, sessions, records, lines, queue, now, past: !!world \}\)/)
  assert.match(ops, /const counts = useMemo\(\(\) => allCounters\(rows\.filter\(.*, now, spend\.usd\)/)
  assert.match(ops, /const waiting = useMemo\(\(\) => waitingOf\(unaskedCards\(rows\), rows, queue/)
  const mine = src('simple/Ops.tsx')
  assert.match(mine, /workSetOf\(\{ views, tasks, sessions, records, shelves: tl\?\.shelves, needs: tl\?\.needs, next: tl\?\.next, confirms, places, history: history\.rows, now \}\)/)
  const code = mine.replace(/\/\/.*$/gm, '')
  for (const own of ['boardRows(', 'queueOf(', 'columnsOf(', 'allCounters(', 'spendToday(', 'unaskedCards(']) assert.ok(!code.includes(own), `the simple page builds no work set of its own: ${own}`)
  const set = src('simple/ops/workset.ts')
  for (const step of ['queueOf(', 'boardRows(', 'columnsOf(', 'allCounters(', 'spendToday(', 'unaskedCards(']) assert.ok(set.includes(step), step)
})

test('an ask is answered from the simple page by the Ship’s own answer: the same call, from the same card', () => {
  const w = workSetOf(store())
  const approval = w.queue.find((q) => q.kind === 'approval')
  assert.ok(approval, 'the fixture holds an approval')
  const yes = answerOf(approval, { verb: 'approve' })
  assert.equal(yes?.method, 'work.answer', 'every question is work.answer, as every surface answers it')
  assert.deepEqual(yes?.params, { question_id: approval.confirm!.correlation_id, option: 'approve' })
  const no = answerOf(approval, { verb: 'decline', note: 'not now' })
  assert.deepEqual(no?.params, { question_id: approval.confirm!.correlation_id, option: 'decline', note: 'not now' })
  const mine = src('simple/Ops.tsx')
  assert.match(mine, /<ItemAnswers i=\{item\} /)
  assert.match(src('ops/Inspector.tsx'), /<Answers i=\{i\} whole /, 'the same answers, under why it waits')
  assert.match(mine, /<ConfirmCard key=\{c\.correlation_id\} c=\{c\} here \/>/, 'a gate question on a session shows as the Ship’s card')
  // The Ship's answers act through the one wrapper that refuses under the time machine.
  assert.match(src('ops/Queue.tsx'), /const \{ busy, act, on \} = useOpsAct\(\)/)
})

test('a running turn is steered from the simple page by the Ship’s Join pane: ⏎ while it runs is turn.submit with steer', () => {
  assert.deepEqual(composerStep({ kind: 'running' }, { kind: 'enter', text: 'go left' }).effect, { send: 'go left', steer: true })
  const mine = src('simple/Ops.tsx')
  assert.match(mine, /import \{ JoinPane \} from '@\/ops\/JoinPane'/)
  assert.match(mine, /<JoinPane key=\{sid\} sessionId=\{sid\} session=\{row\?\.session \?\? session\}/)
  assert.match(src('ops/Composer.tsx'), /post\('join', 'turn\.submit', params\)/)
  // The page can stop and pause a running turn by key, too, through the same acts as the Ship's page.
  const keys = src('simple/ops/useOpsKeys.ts')
  assert.match(keys, /'execution\.stop', \{ execution_id: f\.exe \}/)
})

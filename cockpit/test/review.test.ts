// Finished work reviewed one after another, panels as one group, and a failure the board holds no view of (issues 155, 156).
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { PanelPart } from '@protocol'
import { boardRows, byFamily, columnsOf, othersRow, rowGroups, toReview, unreviewed, type OpsRow } from '../src/ops/board.ts'
import { cardFacts, itemNames, startedWords } from '../src/ops/facts.ts'
import { answerOf, queueOf } from '../src/ops/queue.ts'
import { nextReview, reviewOf } from '../src/ops/review.ts'
import { dismissOf, runAgainOf } from '../src/ops/sections.ts'
import { orderOf, workSetOf } from '../src/simple/ops/workset.ts'
import { folds, standing, tasksOf } from '../src/lib/panel.ts'
import { shelved } from './shelve.ts'
import { HOUR, info, NOW, record, session, view } from './ops-fixtures.ts'

const part = (role: string, order: number, over: Partial<PanelPart> = {}): PanelPart => ({ id: 'pnl_1', title: 'Cache design', role, order, round: 1, at_round: 1, rounds: 2, ...over })
const set = (o: Partial<Parameters<typeof workSetOf>[0]>) => workSetOf(shelved({ views: [], tasks: [], sessions: [session('ses_home')], records: [], confirms: [], history: [], now: NOW, ...o }))
const card = { outcome: 'The gulls are counted.', changed: 'changed nothing' }

test('a task that failed days ago with no view on the board still waits for the owner, and Dismiss clears it', () => {
  const t = info(9, 'failed', { ended_reason: 'the provider refused it', attention: { level: 'needs_you', label: 'failed', since_ms: NOW - 6 * 24 * HOUR }, updated_at_ms: NOW - 6 * 24 * HOUR })
  const w = set({ tasks: [t] })
  assert.deepEqual(w.queue.map((q) => [q.key, q.kind, q.owner]), [['f:exe_t9', 'failure', 'Task 9']])
  assert.equal(w.counts.needs, 1)
  assert.deepEqual(answerOf(w.queue[0], { verb: 'dismiss' }), { method: 'execution.dismiss', params: { execution_id: 'exe_t9' } })
  assert.deepEqual(dismissOf(w.rows.find((r) => r.id === 'ses_t9')!)?.params, { execution_id: 'exe_t9' })
  const gone = set({ tasks: [{ ...t, attention: { level: 'idle', label: 'failed · dismissed', since_ms: NOW } }] })
  assert.equal(gone.queue.length + gone.counts.needs, 0)
})

test('a failure with a view is asked for once, not twice', () => {
  const v = view('exe_t9', 'task', 'failed', { session_id: 'ses_t9' }, 'needs_you')
  const t = info(9, 'failed', { attention: { level: 'needs_you', label: 'failed', since_ms: NOW } })
  assert.equal(queueOf({ confirms: [], views: [v], tasks: [t] }).length, 1)
  // Under its conversation it is one row and one count, on the task's card and not on the conversation's.
  const home = view('exe_home', 'conversation', 'ready', { session_id: 'ses_home' })
  const w = set({ views: [home, { ...v, parent: 'exe_home' }], tasks: [t] })
  assert.deepEqual([w.queue.length, w.waiting.length, w.counts.needs], [1, 0, 1])
  assert.equal(w.rows.find((r) => r.sessionId === 'ses_t9')?.asks, 1)
  assert.deepEqual(itemNames({ ...w.queue[0], title: 'it was refused' }), { title: w.queue[0].owner, owner: 'it was refused' })
})

test('a panel is one group: a role that reported stays in it under a filter, and it is not among what to review', () => {
  const views = [
    view('exe_a', 'task', 'done', { session_id: 'ses_a', title: 'Architect ⧉ Cache design', panel: part('architect', 0), card, ended_at_ms: NOW - HOUR }),
    view('exe_w', 'task', 'running', { session_id: 'ses_w', title: 'Writer ⧉ Cache design', panel: part('writer', 1) }),
  ]
  const w = set({ views })
  assert.equal(w.groups.length, 1)
  assert.equal(standing(w.groups[0]), 'round 1 of 2 · Writer works')
  assert.deepEqual(tasksOf(w.groups[0]).map((t) => t.row.id), ['ses_a', 'ses_w'])
  assert.deepEqual(w.review, [])
  assert.equal(reviewOf(w.rows.find((r) => r.id === 'ses_a')!, w.groups), null, 'a panel is reviewed as one, once it is over')
  assert.ok(w.order.indexOf('ses_a') < w.order.indexOf('ses_w'), 'the walk is the group’s order')
})

test('an ended panel folds and is reviewed as one; a question under one of its roles keeps it open', () => {
  const end = { ended: 'every check passed in round 1' }
  const views = [
    view('exe_a', 'task', 'done', { session_id: 'ses_a', panel: part('architect', 0, end), card, ended_at_ms: NOW - HOUR }),
    view('exe_w', 'task', 'done', { session_id: 'ses_w', panel: part('writer', 1, end), card, ended_at_ms: NOW - HOUR }),
  ]
  const w = set({ views })
  assert.ok(folds(w.groups[0]))
  assert.deepEqual(reviewOf(w.review[0], w.groups)?.params, { executions: ['exe_a', 'exe_w'] })
  assert.equal(nextReview(w.review, 'ses_a', ['ses_a', 'ses_w']), null)
  const sub = view('exe_s', 'task', 'failed', { session_id: 'ses_s', parent: 'exe_w' }, 'needs_you')
  const asked = set({ views: [...views, sub] })
  assert.ok(!folds(asked.groups[0]))
  assert.equal(reviewOf(asked.rows.find((r) => r.id === 'ses_a')!, asked.groups), null)
})

test('reviewed work leaves the list; what an agent or Theseus started is not the owner’s to review', () => {
  const done = (n: number, over = {}) => view(`exe_t${n}`, 'task', 'done', { session_id: `ses_t${n}`, title: `T${n}`, card, ended_at_ms: NOW - n * HOUR, ...over })
  const w = set({ views: [done(1), done(2, { cleared_at_ms: NOW }), done(3, { started: { by: 'agent', name: 'claude', others: true } }), done(4)] })
  assert.deepEqual(w.review.map((r) => r.id), ['ses_t1', 'ses_t4'])
  assert.equal(nextReview(w.review, 'ses_t1', ['ses_t1']), 'ses_t4')
  assert.equal(nextReview(w.review, null, []), 'ses_t1')
  assert.ok(othersRow(w.rows.find((r) => r.id === 'ses_t3')!))
  assert.ok(!w.order.includes('ses_t2'), 'in no list of the page')
  assert.ok(!toReview(w.rows.find((r) => r.id === 'ses_t2')!, NOW))
  assert.ok(w.cols.done.some((r) => r.id === 'ses_t2') && !unreviewed(w.cols).done.some((r) => r.id === 'ses_t2'), 'counted, and off the board')
  const f = cardFacts(w.rows.find((r) => r.id === 'ses_t1')!, NOW)
  assert.equal(f.told?.outcome, card.outcome)
  assert.equal(startedWords({ by: 'agent', name: 'claude', others: true }), 'started by an agent (claude)')
})

test('an ended panel is in exactly one place, whoever started it', () => {
  const end = { ended: 'every check passed in round 1' }
  const panel = (others: boolean, cleared?: number) => ['architect', 'writer'].map((role, n) => view(`exe_${role}`, 'task', 'done', {
    session_id: `ses_${role}`, panel: part(role, n, end), card, ended_at_ms: NOW - HOUR, cleared_at_ms: cleared, started: { by: others ? 'agent' : 'owner', others } }))
  const at = (w: ReturnType<typeof set>) => [w.liveGroups.length, w.drawers.done!.groups.length, w.drawers.agents!.groups.length]
  assert.deepEqual(at(set({ views: panel(false) })), [0, 1, 0])
  assert.equal(set({ views: panel(false) }).reviewGroups.length, 1, 'and it is told as finished since he looked')
  const agents = set({ views: panel(true) })
  assert.deepEqual(at(agents), [0, 0, 1], 'an agent’s is not his to review, and does not vanish')
  assert.equal(agents.reviewGroups.length, 0)
  for (const id of ['ses_architect', 'ses_writer']) assert.equal(orderOf(agents, ['agents']).filter((x) => x === id).length, 1)
  const reviewed = set({ views: panel(false, NOW) })
  assert.deepEqual([...at(reviewed), reviewed.reviewGroups.length], [0, 1, 0, 0], 'reviewed: still in Done, and no longer news')
})

test('only mine keeps what an agent started when the owner paused it or it asks him', () => {
  const by = { started: { by: 'agent', name: 'claude', others: true } } as const
  const t = (id: string, state: 'waiting' | 'running' | 'failed', over = {}) => view(`exe_${id}`, 'task', state, { session_id: `ses_${id}`, ...by, ...over }, state === 'failed' ? 'needs_you' : undefined)
  const w = set({ views: [t('held', 'waiting', { paused: true }), t('runs', 'running'), t('fell', 'failed')] })
  assert.deepEqual([w.paused.map((r) => r.id), w.queue.map((q) => q.sessionId)], [['ses_held'], ['ses_fell']])
  assert.deepEqual([w.flight.length, w.drawers.agents?.rows.map((r) => r.id)], [0, ['ses_runs']], 'and what it runs on its own is in Agents')
})

test('the tasks one conversation started stand together, and every row stands once', () => {
  const t = (id: string, parent: string) => view(`exe_${id}`, 'task', 'running', { session_id: `ses_${id}`, title: id, parent })
  const views = [view('exe_home', 'conversation', 'ready', { session_id: 'ses_home' }), view('exe_c2', 'conversation', 'running', { session_id: 'ses_c2' }), t('a', 'exe_home'), t('b', 'exe_c2'), t('c', 'exe_home')]
  const rows = boardRows({ views, tasks: [], sessions: [], now: NOW, past: false })
  const pick = (id: string) => rows.find((r) => r.id === id)!
  const got = byFamily(['ses_a', 'ses_b', 'ses_c2', 'ses_c'].map(pick), rows).map((r) => r.id)
  assert.deepEqual(got, ['ses_a', 'ses_c', 'ses_c2', 'ses_b'])
})

test('an ended task runs again from its own brief; a live one and a panel’s role do not', () => {
  const rows = (over: object): OpsRow => boardRows({ views: [view('exe_t1', 'task', 'done', { session_id: 'ses_t1', title: 'Tides', ...over })], tasks: [info(1, 'complete')], sessions: [], now: NOW, past: false })[0]
  const recs = [record('tsk_t1', { session: 'ses_t1', objective: 'Read the tide table', state: 'done' })]
  assert.deepEqual(runAgainOf(rows({}), recs), { brief: 'Read the tide table', title: 'Tides', home: 'ses_home' })
  assert.equal(runAgainOf(rows({ state: 'running' }), recs), null)
  assert.equal(runAgainOf(rows({ panel: part('writer', 1) }), recs), null)
  assert.equal(columnsOf([rows({})], NOW).done.length + rowGroups([rows({})]).length, 1)
})

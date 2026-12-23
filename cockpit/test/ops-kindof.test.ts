// What kind of thing a row of the Operations page is, in the table's words (`lib/kinds.ts`).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { OpsRow } from '../src/ops/board.ts'
import { endOf, kindOfRow } from '../src/ops/kindof.ts'

const row = (id: string, kind: OpsRow['kind'], more: object = {}) => ({ id, kind, bucket: 'todo', title: id, ...more }) as unknown as OpsRow
const step = (id: string, parent?: string, kind?: string) => row(id, 'step', { recordId: id, record: { id, parent, kind } })

test('a planned step is a task, one under a task is a subtask, and a project and a milestone are themselves', () => {
  const rows = [step('tsk_p', undefined, 'project'), step('tsk_m', 'tsk_p', 'milestone'), step('tsk_a', 'tsk_m'), step('tsk_b', 'tsk_a'), step('tsk_c', 'tsk_p'), step('tsk_d', 'tsk_gone')]
  assert.deepEqual(rows.map((r) => kindOfRow(r, rows)), ['project', 'milestone', 'task', 'subtask', 'task', 'task'])
})

test('what the daemon runs is a run, or a role of a panel; the rest have their own names', () => {
  const of = (kind: OpsRow['kind'], more?: object) => kindOfRow(row('x', kind, more), [])
  assert.equal(of('task'), 'run')
  assert.equal(of('task', { panel: { id: 'p' } }), 'role')
  assert.deepEqual((['conversation', 'job', 'wake', 'routine', 'watch'] as const).map((k) => of(k)), ['conversation', 'job', 'reminder', 'routine', 'watch'])
  assert.equal(kindOfRow(undefined, []), 'conversation')
})

test('an ending is called done only when it is: blocked, out of budget, dropped and failed have their own words', () => {
  const end = (more: object) => { const e = endOf(row('x', 'task', { bucket: 'ended', ...more })); return e.word ?? e.stand }
  assert.equal(end({ state: 'done', view: { state: 'done', report: { outcome: 'done' } } }), 'done')
  assert.equal(end({ state: 'complete' }), 'done')
  // Dismissed: the view still says needs_you, and its report how it ended.
  assert.equal(end({ state: 'needs_you', view: { state: 'needs_you', dismissed: true, report: { outcome: 'blocked' } }, task: { info: { state: 'complete' } } }), 'Ended blocked')
  assert.equal(end({ state: 'needs_you', view: { state: 'needs_you', dismissed: true, report: { outcome: 'budget_exhausted' } } }), 'Out of budget')
  assert.equal(end({ state: 'failed' }), 'failed')
  assert.equal(end({ state: 'abandoned', record: { state: 'abandoned' } }), 'stopped')
  assert.equal(end({ state: 'cancelled' }), 'stopped')
  assert.equal(end({ state: 'ready' }), 'Ended', 'no word for how: none is made up')
})

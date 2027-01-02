// Which project a conversation files its work under, as the page draws and sends it (GitHub issue 157).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { Filed, ProjectInfo } from '../src/protocol.ts'
import { choicesOf, fileCall, projectWords, seenOf } from '../src/lib/filed.ts'

const conv = (project?: Filed['project']): Filed => ({ session: 'ses_a', title: 'Harbour notes', place: 'Discord, direct messages', shared: false, project, last_active_ms: 1 })
const survey = { id: 'tsk_survey', title: 'Harbour survey', closed: false }
const info = (id: string, title: string, state: string) => ({ id, title, state }) as unknown as ProjectInfo

test('a change names the project it replaces, from what the page showed', () => {
  assert.equal(seenOf(conv()), 'none')
  assert.deepEqual(fileCall(conv(survey), 'tsk_b', ['t1', 't2']), { ...fileCall(conv(survey), 'tsk_b'), turns: ['t1', 't2'] }, 'one talk of it alone')
  assert.deepEqual(fileCall(conv(survey), null), { session: 'ses_a', project: 'none', was: 'tsk_survey' })
  assert.deepEqual(fileCall(conv(), 'tsk_survey'), { session: 'ses_a', project: 'tsk_survey', was: 'none' })
})

test('a closed project is said so, one that is gone too, and either can still be left', () => {
  assert.deepEqual(projectWords(undefined), { name: 'none' })
  assert.deepEqual(projectWords({ ...survey, closed: true }), { name: 'Harbour survey', note: 'closed' })
  assert.deepEqual(projectWords({ id: 'tsk_gone', title: '', closed: true }), { name: 'one that is gone' })
  assert.equal(fileCall(conv({ id: 'tsk_gone', title: '', closed: true }), null).was, 'tsk_gone')
})

test('what is offered is every open project but the one it is under', () => {
  const all = [info('tsk_survey', 'Harbour survey', 'accepted'), info('tsk_old', 'Pier repairs', 'done'), info('tsk_new', 'Tide tables', 'running'), info('tsk_no', 'Dropped', 'abandoned')]
  assert.deepEqual(choicesOf(all, conv()).map((p) => p.id), ['tsk_survey', 'tsk_new'])
  assert.deepEqual(choicesOf(all, conv(survey)).map((p) => p.id), ['tsk_new'])
})

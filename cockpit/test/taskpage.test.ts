import { test } from 'node:test'
import assert from 'node:assert/strict'
import { composerPlan, joinable, panelRole, panelTabs, taskContext, taskIsOver, taskRedirectLine, viewOfTask, wayBack } from '../src/lib/taskpage.ts'

const task = { session_id: 'ses_task0000000000a1b2c3', kind: 'task', parent_session_id: 'ses_main0000000000d4e5f6', title: 'Sound the north channel', label: null, execution_state: 'running' } as never
const talk = { session_id: 'ses_main0000000000d4e5f6', kind: 'conversation', title: 'Main', label: null, execution_state: 'idle' } as never

test('the task header is for a task session only', () => {
  assert.equal(taskContext(talk), null)
  assert.equal(taskContext({ ...(talk as object), parent_session_id: 'ses_other' } as never), null)
  assert.deepEqual(taskContext(task), { taskSession: 'ses_task0000000000a1b2c3', parent: 'ses_main0000000000d4e5f6', title: 'Sound the north channel', ended: false })
  // A task with no parent has nowhere to return to.
  assert.equal(taskContext({ ...(task as object), parent_session_id: undefined } as never), null)
})

test('back goes to the parent conversation', () => {
  assert.equal(taskContext(task)?.parent, 'ses_main0000000000d4e5f6')
})

test('joinable is the protocol\'s: running, queued, waiting, needs you', () => {
  for (const [state, yes] of [['running', true], ['queued', true], ['waiting', true], ['needs_you', true], ['done', false], ['failed', false], ['cancelled', false], ['expired', false]] as const) {
    assert.equal(joinable({ state }), yes, state)
  }
})

test('the work view decides whether the task has ended', () => {
  assert.equal(taskContext(task, { state: 'done' })?.ended, true)
  assert.equal(taskContext(task, { state: 'needs_you' })?.ended, false)
  assert.equal(taskContext({ ...(task as object), execution_state: 'done' } as never)?.ended, true)
})

test('a running task\'s composer posts to the task, as typed', () => {
  const p = composerPlan('ses_task0000000000a1b2c3', taskContext(task), 'go slower')
  assert.equal(p.sessionId, 'ses_task0000000000a1b2c3')
  assert.equal(p.input, 'go slower')
  assert.match(p.placeholder ?? '', /Message this task; it reads it at its next step/)
})

test('an ended task\'s composer posts to the parent with the shared line', () => {
  const p = composerPlan('ses_task0000000000a1b2c3', taskContext(task, { state: 'done' }), 'one more thing')
  assert.equal(p.sessionId, 'ses_main0000000000d4e5f6')
  assert.equal(p.input, taskRedirectLine('Sound the north channel', 'a1b2c3', 'the task is over') + 'one more thing')
  assert.match(p.input, /^\[Written to the task “Sound the north channel” \(…a1b2c3\), and /)
  assert.match(p.placeholder ?? '', /Send to main about this task/)
})

test('a conversation\'s composer is untouched', () => {
  assert.deepEqual(composerPlan('ses_main0000000000d4e5f6', null, 'hi'), { sessionId: 'ses_main0000000000d4e5f6', input: 'hi', placeholder: null })
})

test('a task session is found among the board\'s views', () => {
  const v = (id: string, kind: string, session_id: string) => ({ id, kind, session_id, state: 'running' }) as never
  const views = { a: v('a', 'conversation', 'ses_x'), b: v('b', 'task', 'ses_task0000000000a1b2c3') }
  assert.equal(viewOfTask(views, 'ses_task0000000000a1b2c3')?.id, 'b')
  assert.equal(viewOfTask(views, 'ses_x'), undefined)
})

test('a message that raced the task\'s end is read as the task being over', () => {
  assert.equal(taskIsOver({ code: -32002, data: undefined }), true)
  assert.equal(taskIsOver({ code: -32000, data: { class: 'execution_complete' } }), true)
  assert.equal(taskIsOver({ code: -32000, data: { class: 'provider_overloaded' } }), false)
  assert.equal(taskIsOver({ code: -1 }), false)
})

test('a panel role\'s title reads back as the protocol writes it, and others do not (issue 148)', () => {
  assert.deepEqual(panelRole('⧉ Cache design · writer · round 2'), { panel: 'Cache design', role: 'writer', round: 2 })
  assert.equal(panelRole('⧉ a · b · reviewer · round 1')?.panel, 'a · b')
  assert.equal(panelRole('Cache design: writer (round 2)'), null)
  assert.equal(panelRole('⧉ no round · writer'), null)
})

test('a panel\'s tabs are the newest task of each role, under one parent (issue 148)', () => {
  const v = (id: string, title: string, at: number, parent = 'exe_main') =>
    ({ id, kind: 'task', title, parent, root: 'ses_main', started_at_ms: at, session_id: `ses_${id}`, state: 'running' }) as never
  const views = {
    a: v('a', '⧉ P · architect · round 1', 1),
    w1: v('w1', '⧉ P · writer · round 1', 2),
    r1: v('r1', '⧉ P · reviewer · round 1', 3),
    w2: v('w2', '⧉ P · writer · round 2', 4),
    other: v('other', '⧉ Q · writer · round 1', 5),
    elsewhere: v('elsewhere', '⧉ P · writer · round 3', 6, 'exe_other'),
  }
  const tabs = panelTabs(views, views.w1 as never).map((t) => (t as { id: string }).id)
  assert.deepEqual(tabs, ['a', 'w2', 'r1'])
  assert.deepEqual(panelTabs(views, { title: 'plain task', parent: 'exe_main', root: 'ses_main' } as never), [])
})

test('a task says "asked in" only where somebody asked for it there, though all three hang under the DM', () => {
  const by = (who: 'conversation' | 'theseus' | 'owner') => wayBack({ started: { by: who } }, 'DM @ana', 'an old title')
  assert.equal(by('conversation'), 'asked in DM @ana')
  assert.equal(by('theseus'), 'back to DM @ana', 'what he found himself')
  assert.equal(by('owner'), 'back to DM @ana', 'what was started on a page')
  assert.equal(wayBack({}, undefined, 'Draw the chart'), 'back to Draw the chart')
  assert.equal(wayBack({ started: { by: 'conversation' } }, 'The terminal', ''), 'asked in the terminal')
})

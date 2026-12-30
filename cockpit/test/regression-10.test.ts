import test from 'node:test'
import assert from 'node:assert/strict'
import { budgetWords, dropOf, type DragItem } from '../src/ops/rehome.ts'

test('a rehome asks first, and the original budget stays', () => {
  const task: DragItem = { id: 'ses_task', kind: 'task', title: 'Prepare tides', sessionId: 'ses_task', ended: false, home: 'ses_original', homeTitle: 'Original chat' }
  assert.deepEqual(dropOf(task, { kind: 'conversation', sessionId: 'ses_next', title: 'Next chat' }, false), {
    method: 'task.rehome', params: { task: 'ses_task', home: 'ses_next' }, posture: 'ask',
    words: `Its report goes to the conversation “Next chat” from now on. ${budgetWords('Original chat')}`,
  })
})

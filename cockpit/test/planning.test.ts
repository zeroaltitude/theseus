// A turn's planning in the transcript (issue 153): the loops the turn's own end called so, from its `turn.ended` row; none
// of a turn that runs still, failed or was stopped, whose words have no reply to fold under.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { LedgerEntry } from '@protocol'
import { isPlanning, planningNow, turnRows } from '../src/lib/turns.ts'

const row = (kind: string, data: Record<string, unknown>): LedgerEntry =>
  ({ position: 1, at_unix_ms: 1_790_000_000_000, kind, session_id: 'ses_reef', turn_id: 'turn_a', data })
const said = (loop_index: number) => ({ node_id: `n${loop_index}`, kind: 'assistant_message', loop_index })

test('a finished turn folds the loops its end called planning, and no other message', () => {
  const [t] = turnRows([row('turn.started', {}), row('turn.ended', { stop_reason: 'no_tool_calls', planning: [0, 2] })])
  assert.deepEqual([0, 1, 2, 3].map((i) => isPlanning(t, said(i))), [true, false, true, false])
  assert.equal(isPlanning(t, { node_id: 'n9', kind: 'tool_call', loop_index: 0 }), false)
})

test('a turn that runs, failed or was stopped folds nothing', () => {
  const ends = [[], [row('turn.failed', { error: 'busy' })], [row('turn.ended', { stop_reason: 'stopped' })]]
  for (const end of ends) assert.equal(isPlanning(turnRows([row('turn.started', {}), ...end])[0], said(0)), false)
  assert.equal(isPlanning(undefined, said(0)), false)
})

test("a turn a fork inherited has no row here: the history's list says", () => {
  assert.equal(isPlanning(undefined, said(0), ['n0']), true)
  assert.equal(isPlanning(undefined, said(1), ['n0']), false)
  // A turn whose row is here and says nothing (before its end, in the time machine) shows every word.
  assert.equal(isPlanning(turnRows([row('turn.started', {})])[0], said(0), ['n0']), false)
})

test('the time machine folds no turn it cannot date: an inherited turn before its end shows its words', () => {
  assert.equal(isPlanning(undefined, said(0), planningNow(['n0'], null)), true)
  assert.equal(isPlanning(undefined, said(0), planningNow(['n0'], 1_790_000_000_000)), false)
})

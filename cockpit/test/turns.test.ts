import test from 'node:test'
import assert from 'node:assert/strict'
import { turnsOf } from '../src/ship/turns.ts'
import type { NodeInfo } from '../src/protocol.gen/index.ts'

const node = (node_id: string, turn_id?: string): NodeInfo => ({ node_id, turn_id, kind: 'tool_call', session_id: 's', position: 0, at_unix_ms: 0, text: '', detail: null, bytes: 0 })

test('the newest turns of a stream come whole, the oldest first', () => {
  const nodes = [node('a', 't1'), node('b', 't2'), node('c', 't2'), node('note'), node('d', 't3'), node('e', 't3')]
  const ids = (n: number, cut: boolean) => turnsOf(nodes, n, cut).map((t) => [t.id, t.nodes.length])
  assert.deepEqual(ids(2, true), [['t2', 2], ['t3', 2]])
  assert.deepEqual(ids(9, false), [['t1', 1], ['t2', 2], ['t3', 2]])
  assert.deepEqual(ids(9, true), [['t2', 2], ['t3', 2]], 'a read that stopped inside a turn leaves that turn out')
  assert.deepEqual(turnsOf([node('a', 't1')], 9, true).length, 1)
})

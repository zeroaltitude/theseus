import test from 'node:test'
import assert from 'node:assert/strict'
import { benchNodes, BENCHES_N, didOf, PLAIN_BENCHES_N, tellPlain } from '../src/ship/benches.ts'
import { buildModel, type ShipInput } from '../src/ship/model.ts'
import type { LedgerEntry, NodeInfo } from '../src/protocol.gen/index.ts'

const row = (i: number, session_id: string, data: object = {}, kind = 'turn.ended'): LedgerEntry => ({
  position: i * 10, at_unix_ms: i * 1000, kind, session_id, turn_id: `t${i}`, data: { loops: 2, tool_calls: 3, cost_usd: 0.5, elapsed_ms: 400, model: 'm', ...data },
})
const node = (i: number, session_id: string): NodeInfo => ({ node_id: `n${i}`, kind: 'user_message', session_id, position: i * 10 - 1, at_unix_ms: i * 1000, turn_id: `t${i}`, text: 'hello', detail: null, bytes: 0 })
const model = (nodes: NodeInfo[], rows: LedgerEntry[], own: object = {}) => tellPlain(buildModel({
  sessions: ['a', 'b'].map((id) => ({ session_id: id, kind: 'conversation', label: null, created_at_unix_ms: 0, turns: 1, last_active_ms: 1, ...own })),
  executions: [], tasks: [], nodes, confirms: [], l1: new Set(), jobsRunning: new Set(), streaming: new Map(), failedAt: new Map(), reports: new Map(), born: new Map(), bornSessions: new Map(),
  reserved: new Map(), reach: [], now: 1e6,
} as unknown as ShipInput), rows)

test('a turn’s row is a bench with a lamp a model call and an oar a tool call, at most twelve, told by its own numbers', () => {
  const rows = [row(1, 'a'), row(2, 'a', { loops: 30, tool_calls: 90 }), row(3, 'b'), row(4, 'a', {}, 'turn.failed')]
  const m = model(benchNodes(new Set(['a']), rows, []), rows)
  assert.deepEqual(m.benches.map((b) => [b.turnId, b.models, b.calls, b.cost, b.failed]), [['t1', 2, 3, 0.5, 0], ['t2', 30, 90, 0.5, 0], ['t4', 2, 3, 0.5, 1]])
  const kinds = (t: string, k: string) => m.lights.filter((l) => l.turnId === t && l.kind === k).length
  assert.deepEqual([kinds('t1', 'model'), kinds('t1', 'call'), kinds('t1', 'result')], [2, 3, 3])
  assert.deepEqual([kinds('t2', 'model'), kinds('t2', 'call')], [8, 12])
  assert.ok(m.lights.filter((l) => l.kind === 'result').every((l) => l.ox !== undefined), 'every oar starts at its call')
  assert.ok(m.lights.every((l) => l.toolUseId === undefined), 'a plain oar opens no call')
})

test('the nodes read of a ship take the place of its rows, and the older turns stay plain', () => {
  const rows = [row(1, 'a'), row(2, 'a')]
  const m = model(benchNodes(new Set(['a']), rows, [node(2, 'a'), node(9, 'b')]), rows)
  assert.deepEqual(m.benches.map((b) => [b.turnId, b.calls, b.preview]), [['t1', 3, ''], ['t2', 0, 'hello']])
})

test('a ship has at most its newest benches', () => {
  const rows = Array.from({ length: 60 }, (_, i) => row(i + 1, 'a'))
  const turns = (read: NodeInfo[]) => [...new Set(benchNodes(new Set(['a']), rows, read).map((n) => n.turn_id))]
  assert.deepEqual([turns([]).length, turns([]).at(-1)], [PLAIN_BENCHES_N, 't60'])
  assert.equal(turns([node(60, 'a')]).length, BENCHES_N)
})

test('a ship’s card counts the ship, not what is drawn of it', () => {
  const rows = Array.from({ length: 60 }, (_, i) => row(i + 1, 'a'))
  const m = model(benchNodes(new Set(['a']), rows, []), rows, { turns: 60, tool_calls: 180 })
  const v = m.vessels[m.byId.get('a')!]
  assert.equal(v.benches.length, PLAIN_BENCHES_N)
  assert.deepEqual([m.benches[v.benches[0]].n, m.benches[v.benches.at(-1)!].n], [49, 60], 'each bench by its turn in the session')
  assert.deepEqual(didOf(v, m), { calls: 180 }, 'its messages and failures are not known, so they are not said')
  const all = model([node(1, 'a')], [row(1, 'a')], { turns: 1, tool_calls: 0 })
  assert.deepEqual(didOf(all.vessels[all.byId.get('a')!], all), { calls: 0, messages: 1, models: 0, failed: 0 })
})

import test from 'node:test'
import assert from 'node:assert/strict'
import { before, type Now } from '../src/lib/before.ts'
import type { Snap } from '../src/lib/timemachine.ts'
import type { ExecutionInfo, LedgerEntry, SessionInfo } from '../src/protocol.gen/index.ts'

const usage = (input_tokens: number) => ({ input_tokens, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 })
const empty = (): Snap => ({
  index: 0, lives: new Map(), sessions: new Map(), execs: new Map(), acts: new Map(), asks: new Map(), tight: new Map(), jobs: new Set(), l1: new Set(), startedAt: null, stoppedAt: null,
  costTotal: 0, usageTotal: usage(0), judge: { calls: 0, failed: 0, skipped: 0, costMicros: 0, paused: false, breaker: 'closed' },
})
const row = (at_unix_ms: number, kind: string, session_id: string | null, data: object): LedgerEntry => ({ position: at_unix_ms, at_unix_ms, kind, session_id, turn_id: null, data })
const session = (id: string, created: number, turns: number, cost: number): SessionInfo => ({
  session_id: id, kind: 'conversation', label: null, created_at_unix_ms: created, turns, usage: usage(1000 * turns), execution_id: `exe_${id}`, last_active_ms: 5000, cost_usd: cost, tool_calls: turns, pending_confirms: 0,
})
const exec = (id: string, created: number, state: string): ExecutionInfo => ({
  execution_id: `exe_${id}`, session_id: id, kind: 'conversation', state, turns: 4, interrupted: 0, outstanding: 0, queued_results: 0, created_at_ms: created, updated_at_ms: 5000,
  budget: { limit_usd: 20, spent_usd: 3, reserved_usd: 0, held_unknown_usd: 0, available_usd: 17, resets: 0 },
} as ExecutionInfo)

test('the state before the rows is the lists now, with what the rows changed taken back', () => {
  const rows = [
    row(1000, 'execution.running', 'worked', { execution_id: 'exe_worked', turn: 4 }),
    row(1100, 'provider.call', 'worked', { cost_usd: 0.5, usage: usage(300) }),
    row(1200, 'turn.ended', 'worked', { tool_calls: 2 }),
    row(1300, 'budget.limit_changed', null, { execution_id: 'exe_worked', from_usd: 10, to_usd: 20 }),
  ]
  const now = {
    sessions: [session('worked', 10, 4, 3), session('rested', 20, 7, 1), session('new', 1050, 1, 0.2)],
    executions: [exec('worked', 10, 'blocked'), exec('rested', 20, 'complete'), exec('new', 1050, 'running')],
    unsettled: [], confirms: [{ correlation_id: 'old', requested_at_ms: 900 }, { correlation_id: 'late', requested_at_ms: 1250 }],
    health: { cost_usd_total: 9, usage_total: usage(12_000), uptime_secs: 0, profile: 'plain', tightenings: [] },
  } as unknown as Now
  const s = before(empty(), rows, now)
  const worked = s.sessions.get('worked')!
  assert.deepEqual([worked.turns, worked.cost, worked.usage.input_tokens, worked.toolCalls], [3, 2.5, 3700, 2])
  assert.deepEqual([s.sessions.get('rested')!.turns, s.sessions.has('new')], [7, false], 'one untouched is as it is now; one opened since is not there')
  const e = s.execs.get('exe_worked')!
  assert.deepEqual([e.state, e.turns, e.limit, e.spent], ['waiting', 3, 10, 2.5], 'between two turns, at its limit of then')
  assert.equal(s.execs.get('exe_rested')!.state, 'complete')
  assert.deepEqual([...s.asks.keys()], ['old'])
  assert.deepEqual([s.costTotal, s.usageTotal.input_tokens, s.startedAt, s.profile, s.judge.since], [8.5, 11_700, 1000, 'plain', 1000])
})

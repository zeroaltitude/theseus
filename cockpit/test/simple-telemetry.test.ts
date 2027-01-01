// The telemetry board's numbers (issue 17): what each pane says, over invented health, calls and ledger rows.
import test from 'node:test'
import assert from 'node:assert/strict'
import type { FleetAtWork, FleetTurn, Health, LedgerEntry } from '../src/protocol.gen/index.ts'
import type { ProviderCall } from '../src/lib/calls.ts'
import { autoRange, cameOf, countedOf, failuresOf, foldTurns, headroomOf, headroomWord, hoursOf, latencyOf, machineOf, quantile, rangeStart, runningOf, spendOf } from '../src/simple/telemetry/board.ts'

const NOW = Date.parse('2026-11-14T15:00:00')
const MIN = 60_000
const usage = { input_tokens: 100, output_tokens: 50, cache_read_input_tokens: 400, cache_creation_input_tokens: 0 }
const call = (over: Partial<ProviderCall>): ProviderCall => ({ at: NOW - MIN, position: 1, session_id: 'ses_a', turn_id: null, provider: 'zai', model: 'glm', cost: 0.1, loop: 0, stop: 'end_turn', usage, ...over })
const row = (kind: string, at: number, position = 1): LedgerEntry => ({ position, at_unix_ms: at, kind, session_id: null, turn_id: null, data: {} } as unknown as LedgerEntry)
const health = (over: Record<string, unknown> = {}) => ({
  uptime_secs: 3700, ledger_rows: 12345, provider_errors: 2, wakes: [{ due_local: '16:00' }],
  kernel: { accepting: true, admission_ceiling: 8, turns_held: 1, executions_by_state: { running: 3, waiting: 2, succeeded: 40 }, actions_by_state: { planned: 2, running: 1, succeeded: 90, failed: 4 } },
  disk: { path: '/x', state: 'ok', free_mb: 20_480, total_mb: 102_400, warn_mb: 5_000, floor_mb: 1_000 },
  resident: { rss_bytes: 3 * 1024 ** 3 }, store: { refused_records: 0 }, secrets: { ready: ['a', 'b'], resolving: [], failed: [] }, config: { state: 'confirmed' },
  ...over,
}) as unknown as Health
const fmt = { bytes: (n: number) => `${(n / 1024 ** 3).toFixed(1)} GB`, uptime: (s: number) => `${Math.floor(s / 3600)}h` }

const work = (key: string, open: string): FleetAtWork => ({ key, name: key, open, since_ms: NOW })

test('what is running reads the kernel the way the Bridge tiles do', () => {
  const f = Object.fromEntries(runningOf(health(), [work('place:web', 'ses_1'), work('work:ses_2', 'ses_2'), work('work:ses_3', 'ses_3')], 1).map((x) => [x.key, x]))
  assert.equal(f.running.n, 3)
  assert.equal(f.running.note, '1 place, 2 tasks')
  assert.equal(f.tools.n, 3, 'planned and running are in flight; succeeded and failed are settled')
  assert.equal(f.tools.note, '90 done · 4 failed')
  assert.equal(f.approvals.tone, 'wait')
  assert.equal(f.held.note, 'of 8 Theseus will run at once')
  assert.equal(f.wakes.note, 'next 16:00')
  assert.equal(runningOf(undefined, [], 0).find((x) => x.key === 'running')!.n, 0, 'before health arrives, zero not a crash')
})

test('quantile is the Ship’s own rule, and says nothing for nothing', () => {
  assert.equal(quantile([], 0.5), undefined)
  assert.equal(quantile([100, 300], 0.5), 300, 'the Ship reads the upper of two for its median; so does the board')
  assert.equal(quantile([1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 0.95), 10)
})

test('latency by model: medians and the slow tail, the slowest median first, calls without timing left out of the numbers', () => {
  const calls = [
    ...[100, 200, 300].map((t, i) => call({ model: 'fast', first_token_ms: t, total_ms: t * 2, position: i })),
    call({ model: 'slow', first_token_ms: 900, total_ms: 4000 }),
    call({ model: 'untimed' }),
  ]
  const rows = latencyOf(calls)
  assert.deepEqual(rows.map((r) => r.model), ['slow', 'fast', 'untimed'])
  assert.equal(rows[1].first50, 200)
  assert.equal(rows[1].total95, 600)
  assert.equal(rows[2].calls, 1)
  assert.equal(rows[2].first50, undefined)
})

test('headroom: the newest call that reported limits, the tightest provider first, with its word', () => {
  const calls = [
    call({ provider: 'a', at: 1, rate: { requests_limit: 100, requests_remaining: 90, tokens_limit: 1000, tokens_remaining: 100 } }),
    call({ provider: 'a', at: 2, rate: { requests_limit: 100, requests_remaining: 60, tokens_limit: 1000, tokens_remaining: 800 } }),
    call({ provider: 'b', at: 3, rate: { requests_limit: 100, requests_remaining: 5 } }),
    call({ provider: 'c', at: 4, rate: {} }),
    call({ provider: 'd', at: 5 }),
  ]
  const rows = headroomOf(calls)
  assert.deepEqual(rows.map((r) => r.provider), ['b', 'a', 'c'], 'd never reported limits; c reported none and sorts last')
  assert.equal(rows[0].word, 'nearly out')
  assert.equal(rows[1].fraction, 0.6)
  assert.equal(rows[1].word, 'plenty left')
  assert.equal(rows[2].word, 'this provider sends no limits')
  assert.equal(headroomWord(0.3), 'running low')
})

test('spend: the range by model, and the hour over every call', () => {
  const midnight = new Date(NOW); midnight.setHours(0, 0, 0, 0)
  const old = call({ at: midnight.getTime() - MIN, cost: 5 })
  const earlier = call({ at: midnight.getTime() + MIN, cost: 1, model: 'opus' })
  const recent = call({ at: NOW - 10 * MIN, cost: 0.5 })
  const s = spendOf([old, earlier, recent], [earlier, recent], NOW)
  assert.equal(s.total, 1.5)
  assert.equal(s.hour, 0.5)
  assert.deepEqual(s.byModel.map((r) => [r.model, r.cost, r.tokens]), [['opus', 1, 550], ['glm', 0.5, 550]])
})

test('failures: only fault rows, counted by kind, the newest twelve whole', () => {
  const rows = [row('turn.started', 1), row('tool.failed', 2), row('tool.failed', 3), row('approval.refused', 4), row('provider.call', 5), ...Array.from({ length: 14 }, (_, i) => row('turn.failed', 10 + i))]
  const f = failuresOf(rows)
  assert.equal(f.total, 17)
  assert.deepEqual(f.kinds.map((k) => [k.kind, k.n]), [['turn.failed', 14], ['tool.failed', 2], ['approval.refused', 1]])
  assert.equal(f.recent.length, 12)
  assert.equal(f.recent[0].at_unix_ms, 23, 'newest first')
  assert.deepEqual(failuresOf([]).kinds, [])
})

test('the machine: each fact with a state, and a fact Theseus did not report is not listed', () => {
  const m = Object.fromEntries(machineOf(health(), fmt).map((x) => [x.key, x]))
  assert.equal(m.up.value, '1h')
  assert.equal(m.disk.state, 'ok')
  assert.equal(m.disk.fraction, 0.2)
  assert.equal(m.memory.value, '3.0 GB')
  assert.equal(m.errors.state, 'wait')
  const low = Object.fromEntries(machineOf(health({ disk: { state: 'below_floor', free_mb: 900, total_mb: 1000, warn_mb: 5, floor_mb: 1000 }, store: { refused_records: 3 }, secrets: { ready: [], resolving: [], failed: [{ name: 'k', error: 'x' }] }, resident: undefined }), fmt).map((x) => [x.key, x]))
  assert.equal(low.disk.state, 'fault', 'as the daemon says it')
  const gone = machineOf(health({ disk: { state: 'unknown', free_mb: 0, total_mb: 0, warn_mb: 5, floor_mb: 1 } }), fmt).find((x) => x.key === 'disk')!
  assert.deepEqual([gone.value, gone.state, gone.fraction], ['it could not be read', 'wait', undefined])
  assert.equal(low.store.value, '3 records refused')
  assert.equal(low.secrets.state, 'fault')
  assert.equal(low.memory, undefined)
  assert.deepEqual(machineOf(undefined, fmt), [])
})

test('the machine is told by its own figures, apart from Theseus\u2019s, with the disk he builds on and its warning', () => {
  const G = 1024 ** 3
  const own = { host: 'harbour-light', cores: 64, load: [9, 11.42, 8], more_disks: 2, memory_total_bytes: 123 * G, memory_available_bytes: 96 * G, disks: [
    { point: '/home', records: true, state: 'ok', free_bytes: 200 * G, total_bytes: 295 * G }, { point: '/scratch', builds: true, state: 'short', free_bytes: 4 * G, total_bytes: 3500 * G }] }
  const all = machineOf(health({ machine: own }), fmt)
  const of = (who: string) => all.filter((f) => f.of === who).map((f) => f.key)
  assert.deepEqual(of('machine'), ['host_memory', 'load', 'disk:/home', 'disk:/scratch', 'more_disks'], 'and not the one disk twice')
  assert.ok(of('theseus').includes('up') && of('theseus').includes('memory'))
  const by = Object.fromEntries(all.map((f) => [f.key, f]))
  assert.equal(by.load.value, '11.4 on 64 cores')
  assert.match(by['disk:/scratch'].label, /Theseus.s builds/)
  assert.equal(by['disk:/scratch'].state, 'fault')
})

test('the range: the smallest window with 25 rows, and the first row for all of it', () => {
  const rows = Array.from({ length: 30 }, (_, i) => row('turn.started', NOW - 3 * 3600_000 + i, i))
  assert.equal(autoRange(rows, NOW), '6h', 'none in the last half hour, 30 in the last six hours')
  assert.equal(autoRange(rows.slice(0, 5), NOW), 'all')
  assert.equal(rangeStart('6h', NOW, rows), NOW - 6 * 3600_000)
  assert.equal(rangeStart('all', NOW, rows), rows[0].at_unix_ms, 'the first row, when it is older than a minute')
})

test('the last day by the hour is the last 24 hours: the oldest part of an hour is in it, and what is older is not', () => {
  const now = new Date(2026, 5, 15, 14, 30).getTime()
  const H = 3600_000
  const call = (ago: number, cost: number) => ({ at: now - ago, cost })
  const ended = (ago: number) => ({ kind: 'turn.ended', at_unix_ms: now - ago })
  const hours = hoursOf([call(23.75 * H, 1), call(24.1 * H, 50), call(0, 2)], [ended(23.75 * H), ended(24.1 * H), { kind: 'tool.failed', at_unix_ms: now }], now)
  assert.equal(hours.length, 25)
  assert.equal(new Date(hours[0].at).getHours(), 14)
  assert.equal(hours[0].cost, 1)
  assert.equal(hours[0].turns, 1)
  assert.equal(hours[24].cost, 2)
  assert.equal(hours.reduce((n, h) => n + h.cost, 0), 3)
  // On the hour itself, too: the first is then a whole hour and the last has just begun.
  const sharp = new Date(2026, 5, 15, 14, 0).getTime()
  assert.equal(hoursOf([{ at: sharp - 24 * H, cost: 1 }, { at: sharp, cost: 1 }], [], sharp).reduce((n, h) => n + h.cost, 0), 2)
})

const turn = (id: string, key: string, over: Partial<FleetTurn> = {}, calls = 0): FleetTurn => ({ key, name: key, what: key.startsWith('place:') ? 'place' : 'task', turn: { turn_id: id, session_id: 's', position: 1, at_ms: 1, ms: 5, usd: 0.1, loops: 1, calls }, ...over })

test('a turn says what came of it: his words, else what he did', () => {
  const failed = turn('a', 'work:x', {}, 2)
  failed.turn.failed = true
  assert.deepEqual([turn('a', 'work:x', { said: 'Done.' }, 3), turn('a', 'work:x', {}, 14), turn('a', 'work:x'), turn('a', 'work:x', { runs: true }, 1), failed].map(cameOf),
    ['Done.', 'Made 14 tool calls and said nothing', 'Said nothing', 'Still working', 'It failed after 2 tool calls'])
})

test('turns of one task in a row are one row, the newest first; two words in one place are two', () => {
  const rows = foldTurns([turn('1', 'work:x'), turn('2', 'work:x'), turn('3', 'place:dm'), turn('4', 'place:dm'), turn('5', 'work:x')])
  assert.deepEqual(rows.map((r) => r.map((t) => t.turn.turn_id)), [['1', '2'], ['3'], ['4'], ['5']])
})

test('behind each figure is the list of what it counts, and none is made up for a count Theseus does not list', () => {
  const c = countedOf(health({ wakes: [{ wake_id: 'wak_1', due_local: '16:00', note: '' }] }), [work('work:ses_1', 'ses_1'), work('place:web', 'ses_2')], [{ correlation_id: 'act_1', tool: 'proc.run', session_id: 'ses_1' }] as never, (s) => s ?? '')
  assert.deepEqual(Object.fromEntries(Object.entries(c).map(([k, v]) => [k, v.map((x) => [x.id, x.kind, x.to])])), {
    running: [['work:ses_1', 'run', '/session/ses_1'], ['place:web', 'conversation', '/session/ses_2']],
    approvals: [['act_1', 'run', '/?sel=q%3Aact_1']],
    wakes: [['wak_1', 'reminder', '/ops?lens=timeline']],
  })
  assert.equal(c.tools, undefined)
  assert.equal(c.held, undefined)
})

test('a kind of failure holds every one it counts, the newest first', () => {
  const f = failuresOf([row('turn.failed', 1, 1), row('tool.failed', 2, 2), row('turn.failed', 3, 3)])
  assert.deepEqual(f.kinds.map((k) => [k.kind, k.n, k.rows.map((r) => r.position)]), [['turn.failed', 2, [3, 1]], ['tool.failed', 1, [2]]])
  assert.deepEqual(f.all.map((r) => r.position), [3, 2, 1])
})

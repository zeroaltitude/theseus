// The one ship (344): her benches from every place's turns, the boats, the ports, and numbers that are the daemon's own.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { benchNodes, BENCHES_N, portsOf, shipModel, THESEUS, type Deck } from '../src/ship/benches.ts'
import type { DeckTurn, NodeInfo, PlaceSaid, SessionInfo, ShipDeckResult } from '../src/protocol.gen/index.ts'

const NOW = 1_800_000_000_000
const turn = (n: number, sid: string, o: Partial<DeckTurn> = {}): DeckTurn =>
  ({ turn_id: `t${n}`, session_id: sid, position: n, at_ms: NOW - 1e7 + n * 1000, ms: 500, usd: 0.25, loops: 2, calls: 3, ...o })
const session = (id: string, o: Partial<SessionInfo> = {}) =>
  ({ session_id: id, kind: 'conversation', label: null, created_at_unix_ms: 1, turns: 1, tool_calls: 0, cost_usd: 1, pending_confirms: 0, last_active_ms: NOW - 1e6, ...o }) as SessionInfo
const node = (n: number, sid: string, kind: string, at: number, detail: object = {}) =>
  ({ node_id: `n${n}`, kind, session_id: sid, position: n, at_unix_ms: at, turn_id: `t${Math.floor(n / 10)}`, text: 'hello', detail, bytes: 0 }) as NodeInfo
const deck = (o: Partial<ShipDeckResult> = {}): ShipDeckResult => ({
  turns: [turn(1, 'dm', { place: 'd:1' }), turn(2, 'web', { place: 'web', calls: 30 }), turn(3, 'boat')], places: { 'd:1': 'DM @ada', web: 'The web' },
  boats: [{ session_id: 'boat', out: true, at_ms: NOW, project: 'A chart' }, { session_id: 'home', out: false, at_ms: NOW - 3 * 86_400_000 }], out: 1, back_day: 0, back_week: 1,
  sessions: [session('dm'), session('web'), session('boat', { kind: 'task', turns: 9, execution_state: 'waiting' }), session('home', { kind: 'task', execution_state: 'complete' })],
  hands: { helper: 'boat' }, now: {}, ...o,
})
const draw = (d: ShipDeckResult, o: Partial<Deck> = {}) => shipModel({ deck: d, said: [], planks: [], read: [], span: 'week', ...o }, {
  executions: [], tasks: [], confirms: [], l1: new Set(), jobsRunning: new Set(), streaming: new Map(), failedAt: new Map(), reports: new Map(),
  born: new Map(), bornSessions: new Map(), reserved: new Map(), reach: [], now: NOW,
})

test('there is one ship, whose benches are every place’s turns in order, each with its place and its session', () => {
  const m = draw(deck())
  assert.deepEqual(m.vessels.map((v) => [v.id, v.kind]), [[THESEUS, 'conversation'], ['boat', 'task'], ['home', 'task']])
  assert.deepEqual(m.vessels[0].benches.map((b) => [m.benches[b].turnId, m.benches[b].place, m.benches[b].session]), [['t1', 'd:1', 'dm'], ['t2', 'web', 'web']])
  assert.equal(m.benches[1].calls, 30, 'its number is its own')
  assert.equal(m.lights.filter((l) => l.bench === 1 && l.kind === 'call').length, 12, 'and twelve oars are drawn')
  assert.ok(m.lights.every((l) => l.plain), 'what is drawn from a row says so')
  assert.deepEqual(['dm', 'web', 'helper'].map((s) => m.vessels[m.byId.get(s)!].id), [THESEUS, THESEUS, 'boat'], 'who speaks is aboard her, who helps aboard the boat')
})

test('a boat’s bench has its turn’s number in the task; one that is back has no line to her', () => {
  const m = draw(deck())
  assert.equal(m.benches.find((b) => b.turnId === 't3')!.n, 9)
  assert.deepEqual(m.tethers.map((t) => m.vessels[t.to].id), ['boat'])
  assert.equal(draw(deck(), { span: 'day' }).byId.has('home'), false, 'it came back three days ago')
})

test('a turn that runs has its bench from its nodes; one read in part is told by its row', () => {
  const d = deck({ now: { dm: 'place:d:1' } })
  const m = draw(d, { read: [node(90, 'dm', 'user_message', NOW), node(20, 'web', 'assistant_message', NOW - 1e7)] })
  const last = m.benches[m.vessels[0].benches.at(-1)!]
  assert.deepEqual([last.turnId, last.running, last.unbooked, last.place, last.session], ['t9', true, true, 'd:1', 'dm'])
  assert.ok(m.vessels[0].benches.slice(0, -1).every((b) => !m.benches[b].unbooked), 'an ended turn opens as itself')
  assert.equal(m.vessels[0].rig, 'sail')
  assert.ok(m.lights.filter((l) => l.turnId === 't2').every((l) => l.id.startsWith('row:')))
})

test('she holds her newest forty', () => {
  const turns = Array.from({ length: 60 }, (_, i) => turn(i + 1, 'dm', { place: 'd:1' }))
  const ids = [...new Set(benchNodes(deck({ turns }), []).map((n) => n.turn_id))]
  assert.deepEqual([ids.length, ids.at(-1)], [BENCHES_N, 't60'])
})

test('a port is lit while he talks there, and the one spoken in last is first', () => {
  const said = [{ place: 'old', name: '#quay', session: 'q', yours: true, line: 'Hm.', at_ms: NOW - 9e7 }, { place: 'd:1', name: 'DM @ada', session: 'dm', yours: false, line: 'Yes.', at_ms: NOW - 2e6 }] as PlaceSaid[]
  const ports = portsOf({ deck: deck({ now: { web: 'place:web' } }), said }, NOW)
  assert.deepEqual(ports.map((p) => [p.name, p.lit]), [['DM @ada', false], ['The web', true], ['#quay', false]])
})

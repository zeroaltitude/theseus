// Session states (`src/lib/sessionState.ts`, theseus-emqx), run by `npm test`: the derived state at the window's edges (the
// daemon's rule, line for line), the palette listing every session with the retired ones last, and the time machine's fold
// of the state rows.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import {
  busyOf, DEFAULT_RULE, deriveState, foldLife, paletteOrder, ruleOf, searchText,
  type Life,
} from '../src/lib/sessionState.ts'

const H = 3_600_000
const NOW = 1_800_000_000_000

const of = (turns: number, created: number, active: number, o: Record<string, unknown> = {}) =>
  ({ turns, created_ms: created, last_active_ms: active, busy: false, ...o }) as any

test('the window has two edges, and an empty session its grace', () => {
  assert.equal(deriveState(of(3, 0, NOW - 24 * H + 1), DEFAULT_RULE, NOW).state, 'live')
  assert.equal(deriveState(of(3, 0, NOW - 24 * H), DEFAULT_RULE, NOW).state, 'quiet')
  const created = NOW - H
  assert.equal(deriveState(of(0, created + 1, created + 1), DEFAULT_RULE, NOW).state, 'live', 'within its grace')
  assert.deepEqual(deriveState(of(0, created, created), DEFAULT_RULE, NOW), { state: 'retired', retired: { reason: 'empty', at_ms: NOW } })
  assert.equal(deriveState(of(0, created, created, { reopened_ms: NOW - 1 }), DEFAULT_RULE, NOW).state, 'live', 'reopened')
  // A window the daemon names is the one used.
  assert.equal(deriveState(of(3, 0, NOW - 2 * H), ruleOf({ live_window_ms: H, empty_grace_ms: H }), NOW).state, 'quiet')
})

test('busy reads live whatever its age or its retirement, and still says why it was retired', () => {
  const byHand = { reason: 'by_hand' as const, at_ms: 5 }
  assert.deepEqual(deriveState(of(4, 0, 0, { retired: byHand, busy: true }), DEFAULT_RULE, NOW), { state: 'live', retired: byHand })
  assert.equal(deriveState(of(4, 0, NOW, { retired: byHand }), DEFAULT_RULE, NOW).state, 'retired')
  assert.equal(busyOf({ execution_state: 'waiting', pending_confirms: 1 } as any), true)
  assert.equal(busyOf({ execution_state: 'queued', pending_confirms: 0 } as any), true)
  assert.equal(busyOf({ execution_state: 'waiting', pending_confirms: 0, attention: { level: 'needs_you' } } as any), true)
  assert.equal(busyOf({ execution_state: 'waiting', pending_confirms: 0, attention: { level: 'ready' } } as any), false)
})

const s = (id: string, state: string, o: Record<string, unknown> = {}) => ({ session_id: id, kind: 'conversation', state, ...o }) as any
const fleet = [
  s('a', 'live'), s('b', 'quiet'), s('c', 'retired'), s('d', 'retired'),
  s('t1', 'quiet', { kind: 'task', parent_session_id: 'a' }), s('t2', 'live', { kind: 'task', parent_session_id: 'c' }),
  s('old', undefined as any),
]

test('the palette lists every session, the retired ones after the others, and matches old titles', () => {
  const order = paletteOrder(fleet).map((x: any) => x.session_id)
  assert.equal(order.length, fleet.length, 'every session, whatever the filter')
  assert.deepEqual(order.slice(-2), ['c', 'd'])
  assert.match(searchText({ session_id: 'ses_x', title: 'Chart the reef', label: null, title_was: ['hi there'] } as any), /hi there/)
})

test('the time machine folds the state rows: a move both ways, a retirement, a reopen', () => {
  const lives = new Map<string, Life>()
  const row = (kind: string, sid: string, at: number, data: Record<string, unknown> = {}) => ({ kind, session_id: sid, at_unix_ms: at, data })
  foldLife(lives, row('session.superseded', 'old', 10, { superseded_by: 'new', place: 'dm:42' }))
  assert.deepEqual(lives.get('old'), { supersededBy: { session_id: 'new', at_ms: 10, place: 'dm:42' }, retired: { reason: 'superseded', at_ms: 10 } })
  assert.deepEqual(lives.get('new'), { supersedes: { session_id: 'old', at_ms: 10, place: 'dm:42' } })
  foldLife(lives, row('session.retired', 'new', 20, { reason: 'by_hand' }))
  assert.deepEqual(lives.get('new')!.retired, { reason: 'by_hand', at_ms: 20 })
  foldLife(lives, row('session.reopened', 'old', 30, { was: 'superseded' }))
  const old = lives.get('old')!
  assert.equal(old.retired, undefined)
  assert.equal(old.reopened, 30)
  assert.equal(old.supersededBy!.session_id, 'new', 'the history stays')
  foldLife(lives, row('turn.ended', 'old', 40))
  assert.equal(lives.get('old'), old, 'another kind changes nothing')
})

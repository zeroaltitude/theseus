// Now, and the drawers (GitHub issue 166): the words, what an address or a pin names, and what Ops shows by default over
// what the daemon says of each row. No list works out for itself where a thing belongs.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { DRAWERS, SHELVES, isDrawer, readDrawers, toggled, writeDrawers } from '../src/lib/shelf.ts'
import { paletteFinds } from '../src/lib/sessionState.ts'
import { orderOf, workSetOf } from '../src/simple/ops/workset.ts'
import { store } from './simple-ops-fixtures.ts'
import { NOW, record, view } from './ops-fixtures.ts'
import { shelved } from './shelve.ts'
import type { SessionInfo } from '../src/protocol.gen/index.ts'

const src = (f: string) => readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8')

test('the drawers are what is not shown now, and an address or a pin names them', () => {
  assert.equal(SHELVES.length, 12)
  assert.deepEqual(SHELVES.filter((s) => !DRAWERS.includes(s)), ['needs_you', 'in_flight', 'open', 'scheduled', 'paused', 'conversation'])
  assert.deepEqual(readDrawers('agents,done,nonsense,open'), ['done', 'agents'], 'in the order they are offered; now is no drawer')
  assert.deepEqual(readDrawers(null), [])
  assert.equal(writeDrawers(toggled(['agents'], 'done')), 'done,agents')
  assert.deepEqual(toggled(['done', 'agents'], 'done'), ['agents'])
})

const session = (id: string, over: Partial<SessionInfo>): SessionInfo => ({ session_id: id, kind: 'conversation', turns: 3, created_at_unix_ms: 1, last_active_ms: 5, tool_calls: 0, pending_confirms: 0, cost_usd: 0, labels: [], title: id, usage: {}, ...over } as unknown as SessionInfo)

test('an agent’s and a quiet conversation are in their drawers, a person’s in the list, each with its number', () => {
  const i = store()
  const w = workSetOf({ ...i, sessions: [session('ses_mine', { shelf: 'conversation' }), session('ses_claude', { shelf: 'agents' }), session('ses_busy', { shelf: 'agents', execution_state: 'running' }), session('ses_old', { shelf: 'quiet' })], views: [], tasks: [], records: [], confirms: [] })
  assert.deepEqual(w.resting.map((x) => x.session_id), ['ses_mine'])
  assert.deepEqual([w.drawers.agents?.n, w.drawers.agents?.working, w.drawers.quiet?.n, w.drawers.done?.n], [2, 1, 1, 0])
  assert.deepEqual(w.order, ['ses_mine'])
  assert.deepEqual(orderOf(w, ['agents', 'quiet']), ['ses_busy', 'ses_claude', 'ses_old'], 'the keys walk the drawers that are open')
})

test('what waits for him is listed first whatever is open, whoever started it', () => {
  const w = workSetOf(store())
  const needs = [...w.queue.map((q) => q.key), ...w.waiting.map((r) => r.id)]
  assert.ok(needs.length > 0)
  for (const open of [[], ['agents'], ['done', 'quiet']] as const) assert.deepEqual(orderOf(w, open).slice(0, needs.length), needs)
  const page = src('simple/Ops.tsx')
  assert.ok(page.indexOf('id="ops-needs"') < page.indexOf('<Drawers work='), 'and it stands above the drawers')
})

test('a panel of agents is in Agents, live or ended, with its number, until one of its roles asks him', () => {
  const by = { started: { by: 'agent', name: 'claude', others: true } } as const
  const role = (n: number, state: 'running' | 'done' | 'failed') => view(`exe_r${n}`, 'task', state, { session_id: `ses_r${n}`, title: `role ${n}`, panel: { id: 'pnl_1', title: 'Links', role: `role ${n}`, order: n, round: 1, at_round: 1, rounds: 1 }, ...by }, state === 'failed' ? 'needs_you' : undefined)
  const set = (views: ReturnType<typeof role>[]) => workSetOf({ ...shelved({ views, tasks: [], sessions: [], records: [], now: NOW }), confirms: [], history: [] })
  const w = set([role(1, 'done'), role(2, 'running')])
  assert.deepEqual([w.liveGroups.length, w.flight.length, w.drawers.agents?.groups.length, w.drawers.agents?.n, w.drawers.agents?.working], [0, 0, 1, 1, 1])
  const asks = set([role(1, 'failed'), role(2, 'running')])
  assert.deepEqual([asks.liveGroups.length, asks.drawers.agents?.n], [1, 0])
})

test('a panel that ended with a failure stands with its failure and is not in flight; dismissed, it is in its drawer', () => {
  const role = (n: number, state: 'done' | 'failed', over = {}) => view(`exe_r${n}`, 'task', state, { session_id: `ses_r${n}`, title: `role ${n}`, ended_at_ms: NOW - 1000, panel: { id: 'pnl_1', title: 'Links', role: `role ${n}`, order: n, round: 1, at_round: 1, rounds: 1, ended: 'a role failed' }, ...over }, state === 'failed' && !('dismissed' in over) ? 'needs_you' : undefined)
  const set = (over = {}) => workSetOf({ ...shelved({ views: [role(1, 'done'), role(2, 'failed', over)], tasks: [], sessions: [], records: [], now: NOW }), confirms: [], history: [] })
  const w = set()
  assert.deepEqual([w.queue.length, w.liveGroups.length, w.flight.length, w.needsGroups.length], [1, 0, 0, 1])
  const over = set({ dismissed: true })
  assert.deepEqual([over.queue.length, over.liveGroups.length, over.needsGroups.length, over.drawers.dismissed?.n], [0, 0, 0, 1])
})

test('a panel he paused is with what is paused, once, and in its number', () => {
  const role = (n: number) => view(`exe_r${n}`, 'task', 'waiting', { session_id: `ses_r${n}`, title: `role ${n}`, paused: true, panel: { id: 'pnl_1', title: 'Links', role: `role ${n}`, order: n, round: 1, at_round: 1, rounds: 1 } })
  const w = workSetOf({ ...shelved({ views: [role(1), role(2)], tasks: [], sessions: [], records: [], now: NOW }), confirms: [], history: [] })
  assert.deepEqual([w.liveGroups.length, w.flight.length, w.pausedGroups.length, w.paused.length, w.planned], [0, 0, 1, 0, 1])
  assert.equal(new Set(w.order).size, w.order.length)
})

test('everything the daemon says needs him is under Needs you, a proposal and a planned task that failed among them', () => {
  const records = [record('tsk_offer', { title: 'Say what happens when the clocks change', state: 'proposed' }), record('tsk_fell', { title: 'Paint it', state: 'failed' })]
  const w = workSetOf({ ...shelved({ views: [], tasks: [], sessions: [], records, now: NOW }), confirms: [], history: [] })
  assert.deepEqual(w.waiting.map((r) => r.id).sort(), ['tsk_fell', 'tsk_offer'])
  // One change proposed to a task with no session hides no other that has none.
  const offered = record('tsk_change', { title: 'Hang it lower', state: 'accepted', proposal: { by: 'ses_x', card: 'act_1', base_version: 1, at_ms: NOW } as never })
  const mixed = workSetOf({ ...shelved({ views: [], tasks: [], sessions: [], records: [offered, ...records], now: NOW }), confirms: [], history: [] })
  const here = new Set([...mixed.queue.map((q) => q.key), ...mixed.waiting.map((r) => r.id)])
  assert.ok(mixed.queue.length === 1 && here.has('tsk_fell') && here.has('tsk_offer'), JSON.stringify([...here]))
  for (const i of [store()]) { const x = workSetOf(i); const told = new Set([...x.queue.map((q) => q.sessionId), ...x.waiting.map((r) => r.sessionId ?? r.id)]); for (const r of x.rows) if (r.shelf === 'needs_you' && r.kind !== 'ask' && !r.panel) assert.ok(told.has(r.sessionId ?? r.id) || r.asks > 0, r.id) }
})

test('what finished since he looked opens the drawers it is in, and they show exactly those first', () => {
  const t = (id: string, state: 'done' | 'cancelled', over = {}) => view(`exe_${id}`, 'task', state, { session_id: `ses_${id}`, title: id, ended_at_ms: NOW - 60_000, ...over })
  const set = (views: ReturnType<typeof t>[]) => workSetOf({ ...shelved({ views, tasks: [], sessions: [], records: [], now: NOW }), confirms: [], history: [] })
  const lone = set([t('stopped', 'cancelled')])
  assert.deepEqual([lone.unseen.n, lone.unseen.drawers], [1, ['dropped']], 'a lone cancelled task is in Won’t do, not in Done')
  const w = set([t('old', 'done', { cleared_at_ms: NOW, ended_at_ms: NOW - 1000 }), t('new', 'done'), t('stopped', 'cancelled')])
  assert.deepEqual([w.unseen.n, w.unseen.drawers], [2, ['done', 'dropped']])
  assert.deepEqual(orderOf(w, ['done']), ['ses_new', 'ses_old'], 'the one he has not looked at stands first')
  assert.equal(w.unseen.drawers.flatMap((d) => w.drawers[d]!.rows.filter(w.unseen.has)).length, w.unseen.n)
})

test('a search looks in the drawers too; with nothing typed they are left out', () => {
  const all = [session('ses_mine', { shelf: 'conversation' }), session('ses_claude', { shelf: 'agents' }), session('ses_unsaid', {})]
  assert.deepEqual(paletteFinds(all, ' ').map((s) => s.session_id), ['ses_mine', 'ses_unsaid'])
  assert.equal(paletteFinds(all, 'c').length, 3)
  assert.match(src('components/Shell.tsx'), /isDrawer\(s\.shelf\) && `in \$\{SHELF_NAME/, 'each find says which drawer it is in')
})

test('no page decides for itself which list a row is in', () => {
  for (const f of ['simple/Ops.tsx', 'simple/ops/workset.ts']) assert.ok(!/quiet_after|86_400_000 \* 3|3 \* 86_400_000|started\?\.others \?/.test(src(f)), f)
  assert.ok(isDrawer('quiet') && !isDrawer(undefined))
})

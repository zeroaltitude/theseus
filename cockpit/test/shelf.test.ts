// Now, and the drawers (GitHub issue 166): the words, what an address or a pin names, and what Ops shows by default over
// what the daemon says of each row. No list works out for itself where a thing belongs.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { DRAWERS, SHELVES, isDrawer, readDrawers, toggled, writeDrawers } from '../src/lib/shelf.ts'
import { paletteFinds } from '../src/lib/sessionState.ts'
import { orderOf, workSetOf } from '../src/simple/ops/workset.ts'
import { store } from './simple-ops-fixtures.ts'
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

// The fleet's list and tree (343), on the made-up fleet of the stand-in.
import test from 'node:test'
import assert from 'node:assert/strict'
import { BACK_FIRST, counted, decksOf, headWords, openedOf, STANDS, treeOf, withWaits, type Sort } from '../src/lib/fleet.ts'
import { waitingIds } from '../src/ops/waits.ts'
import { needsOf } from './stand-in/answers.ts'
import { fleetOf } from './stand-in/fleet.ts'
import { made, oneOfEach } from './stand-in/data.ts'

const now = Date.now()
const world = made(now, oneOfEach)
const needs = needsOf(world)
const fleet = (older = false) => { const l = fleetOf(world, now, { older }); return { ...l, rows: withWaits(l.rows, waitingIds(needs, []), needs) } }
const sort: Sort = { k: 'at_ms', desc: true }
const plain = { show: null, q: '', sort }

test('the decks stand in their order, what asks him first, and a long deck says how many more', () => {
  const { rows } = fleet()
  const decks = decksOf(rows, plain)
  assert.deepEqual(decks.map((d) => d.deck), ['ship', 'out', 'back', 'port', 'before'])
  assert.deepEqual(decks[1].rows.map((r) => r.state), ['asks', 'working', 'working', 'waiting'])
  assert.deepEqual([decks[2].rows.length, decks[2].n], [BACK_FIRST, 14])
  assert.deepEqual(headWords(decks[2]), ['Back in the last 7 days', '14 tasks'])
  // The sum is the whole deck's, shown or not.
  assert.equal(decks[2].usd, rows.filter((r) => r.deck === 'back').reduce((a, r) => a + r.usd, 0))
  assert.deepEqual(decksOf(rows, { ...plain, sort: { k: 'usd', desc: false } })[3].rows.map((r) => r.name)[0], '#workshop')
  assert.deepEqual(counted(rows, 261), { out: 4, asks: 1, back: 14, port: 5, older: 261 })
})

test('what waits for him is the one list: where it was asked, each once, a failure never, and not without the list', () => {
  const plain = { part: 'work' as const, deck: 'out' as const, state: 'waiting' as const, name: 'Writer ⧉ A chart', line: 'asked in DM @ana', turns: 1, tools: 0, tokens_in: 0, cached: 0, tokens_out: 0, usd: 0, at_ms: 1 }
  const rows = [
    { ...plain, key: 'work:ses_a', open: 'ses_a', hands: [{ session: 'ses_b', under: 'ses_a', name: 'a', check: false, state: 'working' as const, turns: 1, tools: 0, usd: 0 }] },
    { ...plain, key: 'work:ses_c', open: 'ses_c' },
    { ...plain, key: 'place:x', part: 'place', deck: 'port' as const, line: '2 talks', open: 'ses_d', asks: ['act_1', 'act_2', 'act_over'] },
  ]
  const why = { what: 'May it run?', why: '', suggest: '' }
  const list = { act_1: why, act_2: why, exe_b: why, tsk_c: { ...why, failed: true }, tsk_plan: why }
  const shown = withWaits(rows, waitingIds(list, []), list)
  assert.deepEqual(shown.map((r) => [r.state, r.waits, r.line]), [['asks', 1, 'May it run? · asked in DM @ana'], ['waiting', 0, 'asked in DM @ana'], ['asks', 2, 'May it run?']])
  assert.equal(shown[0].name, 'Writer · A chart')
  assert.equal(counted(shown, 0).asks, 3)
  assert.ok(withWaits(rows, [], undefined).every((r) => r.state === 'waiting'))
})

test('a chip shows its own, whole; a search reads the older ones too', () => {
  const { rows } = fleet(true)
  assert.ok(!decksOf(rows, plain).some((d) => d.deck === 'older'))
  assert.deepEqual(decksOf(rows, { ...plain, show: 'older' }).map((d) => [d.deck, d.rows.length]), [['older', 40]])
  assert.equal(decksOf(rows, { ...plain, show: 'back' })[0].rows.length, 14)
  assert.deepEqual(decksOf(rows, { ...plain, show: 'asks' }).flatMap((d) => d.rows.map((r) => r.name)), ['Choose the paper for salt air'])
  assert.deepEqual(decksOf(rows, { ...plain, q: ' OLDER errand, the 7TH' }).map((d) => d.deck), ['older'])
})

test('the tree has each boat right of the ship and each hand right of its boat, none on another', () => {
  const { rows } = fleet()
  const out = rows.filter((r) => r.deck !== 'back' || r.open === 'ses_arch01')
  // A routine's run was started by nothing that is on the page: it hangs under its boat.
  out.find((r) => r.open === 'ses_loads')!.hands = [{ session: 'run', under: 'elsewhere', name: 'a run', check: false, state: 'working', turns: 1, tools: 0, usd: 0 }]
  const tree = treeOf(out)
  const at = (id: string) => tree.find((l) => l.id === id)!
  assert.equal(tree.length, 1 + 5 + 3)
  assert.ok(tree.every((l) => !l.under || at(l.under).x < l.x))
  assert.equal(at('run').under, 'work:ses_loads')
  assert.equal(at('work:ses_arch01').y, (at('ses_writ02').y + at('ses_revi02').y) / 2)
  assert.equal(new Set(tree.map((l) => `${l.x},${l.y}`)).size, tree.length)
  assert.deepEqual(treeOf([]), [])
})

test('what is open is told by its key, a helper by its session, and what is not on the page still opens', () => {
  const { rows } = fleet()
  const at = (open: string) => { const o = openedOf(rows, open); return [o.row?.name, o.hand?.name, o.sid] }
  assert.deepEqual(at('place:web'), ['The web', undefined, 'ses_talk1'])
  assert.deepEqual(at('ses_arch01'), ['How a tide reads at a glance', undefined, 'ses_arch01'])
  assert.deepEqual(at('ses_writ02'), ['How a tide reads at a glance', 'the writer', 'ses_writ02'])
  assert.deepEqual(at('work:ses_gone'), [undefined, undefined, 'ses_gone'])
})

test('no word of the page says session', () => {
  const words = [...Object.values(STANDS).map(([w]) => w), ...decksOf(fleet(true).rows, { ...plain, q: 'e' }).flatMap(headWords)]
  assert.ok(!words.some((w) => /session/i.test(w)))
})

// What goes on now, in words (348), and both bars in a real browser: what they say, what they read for it, and a phone's width.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { FleetTurn, NodeInfo } from '../src/protocol.gen/index.ts'
import { answered, asked, partWords } from '../src/lib/atwork.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, oneOfEach } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

test('a place and a task are counted once each, in the order asked for, and nothing else is', () => {
  const keys = ['work:ses_a', 'place:web', 'work:ses_a', 'work:ses_b', undefined, 'upkeep:judging']
  assert.equal(partWords(keys), '1 place, 2 tasks')
  assert.equal(partWords(keys, ['work', 'place'], ' · '), '2 tasks · 1 place')
  assert.equal(partWords([]), '')
})

test('a turn goes by its own name, one that was not asked for by its session’s', () => {
  const of = asked([{ session_id: 'ses_a', turn_id: 't1' }, { session_id: null }, { session_id: 'ses_b' }, { session_id: 'ses_a', turn_id: 't1' }])
  assert.deepEqual(of, [['ses_a', null], ['ses_b', null], ['ses_a', 't1']])
  const get = answered(of, [['place:dm', 'DM'], ['work:ses_b', 'Chart'], ['place:web', 'The web']])
  assert.deepEqual([get('ses_a', 't1')?.[1], get('ses_a', 't9')?.[1], get('ses_b')?.[0], get('ses_c'), get(null)], ['The web', 'DM', 'work:ses_b', undefined, undefined])
})

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
let busy = false
let newer = 0
before(async () => {
  if (skip) return
  const world = answersOf(made(Date.now(), oneOfEach))
  s = await standIn(DIST, (method, p) => {
    const r = world(method, p) as { nodes: NodeInfo[]; turns?: FleetTurn[] }
    if (!busy || (p?.session_id ?? 'ses_talk1') !== 'ses_talk1') return r
    // A talk whose newest turn has eighty nodes, and `newer` turns elsewhere since.
    if (method === 'session.history') {
      const nodes = Array.from({ length: 82 }, (_, i): NodeInfo => ({ ...r.nodes[0], node_id: `nod_b${i}`, position: i + 1, kind: 'assistant_message', turn_id: i < 2 ? 'trn_old' : 'trn_new', text: i < 2 ? `Older words ${i}` : `Newer words ${i}` }))
      return { ...r, nodes: nodes.filter((n) => n.position < Number(p.before ?? 99)).slice(-Number(p.n ?? 99)) }
    }
    if (method !== 'fleet.now' || !p?.turns) return r
    const turn = (id: string, session_id: string, position: number): FleetTurn => ({ ...r.turns![1], runs: undefined, key: `place:${session_id}`, name: 'DM @ana', what: 'place', said: `Came of ${id}`, turn: { ...r.turns![1].turn, turn_id: id, session_id, position } })
    return { ...r, turns: [...Array.from({ length: newer }, (_, i) => turn(`trn_x${i}`, 'ses_talk2', 200 + i)), turn('trn_new', 'ses_talk1', 82), turn('trn_old', 'ses_talk1', 2)].slice(0, Number(p.turns)) }
  })
  b = await Browser.open()
  await b.calm()
})
after(async () => { await b?.close(); await s?.close() })
const AT = '[data-testid="at-work"]'

test('the bars say who is at work, and read no list of every session, execution or task for it', { skip }, async () => {
  await b.size(1440, 900)
  await b.go(`http://127.0.0.1:${s.port}/systems`, AT)
  await b.until(`document.querySelector('${AT}').textContent.includes('1 place, 2 tasks')`)
  await b.settle(600)
  const whole = s.asked.filter((a) => ['session.list', 'execution.list', 'fleet.list', 'ship.deck'].includes(a.method) || (a.method === 'task.list' && !(a.params as { bare?: boolean }).bare))
  assert.deepEqual(whole, [])
})

test('on a phone nothing in the bar lies over another thing or outside it', { skip }, async () => {
  await b.size(390, 844, true)
  await b.go(`http://127.0.0.1:${s.port}/speed`, AT)
  await b.until(`document.querySelector('${AT}').textContent.includes('1 place, 2 tasks')`)
  const boxes = await b.eval<[number, number][]>(`[...document.querySelectorAll('.brass-bar > *, .brass-bar > .ml-auto > *')].filter((x) => !x.matches('.absolute, .ml-auto')).map((x) => x.getBoundingClientRect()).filter((r) => r.width > 0).map((r) => [Math.round(r.left), Math.round(r.right)])`)
  assert.ok(boxes.length >= 4, JSON.stringify(boxes))
  boxes.forEach(([left, right], i) => assert.ok(right <= 390 && left >= (boxes[i - 1]?.[1] ?? 0), JSON.stringify(boxes)))
  assert.equal(await b.eval(`(() => { const x = document.querySelector('${AT}'); return x.scrollWidth <= x.clientWidth })()`), true, 'the words are whole')
})

test('a press on the ship’s log goes to the turns of then, and a drag stays on the page', { skip }, async () => {
  await b.size(1440, 900)
  await b.go(`http://127.0.0.1:${s.port}/speed`, '.log-well')
  await b.until(`/since/.test(document.querySelector('.log-bar').textContent)`)
  const slide = (to: number) => b.eval(`(() => { const w = document.querySelector('.log-well'), r = w.getBoundingClientRect(); w.setPointerCapture = () => {}; const at = (type, x) => w.dispatchEvent(new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, clientX: r.left + x, clientY: r.top + 9 })); at('pointerdown', 300); at('pointermove', ${to}); return new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => { at('pointerup', ${to}); ok(1) }))) })()`)
  await slide(420)
  await b.until(`/[?&]t=\\d+/.test(location.search)`)
  assert.equal(await b.eval('location.pathname'), '/speed')
  await slide(300)
  await b.until(`location.pathname === '/ship' && /[?&]t=\\d+/.test(location.search)`)
})

test('a press on one of the newest turns opens that very turn at the right, and its words are not the talk’s first', { skip }, async () => {
  await b.size(1440, 900)
  await b.go(`http://127.0.0.1:${s.port}/telemetry`, '.sf-turn')
  assert.match(await b.eval<string>(`document.querySelector('.sf-turn b').textContent`), /^Still working$/)
  await b.eval(`[...document.querySelectorAll('.sf-turn')].find((x) => x.textContent.includes('two staples') || x.textContent.includes('Two staples')).click()`)
  await b.until(`document.querySelector('.sf-turnside [data-turn][data-linked="1"]')`)
  const [id, shown] = await b.eval<string[]>(`[new URLSearchParams(location.search).get('turn'), document.querySelector('.sf-turnside [data-linked="1"]').dataset.turn]`)
  assert.equal(shown, id)
  await b.eval(`document.querySelector('.sf-turnside-x').click()`)
  await b.until(`!document.querySelector('.sf-turnside') && !location.search.includes('turn=')`)
})

test('an older turn of a busy talk shows its own words, and the panel stays when forty newer ones have come', { skip }, async () => {
  busy = true
  await b.go(`http://127.0.0.1:${s.port}/telemetry`, '.sf-turn')
  const press = (id: string) => b.eval(`[...document.querySelectorAll('.sf-turn')].find((x) => x.textContent.includes('Came of ${id}')).click()`)
  const aside = () => b.eval<string>(`document.querySelector('.sf-turnside')?.textContent ?? ''`)
  const box = () => b.eval<boolean>(`!!document.querySelector('.sf-turnside textarea')`)
  await press('trn_old')
  await b.until(`document.querySelector('.sf-turnside')?.textContent.includes('Older words 1')`)
  assert.doesNotMatch(await aside(), /Newer words/)
  assert.equal(await box(), false, 'an older turn is read, not gone on from')
  await press('trn_new')
  await b.until(`document.querySelector('.sf-turnside textarea') && document.querySelector('.sf-turnside').textContent.includes('Newer words 81')`)
  newer = 41
  s.push('execution.changed', {})
  await b.until(`document.querySelector('.sf-turn').textContent.includes('Came of trn_x0')`)
  assert.equal(await box(), true, 'it stays, with the box he writes in')
  assert.equal(await b.eval(`[...document.querySelectorAll('.sf-turn')].some((x) => x.textContent.includes('Came of trn_new'))`), false, 'though it is off the list')
})

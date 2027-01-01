// A task in the hand (GitHub issue 157): where it can go, what a drop there says and sends, and the same by keyboard.
// Pure first, then in a real browser on the made-up world: a mouse, a finger, the keys, Escape, and a page that changed.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { PlanActParams, TaskRecord } from '../src/protocol.gen/index.ts'
import { besides, canTake, DEEPEST, dropOn, offered, partOf, sameWay, stepAct, tasksToGoUnder, type Spot } from '../src/plan/drag.ts'
import { whenAct } from '../src/lib/planmore.ts'
import { keepPlaces } from '../src/lib/plans.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const rec = (id: string, parent?: string, more: Partial<TaskRecord> = {}): TaskRecord => ({ id, version: 1, title: id, objective: '', acceptance: [], state: 'accepted', parent, deps: [], owner: 'owner', origin: { session: 's', principal: 'o' }, evidence: [], created_at_ms: 0, updated_at_ms: 0, ...more }) as unknown as TaskRecord
const all = [
  rec('harbour', undefined, { kind: 'project', version: 7 }), rec('drawings', 'harbour', { kind: 'milestone', version: 4 }), rec('old', undefined, { kind: 'project', state: 'done' }),
  rec('chart', 'drawings', { version: 3 }), rec('ink', 'chart'), rec('rope', 'harbour'), rec('gone', 'harbour', { state: 'done' }), rec('run', 'chart', { session: 'ses_1' }),
  rec('milk', 'tsk_inbox'), rec('salt'), rec('step', 'run'),
]
const by = new Map(all.map((r) => [r.id, r]))
const his = Object.fromEntries(all.filter((r) => !r.kind && !r.session && r.id !== 'step').map((r) => [r.id, {}]))
const get = (...ids: string[]) => ids.map((id) => by.get(id)!)
const drop = (ids: string[], kind: Spot['kind'], id: string) => dropOn(get(...ids), { kind, id }, by, his)
const no = (d: ReturnType<typeof drop>) => ('no' in d ? d.no : assert.fail(JSON.stringify(d.act)))

test('onto a place or a task it moves, between two lines it takes a place in his order, and the words say which', () => {
  const said = (ids: string[], kind: Spot['kind'], id: string) => { const d = drop(ids, kind, id); return 'act' in d ? [d.words, d.act] : d }
  assert.deepEqual(said(['milk'], 'into', 'harbour'), ['into harbour', { do: 'move', ids: ['milk'], to: 'harbour' }])
  assert.deepEqual(said(['milk'], 'into', 'drawings'), ['into harbour › drawings', { do: 'move', ids: ['milk'], to: 'drawings' }])
  assert.deepEqual(said(['rope'], 'into', 'tsk_inbox'), ['into Inbox', { do: 'move', ids: ['rope'], to: 'inbox' }])
  assert.deepEqual(said(['milk'], 'into', 'chart'), ['under “chart”', { do: 'move', ids: ['milk'], to: 'chart' }])
  assert.deepEqual(said(['milk'], 'before', 'chart'), ['before “chart”', { do: 'order', id: 'milk', before: 'chart' }])
  assert.deepEqual(said(['milk'], 'after', 'salt'), ['after “salt”', { do: 'order', id: 'milk', after: 'salt' }])
})

test('the act carries what it was decided by: what he holds, where it goes, and all above that', () => {
  const d = drop(['milk'], 'before', 'ink')
  assert.ok('act' in d)
  assert.deepEqual(d.seen.map((r) => [r.id, r.version]), [['milk', 1], ['ink', 1], ['chart', 3], ['drawings', 4], ['harbour', 7]])
})

test('what cannot be is said, and where he began says nothing', () => {
  assert.equal(no(drop(['chart'], 'into', 'chart')), '')
  assert.match(no(drop(['chart'], 'into', 'ink')), /hangs under what you hold/)
  assert.match(no(drop(['chart'], 'before', 'ink')), /hangs under what you hold/)
  assert.match(no(drop(['chart'], 'into', 'drawings')), /there already/)
  assert.match(no(drop(['salt'], 'into', 'tsk_inbox')), /there already/)
  assert.match(no(drop(['milk'], 'into', 'gone')), /ended/)
  assert.match(no(drop(['milk'], 'into', 'old')), /ended/)
  assert.match(no(drop(['milk'], 'into', 'run')), /a run holds no tasks/)
  assert.match(no(drop(['milk'], 'into', 'step')), /agent/)
  assert.match(no(drop(['milk'], 'into', 'nowhere')), /not here any more/)
  assert.match(no(drop(['milk', 'rope'], 'before', 'chart')), /one task at a time/)
})

test('several go in one act, a part with its whole and not twice', () => {
  const d = drop(['chart', 'ink', 'milk'], 'into', 'harbour')
  assert.deepEqual('act' in d && d.act, { do: 'move', ids: ['chart', 'milk'], to: 'harbour' })
  assert.deepEqual('act' in d && d.seen.map((r) => r.id), ['chart', 'milk', 'ink', 'harbour'], 'the part too: where it has gone elsewhere since, nothing moves')
})

test('a line is taken only where all it is drawn under is as the page knows it now', () => {
  assert.ok(sameWay(by.get('ink')!, by, by))
  const moved = new Map([...by, ['chart', rec('chart', 'harbour', { version: 4 })] as const])
  assert.ok(!sameWay(by.get('ink')!, by, moved), 'what it hangs under has gone elsewhere since')
  assert.ok(sameWay(by.get('milk')!, by, moved))
  assert.ok(sameWay(rec('new'), by, by), 'one the page does not know yet is judged by the daemon')
})

test('“Move to…” finds his tasks by their words, those a drop could go under and no other', () => {
  const found = (id: string, words: string) => tasksToGoUnder(get(id), all, his, words).map((t) => [t.id, t.of])
  assert.deepEqual(found('milk', 'r'), [['rope', 'harbour'], ['chart', 'harbour › drawings']])
  assert.deepEqual(found('chart', 'ink'), [], 'it hangs under what he moves')
  assert.deepEqual(found('ink', 'chart'), [], 'it is there already')
})

test('where Theseus begins then, a time is its start or its date; of his own it is when he is reminded', () => {
  const sent = (begins: boolean, starts: boolean, at: string) => { const a = whenAct('rope', begins, starts, at); return a.do === 'edit' && a.patch }
  assert.deepEqual(sent(true, true, 'fri 09:00'), { start: 'fri 09:00' })
  assert.deepEqual(sent(true, false, 'none'), { due: 'none' })
  assert.deepEqual(sent(false, false, 'due'), { help: 'remind', remind: 'due' })
  assert.deepEqual(sent(false, false, 'keep'), { help: 'keep' })
})

test('no deeper than the daemon lets tasks hang, counting what hangs under it', () => {
  const chain = Array.from({ length: DEEPEST }, (_, i) => rec(`d${i}`, i ? `d${i - 1}` : 'harbour'))
  const deep = new Map([...by, ...chain.map((r) => [r.id, r] as const)])
  const mine = { ...his, ...Object.fromEntries(chain.map((r) => [r.id, {}])) }
  const onto = (held: string, id: string) => dropOn([deep.get(held)!], { kind: 'into', id }, deep, mine)
  assert.ok('act' in onto('milk', `d${DEEPEST - 2}`))
  assert.ok('no' in onto('milk', `d${DEEPEST - 1}`))
  assert.ok('no' in onto('chart', `d${DEEPEST - 2}`), 'it has a part of its own')
})

test('what can be taken is his, by the daemon’s word, open, and no run, project or milestone', () => {
  assert.deepEqual(all.filter((r) => canTake(r, his)).map((r) => r.id), ['chart', 'ink', 'rope', 'milk', 'salt'])
})

test('a line has three parts, or one where the list is in no order of his', () => {
  assert.deepEqual([102, 120, 138].map((y) => partOf(y, 100, 40)), ['before', 'into', 'after'])
  assert.deepEqual([102, 138].map((y) => partOf(y, 100, 40, false)), ['into', 'into'])
})

test('one place earlier, later, or to the head, among those beside it in the daemon’s order', () => {
  const next = ['salt', 'milk', 'rope', 'chart', 'ink']
  assert.deepEqual(besides(by.get('milk')!, by, next, his).map((r) => r.id), ['salt', 'milk'])
  const step = (id: string, how: 'earlier' | 'later' | 'first') => stepAct(by.get(id)!, how, by, next, his)?.act ?? null
  assert.deepEqual(step('milk', 'earlier'), { do: 'order', id: 'milk', before: 'salt' })
  assert.deepEqual(step('salt', 'later'), { do: 'order', id: 'salt', after: 'milk' })
  assert.deepEqual(step('milk', 'first'), { do: 'order', id: 'milk', before: 'salt' })
  assert.deepEqual([step('salt', 'earlier'), step('salt', 'first'), step('milk', 'later'), step('ink', 'later')], [null, null, null, null])
})

test('what an act ended keeps the place it had, and what is new takes its own', () => {
  assert.deepEqual(keepPlaces(['a', 'b', 'c', 'd'], ['a', 'd']), ['a', 'b', 'c', 'd'])
  assert.deepEqual(keepPlaces(['a', 'b', 'c'], ['c', 'x', 'b']), ['a', 'c', 'x', 'b'], 'the order he has made since holds for the rest')
  assert.deepEqual(keepPlaces([], ['a']), ['a'])
})

test('where no place is in sight, those it can go to are offered: not where it is, not what has ended', () => {
  const list = (id: string, looked: string | null) => offered(get(id), all.filter((r) => r.kind === 'project'), by, looked, his).map((o) => o.id)
  assert.deepEqual(list('milk', null), ['harbour'])
  assert.deepEqual(list('milk', 'harbour'), ['harbour', 'drawings'])
  assert.deepEqual(list('chart', 'harbour'), ['tsk_inbox', 'harbour'])
})

// ---------------------------------------------------------------- in a browser
// (`on` opens a page on a world of its own; `take` leaves the button down.)

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })
async function on(path: string, ready: string, run: (sent: () => PlanActParams['act'][]) => Promise<void>, size: [number, number, boolean] = [1440, 900, false]) {
  s = await standIn(DIST, answersOf(made(Date.now())))
  try {
    await b.size(...size)
    await b.send('Emulation.setTouchEmulationEnabled', { enabled: size[2], maxTouchPoints: 1 })
    await b.go(`http://127.0.0.1:${s.port}${path}`, ready)
    await run(() => s.asked.filter((a) => a.method === 'project.act' && !(a.params as PlanActParams).look).map((a) => (a.params as PlanActParams).act))
  } finally { await s.close() }
}
const line = (id: string) => `[data-col="main"] [data-line="${id}"]`
const text = (q: string) => b.eval<string>(`document.querySelector(${JSON.stringify(q)})?.innerText ?? ''`)
/** A mouse that takes a line and goes there in a few steps; it is still down. */
async function take(from: string, to: string, part = 0.5) {
  const a = await b.at(from), z = await b.at(to, part)
  await b.mouse('mousePressed', a.x, a.y)
  for (const f of [0.1, 0.5, 0.9, 1]) await b.mouse('mouseMoved', a.x + (z.x - a.x) * f, a.y + (z.y - a.y) * f)
  return z
}
const order = () => b.eval<string[]>(`[...document.querySelectorAll('[data-col="main"] .wk-lines[data-ordered] > [data-line]')].map((e) => e.dataset.line)`)

test('a mouse takes a task to a project: it is said while he holds it, sent once when he lets go, opened by nothing, and undone', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const z = await take(line('tsk_compass'), '[data-into="tsk_birds"]')
  await b.until('document.querySelector(".pl-hand")')
  assert.match(await text('.pl-hand'), /Ask about the compass repair[^]*into Field guide to the shore birds/)
  assert.equal(await b.eval('document.querySelector("[data-into=tsk_birds]").dataset.drop'), 'into')
  assert.deepEqual(sent(), [], 'holding sends nothing')
  const at = await b.eval('location.search')
  await b.mouse('mouseReleased', z.x, z.y)
  await b.until('document.querySelector(".wk-said")')
  assert.deepEqual(sent(), [{ do: 'move', ids: ['tsk_compass'], to: 'tsk_birds' }])
  assert.equal(await b.eval('location.search'), at, 'letting go is no press on what lies there')
  assert.equal(await b.eval('!!document.querySelector(".pl-hand, .pl-tray, [data-drop], [data-held]") || document.documentElement.hasAttribute("data-holding")'), false)
  await b.eval(`[...document.querySelectorAll('.wk-said button')].find((x) => x.textContent.includes('Undo')).click()`)
  await b.until('document.querySelector(".wk-said")?.innerText.startsWith("Undone")')
}))

test('between two lines it stands there from then on; on the middle of one it hangs under it', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const was = await order()
  const [first, last] = [was[0], 'tsk_compass']
  assert.notEqual(first, last)
  let z = await take(line(last), line(first), 0.08)
  assert.match(await text('.pl-hand'), /before “/)
  await b.mouse('mouseReleased', z.x, z.y)
  await b.until(`document.querySelector('[data-col="main"] .wk-lines[data-ordered] > [data-line]').dataset.line === ${JSON.stringify(last)}`)
  assert.deepEqual((await order()).slice(0, 2), [last, first])
  z = await take(line(last), line('tsk_oars'))
  assert.match(await text('.pl-hand'), /under “Varnish the oars/)
  await b.mouse('mouseReleased', z.x, z.y)
  await b.until(`getComputedStyle(document.querySelector(${JSON.stringify(line(last))})).getPropertyValue('--d').trim() === '1'`)
  assert.deepEqual(sent().map((a) => a.do), ['order', 'move'])
}))

test('Escape puts it back, a drop on nothing too, and a press that hardly moves opens the task as ever', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  let z = await take(line('tsk_compass'), '[data-into="tsk_birds"]')
  await b.key('Escape')
  await b.until('!document.querySelector(".pl-hand")')
  await b.mouse('mouseReleased', z.x, z.y)
  z = await take(line('tsk_compass'), '.wk-search')
  await b.mouse('mouseReleased', z.x, z.y)
  await b.settle(80)
  assert.deepEqual(sent(), [])
  const a = await b.at(line('tsk_compass'))
  await b.mouse('mousePressed', a.x, a.y)
  await b.mouse('mouseMoved', a.x + 2, a.y + 1)
  await b.mouse('mouseReleased', a.x + 2, a.y + 1)
  await b.until('location.search.includes("sel=tsk_compass")')
}))

test('what he is shown stands still while he holds a task, and a place that changed since is refused and said', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const was = await order()
  const z = await take(line('tsk_compass'), '[data-into="tsk_birds"]')
  // Another page renames the project and adds a task meanwhile.
  s.answers('project.act', { act: { do: 'edit', id: 'tsk_birds', patch: { title: 'Birds of the shore' } } })
  s.answers('project.act', { act: { do: 'add', to: 'inbox', title: 'A thing from elsewhere' } })
  s.push('task.changed', {})
  await b.settle(400)
  assert.deepEqual(await order(), was)
  await b.mouse('mouseReleased', z.x, z.y)
  await b.until('document.querySelector(".wk-said:not([data-ok])")')
  assert.equal(sent().length, 1)
  await b.until(`document.querySelector('[data-into="tsk_birds"]').innerText.includes('Birds of the shore')`)
  assert.ok((await order()).includes('tsk_compass'), 'it did not move')
}))

test('a finger on the grip moves it to a place that comes to him; on the line it scrolls, and rests, and moves nothing', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const on_ = await b.at(line('tsk_compass'))
  await b.finger(on_, { x: on_.x, y: on_.y - 60 }, { x: on_.x, y: on_.y - 200 })
  await b.settle(80)
  assert.deepEqual(sent(), [], 'the line itself scrolls')
  await b.eval(`document.querySelector(${JSON.stringify(line('tsk_compass'))}).scrollIntoView({ block: 'center' })`)
  await b.settle(80)
  const grip = await b.at(`${line('tsk_compass')} .pl-grip`)
  assert.ok(await b.eval(`document.querySelector(${JSON.stringify(`${line('tsk_compass')} .pl-grip`)}).getBoundingClientRect().width >= 40`))
  await b.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [grip] })
  await b.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: grip.x - 30, y: grip.y - 30 }] })
  await b.until('document.querySelector(".pl-tray [data-into=tsk_birds]")')
  const to = await b.at('.pl-tray [data-into="tsk_birds"]')
  await b.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [to] })
  await b.until('document.querySelector(".pl-hand[data-ok]")')
  await b.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await b.until('document.querySelector(".wk-said")')
  assert.deepEqual(sent(), [{ do: 'move', ids: ['tsk_compass'], to: 'tsk_birds' }])
}, [390, 844, true]))

test('by keyboard: Alt with the arrows moves the open task one place, Alt with Home to the head', { skip }, () => on('/work?view=inbox&sel=tsk_compass', line('tsk_compass'), async (sent) => {
  const key = async (key: string) => { for (const type of ['keyDown', 'keyUp']) await b.send('Input.dispatchKeyEvent', { type, key, modifiers: 1 }) }
  const was = await order()
  const i = was.indexOf('tsk_compass')
  await key('ArrowUp')
  await b.until(`[...document.querySelectorAll('[data-col="main"] .wk-lines[data-ordered] > [data-line]')].findIndex((e) => e.dataset.line === 'tsk_compass') < ${i}`)
  await key('Home')
  await b.until(`document.querySelector('[data-col="main"] .wk-lines[data-ordered] > [data-line]').dataset.line === 'tsk_compass'`)
  assert.deepEqual(sent().map((a) => a.do), ['order', 'order'])
}))

test('by keyboard, of two open tasks the one the focus is in; from another list, none', { skip }, () => on('/work?view=inbox&sel=tsk_compass&beside=tsk_oars', '[data-col="beside"] .pl-order button', async (sent) => {
  const key = async (key: string) => { for (const type of ['keyDown', 'keyUp']) await b.send('Input.dispatchKeyEvent', { type, key, modifiers: 1 }) }
  await b.eval(`document.querySelector('[data-col="rail"] [data-into="tsk_birds"]').focus()`)
  await key('ArrowUp')
  await b.settle(80)
  assert.deepEqual(sent(), [])
  await b.eval(`[...document.querySelectorAll('[data-col="beside"] .pl-order button')].find((x) => !x.disabled).focus()`)
  await key('ArrowDown')
  for (let i = 0; i < 40 && !sent().length; i++) await b.settle(50)
  const [act] = sent()
  assert.ok(act.do === 'order' && act.id === 'tsk_oars', JSON.stringify(act))
}, [2560, 1280, false]))

test('on its page: which place it has here, and one press for a place up, down or to the top', { skip }, () => on('/work?view=inbox&sel=tsk_compass', '[data-col="item"] .pl-order', async (sent) => {
  const press = (words: string) => b.eval(`[...document.querySelectorAll('[data-col="item"] .pl-order button')].find((x) => x.textContent.trim() === '${words}' && !x.disabled).click()`)
  const place = () => text('[data-col="item"] .pl-place')
  const was = Number((await place()).split(' ')[0])
  await press('Up')
  await b.until(`document.querySelector('[data-col="item"] .pl-place').textContent.startsWith('${was - 1} of')`)
  await press('To the top')
  await b.until(`document.querySelector('[data-col="item"] .pl-place').textContent.startsWith('1 of')`)
  assert.equal(await b.eval(`[...document.querySelectorAll('[data-col="item"] .pl-order button')].filter((x) => x.disabled).map((x) => x.textContent.trim()).join()`), 'To the top,Up')
  assert.deepEqual(sent().map((a) => a.do), ['order', 'order'])
}))

test('a page that scrolls under a still pointer says anew where it is, and a drag given up presses nothing', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const z = await take(line('tsk_compass'), line('tsk_bell'))
  const words = await text('.pl-hand')
  const by_ = await b.eval<number>(`(() => { let e = document.querySelector(${JSON.stringify(line('tsk_compass'))}); while (e.scrollHeight <= e.clientHeight + 1 || getComputedStyle(e).overflowY === 'visible') e = e.parentElement; const was = e.scrollTop; e.scrollTop = was > 120 ? 0 : was + 200; return e.scrollTop - was })()`)
  assert.ok(Math.abs(by_) > 100, `it scrolled by ${by_}`)
  await b.settle(80)
  assert.notEqual(await text('.pl-hand'), words)
  await b.key('Escape')
  await b.mouse('mouseReleased', z.x, z.y)
  await b.settle(80)
  assert.deepEqual(sent(), [])
  assert.ok(!(await b.eval<string>('location.search')).includes('sel='), 'it opened nothing')
}, [1440, 520, false]))

test('on Ops: a task goes to a project from the bar that comes, or under another task; the row is the row it was', { skip }, () => on('/', '#ops-planned [data-line]', async (sent) => {
  const id = await b.eval<string>(`document.querySelector('#ops-planned [data-line]').dataset.line`)
  const from = `#ops-planned [data-line="${id}"]`
  await b.eval(`document.querySelector(${JSON.stringify(from)}).scrollIntoView({ block: 'center' })`)
  const a = await b.at(from)
  await b.mouse('mousePressed', a.x, a.y)
  await b.mouse('mouseMoved', a.x + 12, a.y + 4)
  await b.until('document.querySelector(".pl-tray [data-into]")')
  const into = await b.eval<string>(`[...document.querySelectorAll('.pl-tray [data-into]')].at(-1).dataset.into`)
  const z = await b.at(`.pl-tray [data-into="${into}"]`)
  await b.mouse('mouseMoved', z.x, z.y)
  await b.until('document.querySelector(".pl-hand[data-ok]")')
  await b.mouse('mouseReleased', z.x, z.y)
  for (let i = 0; i < 40 && !sent().length; i++) await b.settle(50)
  assert.deepEqual(sent(), [{ do: 'move', ids: [id], to: into }])
}))

test('on the line itself: how soon, when, and Done, each one press; the date’s sheet opens under it', { skip }, () => on('/work?view=inbox', line('tsk_compass'), async (sent) => {
  const press = (name: string) => b.eval(`[...document.querySelectorAll(${JSON.stringify(`${line('tsk_compass')} .pl-quick button`)})].find((x) => (x.getAttribute('aria-label') ?? '').startsWith(${JSON.stringify(name)})).click()`)
  await press('First')
  for (let i = 0; i < 40 && sent().length < 1; i++) await b.settle(50)
  await b.until(`!document.querySelector(${JSON.stringify(`${line('tsk_compass')} .pl-quick button:disabled`)})`)
  await press('Remind me')
  await b.until(`document.querySelector(${JSON.stringify(`${line('tsk_compass')} .pl-under .pl-btn`)})`)
  await b.eval(`[...document.querySelectorAll('.pl-under .pl-btn')].find((x) => x.textContent === 'Tomorrow morning').click()`)
  for (let i = 0; i < 40 && sent().length < 2; i++) await b.settle(50)
  await b.until(`!document.querySelector(${JSON.stringify(`${line('tsk_compass')} .pl-quick button:disabled`)})`)
  await press('Mark')
  for (let i = 0; i < 40 && sent().length < 3; i++) await b.settle(50)
  const [soon, when, done] = sent()
  assert.deepEqual(soon, { do: 'edit', id: 'tsk_compass', patch: { priority: 'first' } })
  assert.match(when.do === 'edit' && when.patch.help === 'remind' ? when.patch.remind ?? '' : '', /^\d{4}-\d\d-\d\d 09:00$/)
  assert.deepEqual(done, { do: 'done', ids: ['tsk_compass'] })
}))

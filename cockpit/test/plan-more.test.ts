// What a task has beside its words, a project's next task taken by itself and its week, pressed in a real browser on the
// made-up world (GitHub issue 157): what is sent is what was changed, and what costs is shown before it is said yes to.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { PlanActParams } from '../src/protocol.gen/index.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })

async function on(path: string, ready: string, run: (sent: () => PlanActParams['act'][]) => Promise<void>, size: [number, number, boolean] = [1440, 900, false], w = made(Date.now())) {
  s = await standIn(DIST, answersOf(w))
  try {
    await b.size(...size)
    await b.go(`http://127.0.0.1:${s.port}${path}`, ready)
    await run(() => s.asked.filter((a) => a.method === 'project.act' && !(a.params as PlanActParams).look).map((a) => (a.params as PlanActParams).act))
  } finally { await s.close() }
}
/** Presses the button once it is there and can be pressed: on a busy machine the page draws it a moment later. */
const press = async (within: string, words: string) => {
  const button = `[...document.querySelectorAll(${JSON.stringify(`${within} button`)})].find((x) => x.textContent.trim().startsWith(${JSON.stringify(words)}) && !x.disabled)`
  await b.until(button)
  await b.eval(`${button}.click()`)
}
const text = (q: string) => b.eval<string>(`document.querySelector(${JSON.stringify(q)})?.innerText ?? ''`)
/** Types into the field that the label with these words names. */
const fill = async (label: string, words: string) => {
  await b.eval(`(() => { const l = [...document.querySelectorAll('.pl-form label')].find((x) => x.textContent.startsWith(${JSON.stringify(label)})); const e = document.getElementById(l.htmlFor); e.focus(); e.select?.() })()`)
  await b.send('Input.insertText', { text: words })
}
const ITEM = '[data-col="item"]'
const ACTS = `${ITEM} [data-testid="plan-acts"]`

for (const [name, size] of [['wide', [1440, 900, false]], ['on a phone', [390, 844, true]]] as const) {
  test(`an edit sends the priority, what it waits for, the notes and the links, and the page shows them (${name})`, { skip }, () => on('/work?view=inbox&sel=tsk_compass', `${ACTS} .pl-btn`, async (sent) => {
    await press(ACTS, 'Edit')
    await b.until(`document.querySelector('${ACTS} .pl-pick')`)
    await press(`${ACTS} .pl-pick`, 'First')
    await fill('Waits for', 'fog bell')
    await b.until(`document.querySelector('${ACTS} .pl-waits .pl-list button')`)
    await press(`${ACTS} .pl-waits .pl-list`, 'Find out who tunes')
    await fill('Notes', 'Bring the old one along.')
    await fill('Links', 'no address')
    await b.settle(60)
    assert.match(await text(`${ACTS} form`), /“address” is no whole web address/)
    assert.equal(await b.eval(`[...document.querySelectorAll('${ACTS} form button')].find((x) => x.textContent === 'Save').disabled`), true, 'what is no address is not sent')
    await fill('Links', 'The survey https://github.com/harbour/survey/issues/12')
    await b.settle(60)
    await press(`${ACTS} form`, 'Save')
    await b.until(`document.querySelector('${ITEM} .pl-links em')`)
    assert.deepEqual(sent(), [{ do: 'edit', id: 'tsk_compass', patch: { priority: 'first', notes: 'Bring the old one along.', links: [{ url: 'https://github.com/harbour/survey/issues/12', title: 'The survey' }], waits_for: ['tsk_bell'] } }])
    const page = await text(ITEM)
    for (const words of ['Bring the old one along.', 'The survey', 'open', 'First', 'Find out who tunes the fog bell']) assert.ok(page.includes(words), words)
    assert.equal(await b.eval(`document.querySelector('${ITEM} .pl-links a').rel`), 'noreferrer noopener')
    assert.equal(await b.eval('document.documentElement.scrollWidth <= innerWidth'), true, 'nothing hangs over the side')
  }, [...size]))
}

test('Theseus takes a project’s next task by itself: the sum and the tasks by name first, and one press ends it', { skip }, () => on('/work?p=tsk_tide&sel=tsk_tide', `${ACTS} .pl-btn`, async (sent) => {
  await press(ACTS, 'Have Theseus take the next…')
  await b.until(`document.querySelector('[data-testid="take-next"] .pl-names li')`)
  const names = await b.eval<string[]>(`[...document.querySelectorAll('[data-testid="take-next"] .pl-names li')].map((x) => x.innerText)`)
  assert.ok(names.length > 0)
  assert.deepEqual(sent(), [], 'nothing is sent by looking')
  await fill('Budget', '12')
  await press('[data-testid="take-next"] .pl-pick', '2')
  await press('[data-testid="take-next"]', 'Go ahead, $12.00')
  await b.until(`document.querySelector('${ACTS} .pl-said')`)
  const [act] = sent()
  assert.ok(act.do === 'take')
  assert.deepEqual([act.id, act.budget_usd, act.at_once, act.tasks?.length], ['tsk_tide', 12, 2, names.length])
  assert.match(await text(`${ACTS} .pl-said`), /worked on by Theseus by itself now, 2 tasks at a time, for up to \$12\.00 in all/)
  await press(ACTS, 'Theseus takes the next…')
  await b.until(`document.querySelector('[data-testid="take-next"]')?.innerText.includes('$0.00 of $12.00 spent')`)
  await b.until(`[...document.querySelectorAll('[data-testid="take-next"] button')].some((x) => x.innerText === 'Not any more' && !x.disabled)`)
  await press('[data-testid="take-next"]', 'Not any more')
  await b.until(`document.querySelector('${ACTS} .pl-said')?.innerText.includes('no more tasks by itself')`)
  assert.deepEqual(sent()[1], { do: 'take', id: 'tsk_tide' })
}))

test('a budget’s sheet that is opened again shows the project as it is now, not as it was', { skip }, () => {
  const w = made(Date.now())
  const tide = w.records.find((r) => r.id === 'tsk_tide')!
  return on('/work?p=tsk_tide&sel=tsk_tide', `${ACTS} .pl-btn`, async (sent) => {
    const names = () => b.eval<string[]>(`[...document.querySelectorAll('[data-testid="take-next"] .pl-names li')].map((x) => x.innerText)`)
    await press(ACTS, 'Have Theseus take the next…')
    await b.until(`document.querySelector('[data-testid="take-next"] .pl-names li')`)
    const was = await names()
    await press('[data-testid="take-next"]', 'Leave it')
    // Meanwhile one of them is done, elsewhere, and the project is another version.
    const gone = w.records.find((r) => r.title === was[0])!
    gone.owner = 'owner'
    tide.version += 1
    await press(ACTS, 'Have Theseus take the next…')
    // No name is also what a sheet shows before it has read: only then can it be pressed.
    await b.until(`document.querySelector('[data-testid="take-next"] button[data-lead]:not([disabled])') && document.querySelectorAll('[data-testid="take-next"] .pl-names li').length === ${was.length - 1}`)
    await press('[data-testid="take-next"]', 'Go ahead, $20.00')
    await b.until(`document.querySelector('${ACTS} .pl-said')`)
    const [act] = sent()
    assert.ok(act.do === 'take')
    assert.equal(act.tasks?.length, was.length - 1)
  }, undefined, w)
})

test('a project’s week is read from its records: what moved, what did not, what it cost, what comes next', { skip }, () => on('/work?p=tsk_tide&sel=tsk_tide', `${ACTS} .pl-btn`, async (sent) => {
  await press(ACTS, 'Its week')
  await b.until(`document.querySelector('[data-testid="project-week"]')?.innerText.includes('It cost $3.20')`)
  assert.match(await text('[data-testid="project-week"]'), /Next, as proposed/)
  assert.deepEqual(sent(), [])
}))

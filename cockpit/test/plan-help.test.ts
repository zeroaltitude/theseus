// What Theseus does about a task of his, pressed in a real browser on the made-up world (GitHub issue 167): the one question
// about a new task, looking into one and what that found, and what is assumed of a kind of thing.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { PlanActParams } from '../src/protocol.gen/index.ts'
import { linesWithLinks } from '../src/lib/plans.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, oneOfEach, type Made } from './stand-in/data.ts'
import { standIn } from './stand-in/server.ts'

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })

async function on(path: string, ready: string, world: (w: Made) => void, run: (sent: () => PlanActParams['act'][]) => Promise<void>, size: [number, number, boolean]) {
  const w = made(Date.now(), oneOfEach)
  world(w)
  const s = await standIn(DIST, answersOf(w))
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
const fits = () => b.eval<boolean>('document.documentElement.scrollWidth <= innerWidth')
const ITEM = '[data-col="item"]'
const ACTS = `${ITEM} [data-testid="plan-acts"]`
const SIZES = [['wide', [1440, 900, false]], ['on a phone', [390, 844, true]]] as const

const asks = (w: Made) => {
  const of = (task: string, title: string) => ({ task, title, seen: 's', choices: [{ label: 'This evening, 18:00', how: 'remind' as const, at_ms: Date.now() + 1e7, slot: 'this_evening' as const }, { label: 'Look into it', how: 'look' as const }, { label: 'Just keep it', how: 'keep' as const }] })
  w.changes.unshift({ id: 'und_heard', by: 'Theseus', acts: 1, session: 'ses_talk1', at_ms: Date.now(), told: false, lines: [{ what: 'added to the Inbox, and yours to do', titles: ['Buy milk', 'Oil the gate'], ids: ['tsk_milk', 'tsk_compass'] }], asks: [of('tsk_milk', 'Buy milk'), of('tsk_compass', 'Oil the gate')], places: [] })
}

for (const [name, size] of SIZES) {
  test(`each new thing has its question and its answers, and one that is answered asks no more (${name})`, { skip }, () => on('/work?view=changed', '[data-testid="plan-ask"]', asks, async (sent) => {
    const all = () => b.eval<string[]>(`[...document.querySelectorAll('[data-testid="plan-ask"]')].map((x) => x.innerText)`)
    const [milk, gate] = await all()
    assert.match(milk, /Buy milk: Shall I remind you\?/)
    assert.match(gate, /Oil the gate: Shall I remind you\?/)
    await press('[data-testid="plan-ask"]', 'This evening')
    await b.until(`document.querySelectorAll('[data-testid="plan-ask"]').length === 1`)
    assert.deepEqual(sent().filter((a) => a.do === 'answer'), [{ do: 'answer', id: 'und_heard', task: 'tsk_milk', choice: 0 }])
    assert.equal(await fits(), true, 'nothing hangs over the side')
  }, [...size]))

  test(`a task of his is looked into with one press, reminded of with two, and says so (${name})`, { skip }, () => on('/work?view=inbox&sel=tsk_milk', `${ACTS} .pl-btn`, () => {}, async (sent) => {
    await press(ACTS, 'Look into it')
    await b.until(`document.querySelector('${ITEM} [data-testid="helps"]')?.innerText.includes('looks into it')`)
    await press(ACTS, 'Remind me')
    await b.until(`document.querySelector('${ACTS} .pl-sheet')`)
    await press(`${ACTS} .pl-sheet`, 'Tomorrow morning')
    await b.until(`document.querySelector('${ITEM} [data-testid="helps"]')?.innerText.includes('reminds you')`)
    const [look, remind] = sent()
    assert.deepEqual(look, { do: 'edit', id: 'tsk_milk', patch: { help: 'look' } })
    assert.ok(remind.do === 'edit' && remind.patch.help === 'remind' && /^\d{4}-\d\d-\d\d 09:00$/.test(remind.patch.remind ?? ''), JSON.stringify(remind))
    assert.equal(await fits(), true)
  }, [...size]))
}

for (const [name, size] of SIZES) {
  test(`a task is given to a panel that runs, picked from what is running (${name})`, { skip }, () => on('/work?view=inbox&sel=tsk_milk', `${ACTS} .pl-btn`, () => {}, async (sent) => {
    await press(ACTS, 'Give it to…')
    await b.until(`document.querySelectorAll('${ACTS} .pl-list button').length === 2`)
    assert.match(await text(`${ACTS} .pl-sheet`), /beside its own work/)
    assert.equal(await fits(), true, 'nothing hangs over the side')
    await b.eval(`[...document.querySelectorAll('${ACTS} .pl-list button')].find((x) => x.textContent.includes('Reef survey')).click()`)
    await b.until(`document.querySelector('${ITEM}')?.innerText.replace(/\\s+/g, ' ').includes('Working with the panel “Reef survey”')`)
    assert.deepEqual(sent(), [{ do: 'give', ids: ['tsk_milk'], to: 'pnl_reef' }])
    // Who has it is not offered it again.
    await press(ACTS, 'Give it to…')
    await b.until(`document.querySelector('${ACTS} .pl-list button:disabled')?.textContent.includes('Reef survey')`)
  }, [...size]))
}

test('what a look found stands on the task, each address one to follow', { skip }, () => on('/work?view=inbox&sel=tsk_milk', '[data-testid="found"]', (w) => {
  w.more.tsk_milk = { found: { text: 'The dairy at the quay opens at 7 (https://dairy.example/hours).\nIt is shut on Sundays.', at_ms: Date.now() - 60_000, run: 'ses_look' } }
}, async () => {
  assert.match(await text('[data-testid="found"]'), /Theseus looked into it.*\n+The dairy at the quay opens at 7 \(dairy\.example\/hours\)\.\n+It is shut on Sundays\./)
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('[data-testid="found"] a')].map((a) => [a.href, a.rel])`), [['https://dairy.example/hours', 'noreferrer noopener']])
}, [1440, 900, false]))

test('what is assumed is one list, and he changes it there', { skip }, () => on('/work?view=inbox', '[data-testid="assumes"]', (w) => {
  w.habits.push({ kind: 'things to buy', titles: ['Rope', 'Milk'], answers: [{ how: 'keep' }], assumed: { how: 'remind', slot: 'weekend' }, at_ms: 1 })
}, async (sent) => {
  await b.eval(`document.querySelector('[data-testid="assumes"] summary').click()`)
  assert.match(await text('[data-testid="assumes"]'), /things to buy Milk, Rope/)
  assert.equal(await b.eval(`document.querySelector('[data-testid="assumes"] select').value`), 'remind:weekend')
  await b.eval(`(() => { const s = document.querySelector('[data-testid="assumes"] select'); s.value = 'ask'; s.dispatchEvent(new Event('change', { bubbles: true })) })()`)
  await b.until(`document.querySelector('.wk-said')?.innerText.includes('asked again')`)
  assert.deepEqual(sent(), [{ do: 'habit', kind: 'things to buy', how: 'ask' }])
}, [1440, 900, false]))

test('an address in a line is apart, and what ends the sentence is not in it', () => {
  assert.deepEqual(linesWithLinks('Open at 7 (https://a.example/x).\n\nSee https://www.b.example/y_(z), or ask'), [
    [{ text: 'Open at 7 (' }, { text: 'a.example/x', url: 'https://a.example/x' }, { text: ').' }],
    [{ text: 'See ' }, { text: 'b.example/y_(z)', url: 'https://www.b.example/y_(z)' }, { text: ', or ask' }],
  ])
  assert.deepEqual(linesWithLinks('javascript:alert(1)'), [[{ text: 'javascript:alert(1)' }]])
})

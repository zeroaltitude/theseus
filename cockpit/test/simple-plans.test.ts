// The acts on what he plans, pressed in a real browser on the made-up world (GitHub issue 157, step 2): each is one press,
// is said where the task stands, and can be taken back; nothing is sent before a press.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { PlanActParams } from '../src/protocol.gen/index.ts'
import { DROP } from '../src/protocol.gen/PlanWords.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, oneOfEach } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })

/** A page on a world of its own, and what it asked to change. */
async function on(path: string, ready: string, run: (sent: () => PlanActParams['act'][]) => Promise<void>, size: [number, number, boolean] = [1440, 900, false], more?: Parameters<typeof made>[1]) {
  s = await standIn(DIST, answersOf(made(Date.now(), more)))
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
const type = async (q: string, words: string) => { await b.eval(`(() => { const e = document.querySelector(${JSON.stringify(q)}); e.focus(); e.select?.() })()`); await b.send('Input.insertText', { text: words }) }
const ACTS = '[data-col="item"] [data-testid="plan-acts"]'

test('Done: said on the page of the task, its line stays with what became of it, and Undo opens it again', { skip }, () => on('/work?view=inbox&sel=tsk_compass', `${ACTS} .pl-btn`, async (sent) => {
  assert.deepEqual(sent(), [], 'opening sends nothing')
  await press(ACTS, 'Done')
  await b.until(`document.querySelector('${ACTS} .pl-said')`)
  assert.match(await text(`${ACTS} .pl-said`), /“Ask about the compass repair” is done\./)
  assert.match(await text('[data-col="main"] .wk-task:has([data-id="tsk_compass"])'), /Done/)
  assert.deepEqual(sent(), [{ do: 'done', ids: ['tsk_compass'] }])
  await press(`${ACTS} .pl-said`, 'Undo')
  await b.until(`[...document.querySelectorAll('${ACTS} button')].some((x) => x.textContent.trim() === 'Done')`)
  assert.equal(sent()[1].do, 'undo')
}))

test('one line and Enter adds a task to the Inbox, and the line is ready for the next', { skip }, () => on('/work?view=inbox', '[data-col="main"] .pl-add input', async (sent) => {
  for (const t of ['Buy salt', 'Sweep the stairs']) {
    await type('[data-col="main"] .pl-add input', t)
    await b.enter()
    await b.until(`document.querySelector('[data-col="main"] .wk-lines').innerText.includes(${JSON.stringify(t)})`)
    assert.equal(await b.eval('document.querySelector(\'[data-col="main"] .pl-add input\').value'), '')
  }
  assert.deepEqual(sent().map((a) => (a.do === 'add' ? [a.to, a.title] : a.do)), [['inbox', 'Buy salt'], ['inbox', 'Sweep the stairs']])
  const keys = s.asked.filter((a) => a.method === 'project.act').map((a) => (a.params as PlanActParams).key)
  assert.ok(keys[0] && keys[1] && keys[0] !== keys[1], 'each line has an id of its own')
}))

test('several chosen: their names, one press for all of them, one Undo', { skip }, () => on('/work?view=inbox', '[data-id="tsk_leftlist"]', async (sent) => {
  await press('[data-col="main"]', 'Choose several')
  for (const id of ['tsk_leftlist', 'tsk_bell']) await b.eval(`document.querySelector('.wk-task:has([data-id="${id}"]) .wk-tick').click()`)
  await b.until('document.querySelector(".pl-bulk")')
  await press('.pl-bulk', `${DROP.act}…`)
  await b.settle(60)
  const list = await text('.pl-bulk .pl-names')
  for (const t of ['List the lenses that would fit', 'Find out who tunes the fog bell', 'Ask at the chandlery']) assert.ok(list.includes(t), t)
  assert.deepEqual(sent(), [], 'the list is shown, nothing is sent')
  await press('.pl-bulk', `${DROP.act}: all 3`)
  await b.until('document.querySelector(".wk-said")')
  const [act] = sent()
  assert.deepEqual(act.do === 'drop' && [...act.ids].sort(), ['tsk_bell', 'tsk_bellask', 'tsk_leftlist'])
  assert.equal(await b.eval('!!document.querySelector(".pl-bulk")'), false)
  // Moved together: a part goes with its whole and is not named twice.
  await press('.wk-said', 'Undo')
  await b.settle(300)
  for (const id of ['tsk_leftprice', 'tsk_bell', 'tsk_bellask']) await b.eval(`document.querySelector('.wk-task:has([data-id="${id}"]) .wk-tick').click()`)
  await press('.pl-bulk', 'Move to…')
  await b.settle(60)
  await press('.pl-bulk .pl-list', 'Milestone: Safe to switch on')
  await b.settle(300)
  const move = sent().at(-1)!
  assert.deepEqual(move.do === 'move' && [[...move.ids].sort(), move.to], [['tsk_bell', 'tsk_leftprice'], 'tsk_lamp_m1'])
}))

test('what Theseus changed while he was away: a line for each turn, taken back in one press, the rest put away in one', { skip }, () => on('/work?view=inbox', '.wk-views button', async (sent) => {
  await press('.wk-views', 'Changed since you looked')
  await b.until('document.querySelector("[data-change=und_night]")?.innerText.length > 9')
  assert.match(await text('[data-change="und_night"]'), /“Draw the month as one sheet” is done\. 2 tasks are added to “Field guide to the shore birds”/)
  await press('[data-change="und_night"]', 'Undo')
  await b.until('!document.querySelector("[data-change=und_night]")')
  assert.match(await text('.wk-said'), /^Undone\./)
  await press('[data-col="main"]', 'I have seen these')
  await b.until('!document.querySelector("[data-change]")')
  assert.deepEqual(sent(), [{ do: 'undo', id: 'und_night:2' }, { do: 'seen', changes: { und_noon: 1, und_now: 1 } }])
}))

test('in the conversation where it was done, it is said over the box he writes in, with its Undo, and is no news then', { skip }, () => on('/session/ses_talk1', '[data-testid="plan-told"]', async (sent) => {
  assert.match(await text('[data-testid="plan-told"]'), /“Rub salt in the hinges” is added to the Inbox\./)
  await new Promise((ok) => setTimeout(ok, 1800))
  assert.deepEqual(sent(), [{ do: 'seen', changes: { und_now: 1 } }], 'only what is shown here')
  await press('[data-testid="plan-told"]', 'Undo')
  await b.until('document.querySelector("[data-testid=plan-told]").innerText.includes("Undone")')
  assert.equal(sent()[1].do, 'undo')
  // What he did here is said here, and not in the next conversation he opens.
  await b.eval(`history.pushState({}, '', '/session/ses_talk2'); dispatchEvent(new PopStateEvent('popstate'))`)
  await b.until('document.querySelector("textarea") && !document.querySelector("[data-testid=plan-told]")')
}))

test('on a phone, what is said behind the Facts he looks at is no less news; on the screen for a moment, it is seen', { skip }, () => on('/session/ses_talk1', '[data-testid="plan-told"]', async (sent) => {
  await b.click('.sf-steps [data-step="about"]')
  await new Promise((ok) => setTimeout(ok, 1900))
  assert.deepEqual(sent(), [], 'it is not on the screen')
  await b.click('.sf-steps [data-step="talk"]')
  await new Promise((ok) => setTimeout(ok, 1900))
  assert.deepEqual(sent(), [{ do: 'seen', changes: { und_now: 1 } }])
}, [390, 844, true]))

test('a move is seen: the line says its new place, marked, and leads there; the project’s number says so too', { skip }, () => on('/work?view=inbox&sel=tsk_compass', `${ACTS} .pl-btn`, async () => {
  const line = '[data-col="main"] .wk-task:has([data-id="tsk_compass"])'
  const count = '.wk-project:nth-of-type(2) .num.ml-auto'
  const was = await text(count)
  assert.ok(!(await text(line)).includes('in '), 'in the Inbox’s own list the Inbox goes without saying')
  await press(ACTS, 'Move to…')
  await b.settle(60)
  await press(`${ACTS} .pl-list`, 'Milestone: All forty')
  await b.until(`document.querySelector('${line} .wk-at[data-moved]')`)
  assert.equal(await text(`${line} .wk-at`), 'in Field guide to the shore birds › All forty')
  assert.match(await text(`${ACTS} .pl-said`), /is in “Field guide to the shore birds › All forty” now/)
  await b.until(`document.querySelector('${count}').innerText !== ${JSON.stringify(was)}`)
  assert.ok(await b.eval(`!!document.querySelector('.wk-rail .num[data-turned]')`), 'its number is marked')
  const open = await b.eval<number>(`document.querySelectorAll('[data-col="main"] .wk-lines:first-of-type .wk-task').length`)
  assert.equal(await text('[data-col="main"] .text-ink-faint.num'), String(open - 1), 'its line stays, and is not counted')
  await b.click(`${line} .wk-at`)
  await b.until('document.querySelector(".wk-title")?.textContent === "Field guide to the shore birds"')
  assert.match(await b.eval<string>('location.search'), /sel=tsk_b2|sel=/)
}))

test('a task moved out of the project he looks at leaves word in its place, with the way there and the way back', { skip }, () => on('/work?p=tsk_birds&sel=tsk_bird8', `${ACTS} .pl-btn`, async () => {
  await press(ACTS, 'Move to…')
  await b.settle(60)
  await press(`${ACTS} .pl-list`, 'Inbox')
  await b.until('document.querySelector(".wk-gone")')
  assert.match(await text('.wk-gone'), /“The plover” is now in the Inbox/)
  // What he does next is said too.
  await type('[data-col="main"] .pl-add input', 'Sharpen the pencils')
  await b.enter()
  await b.until('document.querySelector("[data-col=main] .wk-said")?.innerText.includes("Sharpen the pencils")')
  assert.ok(await b.eval('!!document.querySelector(".wk-gone")'))
  await press('.wk-gone', 'Undo')
  await b.until('!document.querySelector(".wk-gone") && document.querySelector("[data-col=main] [data-id=tsk_bird8]")')
}))

test('an edit in place sends only what changed', { skip }, () => on('/work?view=inbox&sel=tsk_bell', `${ACTS} .pl-btn`, async (sent) => {
  await press(ACTS, 'Edit')
  await b.until(`document.activeElement.matches('${ACTS} input')`)
  await type(`${ACTS} input`, 'Find who tunes the fog bell')
  await press(ACTS, 'Save')
  await b.until('document.querySelector("[data-col=item] .wk-open-h h2").textContent === "Find who tunes the fog bell"')
  assert.deepEqual(sent(), [{ do: 'edit', id: 'tsk_bell', patch: { title: 'Find who tunes the fog bell' } }])
}))

test('closing a project shows by name what ends, waits until he says where open tasks go, and ends that list', { skip }, () => on('/work?p=tsk_birds', '.wk-head-acts .pl-btn', async (sent) => {
  await press('.wk-head-acts', 'Close…')
  await b.until('document.querySelector("[data-testid=close-project] .pl-names")')
  const said = await text('[data-testid="close-project"]')
  for (const t of ['The godwit', 'All forty', 'A page on telling young gulls apart', '2 reminders stop']) assert.ok(said.includes(t), t)
  assert.equal(await b.eval('[...document.querySelectorAll("[data-testid=close-project] button")].filter((x) => x.textContent.startsWith("Close as")).every((x) => x.disabled)'), true)
  await b.eval('document.querySelector("[data-testid=close-project] input[type=radio]").click()')
  await b.settle(60)
  await press('[data-testid="close-project"]', 'Close as done')
  await b.settle(400)
  const [act] = sent()
  assert.deepEqual(act.do === 'close' && [act.how, act.open, !!act.seen], ['done', 'inbox', true])
  await b.until('[...document.querySelectorAll(".pl-said")].length === 1')
}))

test('a new project from its name alone opens when it is made', { skip }, () => on('/work', '.wk-new', async (sent) => {
  await b.click('.wk-new')
  await b.until('document.activeElement.matches("[data-testid=new-project] input")')
  await b.send('Input.insertText', { text: 'A bench for the pier' })
  await b.enter()
  await b.until('document.querySelector(".wk-title")?.textContent === "A bench for the pier"')
  assert.equal(sent()[0].do, 'new')
  assert.equal(await b.eval('document.querySelectorAll(".pl-said .pl-link").length'), 1, 'its Undo came along, once')
  assert.ok(!(await b.eval<string>('location.href')).includes('bench'), 'its name is not in the address')
}))

test('on a phone every act is in reach of a thumb', { skip }, () => on('/work?view=inbox&sel=tsk_bell', `${ACTS} .pl-btn`, async () => {
  const small = await b.eval<string[]>(`[...document.querySelectorAll('${ACTS} button')].filter((e) => { const r = e.getBoundingClientRect(); return r.height < 36 || r.right > innerWidth || r.left < 0 }).map((e) => e.textContent)`)
  assert.deepEqual(small, [])
}, [390, 844, true]))

test('whose move it is, and the answers under his hand: one press for his own, a sheet with the sum and the words for Theseus’s', { skip }, () => on('/work?view=inbox&sel=tsk_milk', `${ACTS} [data-answer]`, async (sent) => {
  const line = () => text('[data-col="item"]')
  assert.match(await line(), /Yours/)
  await press(ACTS, 'Have Theseus do it')
  await b.until(`document.querySelector('${ACTS} .pl-start button[type=submit]:not(:disabled)')`)
  assert.match(await text(`${ACTS} .pl-start`), /What Theseus is told[^]*Start, \$\d/)
  assert.deepEqual(sent(), [], 'looking starts nothing')
  await type(`${ACTS} .pl-start input`, 'Two litres')
  await press(`${ACTS} .pl-start`, 'Start')
  await b.until('/it starts as soon as/.test(document.querySelector("[data-col=item]").innerText)')
  await b.go(`http://127.0.0.1:${s.port}/work?view=inbox&sel=tsk_flag`, `${ACTS} [data-answer]`)
  assert.match(await line(), /Go on without it\?/)
  await press(ACTS, 'Have Theseus do it')
  await b.until(`document.querySelector('${ACTS} .pl-start button[type=submit]:not(:disabled)')`)
  assert.match(await text(`${ACTS} .pl-start`), /Go on without it\? Start says yes to that/)
  await press(`${ACTS} .pl-start`, 'Start')
  await b.until(`!document.querySelector('${ACTS} .pl-start')`)
  const [milk, flag] = sent() as Array<{ do: string; ids: string[]; budget_usd: number; say?: string; without?: string }>
  assert.deepEqual([milk.do, milk.ids, milk.say, milk.without, milk.budget_usd > 0], ['start', ['tsk_milk'], 'Two litres', undefined, true])
  assert.deepEqual([flag.ids, flag.without], [['tsk_flag'], 'tsk_pole'], 'the answer names what it goes on without')
}, [1440, 900, false], (w) => {
  oneOfEach(w)
  w.record('pole', 'Raise the pole', { parent: 'tsk_inbox', state: 'abandoned' })
  w.record('flag', 'Mend the flag', { parent: 'tsk_inbox', owner: 'theseus', deps: ['tsk_pole'] })
}))

test('a task that has ended says when, and where it came from, and a press there opens the drawer it lies in (issue 169)', { skip }, () => on('/work?view=inbox&sel=tsk_compass', `${ACTS} .pl-btn`, async () => {
  assert.match(await text('.wk-kind'), /^Task, in the Inbox$/)
  await press(ACTS, 'Done')
  await b.until(`document.querySelector('.wk-kind')?.innerText.includes('from the Inbox')`)
  assert.match(await text('.wk-kind'), /^Task, done today, from the Inbox$/)
  // At once, in the list where it still keeps its line: the press takes it to its drawer, and the Undo stays.
  await b.eval(`document.querySelector('.wk-kind .wk-at').click()`)
  await b.until(`document.querySelector('.wk-drawers [data-id="tsk_compass"]')?.getAttribute('aria-current') === 'true'`)
  assert.equal(await b.eval(`document.querySelectorAll('[data-col="main"] [data-id="tsk_compass"]').length`), 1)
  assert.equal(await b.eval(`!!document.querySelector('${ACTS} .pl-said button')`), true)
  // From another list, so that the drawer is shut when he comes.
  await b.eval(`[...document.querySelectorAll('[data-col="rail"] button')].find((x) => x.textContent.startsWith('Finished')).click()`)
  await b.eval(`history.replaceState(null, '', '/work?view=finished&sel=tsk_compass')`)
  await b.go(`http://127.0.0.1:${s.port}/work?view=finished&sel=tsk_compass`, '.wk-kind .wk-at')
  await b.eval(`document.querySelector('.wk-kind .wk-at').click()`)
  await b.until(`document.querySelector('.wk-drawer[aria-expanded="true"]')?.textContent.startsWith('Done')`)
  assert.equal(await b.eval(`document.querySelector('.wk-drawers [data-id="tsk_compass"]')?.getAttribute('aria-current')`), 'true')
  // He shuts it, and presses the place again.
  await b.eval(`document.querySelector('.wk-drawer[aria-expanded="true"]').click()`)
  await b.until(`!document.querySelector('.wk-drawer[aria-expanded="true"]')`)
  await b.eval(`document.querySelector('.wk-kind .wk-at').click()`)
  await b.until(`document.querySelector('.wk-drawer[aria-expanded="true"]')?.textContent.startsWith('Done')`)
}))

test('from what changed while he was away, a press on where a finished task came from opens its drawer, on it (issue 169)', { skip }, async () => {
  const w = made(Date.now())
  const done = w.records.find((r) => r.id === 'tsk_compass')!
  done.state = 'done'
  w.shelves!.tsk_compass = 'done'
  w.changes = [{ id: 'und_1', by: 'Theseus', lines: [{ what: 'done', titles: [done.title], ids: [done.id] }], acts: 1, at_ms: Date.now() - 60_000, told: false }] as never
  const own = await standIn(DIST, answersOf(w))
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/work?view=changed`, '[data-change] .wk-at')
    assert.equal(await text('[data-change] .wk-at'), 'from the Inbox')
    await b.eval(`document.querySelector('[data-change] .wk-at').click()`)
    await b.until(`document.querySelector('.wk-drawer[aria-expanded="true"]')?.textContent.startsWith('Done')`)
    assert.equal(await b.eval(`document.querySelector('.wk-drawers [data-id="tsk_compass"]')?.getAttribute('aria-current')`), 'true')
  } finally { await own.close() }
})

test('in a project too: a press on where a task just done came from shows it among the finished ones, with its Undo (issue 169)', { skip }, () => on('/work?p=tsk_birds&sel=tsk_bird8', `${ACTS} .pl-btn`, async () => {
  // The open lines after it, in its group: it is among the finished ones when there are none.
  const after = () => b.eval<number>(`(() => { const i = document.querySelector('[data-col="main"] [data-id="tsk_bird8"]'); const all = [...i.closest('.wk-group').querySelectorAll('.wk-rows [data-id]')]; return all.slice(all.indexOf(i) + 1).filter((x) => !x.hasAttribute('data-over')).length })()`)
  await press(ACTS, 'Done')
  await b.until(`document.querySelector('.wk-kind')?.innerText.includes('from Field guide')`)
  assert.ok(await after() > 0, 'his line keeps its place while he stays')
  await b.eval(`document.querySelector('.wk-kind .wk-at').click()`)
  await b.settle(120)
  assert.equal(await after(), 0)
  assert.equal(await b.eval(`document.querySelectorAll('[data-col="main"] [data-id="tsk_bird8"]').length`), 1)
  assert.equal(await b.eval(`!!document.querySelector('${ACTS} .pl-said button')`), true)
}))

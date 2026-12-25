// What is on, on the Work page (GitHub issues 157 and 167): his calendar beside his tasks, by the clock; and which drawers
// stand open on Ops, held by the daemon. Pure first, at a time each test names; then in a real browser.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import type { CalendarEvent, CalendarWindow, Day, DayItem, TodayResult } from '../src/protocol.gen/index.ts'
import { startWords, aheadOf, countOf, freeWords, isPast, nowAt, slotsOf, tasksIn, unreadOf } from '../src/simple/work/day.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, oneOfEach } from './stand-in/data.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const item = (id: string, at?: number, more: Partial<DayItem> = {}): DayItem => ({ id, title: id, kind: 'task', starts: false, at_ms: at, does: 'yours', ...more })
const event = (key: string, from: number, to: number, more: Partial<CalendarEvent> = {}) => ({ calendar: 0, at: '', clash: false, event: { key, title: key, start_ms: from, end_ms: to, all_day: false, attendees: 0, organizer_self: true, html_link: '', busy: false, ...more } })
const day = (words: string, events: Day['events'] = [], items: DayItem[] = []): Day => ({ day: words, words, from_ms: 0, to_ms: 100, events, items })
const result = (more: Partial<TodayResult>): TodayResult => ({ days: [], late: [], working: [], asks: [], calendars: [], ...more })

const today = day('Fri', [event('all', 0, 100, { all_day: true }), event('talk', 30, 40)], [item('early', 20), item('bread', 30, { kind: 'reminder' }), item('late', 60)])

test('beside a start stands that it is one, and when the thing is due', () => {
  assert.equal(startWords({ starts: true, due: '17:00' }), 'Starts then, due 17:00: ')
  assert.equal(startWords({ starts: true }), 'Starts then: ')
  assert.equal(startWords({}), '')
})

test('events and tasks are one list by the clock, the all-day events first, and an event before a task of the same time', () => {
  assert.deepEqual(slotsOf(today).map((s) => (s.kind === 'event' ? s.event.event.key : s.item.id)), ['all', 'early', 'talk', 'bread', 'late'])
})

test('now stands before the first thing still to come; with nothing behind him it is not drawn', () => {
  const s = slotsOf(today)
  assert.deepEqual([10, 25, 35, 70].map((n) => nowAt(s, n)), [null, 2, 4, 5])
  assert.equal(nowAt([], 5), null)
})

test('what is over is an event that has ended or a reminder that has gone off; a task stays until it is done', () => {
  const s = slotsOf(today)
  assert.deepEqual(s.filter((x) => isPast(x, 50)).map((x) => (x.kind === 'event' ? x.event.event.key : x.item.id)), ['talk', 'bread'])
  assert.equal(countOf(result({ days: [today], late: [item('old')] }), 50), 4)
  assert.equal(countOf(undefined, 50), 0)
})

test('the free days are one line, after the day they follow', () => {
  const t = result({ days: [today, day('Sat'), day('Sun', [], [item('x', 5)]), day('Mon'), day('Tue')] })
  assert.deepEqual(aheadOf(t).map((a) => [a.day?.words, a.free.map((d) => d.words)]), [[undefined, ['Sat']], ['Sun', ['Mon', 'Tue']]])
  assert.equal(freeWords([day('Mon'), day('Tue'), day('Wed')]), 'Nothing on Mon, Tue and Wed.')
  assert.equal(freeWords([day('Mon')]), 'Nothing on Mon.')
  assert.equal(freeWords([day('Mon')], true), 'Nothing known on Mon.')
})

test('a calendar was not read where it did not answer; one that is off, or tells only when he is busy, is none of those', () => {
  const calendars = (['ok', 'busy_only', 'off', 'unreachable', 'auth_lapsed', 'forbidden', 'not_found'] as const).map((status): CalendarWindow => ({ id: status, label: status, color: '', sensitive: false, status, detail: '', events: [] }))
  assert.deepEqual(unreadOf({ calendars }).map((c) => c.id), ['unreachable', 'auth_lapsed', 'forbidden', 'not_found'])
})

test('the keys walk the tasks, each once, and no reminder', () => {
  assert.deepEqual(tasksIn(result({ days: [today, day('Sat', [], [item('early', 5, { starts: true })])], asks: [item('q')], late: [item('old')], working: [item('w')] })), ['early', 'late', 'old', 'w'])
})

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
let s: StandIn
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })
/** A page at eleven in the morning, whatever the clock on the wall says. */
async function on(path: string, ready: string, run: () => Promise<void>, size: [number, number, boolean] = [1440, 900, false]) {
  const eleven = new Date(new Date().setHours(11, 0, 0, 0)).getTime()
  s = await standIn(DIST, answersOf(made(eleven, oneOfEach), eleven))
  const { identifier } = await b.send('Page.addScriptToEvaluateOnNewDocument', { source: `{ const by = ${eleven} - Date.now(); const Was = Date; globalThis.Date = class extends Was { constructor(...a) { if (a.length) super(...a); else super(Was.now() + by) } static now() { return Was.now() + by } } }` })
  try {
    await b.size(...size)
    await b.go(`http://127.0.0.1:${s.port}${path}`, ready)
    await run()
  } finally { await b.send('Page.removeScriptToEvaluateOnNewDocument', { identifier }); await s.close() }
}
const text = (q: string) => b.eval<string>(`document.querySelector(${JSON.stringify(q)})?.innerText ?? ''`)

test('Today: his calendar beside his tasks, with what Theseus does about each; an event opens in place, a task beside the list', { skip }, () => on('/work?view=today', '.wk-event', async () => {
  const first = await text('.wk-day')
  for (const want of [/all day\s+Spring tide/, /09:00–09:45\s+Harbour committee/, /at the same time as another/, /13:00–14:00\s+busy/, /17:30\s+Take the bread out\s+Theseus reminds you/]) assert.match(first, want)
  assert.ok(await b.eval(`!!document.querySelector('.wk-day .wk-now')`), 'now is marked')
  assert.match(await text('[data-col="main"]'), /Boat club[^]*not reachable/)
  assert.match(await text('.wk-asks'), /^\d+ other tasks ask you something/)
  assert.match(await text('[data-col="main"]'), /Nothing known on /)
  await b.click('.wk-event > button')
  await b.until('document.querySelector(".wk-event-more")')
  await b.eval(`[...document.querySelectorAll('.wk-event > button')].find((x) => x.innerText.includes('Harbour committee')).click()`)
  await b.until('document.body.innerText.includes("The net loft, upstairs")')
  assert.equal(await b.eval(`[...document.querySelectorAll('.wk-event a')].every((a) => a.rel.includes('noreferrer') && a.target === '_blank')`), true)
  assert.doesNotMatch(await b.eval<string>('location.href + JSON.stringify(localStorage)'), /harbour|committee/i, 'nothing of the calendar is kept')
  await b.click('[data-col="main"] .wk-task [data-id="tsk_dentist"]')
  await b.until('document.querySelector("[data-col=item] .wk-open-h h2")?.textContent === "Ring the dentist"')
  assert.match(await text('.wk-task:has([data-id="tsk_dentist"])'), /Theseus reminds you/)
  assert.deepEqual(s.asked.filter((a) => a.method === 'project.act'), [], 'looking changes nothing')
}))

test('beside another list the last column says what is left of today, and that a calendar could not be read', { skip }, () => on('/work', '.wk-part-read', async () => {
  assert.match(await text('[data-col="feed"]'), /A calendar could not be read/)
  await b.click('.wk-part-read')
  await b.until('document.querySelector(".wk-day")')
}, [2560, 1300, false]))

test('on a phone Today is one column that nothing sticks out of', { skip }, () => on('/work?view=today', '.wk-event', async () => {
  const wide = await b.eval<string[]>(`[...document.querySelectorAll('[data-col="main"] *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.right > innerWidth + 1 }).map((e) => e.className)`)
  assert.deepEqual(wide, [])
}, [390, 844, true]))

test('a drawer he keeps open is kept by the daemon: another page has it too, and one press ends it', { skip }, () => on('/?show=done', '#ops-drawer-done', async () => {
  const keep = () => b.eval(`[...document.querySelectorAll('#ops-drawer-done button')].find((x) => /Keep open|Kept open/.test(x.textContent)).click()`)
  await keep()
  await b.until(`document.querySelector('#ops-drawer-done').innerText.includes('Kept open')`)
  assert.deepEqual(s.asked.filter((a) => a.method === 'list.keep').map((a) => a.params), [{ drawer: 'done', keep: true }])
  await b.eval('localStorage.clear()')
  await b.go(`http://127.0.0.1:${s.port}/`, '#ops-drawer-done')
  assert.ok(await b.eval(`!!document.querySelector('#ops-flight') && !!document.querySelector('#ops-drawer-done')`), 'beside what is now')
  await keep()
  await b.until(`!document.querySelector('#ops-drawer-done')`)
}))

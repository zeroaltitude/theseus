// What waits for him is one list (build 318): the same things under the same number on Ops, on Work and on the link every
// page carries, each answered where it is shown; and nothing beside it says that it needs him.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { queueOf } from '../src/ops/queue.ts'
import { asksOf, owedOf, waitingIds, waitsOf } from '../src/ops/waits.ts'
import { bookOf } from '../src/simple/work/model.ts'
import { confirm, NOW, record, view } from './ops-fixtures.ts'
import { answersOf, needsOf } from './stand-in/answers.ts'
import { changesOf } from './stand-in/changes.ts'
import { longAsk } from './stand-in/asks.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { made, NEEDS, whyEach, type Made } from './stand-in/data.ts'
import { standIn } from './stand-in/server.ts'

const need = NEEDS.approval

test('the list is the daemon’s: each thing once, by its question, its run or its record, the longest first', () => {
  const asks = confirm('act_1')
  const mine = record('tsk_mine', { updated_at_ms: NOW - 9e6 })
  const needs = { act_1: need, tsk_mine: need, tsk_gone: need }
  const queue = queueOf({ confirms: [asks], views: [], records: [mine], tasks: [], needs, past: false, titleOf: (s) => s })
  const list = waitsOf(needs, queue, [mine])
  assert.deepEqual(list.map((w) => w.key), ['tsk_mine', 'q:act_1'], 'one whose record is not in the lists yet is not drawn as an empty line')
  assert.deepEqual([...waitingIds(needs, [asks])].sort(), ['act_1', 'tsk_gone', 'tsk_mine'], 'counted: its record comes with the next read')
  assert.deepEqual(asksOf(list, 'tsk_other', undefined), [], 'a question stands only on what it is about')
  const failed = { ...needs, tsk_mine: { ...needs.tsk_mine, failed: true } }
  assert.deepEqual([...waitingIds(failed, [asks])].sort(), ['act_1', 'tsk_gone'], 'a failure is not counted')
  assert.equal(owedOf(waitsOf(failed, queue, [mine])), owedOf(list) - 1, 'and is still listed')
})

test('a change whose card is over is no entry, whatever its task still holds; one whose card is open is', () => {
  const mine = record('tsk_c', { proposal: { card: 'act_gone', at_ms: NOW, by: 'ses_x' } as never })
  const of = (needs: Record<string, typeof need>, open: ReturnType<typeof confirm>[] = []) =>
    waitsOf(needs, queueOf({ confirms: open, views: [], records: [mine], tasks: [], needs, past: false, titleOf: (s) => s }), [mine]).map((w) => w.key)
  // So it stands too between his yes and the change being made.
  assert.deepEqual([of({}), waitingIds({}, [])], [[], []])
  assert.deepEqual(of({ act_gone: need }), ['q:act_gone'])
  assert.deepEqual(of({}, [confirm('act_gone')]), ['q:act_gone'], 'one just asked, before the list has it')
})

test('a ticket marked as waiting for a person, a change whose card is gone and a task nobody has said whose it is need nobody', () => {
  const change = { card: 'act_gone', at_ms: NOW, title: 'x' } as unknown as NonNullable<ReturnType<typeof record>['proposal']>
  const records = [record('tsk_wait', { state: 'waiting_human' }), record('tsk_blocked', { state: 'blocked' }), record('tsk_change', { proposal: change })]
  const at = (open: string[]) => bookOf({ tasks: [], records, views: [view('v')], open: new Set(open), now: NOW })
  assert.deepEqual(records.map((r) => at([]).byRecord.get(r.id)?.stand === 'needs'), [false, false, false])
  assert.equal(at(['act_gone']).byRecord.get('tsk_change')?.stand, 'needs', 'while its card is open it is his to answer')
})

const DIST = new URL('../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const skip = !existsSync(DIST) ? 'the cockpit is not built' : !chromeAt() ? 'no Chrome here' : false
let b: Browser
before(async () => { if (!skip) { b = await Browser.open(); await b.calm() } })
after(async () => { await b?.close() })

/** Five tasks and a failure, each with its reason, beside the questions the runs ask. */
const world = (): Made => made(Date.now(), whyEach)
const num = (q: string) => b.eval<number>(`Number((document.querySelector('${q}')?.textContent ?? '0').match(/\\d+/)?.[0] ?? 0)`)
const BADGE = '.sf-nav a[href="/"] .sf-badge'

test('Ops, Work and the link on every page say one number, and Work lists all of it', { skip }, async () => {
  const w = world()
  const base = answersOf(w)
  const own = await standIn(DIST, (m, p) => {
    if (m === 'confirm.list') return longAsk('ses_talk1', Date.now(), 1)
    const a = base(m, p) as { needs?: object }
    return m === 'task.list' ? { ...a, needs: { ...needsOf({ ...w, confirms: longAsk('ses_talk1', Date.now(), 1).confirms }), ...a.needs } } : a
  })
  try {
    const at = `http://127.0.0.1:${own.port}`
    await b.size(1920, 1080)
    await b.go(`${at}/`, '#ops-needs .simple-row')
    const n = await b.eval<number>(`document.querySelectorAll('#ops-needs .simple-row').length`)
    assert.ok(n >= 3, `${n} wait on Ops`)
    // One of them is a failed run: it is listed, and in no number.
    assert.equal(await num(BADGE), n - 1, 'the link')
    assert.equal(await num('.sf-stats > :nth-child(1) .simple-stat-n'), n - 1, 'the number on Ops')
    await b.go(`${at}/work?view=waiting`, '[data-col="main"] .wk-line')
    assert.equal(await b.eval<number>(`document.querySelectorAll('[data-col="main"] .wk-line').length`), n, 'the list on Work')
    assert.equal(await num('.sf-stats > :nth-child(1) .simple-stat-n'), n - 1, 'the number on Work')
    assert.equal(await num(BADGE), n - 1, 'the link, on Work')
  } finally { await own.close() }
})

test('a question is answered on Work where it is shown, its answers in sight, and it is gone from the list', { skip }, async () => {
  const w = world()
  w.confirms = longAsk('ses_talk1', Date.now(), 1).confirms.map((c) => ({ ...c, needs_proof: false }))
  const id = w.confirms[0].correlation_id
  const own = await standIn(DIST, answersOf(w))
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/work?view=waiting&sel=q:${id}`, '[data-testid="work-ask"] .ask-card')
    const yes = `[...document.querySelectorAll('[data-testid="work-ask"] button')].find((x) => x.textContent.trim() === 'Decline')`
    const r = await b.eval<{ top: number; bottom: number }>(`(() => { const r = ${yes}.getBoundingClientRect(); return { top: r.top, bottom: r.bottom } })()`)
    assert.ok(r.top > 0 && r.bottom <= 900, JSON.stringify(r))
    const had = await b.eval<number>(`document.querySelectorAll('[data-col="main"] .wk-line').length`)
    await b.eval(`${yes}.click()`)
    await b.until(`document.querySelectorAll('[data-col="main"] .wk-line').length === ${had - 1}`)
    assert.equal(own.asked.some((c) => c.method === 'work.answer'), true)
  } finally { await own.close() }
})

test('long instructions stand behind Details on Work, and what he can press stands over them', { skip }, async () => {
  const w = world()
  const id = Object.keys(w.needs).find((x) => w.needs[x] === NEEDS.stopped)!
  w.records.find((r) => r.id === id)!.objective = Array.from({ length: 40 }, (_, i) => `Step ${i}: read the file again.`).join('\n')
  const own = await standIn(DIST, answersOf(w))
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/work?view=waiting&sel=${id}`, '.wk-details')
    assert.equal(await b.eval<boolean>(`document.querySelector('.wk-details').open`), false)
    assert.ok(await b.eval<boolean>(`document.querySelector('[data-col="item"] [data-testid="needs-why"]').getBoundingClientRect().top < document.querySelector('.wk-details').getBoundingClientRect().top`))
  } finally { await own.close() }
})

test('a routine whose last run failed is answered on Work and on Ops where it is shown', { skip }, async () => {
  for (const [path, col] of [['/work?view=waiting&sel=rtn_tide', 'item'], ['/?sel=rtn_tide', 'open']] as const) {
    const w = world()
    w.views.push(view('rtn_tide', 'routine', 'failed', { session_id: 'ses_rtn', title: 'Read the tide each morning', at_ms: Date.now(), shelf: 'needs_you' }, 'needs_you', Date.now() - 60_000))
    w.needs.rtn_tide = { what: 'Routine: its last run did not finish', why: 'The gauge did not answer.', suggest: 'Open that run and see what stopped it.' }
    const own = await standIn(DIST, answersOf(w))
    try {
      await b.size(1440, 900)
      await b.go(`http://127.0.0.1:${own.port}${path}`, `[data-col="${col}"] [data-testid="routine-acts"]`)
      await b.eval(`[...document.querySelectorAll('[data-col="${col}"] [data-testid="routine-acts"] button')].find((x) => x.textContent === 'Pause').click()`)
      await b.until(`!document.querySelector('[data-testid="routine-acts"]')`)
      assert.deepEqual(own.asked.filter((c) => c.method === 'routine.pause').map((c) => c.params), [{ id: 'ses_rtn' }], path)
    } finally { await own.close() }
  }
})

test('a change that waits for his answer is no second entry: its row leads to the one he answers it by, on Work and on Ops', { skip }, async () => {
  const w = world()
  w.confirms = longAsk('ses_talk1', Date.now(), 1).confirms.map((c) => ({ ...c, needs_proof: false }))
  const base = answersOf(w)
  const ask = 'act_harbourlight'
  const own = await standIn(DIST, (m, p) => {
    if (m !== 'work.changes') return base(m, p)
    const all = changesOf(Date.now())
    return { ...all, in_flight: [{ id: 'c0', title: 'Turn the harbour light at dusk', stage: 'ready', waits: 'owner', waits_on: 'the owner', ask }, ...all.in_flight] }
  })
  try {
    await b.size(1920, 1080)
    const n = Object.values(needsOf(w)).filter((x) => !(x as { failed?: boolean }).failed).length
    for (const [path, col] of [['/work?view=changes', 'main'], ['/', 'lists']] as const) {
      await b.go(`http://127.0.0.1:${own.port}${path}`, `[data-ask="q:${ask}"]`)
      assert.equal(await num(BADGE), n, `${path}: the number is the list's, and the change adds none`)
      const rows = await b.eval<string[]>(`[...document.querySelectorAll('.ch-list li')].filter((e) => /waits (on|for) you/.test(e.innerText)).map((e) => e.dataset.ask)`)
      assert.deepEqual(rows, [`q:${ask}`], 'nothing else there says that it waits for him')
      await b.eval(`document.querySelector('[data-ask="q:${ask}"] a').click()`)
      await b.until(`[...document.querySelectorAll('.ask-card button')].some((x) => x.textContent.trim() === 'Decline' && x.getBoundingClientRect().height > 0)`)
      assert.ok(await b.eval<boolean>(`location.pathname === ${JSON.stringify(path.split('?')[0])}`), `${path}: answered on the page he was on (${col})`)
    }
  } finally { await own.close() }
})

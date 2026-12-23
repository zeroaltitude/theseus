// The simple pages in a real browser (GitHub issue 158), at each of the issue's eleven sizes, over made-up data: each
// size has its arrangement, the columns reach both margins, nothing runs past the edge, lines stay readable, by day and
// by night; and the Work page, opened, searched and walked through, asks only to read and asks nobody but Theseus
// (issue 157). The pictures are left in `cockpit/shots/`, which git does not hold.
//
// It needs Chrome (`CHROME=` names another place), and builds the page for itself when the last such build is older
// than the source. With no Chrome it says so and is skipped: the pure tests still hold the rules.
import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { STAGES } from '../src/simple/frame/arrange.ts'
import { answersOf } from './stand-in/answers.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { big, made } from './stand-in/data.ts'
import { measure } from './stand-in/measure.ts'
import { PAGES, readyOf, sightOf } from './stand-in/pages.ts'
import { standIn, type StandIn } from './stand-in/server.ts'

const HERE = new URL('..', import.meta.url).pathname
const DIST = join(HERE, 'node_modules/.tmp/look')
const SHOTS = join(HERE, 'shots')
const skip = !chromeAt() ? 'no Chrome on this machine' : process.env.THESEUS_LOOK === 'off' ? 'THESEUS_LOOK=off' : false

const newest = (dir: string): number => readdirSync(dir, { withFileTypes: true }).reduce((n, f) => Math.max(n, f.isDirectory() ? newest(join(dir, f.name)) : statSync(join(dir, f.name)).mtimeMs), 0)
let b: Browser
let s: StandIn
const url = (path: string, mode = 'light') => `http://127.0.0.1:${s.port}${path}${path.includes('?') ? '&' : '?'}mode=${mode}`

before(async () => {
  if (skip) return
  if (!existsSync(join(DIST, 'index.html')) || statSync(join(DIST, 'index.html')).mtimeMs < Math.max(newest(join(HERE, 'src')), statSync(join(HERE, 'package-lock.json')).mtimeMs)) {
    execFileSync(process.execPath, [join(HERE, 'node_modules/vite/bin/vite.js'), 'build', '--outDir', relative(HERE, DIST), '--emptyOutDir', '--logLevel', 'error'], { cwd: HERE, stdio: 'inherit', timeout: 300_000 })
  }
  mkdirSync(SHOTS, { recursive: true })
  s = await standIn(DIST, answersOf(made(Date.now())))
  b = await Browser.open()
  await b.calm()
})
after(async () => { await b?.close(); await s?.close() })

for (const [id, path] of Object.entries(PAGES)) {
  test(`${id}: every size has its arrangement, by day and by night, and no empty margins`, { skip, timeout: 180_000 }, async () => {
    b.errors.length = 0
    for (const mode of ['light', 'dark']) {
      await b.size(STAGES[0].width, STAGES[0].height)
      await b.go(url(path, mode), readyOf(id))
      for (const st of STAGES) {
        await b.size(st.width, st.height)
        await b.settle(90)
        await b.picture(join(SHOTS, `${id}-${st.id}${mode === 'dark' ? '-night' : ''}.png`))
        assert.deepEqual(await measure(b, st.arr, st.id === 'monitor' || st.id === 'phone', sightOf(id, st.arr)), [], `${id} at ${st.id}, ${mode}`)
      }
    }
    assert.deepEqual(b.errors, [], 'what the browser complained of')
  })
}

/** What the Work page may ask for: its four reads, and the frame's own. */
const READS = new Set(['project.list', 'project.show', 'task.list', 'work.watch', 'work.unwatch', 'confirm.list', 'executions.watch', 'narrative.watch'])

test('the Work page writes nothing and asks nobody else: opened, chosen, searched, walked and read again', { skip }, async () => {
  await b.size(2560, 1440)
  s.asked.length = 0
  b.requests.length = 0
  await b.go(url('/work'), '[data-col="main"] [data-id]')
  await b.click('.wk-project:nth-of-type(2)')
  await b.until('document.querySelector(".wk-title")?.textContent.includes("shore birds")')
  await b.click('[data-col="main"] [data-id="ses_waders"], [data-col="main"] [data-id]')
  await b.key('j')
  await b.key('k')
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
  await b.click('[data-col="item"] .wk-ref')
  await b.until('document.querySelector("[data-col=beside] .wk-open-h h2")?.textContent.includes("paper")')
  for (const n of [1, 2, 3]) { await b.click(`.wk-views button:nth-child(${n})`); await b.settle(60) }
  await b.key('/')
  await b.send('Input.insertText', { text: 'lens' })
  await b.until('document.querySelector("[data-col=main] .wk-lines [data-id]")')
  assert.ok(!(await b.eval<string>('location.href')).includes('lens'), 'the words of a search are not in the address')
  // Theseus says something changed, and then the connection goes and comes back: the page reads again, both times.
  const reads = () => s.asked.filter((a) => a.method === 'task.list').length
  const was = reads()
  s.push('task.changed', {})
  await b.until('true')
  for (let i = 0; i < 60 && reads() === was; i++) await b.settle(50)
  assert.ok(reads() > was, 'read again on a change')
  const then = reads()
  s.drop()
  await b.until('document.querySelector(".sf-say")')
  for (let i = 0; i < 100 && reads() === then; i++) await b.settle(50)
  assert.ok(reads() > then, 'read again after a reconnect')
  await b.until('!document.querySelector(".sf-say")')
  assert.deepEqual([...new Set(s.asked.map((a) => a.method))].filter((m) => !READS.has(m)), [])
  const shows = s.asked.filter((a) => a.method === 'project.show').map((a) => (a.params as { id: string }).id)
  assert.ok(shows.every((id) => id === 'tsk_tide' || id === 'tsk_birds'), `only the chosen projects are read whole: ${[...new Set(shows)]}`)
  const elsewhere = b.requests.filter((r) => !r.startsWith(`http://127.0.0.1:${s.port}/`) && !r.startsWith(`ws://127.0.0.1:${s.port}/`) && !/^(data|blob|about):/.test(r))
  assert.deepEqual(elsewhere, [], 'no address but its own')
  const kept = await b.eval<string>('JSON.stringify(localStorage)')
  assert.doesNotMatch(kept, /tide|bird|lens|ses_|tsk_/i, 'nothing of the work is kept in the browser')
})

test('a dragged column keeps its width, and any column can have the whole page and give it back', { skip }, async () => {
  await b.size(1920, 1080)
  await b.go(url('/work?p=tsk_tide'), '[data-col="main"] [data-id]')
  const width = (c: string) => b.eval<number>(`document.querySelector('[data-col="${c}"]').getBoundingClientRect().width`)
  const was = await width('rail')
  const at = await b.eval<{ x: number; y: number }>(`(() => { const r = document.querySelector('[data-col="rail"] .sf-grip').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + 200 } })()`)
  await b.mouse('mousePressed', at.x, at.y)
  await b.mouse('mouseMoved', at.x + 60, at.y)
  await b.mouse('mouseMoved', at.x + 120, at.y)
  await b.mouse('mouseReleased', at.x + 120, at.y)
  await b.settle(60)
  assert.ok(Math.abs((await width('rail')) - was - 120) < 3, `${was} became ${await width('rail')}`)
  await b.go(url('/work?p=tsk_birds'), '[data-col="main"] [data-id]')
  assert.ok(Math.abs((await width('rail')) - was - 120) < 3, 'the width is kept')
  assert.equal(await b.eval<string>('Object.keys(localStorage).filter((k) => k.startsWith("cockpit.cols")).join()'), 'cockpit.cols.work.wide')
  await b.click('[data-col="item"] .sf-icon[aria-pressed]')
  await b.settle(60)
  assert.ok((await width('item')) > 1800, 'one column has the page')
  assert.equal(await width('main'), 0)
  await b.key('Escape')
  await b.settle(60)
  assert.ok((await width('main')) > 500, 'and gives it back')
})

test('two columns dragged as far as they go leave the third one readable, also after the window shrinks', { skip }, async () => {
  await b.size(2200, 1080)
  await b.go(url('/work?p=tsk_tide'), '[data-col="main"] [data-id]')
  await b.eval('localStorage.setItem("cockpit.cols.work.wide", JSON.stringify({ rail: 1300, main: 1300 }))')
  await b.go(url('/work?p=tsk_tide'), '[data-col="main"] [data-id]')
  for (const w of [2200, 1700]) {
    await b.size(w, 1080)
    await b.settle(90)
    const [rail, main, item] = await b.eval<number[]>('["rail", "main", "item"].map((c) => document.querySelector(`[data-col="${c}"]`).getBoundingClientRect()).map((r) => r.right <= innerWidth ? r.width : -1)')
    assert.ok(rail >= 240 && main >= 240 && item >= 280, `${w}: ${rail}, ${main}, ${item}`)
  }
  await b.eval('localStorage.clear()')
})

test('what is typed into a form of Configuration is still there after the window is made wider and narrower', { skip }, async () => {
  await b.size(1440, 900)
  await b.go(url('/config?v=controls'), '#projects input')
  s.asked.length = 0
  const fields = '[...document.querySelectorAll("#projects input, #projects textarea")]'
  const n = await b.eval<number>(`${fields}.length`)
  assert.ok(n >= 3)
  for (let i = 0; i < n; i++) {
    await b.eval(`${fields}[${i}].focus()`)
    await b.send('Input.insertText', { text: `typed ${i}` })
  }
  const said = () => b.eval<string[]>(`${fields}.map((e) => e.value)`)
  const typed = await said()
  assert.ok(typed.every((v, i) => v.includes(`typed ${i}`)), JSON.stringify(typed))
  for (const [w, h] of [[1920, 1080], [1440, 900], [820, 1180], [2560, 1440]]) {
    await b.size(w, h)
    await b.settle(90)
    assert.deepEqual(await said(), typed, `${w} by ${h}`)
  }
  assert.ok(s.asked.every((a) => !/^project\.(create|trust|untrust)$/.test(a.method)), 'and nothing was sent')
})

test('every number on Work opens a list that holds as many, by pointer and by keyboard', { skip }, async () => {
  await b.size(1920, 1080)
  const number = (i: number) => b.eval<number>(`Number(document.querySelectorAll('.sf-stats .simple-stat-n')[${i}].textContent)`)
  const lines = (q: string) => b.eval<number>(`document.querySelectorAll('[data-col="main"] ${q}').length`)
  for (const by of ['pointer', 'keyboard']) {
    for (const [i, q] of [[0, '.wk-line'], [1, '.wk-line'], [2, '.wk-card']] as const) {
      await b.go(url('/work'), '[data-col="main"] [data-id]')
      const n = await number(i)
      if (by === 'pointer') await b.click(`.sf-stats > :nth-child(${i + 1})`)
      else { await b.eval(`document.querySelectorAll('.sf-stats > button')[${i}].focus()`); await b.enter() }
      await b.until(`location.search.includes('view=${['waiting', 'working', 'finished'][i]}')`)
      await b.settle(60)
      if (i < 2) assert.equal(await lines(q), n, `${by}: ${i}`)
      else {
        assert.equal(await b.eval<number>('Number(document.querySelector(".wk-when").dataset.count)'), n, 'the week’s heading')
        const before = await b.eval<number>('(() => { const old = [...document.querySelectorAll(".wk-when")].find((h) => h.textContent.startsWith("Before")); return [...document.querySelectorAll(".wk-card")].filter((c) => !old || old.compareDocumentPosition(c) & Node.DOCUMENT_POSITION_PRECEDING).length })()')
        assert.equal(before, n, 'as many cards before the older ones')
      }
    }
  }
  // The first column's numbers too.
  for (const i of [1, 2, 3, 4]) {
    await b.click(`.wk-views button:nth-child(${i})`)
    await b.settle(60)
    const n = await b.eval<number>(`Number(document.querySelector('.wk-views button:nth-child(${i}) .wk-n').textContent)`)
    assert.equal(await b.eval<number>('Number(document.querySelector("[data-col=main] .panel-title .num").textContent)'), n)
  }
})

test('every number on Telemetry and Benchmarks that opens something opens as many as it says, by pointer and by keyboard', { skip }, async () => {
  await b.size(1920, 1080)
  await b.go(url('/telemetry'), '.sf-figures button')
  const press = async (q: string, by: string) => { if (by === 'pointer') await b.click(q); else { await b.eval(`document.querySelector(${JSON.stringify(q)}).focus()`); await b.enter() } await b.settle(60) }
  const behind = () => b.eval<{ said: number; rows: number } | null>('(() => { const e = document.querySelector(".sf-behind"); return e && { said: Number(e.querySelector("[data-count]").dataset.count), rows: e.querySelector(".sf-newest").children.length } })()')
  for (const by of ['pointer', 'keyboard']) {
    const figures = await b.eval<Array<{ i: number; n: number }>>('[...document.querySelectorAll(".sf-figures > *")].flatMap((e, i) => e.tagName === "BUTTON" ? [{ i: i + 1, n: Number(e.querySelector(".simple-stat-n").textContent) }] : [])')
    assert.ok(figures.length >= 3, 'what works, what is due and everything there is')
    for (const f of figures) {
      await press(`.sf-figures > :nth-child(${f.i})`, by)
      assert.deepEqual(await behind(), { said: f.n, rows: f.n })
      await press('.sf-behind-h', by)
    }
    const kinds = await b.eval<number[]>('[...document.querySelectorAll(".sf-n-row .num")].map((e) => Number(e.textContent))')
    assert.ok(kinds.length > 0)
    for (const [i, n] of kinds.entries()) {
      await b.eval(`document.querySelectorAll('.sf-n-row')[${i}].${by === 'pointer' ? 'click()' : 'focus()'}`)
      if (by === 'keyboard') await b.enter()
      await b.settle(60)
      assert.deepEqual(await behind(), { said: n, rows: n })
      await press('.sf-behind-h', by)
    }
  }
  await b.go(url('/bench'), '.sf-stands button.sf-n')
  const all = await b.eval<number>('document.querySelectorAll(".sf-stands button.sf-n").length')
  for (let i = 0; i < all; i++) {
    await b.eval(`document.querySelectorAll('.sf-stands button.sf-n')[${i}].click()`)
    await b.settle(20)
    const [n, rows] = await b.eval<number[]>(`(() => { const e = document.querySelectorAll('.sf-stands button.sf-n')[${i}]; return [parseInt(e.textContent, 10), e.nextElementSibling.children.length] })()`)
    assert.equal(rows, n)
  }
})

test('a line of the Working list that ends shows how it ended for a moment, and then goes', { skip }, async () => {
  const w = made(Date.now())
  const live = await standIn(DIST, answersOf(w))
  try {
    await b.size(1920, 1080)
    await b.go(`http://127.0.0.1:${live.port}/work?view=working`, '[data-id="ses_loads"]')
    const t = w.tasks.find((x) => x.task_id === 'ses_loads')!
    const v = w.views.find((x) => x.session_id === 'ses_loads')!
    Object.assign(t, { state: 'complete' })
    Object.assign(v, { state: 'done', ended_at_ms: Date.now(), at_ms: Date.now(), position: 9000, doing: undefined, report: { outcome: 'done', first_line: 'The third circuit carries most.' }, attention: { level: 'ready', label: 'done', since_ms: Date.now() } })
    live.push('work.changed', { position: 9000, at_ms: Date.now(), views: [v] })
    live.push('task.changed', {})
    await b.until('document.querySelector("[data-id=ses_loads]")?.innerText.includes("The third circuit carries most.")')
    assert.match(await b.eval<string>('document.querySelector("[data-id=ses_loads]").innerText'), /Done/)
    await b.until('!document.querySelector("[data-id=ses_loads]")', 14_000)
  } finally { await live.close() }
})

test('when all that finished is marked reviewed the page says that, and not that nothing finished', { skip }, async () => {
  const w = made(Date.now())
  for (const t of w.tasks) if (['complete', 'failed', 'cancelled'].includes(t.state)) t.cleared_at_ms = Date.now()
  for (const v of w.views) if (['done', 'failed', 'cancelled'].includes(v.state)) v.cleared_at_ms = Date.now()
  for (const r of w.records) if (!r.session && ['done', 'failed', 'abandoned'].includes(r.state)) r.state = 'accepted'
  const all = await standIn(DIST, answersOf(w))
  try {
    await b.size(2560, 1440)
    await b.go(`http://127.0.0.1:${all.port}/work?p=tsk_tide`, '[data-col="feed"] h3')
    const said = await b.eval<string>('document.querySelector("[data-col=feed]").innerText')
    assert.match(said, /Everything finished is marked reviewed \(\d+\)/)
    assert.doesNotMatch(said, /Nothing has finished/)
  } finally { await all.close() }
})

test('with no work outside a project the list says what it leaves out, and a search finds that', { skip }, async () => {
  const w = made(Date.now())
  const loose = new Set(['tsk_compass'])
  w.records = w.records.filter((r) => !loose.has(r.id))
  w.tasks = w.tasks.filter((t) => !['ses_rope', 'ses_bread', 'ses_letters'].includes(t.task_id))
  const filed = await standIn(DIST, answersOf(w))
  try {
    await b.size(1920, 1080)
    await b.go(`http://127.0.0.1:${filed.port}/work?view=loose`, '[data-col="main"] .wk-empty')
    assert.match(await b.eval<string>('document.querySelector("[data-col=main]").innerText'), /list for improving itself is kept apart/)
    await b.key('/')
    await b.send('Input.insertText', { text: 'start-up words' })
    await b.until('document.querySelector("[data-col=main] [data-id=tsk_selfitem]")')
  } finally { await filed.close() }
})

test('a column that filled the page and then left it gives the page back', { skip }, async () => {
  await b.size(2560, 1440)
  await b.go(url('/session/ses_talk1'), '[data-col="more"]')
  await b.click('[data-col="more"] .sf-icon[aria-pressed]')
  await b.settle(60)
  await b.size(1440, 900)
  await b.settle(120)
  assert.ok(await b.eval<number>('document.querySelector("[data-col=talk]").getBoundingClientRect().width') > 400, 'the conversation is back')
  await b.size(2560, 1440)
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit&beside=ses_paper'), '[data-col="beside"]')
  await b.click('[data-col="beside"] .sf-icon[aria-pressed]')
  await b.settle(60)
  await b.click('[data-col="beside"] .sf-icon[aria-label="Close it"]')
  await b.settle(120)
  assert.ok(await b.eval<number>('document.querySelector("[data-col=main]").getBoundingClientRect().width') > 400, 'and so are the columns when it is closed')
})

test('on a phone every section says its name, and an address that names nothing to open still shows the search', { skip }, async () => {
  await b.size(390, 844)
  await b.go(url('/memories?open=cat_t1'), '[data-col]')
  assert.deepEqual(await b.eval<string[]>('[...document.querySelectorAll(".sf-nav a")].map((a) => a.getAttribute("aria-label").split(",")[0])'), ['Ops', 'Work', 'Benchmarks', 'Telemetry', 'Configuration', 'Memories'])
  assert.ok(await b.eval<number>('document.querySelector("[data-col=find] input").getBoundingClientRect().height') > 10)
})

test('on a phone a search is typed, changed, opened and come back to', { skip }, async () => {
  await b.size(390, 844)
  await b.go(url('/work'), '.wk-project')
  await b.click('.wk-search input')
  for (const c of 'lens x') await b.key(c)
  await b.settle(120)
  const box = () => b.eval<{ q: string; on: boolean; h: number }>('(() => { const i = document.querySelector(".wk-search input"); return { q: i.value, on: document.activeElement === i, h: i.getBoundingClientRect().height } })()')
  assert.deepEqual({ ...(await box()), h: undefined }, { q: 'lens x', on: true, h: undefined })
  assert.ok((await box()).h > 10, 'the box is still in sight')
  await b.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Backspace', windowsVirtualKeyCode: 8 })
  await b.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Backspace', windowsVirtualKeyCode: 8 })
  await b.until('document.querySelector("[data-col=main] .wk-lines [data-id]")')
  await b.click('[data-col="main"] .wk-lines [data-id]')
  await b.until('document.querySelector(".sf-cols").dataset.level === "item"')
  await b.click('[data-col="item"] .sf-back')
  await b.until('document.querySelector(".sf-cols").dataset.level === "found"')
  assert.equal((await box()).q, 'lens')
})

test('on a phone a session’s budget is under Facts, every figure of it', { skip }, async () => {
  await b.size(390, 844)
  await b.go(url('/session/ses_talk1'), '[data-turn]')
  await b.click('.sf-steps [data-step="about"]')
  await b.settle(60)
  const said = await b.eval<string>('document.querySelector(".sf-shead").innerText')
  for (const word of ['budget', 'reserved', 'held', 'left']) assert.ok(said.includes(word), `${word}: ${said}`)
})

test('on a phone each step is one screen, and back is back', { skip }, async () => {
  await b.size(390, 844)
  await b.go(url('/work'), '.wk-project')
  const level = () => b.eval<string>('document.querySelector(".sf-cols").dataset.level')
  assert.equal(await level(), 'rail')
  await b.click('.wk-project')
  await b.until('document.querySelector(".sf-cols").dataset.level === "main"')
  await b.until('document.querySelector("[data-col=main] [data-id]")')
  await b.click('[data-col="main"] [data-id]')
  await b.until('document.querySelector(".sf-cols").dataset.level === "item"')
  await b.eval('history.back()')
  await b.until('document.querySelector(".sf-cols").dataset.level === "main"')
  await b.click('[data-col="main"] .sf-back')
  await b.until('document.querySelector(".sf-cols").dataset.level === "rail"')
})

test('six thousand pieces of work open in a few seconds, and a search answers at once', { skip }, async () => {
  const many = await standIn(DIST, answersOf(big(6000, Date.now())))
  try {
    await b.size(1920, 1080)
    const from = Date.now()
    await b.go(`http://127.0.0.1:${many.port}/work`, '[data-col="main"] [data-id]')
    const open = Date.now() - from
    await b.key('/')
    const typed = Date.now()
    await b.send('Input.insertText', { text: 'fathoms' })
    await b.until('document.querySelector("[data-col=main] .wk-lines [data-id]")')
    const found = Date.now() - typed
    console.log(`opened in ${open} ms, found in ${found} ms`)
    assert.ok(open < 12_000 && found < 4_000, `opened in ${open} ms, found in ${found} ms`)
  } finally { await many.close() }
})

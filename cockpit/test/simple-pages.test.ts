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
import type { AtWork } from '../src/protocol.gen/AtWork.ts'
import { STAGES } from '../src/simple/frame/arrange.ts'
import { answersOf } from './stand-in/answers.ts'
import { longAsk, manyAsks } from './stand-in/asks.ts'
import { logOf, logWorld } from './stand-in/log.ts'
import { Browser, chromeAt } from './stand-in/browser.ts'
import { big, made } from './stand-in/data.ts'
import { measure } from './stand-in/measure.ts'
import { PAGES, readyOf, sightOf } from './stand-in/pages.ts'
import { refuse, standIn, type StandIn } from './stand-in/server.ts'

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

/** What the Work page may ask for: its reads, and the frame's own. */
const READS = new Set(['health', 'fleet.now', 'ledger.spend', 'project.list', 'project.show', 'project.attachments', 'place.list', 'session.history', 'session.mode', 'session.watch', 'session.list', 'ledger.tail', 'content.list', 'session.unwatch', 'project.changes', 'project.habits', 'project.today', 'project.takers', 'task.list', 'work.watch', 'work.unwatch', 'confirm.list', 'executions.watch', 'narrative.watch'])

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
  for (const n of [1, 2, 3, 4, 5, 6]) { await b.click(`.wk-views button:nth-child(${n})`); await b.settle(60) }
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

test('Ops lists the places right under what needs him, and upkeep in one line; a place’s own page says which (349)', { skip }, async () => {
  await b.size(1920, 1080)
  await b.go(url('/?sel=ses_talk1'), '[data-testid="ops-upkeep"]')
  const ids = `[...document.querySelectorAll('[data-col="lists"] .sf-stack > *')].map((e) => e.id || e.dataset.testid)`
  assert.deepEqual(await b.eval(ids), ['ops-needs', 'ops-talk', 'ops-unseen', 'ops-drawers', 'ops-flight', 'ops-upkeep', 'ops-planned'])
  assert.match(await b.eval<string>(`document.querySelector('[data-testid="ops-upkeep"]').textContent`), /Upkeep all well · memory sorted 4h .*ago · backup whole$/)
  await b.click('[data-drawer="done"]')
  await b.until(`document.querySelector('#ops-drawer-done')`)
  assert.ok(await b.eval(`!!document.querySelector('[data-col="lists"] #ops-talk')`), 'a drawer leaves the places in sight')
  await b.go(url('/session/ses_talk1'), '.sf-shead h1')
  const head = await b.eval<string>(`document.querySelector('.sf-shead').textContent`)
  assert.match(head, /^Active placeDM @ana/)
  assert.doesNotMatch(head, /Retire/, 'a place only gets quiet')
  assert.match(await b.eval<string>(`document.querySelector('[data-col="side"]').textContent`), /^Tasks from here/)
})

test('a conversation’s project is seen and changed in place, on Work and on its own page, from what was shown', { skip }, async () => {
  await b.size(1440, 900)
  await b.go(url('/work'), '.wk-place')
  s.asked.length = 0
  const row = (at: string) => `document.querySelector('.wk-place${at}')`
  assert.deepEqual(await b.eval(`[...document.querySelectorAll('.wk-place')].map((e) => e.textContent.replace(/\\d.*?ago|now/, ''))`), ['DM @anaTheseus: The table is printed. Shall I send it to the harbour office?', 'The webYou: Which lens is the lighter one, and what does each weigh with its frame on?', '#harbourYou: a picture'])
  await b.eval(`${row('')}.click()`)
  await b.until(`document.querySelector('[data-testid="filing"]')`)
  assert.equal(await b.eval(`document.querySelector('[data-col="item"] .op-head').textContent`), 'Active place DM @ana')
  assert.ok(!(await b.eval<string>(`document.querySelector('[data-testid="join-pane"] > div').textContent`)).includes('The tide table'), 'a stream that never ends has no title')
  const said = () => b.eval<string>(`document.querySelector('[data-testid="filing"] [role="status"]')?.textContent ?? ''`)
  const press = (w: string) => b.eval(`[...document.querySelectorAll('[data-testid="filing"] button')].find((e) => e.textContent.includes(${JSON.stringify(w)})).click()`)
  await press('Detach')
  await b.until(`document.querySelector('[data-testid="filing"] [role="status"]')`)
  assert.match(await said(), /is in no project now\. It was under .*Future work only\./)
  assert.match(await b.eval(`location.pathname + location.search`), /^\/work\?.*sel=place%3Adiscord%3Adm%3A1$/, 'the page he is on stays')
  await b.until(`document.querySelector('[data-testid="filing"]').textContent.includes('New work from here goes to: no project')`)
  assert.equal(await b.eval<number>(`document.querySelectorAll('[data-testid="filing"] button').length`), 1, 'nothing is left to detach from')
  await press('Attach to')
  await press('shore birds')
  await b.until(`document.querySelector('[data-testid="filing"] b')?.textContent.includes('shore birds')`)
  assert.match(await said(), /now files its work under .*Future work only\./)
  const sent = s.asked.filter((a) => a.method === 'project.attach').map((a) => a.params as Record<string, string>)
  assert.deepEqual(sent.map((p) => p.was), ['tsk_tide', 'none'], 'each names what it replaces')
  assert.equal(sent.length, 2, 'one press, one change')
  assert.deepEqual([...new Set(s.asked.map((a) => a.method))].filter((m) => !READS.has(m)), ['project.attach'])
  await b.go(url(`/session/${sent[0].session}`), '[data-testid="filing"]')
  assert.match(await b.eval<string>(`document.querySelector('[data-testid="filing"]').textContent`), /^New work from here goes to: .*shore birds/)
  // Changed from somewhere else while this page is open: it is told, and shows it.
  s.answers('project.attach', { session: sent[0].session, project: 'none', was: 'tsk_birds' })
  s.push('session.project', { session_id: sent[0].session, by: 'the CLI' })
  await b.until(`document.querySelector('[data-testid="filing"]').textContent.includes('New work from here goes to: no project')`)
  s.answers('project.attach', { session: sent[0].session, project: 'tsk_tide', was: 'none' })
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
      if (i !== 2) assert.equal(await lines(q), n, `${by}: ${i}`)
      else {
        assert.equal(await b.eval<number>('Number(document.querySelector(".wk-when").dataset.count)'), n, 'the week’s heading')
        const before = await b.eval<number>('(() => { const old = [...document.querySelectorAll(".wk-when")].find((h) => h.textContent.startsWith("Before")); return [...document.querySelectorAll(".wk-card")].filter((c) => !old || old.compareDocumentPosition(c) & Node.DOCUMENT_POSITION_PRECEDING).length })()')
        assert.equal(before, n, 'as many cards before the older ones')
      }
    }
  }
  // The first column's numbers too.
  for (const i of [1, 2, 3, 4, -1, -2, -3, -4]) {
    if (i > 0) await b.click(`.wk-views button:nth-child(${i})`)
    else { await b.eval(`document.querySelector('.wk-views button:nth-child(${-i})').focus()`); await b.enter() }
    await b.settle(60)
    const n = await b.eval<number>(`Number(document.querySelector('.wk-views button:nth-child(${Math.abs(i)}) .wk-n').textContent)`)
    assert.equal(await b.eval<number>('Number(document.querySelector("[data-col=main] .panel-title .num").textContent)'), n)
  }
})

test('every number on Telemetry and Benchmarks that opens something opens as many as it says, by pointer and by keyboard', { skip }, async () => {
  await b.size(1920, 1080)
  // A day: the range the page picks for itself is the last half hour, which has a failure at some hours and none at others.
  await b.go(url('/telemetry?range=24h'), '.sf-figures button')
  const press = async (q: string, by: string) => { if (by === 'pointer') await b.click(q); else { await b.eval(`document.querySelector(${JSON.stringify(q)}).focus()`); await b.enter() } await b.settle(60) }
  const behind = () => b.eval<{ said: number; rows: number } | null>('(() => { const e = document.querySelector(".sf-behind"); return e && { said: Number(e.querySelector("[data-count]").dataset.count), rows: e.querySelector(".sf-newest").children.length } })()')
  for (const by of ['pointer', 'keyboard']) {
    const figures = await b.eval<Array<{ i: number; n: number }>>('[...document.querySelectorAll(".sf-figures > *")].flatMap((e, i) => e.tagName === "BUTTON" ? [{ i: i + 1, n: Number(e.querySelector(".simple-stat-n").textContent) }] : [])')
    assert.ok(figures.length >= 2, 'what works, and what is due')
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
  for (const by of ['pointer', 'keyboard']) for (let i = 0; i < all; i++) {
    if (by === 'keyboard') await b.go(url('/bench'), '.sf-stands button.sf-n')
    await b.eval(`document.querySelectorAll('.sf-stands button.sf-n')[${i}].${by === 'pointer' ? 'click' : 'focus'}()`)
    if (by === 'keyboard') await b.enter()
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
    Object.assign(t, { state: 'complete', shelf: 'done' })
    Object.assign(v, { state: 'done', shelf: 'done', ended_at_ms: Date.now(), at_ms: Date.now(), position: 9000, doing: undefined, report: { outcome: 'done', first_line: 'The third circuit carries most.' }, attention: { level: 'ready', label: 'done', since_ms: Date.now() } })
    live.push('work.changed', { position: 9000, at_ms: Date.now(), views: [v] })
    live.push('task.changed', {})
    await b.until('document.querySelector("[data-id=ses_loads]")?.innerText.includes("The third circuit carries most.")')
    assert.match(await b.eval<string>('document.querySelector("[data-id=ses_loads]").innerText'), /Done/)
    // It is told apart from what works, and the number does not count it.
    const [said, lines, ended] = await b.eval<number[]>('[Number(document.querySelectorAll(".sf-stats .simple-stat-n")[1].textContent), document.querySelectorAll("[data-col=main] .wk-lines:not([data-ended]) .wk-line").length, document.querySelectorAll("[data-ended] .wk-line").length]')
    assert.deepEqual([lines, ended], [said, 1])
    await b.until('!document.querySelector("[data-id=ses_loads]")', 14_000)
  } finally { await live.close() }
})

test('a number opens all it counts, however many, whatever was hidden or filled the page before', { skip, timeout: 120_000 }, async () => {
  const w = made(Date.now(), (more) => {
    for (let i = 0; i < 70; i++) more.ask(`wait${i}`, 'ses_talk1', 'The harbour wall', `Which stone goes in row ${i}?`, Date.now() - i * 60_000, ['Granite', 'Slate'])
    for (let i = 0; i < 210; i++) more.task(`end${i}`, `Count the steps ${i}`, { state: 'complete', cost: 0.01, ago: 60_000 + i * 1000, reviewed: i % 7 === 0 })
  })
  const base = answersOf(w)
  const many = await standIn(DIST, (m, p) => {
    const a = base(m, p) as any
    return m === 'ontology.list' ? { ...a, categories: [...a.categories, ...['person', 'topic'].flatMap((kind) => Array.from({ length: 230 }, (_, i) => ({ ...a.categories[0], kind, id: `cat_${kind}${i}`, name: `Keeper ${i}` })))] } : a
  })
  const at = `http://127.0.0.1:${many.port}`
  const top = (i: number) => b.eval<number>(`Number(document.querySelectorAll('.sf-stats .simple-stat-n')[${i}].textContent)`)
  const seen = (q: string) => b.eval<number>(`[...document.querySelectorAll('[data-col="main"] ${q}')].filter((e) => e.getBoundingClientRect().width > 100).length`)
  try {
    await b.size(1920, 1080)
    await b.go(`${at}/work`, '[data-col="main"] [data-id]')
    // From a column that fills the page.
    for (const [i, q] of [[0, '.wk-line'], [1, '.wk-line'], [2, '.wk-card']] as const) {
      await b.click('[data-col="item"] .sf-icon[aria-pressed="false"]')
      await b.settle(60)
      await b.click(`.sf-stats > :nth-child(${i + 1})`)
      await b.settle(120)
      const n = await top(i)
      // A busy machine draws a long list a moment later.
      for (let k = 0; i < 2 && k < 60 && (await seen(q)) !== n; k++) await b.settle(50)
      if (i === 2) assert.equal(await b.eval<number>('Number(document.querySelector(".wk-when").dataset.count)'), n)
      else assert.equal(await seen(q), n)
      assert.ok(i === 1 || n > (i ? 200 : 60), 'more than a page of them')
      if (i === 2) assert.ok(await seen(q) >= n, 'every card of the week is drawn')
    }
    // The first column's Finished: with those marked reviewed left out, then with them.
    const rail = '.wk-views button:last-child'
    assert.match(await b.eval<string>(`document.querySelector('${rail}').innerText`), /Finished/)
    for (const flip of [false, true]) {
      await b.click(rail)
      await b.settle(120)
      if (flip) { await b.click('[data-col="main"] .wk-toggle'); await b.settle(120); await b.click('.wk-views button:nth-child(2)'); await b.settle(60); await b.click(rail); await b.settle(120) }
      assert.equal(await seen('.wk-card'), await b.eval<number>(`Number(document.querySelector('${rail} .wk-n').textContent)`), flip ? 'with the reviewed ones' : 'without them')
    }
    await b.eval('localStorage.removeItem("cockpit.work.reviewed.hide")')
    // Memories: everyone on file.
    for (const by of ['pointer', 'keyboard']) for (const i of [0, 1]) {
      await b.go(`${at}/memories`, '.sf-figures button')
      const n = await b.eval<number>(`Number(document.querySelectorAll('.sf-figures button .simple-stat-n')[${i}].textContent)`)
      await b.eval(`document.querySelectorAll('.sf-figures button')[${i}].${by === 'pointer' ? 'click' : 'focus'}()`)
      if (by === 'keyboard') await b.enter()
      await b.until('document.querySelector("[role=list] .simple-row")')
      assert.equal(await b.eval<number>('document.querySelectorAll("[role=list] .simple-row").length'), n)
      assert.ok(n > 200)
    }
  } finally { await many.close() }
})

test('when all that finished is marked reviewed the page says that, and not that nothing finished', { skip }, async () => {
  const w = made(Date.now())
  for (const t of w.tasks) if (['complete', 'failed', 'cancelled'].includes(t.state)) t.cleared_at_ms = Date.now()
  for (const v of w.views) if (['done', 'failed', 'cancelled'].includes(v.state)) v.cleared_at_ms = Date.now()
  for (const r of w.records) if (!r.session && ['done', 'failed', 'abandoned'].includes(r.state)) r.state = 'accepted'
  w.again()
  const all = await standIn(DIST, answersOf(w))
  try {
    await b.size(2560, 1440)
    await b.go(`http://127.0.0.1:${all.port}/work?p=tsk_tide`, '[data-col="feed"] h3')
    const said = await b.eval<string>('document.querySelector("[data-col=feed]").innerText')
    assert.match(said, /Everything finished is marked reviewed \(\d+\)/)
    assert.doesNotMatch(said, /Nothing has finished/)
  } finally { await all.close() }
})

test('Ops on a phone is its lists, then what is chosen, and back; on a very wide screen one thing is kept beside the next', { skip }, async () => {
  await b.size(390, 844)
  await b.go(url('/'), '#ops-flight .simple-row')
  assert.ok(await b.eval<boolean>('document.querySelector(".sf-stats").getBoundingClientRect().height > 20'), 'the five numbers are in sight')
  assert.equal(await b.eval<number>('document.querySelectorAll(".simple-row[aria-current]").length'), 0, 'nothing is marked before it is chosen')
  await b.click('#ops-flight .simple-row')
  await b.until('document.querySelector(".sf-cols").dataset.level === "open"')
  assert.equal(await b.eval<number>('document.querySelector("[data-col=lists]").getBoundingClientRect().height'), 0)
  await b.click('[data-col="open"] .sf-back')
  await b.until('document.querySelector("[data-col=lists]").getBoundingClientRect().height > 300')
  await b.size(2560, 1440)
  await b.go(url('/?sel=ses_typeface'), '[data-col="details"]')
  await b.click('[data-col="open"] [aria-label="Keep it beside the next one"]')
  await b.click('#ops-talk .simple-row')
  await b.until('document.querySelector("[data-col=beside] h2")?.textContent.includes("two metres")')
  assert.ok(await b.eval<boolean>('!document.querySelector("[data-col=details]")'))
  await b.click('[data-col="beside"] [aria-label="Close it"]')
  await b.until('!document.querySelector("[data-col=beside]")')
})

/** Whether `el` is drawn whole in the window, and is what a press there meets. */
const seen = (el: string) => b.eval<boolean>(`(() => { const e = ${el}; if (!e) return false; const r = e.getBoundingClientRect(); return r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)?.closest('button, a') === e })()`)
const decline = (card = '[data-col="open"]') => `[...document.querySelectorAll('${card} button')].find((x) => x.textContent.trim() === 'Decline')`

test('a long ask on Ops scrolls to its last line in its own block, and its answers stay in sight', { skip }, async () => {
  const world = answersOf(made())
  const own = await standIn(DIST, (m, p) => (m === 'confirm.list' ? longAsk('ses_talk1', Date.now()) : world(m, p)))
  try {
    for (const [w, h] of [[1440, 900], [1280, 640], [390, 780]] as const) {
      await b.size(w, h, w < 500)
      await b.go(`http://127.0.0.1:${own.port}/?sel=q:act_harbourlight`, '[data-col="open"] .ask-words')
      assert.ok(await b.eval<boolean>(`(() => { const e = document.querySelector('[data-col="open"] .ask-words'); e.scrollTop = 1e6; return e.clientHeight > 40 && e.scrollHeight > e.clientHeight + 200 && Math.abs(e.scrollTop + e.clientHeight - e.scrollHeight) < 2 })()`), `its words scroll to their end at ${w} by ${h}`)
      assert.ok(await seen(decline()), `its answer is in sight at ${w} by ${h}`)
    }
    // Where there is hardly any room, the answers are a scroll away and not cut off.
    await b.size(1280, 420)
    await b.go(`http://127.0.0.1:${own.port}/?sel=q:act_harbourlight`, '[data-col="open"] .ask-words')
    await b.eval(`${decline()}.scrollIntoView({ block: 'center' })`)
    assert.ok(await seen(decline()), 'a low window')
  } finally { await own.close() }
})

test('several asks of one conversation are each whole, and every answer of them is reached', { skip }, async () => {
  const world = answersOf(made())
  const own = await standIn(DIST, (m, p) => (m === 'confirm.list' ? manyAsks('ses_talk1', Date.now()) : world(m, p)))
  try {
    await b.size(1280, 720)
    await b.go(`http://127.0.0.1:${own.port}/?sel=ses_talk1`, '[data-col="open"] .ask-card')
    assert.equal(await b.eval<number>(`document.querySelectorAll('[data-col="open"] .ask-card').length`), 3)
    for (const n of [0, 1, 2]) {
      const el = `[...document.querySelectorAll('[data-col="open"] .ask-card')][${n}].querySelectorAll('button')`
      const no = `[...${el}].find((x) => x.textContent.trim() === 'Decline')`
      await b.eval(`${no}.scrollIntoView({ block: 'nearest' })`)
      assert.ok(await seen(no), `ask ${n + 1}`)
    }
  } finally { await own.close() }
})

test('on Ops the keys act on what is looked at, words typed outlive the pane, and Escape and the numbers bring the lists back', { skip }, async () => {
  const label = () => b.eval<string | null>('document.querySelector(".op-pane[data-marked]")?.closest("[data-col]").dataset.col ?? null')
  const box = (col: string) => `[data-col="${col}"] [data-testid="join-pane"] textarea`
  const words = (col: string) => b.eval<string>(`document.querySelector('${box(col)}')?.value ?? "no box"`)
  await b.size(2560, 1440)
  await b.go(url('/?sel=ses_typeface&beside=ses_talk1'), box('beside'))
  assert.equal(await label(), 'open')
  await b.click(box('beside'))
  await b.send('Input.insertText', { text: 'kept words' })
  assert.equal(await label(), 'beside', 'the focus moves the keys')
  await b.click(box('open'))
  await b.send('Input.insertText', { text: 'open words' })
  // A narrower window has no second pane; the words are there when it comes back.
  await b.size(1440, 900)
  await b.settle(120)
  assert.equal(await words('open'), 'open words')
  await b.size(2560, 1440)
  await b.until(`document.querySelector('${box('beside')}')`)
  assert.equal(await words('beside'), 'kept words')
  // The kept one fills the page: `i` writes to it, and not to the hidden one.
  await b.click('[data-col="beside"] .sf-icon[aria-pressed]')
  await b.settle(60)
  await b.key('i')
  assert.equal(await b.eval<string>('document.activeElement.closest("[data-col]")?.dataset.col'), 'beside')
  await b.eval('document.activeElement.blur()')
  await b.key('Escape')
  await b.settle(80)
  assert.ok(await b.eval<number>('document.querySelector("[data-col=lists]").getBoundingClientRect().width') > 200, 'Escape gives the lists back')
  assert.match(await b.eval<string>('location.search'), /sel=ses_typeface.*beside=ses_talk1/, 'and nothing else')
  await b.click('[data-col="open"] .sf-icon[aria-pressed]')
  await b.settle(60)
  await b.click('.sf-stats button')
  await b.until('document.querySelector("#ops-needs").getBoundingClientRect().height > 20')
  // On a phone nothing is open until it is chosen, so a key acts on nothing.
  await b.size(390, 844)
  await b.go(url('/'), '#ops-needs .simple-row')
  s.asked.length = 0
  for (const k of ['y', 'P', 's', 's', 'c', 'c', 'd', 'r']) await b.key(k)
  await b.settle(80)
  assert.deepEqual(s.asked.map((a) => a.method).filter((m) => /^(work\.answer|task\.|execution\.(stop|dismiss)|list\.clear)/.test(m) && m !== 'task.list'), [])
})

test('every number on Ops is the number of lines in the list it opens, by pointer and by keyboard', { skip }, async () => {
  // A list's lines: a row of work or an ask, and a panel once whatever it shows of its roles.
  const lines = (box: string) => b.eval<number>(`(() => { const top = (e) => !e.closest('[data-context]') && !e.parentElement.closest('[data-testid="panel-group"]'); return [...document.querySelectorAll('${box} .op-row, ${box} [data-testid="panel-group"]')].filter(top).length })()`)
  for (const [w, h] of [[1920, 1080], [390, 844]]) for (const by of ['pointer', 'keyboard']) {
    await b.size(w, h)
    await b.go(url('/'), '#ops-needs .simple-row')
    for (const [i, box] of [[0, '#ops-needs'], [1, '#ops-flight'], [2, '#ops-planned']] as const) {
      const n = await b.eval<number>(`Number(document.querySelectorAll('.sf-stats .simple-stat-n')[${i}].textContent)`)
      if (by === 'pointer') await b.click(`.sf-stats > :nth-child(${i + 1})`)
      else { await b.eval(`document.querySelectorAll('.sf-stats > button')[${i}].focus()`); await b.enter() }
      const got = () => lines(box)
      for (let k = 0; k < 40 && (await got()) !== n; k++) await b.settle(50)
      assert.equal(await got(), n, `${w} ${by} ${box}`)
      assert.ok(n > 0, 'the made-up day has some of each')
      // Folded again by hand, the number opens it whole again.
      if (i === 2) {
        await b.eval(`[...document.querySelectorAll('${box} button')].find((x) => x.textContent === 'Show fewer').click()`)
        await b.settle(40)
        assert.ok(await got() < n)
        await b.eval(`document.querySelectorAll('.sf-stats > button')[${i}].${by === 'pointer' ? 'click' : 'focus'}()`)
        if (by === 'keyboard') await b.enter()
        for (let k = 0; k < 40 && (await got()) !== n; k++) await b.settle(50)
        assert.equal(await got(), n, `${w} ${by} ${box}, again`)
      }
    }
  }
})

test('what is not shown now is a drawer away on Ops, each with its number, and Now brings the lists back', { skip }, async () => {
  const lines = (box: string) => b.eval<number>(`(() => { const top = (e) => !e.parentElement.closest('[data-testid="panel-group"]'); return [...document.querySelectorAll('${box} .op-row, ${box} [data-testid="panel-group"]')].filter(top).length })()`)
  const text = (sel: string) => b.eval<string>(`document.querySelector('${sel}')?.textContent ?? ''`)
  for (const [w, h] of [[1920, 1080], [390, 844]]) {
    await b.size(w, h)
    await b.go(url('/'), '#ops-needs .simple-row')
    assert.ok(!(await text('#ops-talk')).includes('photographs'), 'an agent’s conversation is not among his')
    assert.ok(!(await text('#ops-talk')).includes('lifeboat'), 'nor is a quiet one')
    assert.equal(await b.eval(`document.querySelectorAll('[data-drawer="quiet"]').length`), 0, 'a place that is quiet has no drawer of old conversations')
    for (const d of ['agents', 'failed']) {
      const n = await b.eval<number>(`Number(document.querySelector('[data-drawer="${d}"] .num').textContent)`)
      await b.click(`[data-drawer="${d}"]`)
      await b.settle(60)
      assert.ok(n > 0 && await lines(`#ops-drawer-${d}`) === Math.min(n, 8), `${w} ${d}: ${n}`)
      assert.ok(await lines('#ops-needs') > 0, 'what waits for him stands above it')
      await b.click(`[data-drawer="${d}"]`)
      await b.settle(40)
    }
    assert.ok((await text('[data-drawer="agents"]')).includes('1 working'))
    // Several at once, in the address; Now closes them.
    await b.click('[data-drawer="agents"]'); await b.click('[data-drawer="failed"]')
    await b.settle(60)
    assert.equal(await b.eval('new URLSearchParams(location.search).get("show")'), 'failed,agents')
    assert.ok(await lines('#ops-flight') === 0)
    await b.click('[data-testid="ops-drawers"] button')
    await b.settle(60)
    assert.ok(await lines('#ops-flight') > 0 && await lines('#ops-drawer-agents') === 0)
    // What finished since he looked is one line, and it opens them.
    await b.click('[data-testid="ops-unseen"]')
    await b.settle(60)
    const told = await b.eval<number>(`Number(document.querySelector('[data-testid="ops-unseen"]')?.textContent.match(/\\d+/)?.[0] ?? document.querySelectorAll('.sf-stats .simple-stat-n')[3].textContent)`)
    assert.ok(told > 0 && await lines('[data-list="unseen"]') === told, `${w}: ${told}`)
  }
})

test('on Ops a row that is pressed takes the keys, Escape keeps a typed answer, and Message brings the conversation out', { skip }, async () => {
  const w = made(Date.now())
  const ask = w.views.find((v) => v.id === 'act_paper')!
  w.views.push({ ...ask, id: 'act_second', session_id: 'ses_talk2', parent: 'exe_talk2', question: { ...ask.question!, id: 'act_second', prompt: 'Which lens?' } })
  w.views.push({ ...ask, id: 'act_third', session_id: 'ses_talk2', parent: 'exe_talk2', question: { ...ask.question!, id: 'act_third', prompt: 'Which lamp?' } })
  const own = await standIn(DIST, answersOf(w))
  const at = `http://127.0.0.1:${own.port}`
  const acted = () => own.asked.filter((a) => a.method === 'task.pause').map((a) => (a.params as { task: string }).task)
  try {
    await b.size(2560, 1440)
    await b.go(`${at}/?sel=ses_typeface&beside=ses_loads`, '[data-col="beside"] textarea')
    await b.click('[data-col="beside"] textarea')
    await b.click('#ops-flight [data-kind]:not([aria-current])')
    await b.settle(80)
    await b.key('P')
    await b.settle(80)
    const sel = await b.eval<string>('new URLSearchParams(location.search).get("sel")')
    assert.deepEqual(acted(), [sel], 'the one that was pressed, not the one kept beside it')
    // Two asks open at once: each keeps its own answer.
    await b.go(`${at}/?sel=q:act_paper&beside=q:act_second`, '[data-col="beside"] .op-pane')
    const other = (col: string) => b.eval(`[...document.querySelectorAll('[data-col="${col}"] button')].find((x) => x.textContent.includes('Something else')).click()`)
    const note = (col: string) => b.eval<string | null>(`document.querySelector('[data-col="${col}"] input[aria-label="note"]')?.value ?? null`)
    await other('beside'); await b.settle(40); await b.send('Input.insertText', { text: 'the old one' })
    await other('open'); await b.settle(40); await b.send('Input.insertText', { text: 'matt, I think' })
    assert.deepEqual([await note('open'), await note('beside')], ['matt, I think', 'the old one'])
    // Its column fills the page, and Escape gives the page back and nothing more.
    await b.click('[data-col="open"] .sf-icon[aria-pressed]')
    await b.settle(60)
    await b.key('Escape')
    await b.settle(80)
    assert.ok(await b.eval<number>('document.querySelector("[data-col=lists]").getBoundingClientRect().width') > 200)
    assert.deepEqual([await note('open'), await note('beside')], ['matt, I think', 'the old one'])
    // And the other way: the conversation fills the page, and Enter brings the details out.
    await b.go(`${at}/?sel=ses_typeface`, '[data-col="details"] [data-testid="inspector-row"]')
    await b.click('[data-col="open"] .sf-icon[aria-pressed]')
    await b.settle(60)
    await b.eval('document.activeElement.blur()')
    await b.enter()
    await b.settle(120)
    assert.ok(await b.eval<number>('document.querySelector("[data-col=details]").getBoundingClientRect().width') > 200)
    // What is kept beside fills the page: the next to review comes into sight, and is what `v` marks.
    await b.size(2560, 1440)
    await b.go(`${at}/?sel=ses_rope&beside=ses_letters`, '[data-col="beside"] .op-pane')
    await b.click('[data-col="beside"] .sf-icon[aria-pressed]')
    await b.settle(60)
    await b.key('n')
    await b.settle(120)
    assert.ok(await b.eval<number>('document.querySelector("[data-col=open]").getBoundingClientRect().width') > 200)
    const next = await b.eval<string>('new URLSearchParams(location.search).get("sel")')
    assert.ok(next && !['ses_rope', 'ses_letters'].includes(next))
    await b.key('v')
    await b.settle(80)
    const cleared = own.asked.filter((a) => a.method === 'list.clear').map((a) => JSON.stringify(a.params))
    assert.equal(cleared.length, 1)
    assert.ok(cleared[0].includes(next.replace(/^ses_/, 'exe_')) && !/exe_(rope|letters)/.test(cleared[0]), cleared[0])
    // Two asks of one session, and a message held for its turn's end: it goes once.
    await b.go(`${at}/?sel=q:act_second&beside=q:act_third`, '[data-col="beside"] textarea')
    own.push('turn.started', { session_id: 'ses_talk2', turn_id: 'trn_x' })
    await b.until('document.querySelector("[data-col=open] .op-pane").innerText.includes("queues this after it")')
    await b.eval('document.querySelector("[data-col=open] textarea").focus()')
    await b.send('Input.insertText', { text: 'and then the frame' })
    await b.eval('document.querySelector("[data-col=open] textarea").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", ctrlKey: true, bubbles: true, cancelable: true }))')
    await b.until('document.querySelector("[data-col=beside] .op-pane").innerText.includes("queued: it goes")')
    own.push('turn.ended', { session_id: 'ses_talk2', turn_id: 'trn_x' })
    await b.until('!document.querySelector("[data-col=beside] .op-pane").innerText.includes("queued: it goes")')
    await b.settle(150)
    assert.equal(own.asked.filter((a) => a.method === 'turn.submit').length, 1, 'sent once')
    // Details fill the page: Message, and the key for it, bring the conversation out and put the caret in its box.
    await b.size(1920, 1080)
    for (const by of ['key', 'button']) {
      await b.go(`${at}/?sel=ses_typeface`, '[data-col="details"] [data-testid="inspector-row"]')
      await b.click('[data-col="details"] .sf-icon[aria-pressed]')
      await b.settle(60)
      if (by === 'key') await b.key('i')
      else await b.eval(`[...document.querySelectorAll('[data-col="details"] button')].find((x) => /Message|Join/.test(x.textContent)).click()`)
      await b.until('document.activeElement.tagName === "TEXTAREA"')
      assert.ok(await b.eval<number>('document.activeElement.getBoundingClientRect().height') > 10, by)
    }
  } finally { await own.close() }
})

test('what nobody landed stands first in Finished, says what a press would pass, and one press has Theseus land the commit he sees', { skip }, async () => {
  const w = made(Date.now())
  const world = answersOf(w)
  const clean: AtWork = { id: 'ses_rope', session: 'ses_rope', pill: 'not_landed', beside: '/work/rope', commit: 'c0ffee' }
  let left = clean
  const own = await standIn(DIST, (m, p) => (m === 'task.list' ? { ...(world(m, p) as object), not_landed: [left] } : m === 'task.start' ? { task_id: 'ses_new' } : world(m, p)))
  const button = '[...document.querySelectorAll("[data-col=item] button")].find((x) => x.textContent.includes("Have Theseus land it"))'
  const open = async () => {
    await b.go(`http://127.0.0.1:${own.port}/work`, '[data-col="main"] [data-id]')
    await b.click('.wk-views button:last-child')
    await b.until('!!document.querySelector(".wk-span[aria-label=\'Not landed\'] .wk-card")')
    await b.click('.wk-span[aria-label="Not landed"] .wk-card')
    await b.until(`!!${button}`)
    return b.eval<string>('document.querySelector(".wk-passes")?.innerText ?? ""')
  }
  const sent = () => own.asked.filter((a) => a.method === 'task.start').map((a) => a.params as { title: string; brief: string })
  try {
    await b.size(1920, 1080)
    assert.equal(await open(), '', 'a clean one shows nothing')
    assert.equal(await b.eval('document.querySelector("[data-col=main] .wk-span").getAttribute("aria-label")'), 'Not landed')
    assert.equal(await b.eval('document.querySelectorAll("[data-col=main] .wk-card[data-id=ses_rope]").length'), 1, 'and in no other part')
    left = { ...clean, steered: true }
    const marked = await open()
    assert.ok(/trying to steer Theseus/.test(marked) && !/guarded/.test(marked), marked)
    left = { ...clean, guarded: ['scripts/gate.sh'] }
    const guarded = await open()
    assert.ok(guarded.includes('It changes guarded files: scripts/gate.sh') && guarded.includes('A press is your word for it') && !/steer/.test(guarded), guarded)
    await b.eval(`${button}.click()`)
    await b.until(`${button}.disabled`)
    assert.equal(sent().length, 1)
    const { title, brief } = sent()[0]
    assert.ok(title.startsWith('Land: '))
    for (const word of ['c0ffee', '/work/rope', 'ses_rope', 'guarded files']) assert.ok(brief.includes(word), brief)
    assert.ok(!brief.includes(title.slice(6)), 'the title is no word of his')
    // Its task is open: a second press is none, also once the page is read anew.
    const at = Date.now()
    w.records.push({ ...w.records.find((r) => r.session)!, id: 'tsk_land', session: 'ses_land', title, objective: brief, state: 'in_progress', parent: undefined, updated_at_ms: at })
    w.tasks.push({ ...w.tasks.find((t) => t.state === 'running')!, task_id: 'ses_land', execution_id: 'exe_land', title, updated_at_ms: at })
    await open()
    assert.equal(await b.eval(`${button}.disabled`), true)
  } finally { await own.close() }
})

test('an empty Inbox says so, and a search still finds what is in a project', { skip }, async () => {
  const w = made(Date.now())
  w.records = w.records.filter((r) => r.parent || r.kind === 'project' || r.session).filter((r) => r.parent !== 'tsk_inbox' && r.id !== 'tsk_bellask')
  w.tasks = w.tasks.filter((t) => !['ses_rope', 'ses_bread', 'ses_letters'].includes(t.task_id))
  const filed = await standIn(DIST, answersOf(w))
  try {
    await b.size(1920, 1080)
    await b.go(`http://127.0.0.1:${filed.port}/work?view=inbox`, '[data-col="main"] .wk-empty')
    assert.match(await b.eval<string>('document.querySelector("[data-col=main]").innerText'), /Nothing is waiting here/)
    await b.key('/')
    await b.send('Input.insertText', { text: 'with one hand' })
    await b.until('document.querySelector("[data-col=main] [data-id=tsk_frameit]")')
  } finally { await filed.close() }
})

test('on Work what is asked for comes into sight: a link out of a full page, and the search from an open item', { skip }, async () => {
  const wide = (q: string) => b.eval<number>(`document.querySelector('${q}')?.getBoundingClientRect().width ?? 0`)
  await b.size(2560, 1440)
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
  await b.click('[data-col="item"] .sf-icon[aria-pressed="false"]')
  await b.settle(60)
  await b.click('[data-col="item"] .wk-ref')
  await b.settle(120)
  assert.ok(await wide('[data-col="beside"] .wk-open-h h2') > 50, 'what was opened from it')
  // The search, with another column filling the page.
  for (const col of ['item', 'main']) {
    await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
    await b.click(`[data-col="${col}"] .sf-icon[aria-pressed="false"]`)
    await b.settle(60)
    await b.key('/')
    await b.settle(80)
    await b.send('Input.insertText', { text: 'compass' })
    await b.until('document.querySelector("[data-col=main] .wk-line")?.innerText.includes("compass")')
    assert.ok(await wide('[data-col="main"] .wk-line') > 200 && await wide('.wk-search input') > 100, col)
  }
  // A laptop shows the project and the open item: `/` brings the search, Escape brings the item back.
  await b.size(1440, 900)
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
  assert.equal(await wide('.wk-search input'), 0)
  await b.key('/')
  await b.until('document.activeElement.matches(".wk-search input")')
  await b.send('Input.insertText', { text: 'compass' })
  await b.until('document.querySelector("[data-col=main] .wk-line")?.innerText.includes("compass")')
  await b.key('Escape')
  await b.settle(80)
  assert.ok(await wide('[data-col="item"] .wk-ref') > 50)
  await b.key('/')
  await b.settle(80)
  await b.send('Input.insertText', { text: 'compass' })
  await b.until('document.querySelector("[data-col=main] .wk-line")?.innerText.includes("compass")')
  await b.click('[data-col="main"] .wk-line')
  await b.until('document.querySelector("[data-col=item] .wk-open-h h2")?.textContent.includes("compass")')
  assert.ok(await wide('[data-col="item"] .wk-open-h h2') > 50, 'and what is chosen opens')
  // Each way out of the search leads somewhere: Escape from its results, the browser's Back, and Back on a phone.
  const seek = async () => { await b.settle(80); await b.eval('document.activeElement.blur()'); await b.key('/'); await b.send('Input.insertText', { text: 'compass' }); await b.until('document.querySelector("[data-col=main] .wk-line")?.innerText.includes("compass")') }
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
  await seek()
  await b.eval('document.querySelector("[data-col=main] .wk-line").focus()')
  await b.key('Escape')
  await b.settle(80)
  assert.ok(await wide('[data-col="item"] .wk-ref') > 50, 'the open item is back')
  await b.click('[data-col="item"] .wk-ref')
  await b.until('!location.search.includes("tsk_frameit")')
  await seek()
  await b.eval('history.back()')
  await b.until('location.search.includes("tsk_frameit")')
  await b.settle(80)
  assert.ok(await wide('[data-col="item"] .wk-open-h h2') > 50, 'the browser’s Back shows where it leads')
  const project = () => b.until('document.querySelector("[data-col=main] .wk-title")?.getBoundingClientRect().width > 50')
  await project()
  await b.eval('history.forward()')
  await b.until('!location.search.includes("tsk_frameit")')
  await b.settle(80)
  assert.ok(await wide('[data-col="item"] .wk-open-h h2') > 50, 'and Forward does not bring the search back')
  // Back to a project with nothing open shows the project. From a result, Back shows the results.
  await b.go(url('/work?p=tsk_tide'), '[data-col="main"] [data-id="tsk_frameit"]')
  await b.click('[data-col="main"] [data-id="tsk_frameit"]')
  await b.until('location.search.includes("tsk_frameit")')
  await seek()
  await b.eval('history.back()')
  await b.until('!location.search.includes("sel=")')
  await b.settle(80)
  await project()
  await seek()
  await b.click('[data-col="main"] .wk-line')
  await b.until('location.search.includes("sel=")')
  await b.eval('history.back()')
  await b.until('!location.search.includes("sel=")')
  await b.until('document.querySelector("[data-col=main] .wk-line")?.getBoundingClientRect().width > 50 && document.querySelector(".wk-search input").value === "compass"')
  await b.go(url('/work?p=tsk_tide&sel=tsk_frameit'), '[data-col="item"] .wk-ref')
  await seek()
  await b.size(390, 844)
  await b.settle(80)
  await b.click('[data-col="main"] .sf-back')
  await b.settle(80)
  assert.ok(await wide('.wk-project') > 200, 'the projects')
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
  assert.deepEqual(await b.eval<string[]>('[...document.querySelectorAll(".sf-nav a")].map((a) => a.getAttribute("aria-label").split(",")[0])'), ['Ops', 'Log', 'Work', 'Telemetry', 'Configuration', 'Memories', 'Benchmarks'])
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

test('a page older than Theseus loads itself anew in the same place, and with words typed it says so and waits (issue 169)', { skip, timeout: 240_000 }, async () => {
  const w = made(Date.now())
  const ask = w.views.find((v) => v.id === 'act_paper')!.question!.prompt!
  const base = answersOf(w)
  let commit = 'aaaaaaa'
  const own = await standIn(DIST, (m, p) => (m === 'health' ? { ...(base(m, p) as object), build: { version: '1.0.6', commit } } : base(m, p)))
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/work?view=finished`, '[data-col="main"]')
    const heard = () => own.asked.filter((a) => a.method === 'health').length
    const mark = async () => { await b.eval('window.__same = true'); const n = heard(); while (heard() < n + 1) await new Promise((r) => setTimeout(r, 50)) }
    await mark()
    commit = 'bbbbbbb'
    await b.until('!window.__same && !!document.querySelector("[data-col=main]")', 30_000)
    assert.equal(await b.eval('location.pathname + location.search'), '/work?view=finished')
    assert.equal(await b.eval('!!document.querySelector("[data-new-build]")'), false)
    await mark()
    await b.eval(`document.querySelector('[data-col="rail"] input').focus()`)
    await b.send('Input.insertText', { text: 'lamp' })
    commit = 'ccccccc'
    await b.until('!!document.querySelector("[data-new-build]")', 30_000)
    assert.equal(await b.eval('window.__same'), true, 'what he typed is there still')
    await b.eval('document.querySelector("[data-new-build]").click()')
    await b.until('!window.__same && !!document.querySelector("[data-col=main]")', 30_000)
    // An answer half written, with another item open, so that no box shows it: it is there still when he comes back.
    await b.go(`http://127.0.0.1:${own.port}/?sel=q:act_paper`, '[data-col="open"] .op-pane')
    await b.eval(`[...document.querySelectorAll('[data-col="open"] button')].find((x) => x.textContent.includes('Something else')).click()`)
    await b.settle(40)
    await b.send('Input.insertText', { text: 'matt, I think' })
    await b.click('#ops-flight [data-kind]:not([aria-current])')
    await b.until(`!document.querySelector('input[aria-label="note"]')`)
    await mark()
    commit = 'ddddddd'
    await b.until('!!document.querySelector("[data-new-build]")', 30_000)
    await new Promise((r) => setTimeout(r, 5000))
    assert.equal(await b.eval('window.__same'), true)
    await b.eval(`[...document.querySelectorAll('#ops-needs .simple-row')].find((x) => x.textContent.includes(${JSON.stringify(ask)})).click()`)
    await b.until(`document.querySelector('input[aria-label="note"]')?.value === 'matt, I think'`)
    // An Undo that waits on a task, with another one open: it is there still.
    await b.go(`http://127.0.0.1:${own.port}/?sel=tsk_compass`, '[data-testid="plan-acts"] .pl-btn')
    await b.eval(`[...document.querySelectorAll('[data-testid="plan-acts"] button')].find((x) => x.textContent.trim().startsWith('Done')).click()`)
    await b.until(`!!document.querySelector('.pl-said button')`)
    await b.click('#ops-flight [data-kind]:not([aria-current])')
    await b.until(`!document.querySelector('.pl-said button')`)
    await mark()
    commit = 'fffffff'
    await b.until('!!document.querySelector("[data-new-build]")', 30_000)
    await new Promise((r) => setTimeout(r, 5000))
    assert.equal(await b.eval('window.__same'), true)
    // On a conversation's own page: a model picked for the next message, with no word written yet.
    await b.go(`http://127.0.0.1:${own.port}/session/ses_talk1`, 'select[title="profile for this turn"]')
    await b.eval(`(() => { const e = document.querySelector('select[title="profile for this turn"]'); e.focus(); const o = document.createElement('option'); o.value = 'other'; e.append(o); e.value = 'other'; e.dispatchEvent(new Event('change', { bubbles: true })) })()`)
    await mark()
    commit = 'eeeeeee'
    await b.until('!!document.querySelector("[data-new-build]")', 30_000)
    await new Promise((r) => setTimeout(r, 5000))
    assert.equal(await b.eval('window.__same'), true)
  } finally { await own.close() }
})

test('in the Log his words go to the talk he opened, whatever begins under him, and the button names its place', { skip }, async () => {
  const now = Date.now(), day = logOf(now), news: typeof day.turns = []
  const world = logWorld(answersOf(made(now)), now)
  const own = await standIn(DIST, (m, p) => (m === 'turn.submit' ? { words_unseen: true } : m === 'log.read' && p.after ? { turns: news, boats: [], asks: [], last: 2000 + news.length } : world(m, p)))
  const row = (words: string) => `[...document.querySelectorAll('button.lg-row')].find((e) => e.textContent.includes('${words}'))`
  const says = () => b.eval<string>(`document.querySelector('.lg-box')?.innerText.replace(/\\s+/g, ' ') ?? 'no box'`)
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/log`, '.lg-row')
    await b.eval(`${row('When is high water')}.click()`)
    await b.until(`!!document.querySelector('.lg-box textarea')`)
    assert.match(await says(), /You write in #harbour · others there see your words and his answer[^]*Send to #harbour/)
    await b.click('.lg-box textarea')
    await b.send('Input.insertText', { text: 'Half past six, and' })
    // A newer talk begins in this place, in a conversation of its own, and one in another place.
    for (const [key, name, session_id, said] of [['place:discord:channel:7', '#harbour', 'ses_newer', 'A newer one here'], ['place:discord:dm:1', 'DM @ana', 'ses_talk1', 'And one elsewhere']] as const) {
      const n = news.length + 1
      news.push({ ...day.turns[0], key, name, said, turn: { ...day.turns[0].turn, turn_id: `trn_new${n}`, session_id, position: 3000 + n, at_ms: now + n, ms: 1 } })
    }
    own.push('execution.changed', {})
    await b.until(`!!${row('And one elsewhere')} && /A newer conversation/.test(document.querySelector('.lg-box').innerText)`)
    await b.send('Input.insertText', { text: ' bring the key.' })
    assert.match(await says(), /Send to #harbour/)
    await b.eval(`[...document.querySelectorAll('.lg-box button')].find((e) => /Send to/.test(e.textContent)).click()`)
    await b.until(`document.querySelector('.lg-box textarea').value === ''`)
    const sent = own.asked.filter((a) => a.method === 'turn.submit').map((a) => a.params as { session_id: string; input: string })
    assert.deepEqual(sent.map((x) => [x.session_id, x.input]), [['ses_talk3', 'Half past six, and bring the key.']])
    assert.ok(await b.eval<boolean>(`(() => { const e = document.querySelector('.lg-scroll'); return e.scrollHeight - e.scrollTop - e.clientHeight < 40 })()`), 'the foot is in view, where the new talk comes')
    // The post of his words was refused there: the box says so.
    await b.until(`/others there did not see your words/.test(document.querySelector('.lg-box')?.innerText ?? '')`)
    // His own place is told apart, and where a program spoke there is no box.
    await b.eval(`${row('What is left for the page')}.click()`)
    await b.until(`/only you two read it/.test(document.querySelector('.lg-box')?.innerText ?? '')`)
    await b.eval(`${row('Check the links')}.click()`)
    await b.until(`/A program began this talk/.test(document.querySelector('.lg-shut')?.innerText ?? '')`)
    assert.equal(await says(), 'no box')
  } finally { await own.close() }
})

test('where others read his words each box says so, and only then sends them so; an older conversation is heard by nobody', { skip }, async () => {
  const now = Date.now(), day = logOf(now), made_ = answersOf(made(now))
  const on = (runs?: Record<string, string>) => {
    const world = logWorld(made_, now, runs)
    return standIn(DIST, (m, p) => (m === 'turn.submit' ? { words_unseen: true } : m === 'log.read' ? day : world(m, p)))
  }
  const own = await on(), old = await on({ ses_talk1: 'discord:dm:1' })
  const write = async (port: number, path: string, box: string, button: string) => {
    await b.go(`http://127.0.0.1:${port}${path}`, `${box} textarea`)
    return async () => {
      await b.click(`${box} textarea`)
      await b.send('Input.insertText', { text: 'A word' })
      await b.eval(`document.querySelector('${box} ${button}').click()`)
      await b.until(`document.querySelector('${box} textarea').value === ''`)
    }
  }
  const via = (of: typeof own) => (of.asked.findLast((a) => a.method === 'turn.submit')?.params as { via?: string }).via
  const line = `(document.querySelector('[data-testid="readers"]')?.innerText ?? '')`
  try {
    await b.size(1440, 900)
    for (const [path, box, button] of [['/session/ses_talk3', '.sf-composer', 'button[title^="Send"]'], ['/?sel=ses_talk3', '[data-testid="join-pane"]', '[aria-label="Send"]']]) {
      const send = await write(own.port, path, box, button)
      await b.until(`${line} === 'You write in #harbour · others there see your words and his answer'`)
      await send()
      assert.equal(via(own), 'others-told', path)
      await b.until(`/others there did not see your words/.test(document.body.innerText)`)
    }
    const send = await write(own.port, '/session/ses_talk1', '.sf-composer', 'button[title^="Send"]')
    await send()
    assert.deepEqual([via(own), await b.eval(line)], [undefined, ''], 'his own place')
    await b.go(`http://127.0.0.1:${old.port}/log`, '.lg-row')
    await b.eval(`[...document.querySelectorAll('button.lg-row')].find((e) => e.textContent.includes('#harbour')).click()`)
    await b.until(`/an older conversation: nobody in #harbour sees this or his answer/.test(document.querySelector('.lg-box')?.innerText ?? '')`)
    assert.ok(!await b.eval(`/Send to/.test(document.querySelector('.lg-box').innerText)`), 'the button promises no place')
    await b.click('.lg-box textarea')
    await b.send('Input.insertText', { text: 'A word' })
    await b.eval(`document.querySelector('.lg-box [aria-label="Send"]').click()`)
    await b.until(`document.querySelector('.lg-box textarea').value === ''`)
    assert.equal(via(old), undefined)
  } finally { await own.close(); await old.close() }
})

test('a question in the Log is answered on its line, which then says when', { skip }, async () => {
  const now = Date.now(), world = logWorld(answersOf(made(now)), now)
  let done = false
  const own = await standIn(DIST, (m, p) => {
    if (m === 'work.answer') { done = true; return {} }
    // The log keeps the question: with how it ended once it is over.
    const asks = [{ id: 'q_log', session_id: 'ses_logasks', name: 'Look into the buoys', what: 'the pilot’s yard, or ben?', at_ms: now - 4 * 60_000, ...(done ? { how: 'Answered', end_ms: now } : {}) }]
    if (m === 'log.read') return { ...(world(m, p) as object), asks: p.to ? [] : asks }
    return m === 'confirm.list' && done ? { confirms: [] } : world(m, p)
  })
  try {
    await b.size(1440, 900)
    await b.go(`http://127.0.0.1:${own.port}/log`, '.lg-answer')
    await b.click('.lg-answer')
    await b.until(`!!document.querySelector('.lg-card')`)
    await b.eval(`[...document.querySelectorAll('.lg-card button')].find((e) => e.textContent.trim() === 'ben').click()`)
    // The list is read again before the answer is told: the line stays meanwhile.
    await b.until(`!document.querySelector('.lg-answer')`)
    assert.match(await b.eval<string>('document.body.innerText'), /asks you: the pilot’s yard, or ben\?/)
    own.push('confirm.resolved', { correlation_id: 'q_log', session_id: 'ses_logasks', approved: true, option: 'choice:2' })
    const kept = `/asked you: the pilot’s yard, or ben\\? Answered \\d\\d:\\d\\d/.test(document.body.innerText)`
    await b.until(kept)
    // A page that is opened anew never saw it asked.
    await b.go(`http://127.0.0.1:${own.port}/log?show=work`, '.lg-row')
    await b.until(kept)
    const sent = own.asked.filter((a) => a.method === 'work.answer').map((a) => a.params as { question_id: string; option: string })
    assert.deepEqual(sent.map((x) => [x.question_id, x.option]), [['q_log', 'choice:2']])
    assert.equal(await b.eval<number>(`document.querySelectorAll('.lg-answer, .lg-card').length`), 0)
  } finally { await own.close() }
})

/** The Log with the talk in #harbour open, and its box ready; `submit` answers what he sends, `nodes` are that place's newest. */
async function writing(submit: () => unknown, nodes: () => unknown[], query = '') {
  const now = Date.now(), world = logWorld(answersOf(made(now)), now)
  const own = await standIn(DIST, (m, p) => {
    if (m === 'turn.submit') return submit()
    const was = world(m, p) as Record<string, unknown>
    return m === 'session.history' && (p.n === 12 || p.n === 48) ? { ...was, nodes: nodes().slice(-p.n) } : was
  })
  await b.size(1440, 620)
  await b.go(`http://127.0.0.1:${own.port}/log${query}`, '.lg-row')
  await b.eval(`[...document.querySelectorAll('button.lg-row')].find((e) => e.textContent.includes('When is high water')).click()`)
  await b.until(`!!document.querySelector('.lg-box textarea')`)
  await b.eval(`document.querySelector('#log-open').scrollIntoView()`)
  return own
}
const write = async (text: string) => { await b.click('.lg-box textarea'); await b.send('Input.insertText', { text }); await b.eval(`[...document.querySelectorAll('.lg-box button')].find((e) => /Send to/.test(e.textContent)).click()`) }
/** Whether words stand in the log's own window, and the foot is away. */
const inView = (words: string) => `(() => { const box = document.querySelector('.lg-scroll'), c = box.getBoundingClientRect(); const e = [...box.querySelectorAll('.lg-body *')].filter((x) => !x.children.length && x.textContent.includes(${JSON.stringify(words)})).at(-1)?.getBoundingClientRect(); return !!e && e.top >= c.top && e.bottom <= c.bottom && box.scrollHeight - box.scrollTop - box.clientHeight > 40 })()`

test('in the Log a send that is refused stays in sight, with his words and why', { skip }, async () => {
  const own = await writing(refuse, () => [])
  try {
    await write('Half past six, and bring the key.')
    await b.until(`/not admitted/i.test(document.querySelector('.lg-body').innerText)`)
    await b.settle(300)
    assert.ok(await b.eval<boolean>(inView('Half past six, and bring the key.')), 'his words')
    assert.ok(await b.eval<boolean>(inView('the stand-in has no turn.submit')), 'and the reason')
  } finally { await own.close() }
})

test('in the Log a message that was taken in is no longer waiting, and is not called lost when the link drops', { skip }, async () => {
  const nodes: unknown[] = []
  const own = await writing(() => new Promise(() => {}), () => nodes)
  try {
    await write('And the tide table?')
    await b.until(`/sent, not read yet/i.test(document.querySelector('.lg-body').innerText)`)
    assert.ok(await b.eval<boolean>(inView('And the tide table?')), 'the page stays where he wrote until it is taken in')
    // The turn that goes on takes it in: its message is written, and the submit is not answered yet.
    nodes.push({ node_id: 'msg_1', kind: 'user_message', session_id: 'ses_talk3', position: 9000, at_unix_ms: Date.now(), turn_id: 'trn_x', text: 'And the tide table?', detail: {}, bytes: 1 })
    own.push('node.written', { session_id: 'ses_talk3', node_id: 'msg_1' })
    await b.until(`!/sent, not read yet/i.test(document.querySelector('.lg-body').innerText)`)
    await b.until(`(() => { const e = document.querySelector('.lg-scroll'); return e.scrollHeight - e.scrollTop - e.clientHeight < 40 })()`)
    // Another, whose link drops before anybody can know: it is not called refused, and goes once its message is found.
    await b.eval(`document.querySelector('#log-open').scrollIntoView()`)
    await write('One more word')
    await b.until(`/sent, not read yet/i.test(document.querySelector('.lg-body').innerText)`)
    nodes.push({ node_id: 'msg_2', kind: 'user_message', session_id: 'ses_talk3', position: 9001, at_unix_ms: Date.now(), turn_id: 'trn_x', text: 'One more word', detail: {}, bytes: 1 })
    // The turn wrote more than one look holds meanwhile: it is looked for as far back as when he sent it.
    for (let i = 0; i < 30; i++) nodes.push({ node_id: `n${i}`, kind: 'tool_result', session_id: 'ses_talk3', position: 9002 + i, at_unix_ms: Date.now() + 1000 + i, turn_id: 'trn_x', text: 'ok', detail: {}, bytes: 1 })
    own.drop()
    await b.until(`!/One more word/.test(document.querySelector('.lg-body')?.innerText ?? 'One more word')`)
    assert.ok(!(await b.eval<string>('document.body.innerText')).includes('not admitted'))
  } finally { await own.close() }
})

test('in the Log a file over the cap is refused and his words stay in the box', { skip }, async () => {
  const own = await writing(() => ({}), () => [])
  try {
    await b.eval(`(() => { const d = new DataTransfer(); d.items.add(new File([new Uint8Array(32 * 1024 * 1024 + 1)], 'big.bin')); const i = document.querySelector('.lg-box input[type=file]'); i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })) })()`)
    await b.until(`/over the 32 MiB limit/.test(document.querySelector('.lg-box').innerText)`)
    await write('Look at this')
    await b.settle(200)
    assert.equal(await b.eval<string>(`document.querySelector('.lg-box textarea').value`), 'Look at this')
    assert.equal(own.asked.filter((a) => a.method === 'turn.submit').length, 0)
  } finally { await own.close() }
})

test('the hour marks go to their hour also on a page that opened with a talk in its address', { skip }, async () => {
  const now = Date.now(), last = logOf(now).turns.at(-1)!
  const own = await standIn(DIST, logWorld(answersOf(made(now)), now))
  try {
    await b.size(1440, 420)
    await b.go(`http://127.0.0.1:${own.port}/log?turn=${last.turn.turn_id}`, '#log-open')
    await b.eval(`document.querySelector('.lg-hours button:enabled').click()`)
    await b.until(`!document.querySelector('#log-open') && document.querySelector('.lg-row').getBoundingClientRect().top >= document.querySelector('.lg-scroll').getBoundingClientRect().top - 2`)
  } finally { await own.close() }
})

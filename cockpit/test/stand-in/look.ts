// Look at the simple pages (GitHub issue 158): `npm run look -- [--out DIR] [--pages work,ops] [--stages phone,monitor]
// [--night]` takes a picture of each page at each stage from the build in `crates/theseusd/cockpit/dist`, against the
// stand-in; `npm run look -- --serve 7476` only serves it, to be opened by hand.
import { mkdirSync } from 'node:fs'
import { connect } from 'node:net'
import { STAGES } from '../../src/simple/frame/arrange.ts'
import { answersOf } from './answers.ts'
import { Browser } from './browser.ts'
import { made } from './data.ts'
import { OPS, PAGES, readyOf, TABS } from './pages.ts'
import { refuse, standIn, type Answers } from './server.ts'

/** One call to a daemon's own socket: a line each way. */
const ask = (sock: string, method: string, params: unknown) => new Promise<unknown>((ok, no) => {
  const c = connect(sock)
  let said = ''
  c.on('error', no).on('data', (d) => {
    said += d
    for (const line of said.split('\n').slice(0, -1)) { const m = JSON.parse(line); if (m.id === 1) { c.end(); if (m.error) no(refused); else ok(m.result) } }
  })
  c.write(`${JSON.stringify({ jsonrpc: '2.0', id: 1, method, params })}\n`)
})
let refused: unknown
try { refuse() } catch (e) { refused = e }

const arg = (name: string) => { const i = process.argv.indexOf(`--${name}`); return i < 0 ? undefined : process.argv[i + 1] }
const dist = arg('dist') ?? new URL('../../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const serve = arg('serve')
const world = answersOf(made(Date.now()))
// `--daemon SOCKET`: a scratch daemon of your own (never the operator's) answers what the made-up world does not hold.
const sock = arg('daemon')
const MINE = /^(project|task|work|session|execution|executions|ledger|narrative|confirm|compilation)\./
const answers: Answers = sock ? (method, p) => (MINE.test(method) ? world(method, p) : ask(sock, method, p)) : world
// The owner's choice of 2026-12-22, in the look only: how strongly a kind colours its rows (`work.css`, `data-kinds`).
const kinds = arg('kinds') ?? 'quiet'
const choice = serve
  ? `{ const h = document.documentElement; const bar = document.createElement('div'); bar.setAttribute('style', 'position:fixed;left:50%;bottom:14px;transform:translateX(-50%);z-index:99;display:flex;gap:4px;align-items:center;padding:5px 6px 5px 14px;border-radius:99px;font:500 12.5px Inter Variable,sans-serif;background:#13202e;color:#dbe4f0;box-shadow:0 12px 34px -12px #000b'); bar.append('Colour of each kind (this look only)');
      const set = (v) => { h.dataset.kinds = v; localStorage.setItem('look.kinds', v); for (const b of bar.querySelectorAll('button')) b.style.background = b.dataset.v === v ? '#d6a548' : 'none', b.style.color = b.dataset.v === v ? '#13202e' : 'inherit' };
      for (const v of ['quiet', 'full']) { const b = document.createElement('button'); b.dataset.v = v; b.textContent = v; b.setAttribute('style', 'padding:4px 12px;border-radius:99px;font-weight:600'); b.onclick = () => set(v); bar.append(b) }
      document.body.append(bar); set(new URLSearchParams(location.search).get('kinds') ?? localStorage.getItem('look.kinds') ?? 'quiet') }`
  : `document.documentElement.dataset.kinds = '${kinds === 'full' ? 'full' : 'quiet'}'`
const s = await standIn(dist, answers, serve ? Number(serve) : 0, choice)
if (serve) console.log(`made-up data at http://127.0.0.1:${s.port}/work`)
else {
  const out = arg('out') ?? new URL('../../shots', import.meta.url).pathname
  mkdirSync(out, { recursive: true })
  const pages = arg('pages')?.split(',') ?? Object.keys(sock ? TABS : PAGES)
  const stages = STAGES.filter((x) => !arg('stages') || arg('stages')!.split(',').includes(x.id))
  const b = await Browser.open()
  await b.calm()
  for (const st of stages) {
    await b.size(st.width, st.height, st.arr === 'phone')
    for (const id of pages) for (const night of process.argv.includes('--night') ? [true] : process.argv.includes('--both') ? [false, true] : [false]) {
      const path = PAGES[id] ?? TABS[id] ?? OPS[id]
      await b.go(`http://127.0.0.1:${s.port}${path}${path.includes('?') ? '&' : '?'}mode=${night ? 'dark' : 'light'}`, arg('ready') ?? readyOf(id))
      if (sock) await b.settle(900)
      await b.picture(`${out}/${id}-${st.id}${night ? '-night' : ''}.png`)
    }
  }
  console.log(`${stages.length * pages.length} views in ${out}`)
  if (b.errors.length) console.log([...new Set(b.errors)].slice(0, 12).join('\n'))
  if (s.refused.size) console.log(`refused: ${[...s.refused].join(', ')}`)
  await b.close()
  await s.close()
}

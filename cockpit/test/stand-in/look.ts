// Look at the simple pages (GitHub issue 158): `npm run look -- [--out DIR] [--pages work,ops] [--stages phone,monitor]
// [--night]` takes a picture of each page at each stage from the build in `crates/theseusd/cockpit/dist`, against the
// stand-in; `npm run look -- --serve 7476` only serves it, to be opened by hand.
import { mkdirSync } from 'node:fs'
import { STAGES } from '../../src/simple/frame/arrange.ts'
import { answersOf } from './answers.ts'
import { Browser } from './browser.ts'
import { made } from './data.ts'
import { PAGES, readyOf } from './pages.ts'
import { standIn } from './server.ts'

const arg = (name: string) => { const i = process.argv.indexOf(`--${name}`); return i < 0 ? undefined : process.argv[i + 1] }
const dist = arg('dist') ?? new URL('../../../crates/theseusd/cockpit/dist', import.meta.url).pathname
const serve = arg('serve')
const s = await standIn(dist, answersOf(made(Date.now())), serve ? Number(serve) : 0)
if (serve) console.log(`made-up data at http://127.0.0.1:${s.port}/work`)
else {
  const out = arg('out') ?? new URL('../../shots', import.meta.url).pathname
  mkdirSync(out, { recursive: true })
  const pages = arg('pages')?.split(',') ?? Object.keys(PAGES)
  const stages = STAGES.filter((x) => !arg('stages') || arg('stages')!.split(',').includes(x.id))
  const b = await Browser.open()
  await b.calm()
  for (const st of stages) {
    await b.size(st.width, st.height, st.arr === 'phone')
    for (const id of pages) for (const night of process.argv.includes('--night') ? [true] : process.argv.includes('--both') ? [false, true] : [false]) {
      const path = PAGES[id]
      await b.go(`http://127.0.0.1:${s.port}${path}${path.includes('?') ? '&' : '?'}mode=${night ? 'dark' : 'light'}`, readyOf(id))
      await b.picture(`${out}/${id}-${st.id}${night ? '-night' : ''}.png`)
    }
  }
  console.log(`${stages.length * pages.length} views in ${out}`)
  if (b.errors.length) console.log([...new Set(b.errors)].slice(0, 12).join('\n'))
  if (s.refused.size) console.log(`refused: ${[...s.refused].join(', ')}`)
  await b.close()
  await s.close()
}

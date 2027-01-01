// The money river (342): what leaves the three parts is what reaches the sea, the cents a person adds are the cents that
// stand there, and no name on its left says "session".
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { drawn, partOf, sharesOf, toTheCent, PARTS } from '../src/lib/river.ts'
import type { SpendGroup } from '../src/protocol.gen/index.ts'

const price = { input: 3, output: 15, cacheRead: 0.3, cacheWrite: 3.75, cacheWrite1h: 6 }
const usage = (input: number, output = 0, read = 0) => ({ input_tokens: input, output_tokens: output, cache_read_input_tokens: read, cache_creation_input_tokens: 0 })
const group = (key: string, label: string, usd: number, model = 'm-big', u = usage(1000, 50, 9000), more: Partial<SpendGroup> = {}): SpendGroup =>
  ({ key, label, usd, turns: 1, sessions: 1, part: partOf(key), flows: [{ model, usd, turns: 1, usage: u }], ...more })

const groups = [
  group('place:discord:dm:7', 'DM @ada', 60.333), group('place:cli', 'The terminal', 20.1),
  ...Array.from({ length: 14 }, (_, i) => group(`work:ses_${i}`, `Task ${i}`, 5 - i / 10)),
  group('work:self-before', 'Improving himself, before 1 January', 0.5),
  group('work:rest', '212 smaller tasks', 30, 'm-other', usage(10), { folded: 212 }),
  group('upkeep:judging', 'Judging', 0.151, 'jev', usage(900, 3)), group('upkeep:memory', 'Memory', 0.004, 'm-small', usage(0)),
]
const shares = sharesOf(groups, new Map([['m-big', price]]))
const total = groups.reduce((a, g) => a + g.usd, 0)
const near = (a: number, b: number) => assert.ok(Math.abs(a - b) < 1e-9, `${a} against ${b}`)
const into = (links: Map<string, number>, to: string) => [...links].filter(([k]) => k.endsWith(`\u0000${to}`)).reduce((a, [, x]) => a + x, 0)

test('every dollar leaves a part and reaches the sea, at both widths', () => {
  for (const narrow of [false, true]) {
    const d = drawn(groups, shares, 'dollars', narrow)
    near(into(d.links, 'sea'), total)
    near(PARTS.reduce((a, p) => a + d.value.get(`p:${p}`)!, 0), total)
    assert.equal([...d.value.keys()].some((n) => n.startsWith('s:')), !narrow)
  }
  // What has dollars and no tokens is shown, as that.
  assert.equal(shares.find((s) => s.key === 'upkeep:memory' && s.usd > 0)?.kind, 'uncounted')
})

test('the parts stand in their order, each with its costliest names, then its rest as one, then the old loop', () => {
  const d = drawn(groups, shares, 'dollars')
  const left = [...d.value.keys()].filter((n) => /^[ps]:/.test(n))
  assert.deepEqual(left.filter((n) => n.startsWith('p:')), ['p:place', 'p:work', 'p:upkeep'])
  const work = left.filter((n) => n.startsWith('s:work'))
  assert.deepEqual([work.length, work.at(-2), work.at(-1)], [11, 's:work:rest', 's:work:self-before'])
  // Five of the page's own and the daemon's 212.
  assert.equal(d.word.get('s:work:rest'), '217 smaller tasks')
  assert.ok(d.value.has('s:upkeep:memory'), 'Upkeep keeps its names however thin')
  for (const n of left) assert.doesNotMatch(d.word.get(n)!, /session|conversation|^\d+ other/i)
})

test('the three in cents add up to the cent', () => {
  for (const v of [[1.005, 2.005, 3.005], [0.333, 0.333, 0.334], [595.126, 2310.126, 31.706], [0, 0, 0], [0.004, 0.004, 0.004]]) {
    const sum = v.reduce((a, b) => a + b, 0)
    const shown = toTheCent(v, sum)
    assert.equal(Math.round(shown.reduce((a, b) => a + b, 0) * 100), Math.round(sum * 100), String(v))
    shown.forEach((x, i) => assert.ok(Math.abs(x - v[i]) < 0.01))
  }
})

test('the page sums no rows, and says places and tasks', () => {
  const page = readFileSync(new URL('../src/views/Money.tsx', import.meta.url), 'utf8')
  assert.match(page, /'ledger\.spend', \{ by: 'part'/)
  assert.doesNotMatch(page.replace(/\/session\//g, ''), /session|conversation/i)
  assert.match(readFileSync(new URL('../src/components/Budgets.tsx', import.meta.url), 'utf8'), /'task' : 'place'/)
  assert.match(page, /reading = !spend \|\| spend\.building/)
  assert.match(page, /reading \? '—' : usd\(n\)/, 'no sum stands while the ledger is read')
})

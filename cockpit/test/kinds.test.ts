// The table of kinds: each has a word, a shape and a colour of its own, is told apart by eyes that do not see all
// colours, stands out from its tile by day and by night, and is never near a colour that says a state.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { KINDS, LEGEND, type Kind } from '../src/lib/kinds.ts'
import { contrast, deltaE } from '../src/lib/palette.ts'

const kinds = Object.keys(KINDS) as Kind[]
const MODES = [
  { mode: 'day', page: '#ffffff', states: { waits: '#846205', works: '#017282', done: '#067551', failed: '#ba3550' } },
  { mode: 'night', page: '#141a26', states: { waits: '#fbbf24', works: '#22d3ee', done: '#34d399', failed: '#fb7185' } },
] as const
const mix = (a: string, b: string, f: number) => `#${[1, 3, 5].map((i) => Math.round(parseInt(a.slice(i, i + 2), 16) * f + parseInt(b.slice(i, i + 2), 16) * (1 - f)).toString(16).padStart(2, '0')).join('')}`

test('every kind has a word, a shape, a colour and a meaning, and no two share any of them', () => {
  for (const field of ['word', 'many', 'icon', 'day', 'night', 'means'] as const) assert.equal(new Set(kinds.map((k) => KINDS[k][field])).size, kinds.length, field)
  for (const k of kinds) assert.match(KINDS[k].means, /^[A-Z].{12,}\.$/, k)
  assert.equal(new Set(LEGEND).size, LEGEND.length)
})

test('the tile draws every kind, by the shape the table names', () => {
  const s = readFileSync(new URL('../src/components/KindTile.tsx', import.meta.url), 'utf8')
  const map = s.slice(s.indexOf('const ICONS'), s.indexOf('/** What gives'))
  for (const k of kinds) {
    const drawn = new RegExp(`\\b${k}: (\\w+)`).exec(map)?.[1]
    assert.ok(drawn, `${k} has no shape`)
    assert.ok(drawn.toLowerCase().startsWith(KINDS[k].icon.replaceAll('-', '')), `${k}: ${drawn} is not ${KINDS[k].icon}`)
  }
})

for (const { mode, page, states } of MODES) {
  test(`by ${mode}: each shape stands out from its own tile, and no kind looks like a state`, () => {
    for (const k of kinds) {
      const c = KINDS[k][mode]
      assert.ok(contrast(c, mix(c, page, 0.14)) >= 4.5, `${k} on its tile: ${contrast(c, mix(c, page, 0.14)).toFixed(2)}`)
      for (const [word, state] of Object.entries(states)) assert.ok(deltaE(c, state) >= 10, `${k} is near the colour of what ${word}: ${deltaE(c, state).toFixed(1)}`)
    }
  })
  test(`by ${mode}: the kinds of a project’s own page are told apart by colour as well as by shape`, () => {
    const near: string[] = []
    for (const [i, a] of LEGEND.entries()) for (const b of LEGEND.slice(i + 1)) if (deltaE(KINDS[a][mode], KINDS[b][mode]) < 5) near.push(`${a} and ${b}: ${deltaE(KINDS[a][mode], KINDS[b][mode]).toFixed(1)}`)
    assert.deepEqual(near, [])
  })
}

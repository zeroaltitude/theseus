// The simple pages' frame (GitHub issue 158): the arrangement each size gets, the widths a person dragged, and that no
// page goes back to a fixed width. What the arrangements look like is `test/simple-pages.test.ts`'s, in a browser.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { TAB_IDS, tabsOf } from '../src/simple/session/tabs.ts'
import { arrangementOf, clampWidth, EDGES, NARROWEST, parseWidths, slotsOf, STAGES, widthsKey } from '../src/simple/frame/arrange.ts'

test('each of issue 158’s eleven sizes has its arrangement', () => {
  assert.equal(STAGES.length, 11)
  for (const s of STAGES) assert.equal(arrangementOf(s.width, s.height).arr, s.arr, `${s.id} ${s.width}x${s.height}`)
})

test('width says how many columns, and the shape whether the open thing goes below', () => {
  assert.equal(arrangementOf(EDGES.phone - 1, 400).arr, 'phone')
  assert.equal(arrangementOf(EDGES.phone, 600).arr, 'compact')
  assert.equal(arrangementOf(1000, 1249).arr, 'compact')
  assert.equal(arrangementOf(1000, 1250).arr, 'tall')
  assert.equal(arrangementOf(EDGES.wide, 1000).arr, 'wide')
  assert.equal(arrangementOf(EDGES.extra, 1000).arr, 'extra')
  assert.deepEqual(arrangementOf(EDGES.more, 1440), { arr: 'extra', more: true })
  // A very wide and very high screen has room for its columns whatever its shape.
  assert.equal(arrangementOf(2400, 3400).arr, 'extra')
  // A browser's own bars take some of the height: a turned monitor stays tall and a half monitor stays compact.
  assert.equal(arrangementOf(1080, 1780).arr, 'tall')
  assert.equal(arrangementOf(960, 950).arr, 'compact')
})

test('two things are open at once only where there is a column for each', () => {
  for (const s of STAGES) assert.equal(slotsOf(arrangementOf(s.width, s.height)), s.arr === 'extra' ? 2 : 1, s.id)
})

test('a dragged column is never too narrow to read nor so wide that it starves the rest', () => {
  assert.equal(clampWidth(20, 1400), NARROWEST)
  assert.equal(clampWidth(5000, 1000), 600)
  assert.equal(clampWidth(311.6, 1400), 312)
  assert.equal(clampWidth(300, 200), NARROWEST, 'a row narrower than one column')
})

test('what this browser keeps is a column’s name and its pixels, one set for each arrangement', () => {
  assert.equal(widthsKey('work', 'wide'), 'cockpit.cols.work.wide')
  assert.deepEqual(parseWidths('{"rail":320,"main":701.5}'), { rail: 320, main: 701.5 })
  for (const bad of [null, '', '{', '[1]', '"x"', 'null', '{"rail":"320"}', '{"rail":12}', '{"rail":1e9}', '{"a b":300}', '{"rail":null}']) assert.deepEqual(parseWidths(bad), {}, String(bad))
})

test('the two inspectors of a session never show the same tab, and the first keeps the one it was asked for', () => {
  assert.deepEqual(tabsOf(null, null), ['timeline', 'context'])
  assert.deepEqual(tabsOf('context', null), ['context', 'timeline'])
  assert.deepEqual(tabsOf('spend', 'timeline'), ['spend', 'timeline'])
  // Chosen while there was only one: the second gives way when it comes back.
  assert.deepEqual(tabsOf('timeline', 'timeline'), ['timeline', 'context'])
  assert.deepEqual(tabsOf('nonsense', 'nonsense'), ['timeline', 'context'])
  for (const a of TAB_IDS) for (const b of TAB_IDS) { const [x, y] = tabsOf(a, b); assert.equal(x, a); assert.notEqual(x, y) }
})

const SIMPLE = new URL('../src/simple', import.meta.url).pathname
const files = (dir: string): string[] => readdirSync(dir, { withFileTypes: true }).flatMap((f) => (f.isDirectory() ? files(join(dir, f.name)) : /\.(tsx|css)$/.test(f.name) ? [join(dir, f.name)] : []))

test('no simple page holds itself to a fixed width in the middle of the screen', () => {
  for (const f of files(SIMPLE)) {
    const s = readFileSync(f, 'utf8')
    assert.doesNotMatch(s, /mx-auto[^"'`]*max-w-\[1\d{3}px\]|max-w-\[1\d{3}px\][^"'`]*mx-auto/, f)
  }
})

test('a page’s columns are laid out from the frame’s own arrangement, never from the window', () => {
  const css = readFileSync(join(SIMPLE, 'frame/frame.css'), 'utf8')
  assert.doesNotMatch(css, /@media \((min|max)-width/)
  for (const page of ['work', 'session', 'settings', 'memories', 'kinds']) for (const arr of ['tall', 'compact', 'wide', 'extra']) {
    const named = css.split('\n').some((l) => l.includes(`"${page}"`) && l.includes(`[data-arr="${arr}"]`) && /grid-template/.test(l))
    assert.ok(named, `${page} has no ${arr} arrangement of its own`)
  }
  // Those who ask for less motion get none.
  assert.match(css, /prefers-reduced-motion: reduce/)
  assert.match(css, /html\.calm \.sf-frame/)
})

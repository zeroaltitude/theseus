// The proposals panel where two rows meet: the filing lock and one-call batches (theseus-6o8q8) with
// Never (theseus-648f8). A merge of the two is green whichever side of
// `answer()` it keeps, so these pin the places where taking the wrong side silently drops a feature.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

test('the panel hands its picked rows to the reject as it does to the accept', () => {
  const src = readFileSync(new URL('../src/components/People.tsx', import.meta.url), 'utf8')
  assert.match(src, /acceptCalls\(gs\) : rejectCalls\(gs\)/)
  assert.equal(src.match(/rejectCalls\(/g)?.length, 1, 'one reject path, through answer()')
})

test('the panel keeps the Never buttons and the filing lock together', () => {
  const src = readFileSync(new URL('../src/components/People.tsx', import.meta.url), 'utf8')
  assert.match(src, /<BulkActions /)
  assert.match(src, /<PersonNever /)
  assert.match(src, /<NeversList /)
  assert.match(src, /disabled=\{pickOff\(progress, !rowBulkable\(g\)\)\}/)
  assert.match(src, /<ShipsWheel /)
})

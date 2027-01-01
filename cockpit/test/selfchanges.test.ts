// The self card's pure parts (`src/lib/selfchanges.ts`), run by `npm test` with node's own runner.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { kindWords, numbersLine } from '../src/lib/selfchanges.ts'

test('a row reads its numbers in a line and its self kind without the prefix', () => {
  assert.equal(numbersLine(null), '')
  assert.equal(numbersLine({ cost_usd: 1.25, fixed: 4 }), 'cost_usd 1.25 · fixed 4')
  assert.equal(kindWords({ kind: 'self.joined' }), 'joined')
  assert.equal(kindWords({ kind: 'pack.mode' }), 'pack.mode')
})

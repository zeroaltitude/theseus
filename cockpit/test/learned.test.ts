// The learned card's pure part (`src/lib/learned.ts`), run by `npm test` with node's own runner.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { numbersLine } from '../src/lib/learned.ts'

test('a row reads its numbers in a line', () => {
  assert.equal(numbersLine(null), '')
  assert.equal(numbersLine({ cost_usd: 1.25, fixed: 4 }), 'cost_usd 1.25 · fixed 4')
})

// A typed budget, read before it is sent (issue 40).
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { budgetAsked } from '../src/ops/forms-budget.ts'

test('a budget is dollars and cents within what the daemon takes, and is told against what was spent', () => {
  assert.deepEqual(budgetAsked('', 1, 2), {})
  assert.deepEqual(budgetAsked('$4', 1, 2), { usd: 4, words: '$3.00 more to spend, where it had $1.00.' })
  assert.equal(budgetAsked('0.5', 1, 2).usd, 0.5)
  assert.match(budgetAsked('0.5', 1, 2).words!, /has spent \$1.00 already/)
  for (const no of ['2', 'two', '-1', '1e3', '0', '0.001', '10001', '1.234']) assert.equal(budgetAsked(no, 1, 2).usd, undefined, no)
})

// The stop nudge in words (`src/lib/nudge.ts`), run by `npm test`: the same cases as theseus-protocol's
// `a_nudged_turn_says_so_after_its_fallback`, so every surface says one thing (theseus-fh0u).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { TurnNudge, TurnPromise } from '@protocol'
import { nudgeLine, promiseLine } from '../src/lib/nudge.ts'

test("a nudge's line says whether the model went on", () => {
  const n: TurnNudge = { judgment: 'jdg_1', by: 'announced_unfinished', p: 0.97, loop: 0, acted: true }
  assert.equal(nudgeLine(n), 'Nudged once: the reply said more work would follow; the model went on.')
  n.acted = false
  assert.equal(nudgeLine(n), 'Nudged once: the reply said more work would follow; the model answered without acting.')
})

// The promise rule's line (issue 73): the same cases as theseus-protocol's
// `a_promise_the_harness_acted_on_says_what_became_of_it`.
test("a promise's line says what became of it", () => {
  const p: TurnPromise = {
    said: "I'll continue with item 2 next", by: 'closing_words', loop: 3, guarded: true, outcome: 'wake',
    wake: { wake_id: 'wak_1', due_at_ms: 1, at: '16:41' },
  }
  assert.equal(promiseLine(p), `Promised "I'll continue with item 2 next": a wake is set for 16:41.`)
  p.outcome = 'kept'
  p.kept = 'task 4f2a1b started'
  assert.equal(promiseLine(p), `Promised "I'll continue with item 2 next": kept: task 4f2a1b started.`)
  p.outcome = 'stopped'
  assert.equal(promiseLine(p), `Promised "I'll continue with item 2 next": asked to back it, the reply said it stopped.`)
  p.outcome = 'unbacked'
  p.why = '20 wakes are pending, the most it may hold'
  assert.equal(
    promiseLine(p),
    `Promised "I'll continue with item 2 next": nothing is set to do it (20 wakes are pending, the most it may hold).`,
  )
})

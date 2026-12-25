// The stop nudge in words (`src/lib/nudge.ts`), run by `npm test`: the same cases as theseus-protocol's
// `a_nudged_turn_says_so_after_its_fallback`, so every surface says one thing (theseus-fh0u).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import type { NodeInfo, TurnNudge, TurnPromise } from '@protocol'
import { declined, declinedNodes, heldNodes, nudgeLine, promiseLine, promiseShown } from '../src/lib/nudge.ts'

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

// Phase 1b's decline: the guard's answer `none` is the harness's business, and no surface shows it or its line.
test('a declined guard is shown nowhere, and its outcome draws no line', () => {
  const node = (over: Partial<NodeInfo>): NodeInfo => ({ ...({} as NodeInfo), kind: 'assistant_message', text: '', ...over })
  const guard = node({ kind: 'user_message', author: 'harness:promise', text: '[The harness: …]' })
  assert.equal(declined(guard, node({ text: '`none`.' })), true)
  assert.equal(declined(guard, node({ text: '' })), true)
  assert.equal(declined(guard, node({ text: "I've stopped: the docs are yours." })), false)
  assert.equal(declined(guard, node({ text: 'none', detail: { tool_calls: [{ id: 'w1' }] } })), false)
  assert.equal(declined(node({ kind: 'user_message', author: 'harness:stop_nudge' }), node({ text: 'none' })), false)
  assert.equal(declined(undefined, node({ text: 'none' })), false)
  const p: TurnPromise = { said: "I'll leave the branch as it is", by: 'closing_words', loop: 0, guarded: true, outcome: 'declined' }
  assert.equal(promiseShown(p), false)
  p.outcome = 'wake'
  assert.equal(promiseShown(p), true)
})

// Review R5: the declined pair is hidden across the history, whatever harness line stands between them (a clock's).
test('a declined guard and its answer are found across a harness line, and nothing else is', () => {
  const node = (over: Partial<NodeInfo>): NodeInfo => ({ ...({} as NodeInfo), kind: 'assistant_message', text: '', ...over })
  const reply = node({ text: "Item 2 is done. I'll leave the branch as it is." })
  const guard = node({ kind: 'user_message', author: 'harness:promise', text: '[The harness: …]' })
  const clock = node({ kind: 'user_message', author: 'harness:clock', text: '[The harness: 4 minutes left]' })
  const none = node({ text: 'none' })
  const hidden = declinedNodes([reply, guard, clock, none])
  assert.deepEqual([...hidden], [guard, none])
  assert.equal(hidden.has(reply) || hidden.has(clock), false, 'the reply and the clock stay')
  const refused = node({ detail: { stop_reason: 'refusal' } })
  assert.deepEqual([...declinedNodes([reply, guard, refused, none])], [guard, none], 'a refused answer was asked for again')
  const owner = node({ kind: 'user_message', author: 'discord:owner', text: 'none of that' })
  assert.equal(declinedNodes([reply, guard, owner, none]).size, 0, "a person's message between is no decline")
  assert.equal(declinedNodes([reply, guard, node({ text: "I've stopped: the docs are yours." })]).size, 0)
})

// Issue 73, phase 3: a question the re-ask check held is shown marked as withdrawn; one the model passed on with `new`
// is shown as any reply, and the guard and its `new` are hidden as a declined promise guard's are.
test('a held question is marked withdrawn, and one passed on with `new` is not', () => {
  const node = (over: Partial<NodeInfo>): NodeInfo => ({ ...({} as NodeInfo), kind: 'assistant_message', text: '', ...over })
  const asks = node({ text: 'Item 2 is done. Want me to go on with item 3?' })
  const guard = node({ kind: 'user_message', author: 'harness:reask', text: '[The harness: …]' })
  const rewrite = node({ text: 'Item 2 is done; the pursuit is on item 3.' })
  assert.deepEqual([...heldNodes([asks, guard, rewrite])], [asks])
  assert.equal(declinedNodes([asks, guard, rewrite]).size, 0, 'a rewrite is no decline')
  // `none` declines the promise guard alone; `new` the re-ask guard alone.
  assert.equal(declined(guard, node({ text: 'none' })), false)
  assert.equal(declined(guard, node({ text: '`new`.' })), true)
  assert.equal(declined(node({ kind: 'user_message', author: 'harness:promise' }), node({ text: 'new' })), false)
  const merge = node({ text: 'Item 4 is done. Should I merge it to main?' })
  const passed = node({ text: 'new' })
  assert.equal(heldNodes([merge, guard, passed]).size, 0, 'passed on: not withdrawn')
  assert.deepEqual([...declinedNodes([merge, guard, passed])], [guard, passed])
  // A person's message between the reply and the guard: that reply was not the held one.
  const owner = node({ kind: 'user_message', author: 'discord:owner', text: 'ok' })
  assert.equal(heldNodes([asks, owner, guard, rewrite]).size, 0)
})


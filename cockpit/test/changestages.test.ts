// A change's stage in words (`src/lib/changestages.ts`): every stage the daemon may say has a name, a colour and its
// place on the way, and what is not known is said and never drawn as progress.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { askKey, sinceWords, STAGE, stageOf, stageWords, STEPS, waitsWords } from '../src/lib/changestages.ts'
import type { ChangeStage } from '../src/protocol.gen/index.ts'

const MIN = 60_000

test('every stage of the wire has words, and the way to live only goes forward', () => {
  const wire = readFileSync(new URL('../src/protocol.gen/ChangeStage.ts', import.meta.url), 'utf8')
  const names = [...wire.split('export type')[1].matchAll(/"([a-z_]+)"/g)].map((m) => m[1] as ChangeStage)
  assert.deepEqual([...names].sort(), Object.keys(STAGE).sort())
  const steps = names.map((n) => STAGE[n].step).filter((s) => s != null)
  assert.deepEqual(steps, steps.map((_, i) => i + 1))
  assert.equal(steps.length, STEPS)
  for (const n of ['failed', 'stopped', 'not_known'] as const) assert.equal(STAGE[n].step, undefined, n)
})

test('a stage names its round, and one nobody told this page of is said as it came', () => {
  assert.equal(stageWords({ stage: 'in_review', round: 1 }), 'In review')
  assert.equal(stageWords({ stage: 'in_review', round: 2 }), 'In review, round 2')
  assert.equal(stageWords({ stage: 'fixing', round: 1 }), 'Fixing, round 1')
  assert.equal(stageWords({ stage: 'building', round: 1 }), 'Building a fix, round 1')
  assert.equal(stageWords({ stage: 'merged' }), 'Merged, not live')
  assert.equal(stageOf({ stage: 'sea_trial' as ChangeStage }).word, 'sea trial')
})

test('its time and its wait are the daemon\u2019s, and a time it does not have is said', () => {
  const at = (stage: ChangeStage) => sinceWords({ stage, since_ms: 0 }, 12 * MIN)
  assert.equal(at('building'), 'for 12m')
  assert.equal(at('live'), 'for 12m')
  assert.equal(at('failed'), '12m ago')
  assert.equal(sinceWords({ stage: 'merging' }, MIN), 'since when is not known')
  // It waits for him by an entry that he can answer, and says nothing of him without one.
  assert.equal(waitsWords({ waits: 'owner', waits_on: 'the owner', ask: 'act_1' }), 'waits for your answer')
  assert.equal(waitsWords({ waits: 'owner', waits_on: 'the owner' }), undefined)
  assert.deepEqual([askKey({ ask: 'act_1' }), askKey({ ask: 'exe_1' }), askKey({})], ['q:act_1', 'f:exe_1', undefined])
  assert.equal(waitsWords({ waits: 'landing', waits_on: 'somebody to land it' }), 'waits for somebody to land it')
  assert.equal(waitsWords({}), undefined)
})

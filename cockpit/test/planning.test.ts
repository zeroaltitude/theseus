// A turn's planning (issue 153): the cockpit's mirror of the protocol's rule, on the cases both share.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import type { NodeInfo } from '@protocol'
import { planningOf } from '../src/lib/planning.ts'

interface Case { name: string; nodes: NodeInfo[]; planning: string[] }
const cases = JSON.parse(readFileSync(new URL('../../crates/theseus-protocol/tests/fixtures/planning.json', import.meta.url), 'utf8')) as Case[]

test('the rule reads the typed parts as the shared cases say', () => {
  assert.ok(cases.length >= 10)
  for (const c of cases) assert.deepEqual([...planningOf(c.nodes)].sort(), [...c.planning].sort(), c.name)
})

test('a turn that runs, was stopped or failed keeps all its words in sight', () => {
  const c = cases.find((x) => x.planning.length > 0)
  assert.ok(c)
  assert.equal(planningOf(c.nodes, () => true).size, 0)
})

// The tasks one conversation or task started stand under it as one unit, on every page that lists them, and none of them is
// lost or drawn twice (issue 156).
import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { OpsRow } from '../src/ops/board.ts'
import { families, familyOf, standingOf, walked, type Drawn } from '../src/ops/family.ts'

const row = (id: string, kind: OpsRow['kind'], bucket: OpsRow['bucket'], parent?: string, spent = 0): OpsRow =>
  ({ id, kind, bucket, title: id, short: id, paused: false, parent, column: null, counted: true, asks: 0, activityMs: 0, view: { cost: { spent_usd: spent, limit_usd: 1 } } }) as unknown as OpsRow

const shape = (all: readonly Drawn[]): unknown[] => all.map((d) => (d.family ? [`${d.row ? '' : '^'}${d.family.head.id}`, shape(d.under)] : d.row!.id))

test('two tasks of one conversation are one unit where the first of them stands, and a lone one is not', () => {
  const home = row('home', 'conversation', 'rest')
  const other = row('other', 'conversation', 'rest')
  const a = row('a', 'task', 'working', 'home', 0.2)
  const b = row('b', 'task', 'needs', 'home', 0.3)
  const c = row('c', 'task', 'working', 'other')
  assert.deepEqual(shape(families([c, a, b], [home, other, a, b, c])), ['c', ['^home', ['a', 'b']]])
  const f = familyOf(home, [a, b])
  assert.equal(standingOf(f), '2 tasks · 1 needs you · 1 works')
  assert.deepEqual([f.state, f.spentUsd], ['needs_you', 0.5])
})

test('a parent in the same list heads its family, however many it has and wherever it stands, and a task’s tasks stand in its own', () => {
  const home = row('home', 'conversation', 'working')
  const a = row('a', 'task', 'working', 'home')
  const under = row('under', 'task', 'working', 'a')
  const lone = row('lone', 'conversation', 'working')
  const all = [lone, home, a, under]
  assert.deepEqual(shape(families([under, lone, a, home], all)), [['home', [['a', ['under']]]], 'lone'])
  assert.deepEqual(shape(families([lone, under], all)), ['lone', 'under'], 'one task whose parent is not listed stands alone')
})

test('every row is drawn once, in any order the daemon tells them, a loop of parents too', () => {
  const rows = [row('x', 'task', 'working', 'y'), row('y', 'task', 'working', 'x'), row('p', 'conversation', 'working'), row('q', 'task', 'ended', 'p'), row('r', 'task', 'scheduled', 'p'), row('s', 'task', 'working', 'r'), row('gone', 'task', 'working', 'nobody')]
  for (let i = 0; i < rows.length; i++) {
    const turned = [...rows.slice(i), ...rows.slice(0, i)]
    const drawn = walked(families(turned, rows)).map((r) => r.id)
    assert.deepEqual([...drawn].sort(), rows.map((r) => r.id).sort(), drawn.join(' '))
  }
})

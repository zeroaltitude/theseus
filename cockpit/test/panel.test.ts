// A panel as one group (issue 156): the cockpit's mirror of the protocol's rule, on the cases both share.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import type { WorkView } from '@protocol'
import { folds, fullName, groupsOfViews, MARK, named, roleOf, roundLine, roundsTold, standing, tasksOf } from '../src/lib/panel.ts'

interface Case { name: string; views: Partial<WorkView>[]; groups: Array<{ heading: string; folds: boolean; roles: Array<[string, string, string[], string[]]>; told: string[]; failed: number }> }
const cases = JSON.parse(readFileSync(new URL('../../crates/theseus-protocol/tests/fixtures/panel_groups.json', import.meta.url), 'utf8')) as Case[]
const BASE = { kind: 'task', position: 9, at_ms: 9, root: 'exe_c', parent: 'exe_c', title: '', attention: { level: 'working', label: 'turn 1', since_ms: 5 }, started_at_ms: 1, state_since_ms: 5 }

test('a panel is one group as the shared cases say', () => {
  assert.ok(cases.length >= 8)
  for (const c of cases) {
    const got = groupsOfViews(c.views.map((v) => ({ ...BASE, ...v }) as WorkView)).map((g) => ({
      heading: `${MARK} ${g.title} · ${standing(g)}`, folds: folds(g), roles: g.roles.map((r) => [named(r.newest).lead, r.newest.id, r.earlier.map((t) => t.id), r.inSight.map((t) => t.id)]), told: roundsTold(tasksOf(g)).map(roundLine), failed: g.failed,
    }))
    assert.deepEqual(got, c.groups.map(({ heading, folds, roles, told, failed }) => ({ heading: heading.replace(/ · \$[\d.]+$/, ''), folds, roles, told, failed })), c.name)
  }
})

test('both forms of a role’s title read back, role first', () => {
  assert.deepEqual(roleOf('Writer · round 2 ⧉ Cache design'), { panel: 'Cache design', role: 'Writer', round: 2 })
  assert.deepEqual(roleOf('⧉ a · b · reviewer · round 1'), { panel: 'a · b', role: 'reviewer', round: 1 })
  for (const t of ['Cache design: writer (round 2)', '⧉ no round · writer', 'Count the gulls ⧉ pier', '⧉']) assert.equal(roleOf(t), null, t)
  assert.equal(fullName({ title: '⧉ Cache design · writer · round 2' }), 'Writer · round 2 ⧉ Cache design')
  assert.equal(fullName({ title: 'Count the gulls' }), 'Count the gulls')
})

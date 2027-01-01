// Where things lie on the Ship's chart (344), and her planks.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chart, type Port } from '../src/ship/chart.ts'
import type { Bench, Vessel } from '../src/ship/model.ts'
import { planksOf } from '../src/ship/planks.ts'
import type { LedgerEntry } from '../src/protocol.gen/index.ts'

const vessel = (id: string, o: Partial<Vessel> = {}) => ({ id, kind: 'task', length: 15, beam: 2.5, created: 0, lastActive: 0, rig: 'anchor', x: 0, z: 0, ...o }) as Vessel
const port = (key: string, lit = false): Port => ({ key, name: key, at: 0, session: key, lit })

test('nothing lies on anything else: she, twenty boats and eight ports', () => {
  const boats = Array.from({ length: 20 }, (_, i) => vessel(`b${i}`, { out: i < 9, created: i, ...(i < 3 ? { project: 'A chart' } : {}) }))
  const all = [vessel('theseus', { kind: 'conversation', length: 54, beam: 9 }), ...boats]
  const rings = chart(all, [{ place: 'p0', x: 4 } as Bench], Array.from({ length: 8 }, (_, i) => port(`p${i}`, i === 0)))
  for (const a of all) for (const b of all) {
    if (a === b) continue
    const apart = Math.abs(a.x - b.x) >= (a.length + b.length) / 2 || Math.abs(a.z - b.z) >= (a.beam + b.beam) / 2 + 2
    assert.ok(apart, `${a.id} lies on ${b.id}`)
  }
  const ports = rings.filter((r) => r.port)
  for (const a of ports) for (const b of ports) if (a !== b) assert.ok(Math.hypot(a.x - b.x, a.z - b.z) > a.radius + b.radius)
  assert.ok(ports[0].to && !ports[1].to, 'the lit port alone has a line to her bench')
  const convoy = rings.filter((r) => !r.port)
  assert.deepEqual(convoy.map((r) => [r.label, r.members.length]), [['A chart', 3]])
  for (const v of all.slice(4)) assert.ok(Math.hypot(v.x - convoy[0].x, v.z - convoy[0].z) > convoy[0].radius, `${v.id} is in no convoy`)
})

const row = (position: number, kind: string, data: object, session_id: string | null = null) => ({ position, at_unix_ms: position * 1000, kind, session_id, turn_id: null, data }) as LedgerEntry
const start = (at: number, commit: string) => row(at, 'server.started', { build: { version: '1', commit } })

test('a landing is a plank once a start runs it, and a build that no landing explains says no more than it knows', () => {
  const rows = [start(1, 'a'), row(2, 'self.joined', { why: 'The tide page', merge: 'b', review: 'read' }, 'ses_1'), start(3, 'a'), start(4, 'b'), start(5, 'c'), row(6, 'self.joined', { why: 'Not live yet' })]
  assert.deepEqual(planksOf(rows).map((p) => [p.at, p.title, p.session]), [[5000, 'A new build of him', undefined], [4000, 'The tide page', 'ses_1']])
  assert.equal(planksOf(rows, 4500).length, 1, 'at a moment before')
  assert.equal(planksOf([start(1, 'a')]).length, 0, 'the first start known is no change')
})

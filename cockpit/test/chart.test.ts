// Where things lie on the Ship's chart (344), and her planks.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { chart, type Port, type Sail } from '../src/ship/chart.ts'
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

test('the sails stand beyond the ports, a row for each day, the older the farther, and none on another', () => {
  const now = new Date(2027, 0, 1, 12).getTime()
  const sails = Array.from({ length: 400 }, (_, i) => ({ id: `s${i}`, title: '', at: now - i * 1_500_000, out: false, word: '', tone: 'ok', x: 0, z: 0, size: 1 }) as Sail)
  const rings = chart([vessel('theseus', { kind: 'conversation', length: 54, beam: 9 })], [], [port('p0')], sails)
  const quay = rings.find((r) => r.port)!
  for (const [i, s] of sails.entries()) {
    assert.ok(s.z < quay.z - quay.radius, 'past the ports')
    const next = sails[i + 1]
    if (next) assert.ok(next.z < s.z - s.size || (next.z === s.z && next.x > s.x + s.size * 0.7), `${i}`)
  }
  const days = rings.filter((r) => r.day)
  assert.equal(days.length, new Set(sails.map((s) => new Date(s.at).getDate())).size)
  assert.ok(days.every((d, i) => i === 0 || d.z < days[i - 1].z), 'each day named before its row')
})

const row = (position: number, kind: string, data: object, session_id: string | null = null) => ({ position, at_unix_ms: position * 1000, kind, session_id, turn_id: null, data }) as LedgerEntry
const start = (at: number, commit: string) => row(at, 'server.started', { build: { version: '1', commit } })

test('a landing is a plank once a start runs it, and a build that no landing explains says no more than it knows', () => {
  const rows = [start(1, 'a'), row(2, 'self.joined', { why: 'The tide page', merge: 'b', review: 'read' }, 'ses_1'), start(3, 'a'), start(4, 'b'), start(5, 'c'), row(6, 'self.joined', { why: 'Not live yet' })]
  const drawn = (at?: number) => planksOf(rows, 0, at).drawn
  assert.deepEqual(drawn().map((p) => [p.at, p.title, p.session]), [[5000, 'A new build of him', undefined], [4000, 'The tide page', 'ses_1']])
  assert.equal(drawn(4500).length, 1, 'at a moment before')
  assert.equal(planksOf([start(1, 'a')], 0).drawn.length, 0, 'the first start known is no change')
})

test('the hull holds twenty planks, and her card counts every one of the week', () => {
  const landings = Array.from({ length: 30 }, (_, i) => [row(10 + 2 * i, 'self.joined', { why: `Change ${i}` }), start(11 + 2 * i, `c${i}`)]).flat()
  const { drawn, fresh } = planksOf([start(1, 'a'), ...landings], 20_000)
  assert.deepEqual([drawn.length, drawn[0].title, fresh], [20, 'Change 29', 25], 'five came before the week')
})

// The chart (344, design 340): she lies in the middle; the ports stand along the coast to the north; the boats that are
// out lie astern, a project's as a convoy inside one ring; the boats that are back lie alongside to the south. Pure.
import type { Bench, Formation, Vessel } from './model'

/** A place he talks in. */
export interface Port {
  key: string
  name: string
  /** When the last thing was said there, by whom, and what. */
  at: number
  yours?: boolean
  line?: string
  /** The talk that opens when the port is pressed. */
  session: string
  /** He talks there now, or did a few minutes ago. */
  lit: boolean
}

const ROWS = 4
const ROW = 10.5
const COLUMN = 24

const put = (v: Vessel, x: number, z: number) => Object.assign(v, { x, z, heading: -0.03 })

/** Place every vessel, and say which rings stand on the chart. */
export function chart(vessels: Vessel[], benches: Bench[], ports: Port[]): Formation[] {
  const rings: Formation[] = []
  const her = vessels.find((v) => v.kind !== 'task')
  if (her) put(her, 0, 0)
  const half = Math.max(20, (her?.length ?? 0) / 2)
  const boats = vessels.filter((v) => v !== her)
  const isOut = (v: Vessel) => v.out ?? v.rig !== 'anchor'
  // Out: astern, the oldest nearest her; a convoy's boats one under the other.
  const convoy = (v: Vessel) => v.project ?? ''
  const out = boats.filter(isOut).sort((a, b) => Number(!convoy(a)) - Number(!convoy(b)) || convoy(a).localeCompare(convoy(b)) || a.created - b.created)
  out.forEach((v, i) => put(v, -half - 20 - Math.floor(i / ROWS) * COLUMN - (i % ROWS) * 1.6, ((i % ROWS) - (Math.min(out.length, ROWS) - 1) / 2) * ROW + 4))
  for (const name of new Set(out.map(convoy).filter(Boolean))) {
    const own = out.filter((v) => v.project === name)
    const x = own.reduce((a, v) => a + v.x, 0) / own.length
    const z = own.reduce((a, v) => a + v.z, 0) / own.length
    const radius = Math.max(...own.map((v) => Math.hypot(v.x - x, v.z - z) + v.length / 2)) + 3
    rings.push({ key: `convoy:${name}`, label: name, x, z, radius, members: own.map((v) => vessels.indexOf(v)) })
  }
  // Back: alongside, the newest first.
  const back = boats.filter((v) => !isOut(v)).sort((a, b) => b.lastActive - a.lastActive)
  const abreast = back.length > 8 ? 5 : back.length > 3 ? 4 : 3
  back.forEach((v, i) => put(v, -half * 0.62 + (i % abreast) * 22 + (Math.floor(i / abreast) % 2) * 9, 20 + Math.floor(i / abreast) * 11))
  ports.forEach((port, i) => {
    const t = ports.length > 1 ? i / (ports.length - 1) : 0.5
    const b = port.lit && her ? benches.findLast((x) => x.place === port.key) : undefined
    rings.push({
      key: `port:${port.key}`, label: port.name, members: [], port, radius: port.lit ? 4.6 : 3.4,
      x: -half * 1.05 + half * 2.25 * t, z: -27 - Math.sin(t * Math.PI) * 4,
      ...(b && her ? { to: { x: b.x, z: -her.beam * 0.42 } } : {}),
    })
  })
  return rings
}

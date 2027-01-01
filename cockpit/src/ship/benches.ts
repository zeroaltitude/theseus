// The Ship's benches from the turns' own rows (branch 339, design 340). A `turn.ended` row says when a turn ran, what it
// cost and how many model and tool calls it made: a bench, its lamps and its oars. So the fleet is drawn from one read
// of rows, and the nodes themselves are read for a ship at work or selected alone; then its benches take their real
// lights. Until they do, a lamp and an oar are plain: they open nothing, and say only what they are. Pure, so `npm
// test` runs it (test/benches.test.ts).
import type { LedgerEntry, NodeInfo } from '@protocol'
import type { ShipModel, Vessel } from './model'

export const TURN_ROWS = ['turn.ended', 'turn.failed']

/** At most this is drawn: benches of a ship whose nodes are read and of a plain one (the newest), and of a plain bench
 *  oars and lamps; its card says its numbers. */
export const BENCHES_N = 40
export const PLAIN_BENCHES_N = 12
const OARS_N = 12
const LAMPS_N = 8

const PLAIN = 'row:'
const num = (v: unknown): number => (typeof v === 'number' && v > 0 ? v : 0)
const dataOf = (r: LedgerEntry) => (r.data ?? {}) as Record<string, unknown>

/** The plain nodes of one turn's row: who asked, each model call, and each call with its result. */
function plain(r: LedgerEntry): NodeInfo[] {
  const d = dataOf(r)
  const node = (i: string, kind: string, text: string, detail: Record<string, unknown> = {}): NodeInfo => ({
    node_id: `${PLAIN}${r.turn_id}:${i}`, kind, session_id: r.session_id!, position: r.position, at_unix_ms: r.at_unix_ms, turn_id: r.turn_id!, text, detail, bytes: 0,
  })
  const lamps = Math.min(LAMPS_N, Math.max(1, num(d.loops)))
  const oars = Math.min(OARS_N, num(d.tool_calls))
  const out = [node('u', 'user_message', '')]
  for (let l = 0; l < lamps; l++) {
    out.push(node(`m${l}`, 'assistant_message', 'a model call', { model: d.model }))
    for (let c = Math.ceil((oars * l) / lamps); c < Math.ceil((oars * (l + 1)) / lamps); c++) {
      const use = `${PLAIN}${r.turn_id}:${c}`
      out.push(node(`c${c}`, 'tool_call', '', { tool_use_id: use, plan: { summary: 'a call' } }), node(`r${c}`, 'tool_result', '', { tool_use_id: use, status: 'ok' }))
    }
  }
  return out
}

/** What is drawn of the ships in `ids`: the newest benches of each, from the nodes read of it, else from its turns' rows. */
export function benchNodes(ids: ReadonlySet<string>, rows: readonly LedgerEntry[], read: Iterable<NodeInfo>): NodeInfo[] {
  // Each ship's turns, the newest last: its real nodes, or its row.
  const ships = new Map<string, Map<string, { at: number; nodes: NodeInfo[] | LedgerEntry }>>()
  const shipOf = (sid: string) => {
    const s = ships.get(sid) ?? new Map<string, { at: number; nodes: NodeInfo[] | LedgerEntry }>()
    ships.set(sid, s)
    return s
  }
  for (const n of read) {
    if (!ids.has(n.session_id)) continue
    const turns = shipOf(n.session_id)
    const t = turns.get(n.turn_id ?? n.node_id)
    if (t) (t.nodes as NodeInfo[]).push(n)
    else turns.set(n.turn_id ?? n.node_id, { at: n.at_unix_ms, nodes: [n] })
  }
  for (const r of rows) {
    if (!r.session_id || !r.turn_id || !ids.has(r.session_id)) continue
    const turns = shipOf(r.session_id)
    if (!turns.has(r.turn_id)) turns.set(r.turn_id, { at: r.at_unix_ms, nodes: r })
  }
  return [...ships.values()].flatMap((turns) => [...turns.values()].sort((a, b) => a.at - b.at)
    .slice([...turns.values()].some((t) => Array.isArray(t.nodes)) ? -BENCHES_N : -PLAIN_BENCHES_N)
    .flatMap((t) => (Array.isArray(t.nodes) ? t.nodes : plain(t.nodes))))
}

/** The plain benches told by their rows, whose numbers may be more than is drawn; and no plain light names a call. */
export function tellPlain(m: ShipModel, rows: readonly LedgerEntry[]): ShipModel {
  const by = new Map(rows.map((r) => [r.turn_id, r]))
  for (const l of m.lights) if (l.id.startsWith(PLAIN)) l.toolUseId = undefined
  for (const b of m.benches) {
    const r = by.get(b.turnId)
    if (!r || !m.lights[b.lights[0]]?.id.startsWith(PLAIN)) continue
    const d = dataOf(r)
    Object.assign(b, { models: num(d.loops), calls: num(d.tool_calls), cost: num(d.cost_usd), at: r.at_unix_ms - num(d.elapsed_ms), failed: r.kind === 'turn.failed' ? 1 : 0 })
  }
  // A bench's number is its turn's in the session, whose own count has every turn that ended.
  for (const v of m.vessels) {
    const older = Math.max(0, v.turns - v.benches.filter((b) => by.has(m.benches[b].turnId)).length)
    for (const b of v.benches) m.benches[b].n += older
  }
  return m
}

/** What a ship's card says it did: its tool calls by its own count, and the rest only where every turn's nodes are here. */
export function didOf(v: Vessel, m: ShipModel): { calls: number; messages?: number; models?: number; failed?: number } {
  const benches = v.benches.map((b) => m.benches[b])
  const lights = benches.flatMap((b) => b.lights.map((l) => m.lights[l]))
  const calls = Math.max(v.toolCalls, benches.reduce((n, b) => n + b.calls, 0))
  if (benches.length < v.turns || lights.some((l) => l.id.startsWith(PLAIN))) return { calls }
  const of = (kind: string) => lights.filter((l) => l.kind === kind).length
  return { calls, messages: of('user'), models: of('model'), failed: benches.reduce((n, b) => n + b.failed, 0) }
}

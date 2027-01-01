// The one ship from `ship.deck` (344, design 340). Her benches are the newest turns of every place, each from its own row:
// when it ran, what it cost, how many model and tool calls it made. Nodes are read for a turn that runs, and for the bench
// he goes close to; then its lamps and oars take their real lights. Until they do, they are plain: they open nothing, and
// say only what they are. Pure (test/benches.test.ts).
import type { DeckSail, DeckTurn, NodeInfo, PlaceSaid, SessionInfo, ShipDeckResult } from '@protocol'
import { buildModel, rigOf, type Plank, type ShipInput, type ShipModel } from './model.ts'
import type { Port, Sail } from './chart.ts'
import { pennants } from '../lib/pennants.ts'
import { stateWord } from './words.ts'

/** Her own id on the chart: no session has it. */
export const THESEUS = 'theseus'

/** At most this is drawn: her benches and a boat's, and a bench's oars and lamps. Its card says its numbers. */
export const BENCHES_N = 40
export const BOAT_BENCHES_N = 12
const OARS_N = 12
const LAMPS_N = 8
const PORTS_N = 8

const PLAIN = 'row:'
/** A port stays lit this long after the last word there. */
const LIT_MS = 15 * 60_000

/** The plain nodes of one turn's row: who asked, each model call, and each call with its result. */
function plain(t: DeckTurn): NodeInfo[] {
  const node = (i: string, kind: string, text: string, detail: Record<string, unknown> = {}): NodeInfo => ({
    node_id: `${PLAIN}${t.turn_id}:${i}`, kind, session_id: t.session_id, position: 0, at_unix_ms: t.at_ms, turn_id: t.turn_id, text, detail, bytes: 0,
  })
  const lamps = Math.min(LAMPS_N, Math.max(1, t.loops))
  const oars = Math.min(OARS_N, t.calls)
  const out = [node('u', 'user_message', '')]
  for (let l = 0; l < lamps; l++) {
    out.push(node(`m${l}`, 'assistant_message', 'a model call', { model: t.model }))
    for (let c = Math.ceil((oars * l) / lamps); c < Math.ceil((oars * (l + 1)) / lamps); c++) {
      const use = `${PLAIN}${t.turn_id}:${c}`
      out.push(node(`c${c}`, 'tool_call', '', { tool_use_id: use, plan: { summary: 'a call' } }), node(`r${c}`, 'tool_result', '', { tool_use_id: use, status: 'ok' }))
    }
  }
  return out
}

const callId = (n: NodeInfo) => (n.detail as { tool_use_id?: string } | null)?.tool_use_id
const calls = (nodes: NodeInfo[]) => nodes.filter((n) => n.kind === 'tool_call')

/** A turn's real nodes, no more than a bench holds: its first word, its newest model calls, and of its calls those that go on
 *  or failed before the rest. */
function trimmed(nodes: NodeInfo[]): NodeInfo[] {
  const result = new Map(nodes.filter((n) => n.kind === 'tool_result').map((n) => [callId(n), n]))
  const weight = (n: NodeInfo) => { const r = result.get(callId(n)); return !r ? 2 : (r.detail as { is_error?: boolean } | null)?.is_error ? 1 : 0 }
  const keep = new Set<NodeInfo | undefined>([...nodes.filter((n) => n.kind === 'assistant_message').slice(-LAMPS_N), ...nodes.filter((n) => n.kind === 'user_message').slice(0, 1)])
  for (const c of calls(nodes).sort((a, b) => weight(b) - weight(a) || b.position - a.position).slice(0, OARS_N)) keep.add(c).add(result.get(callId(c)))
  return nodes.filter((n) => keep.has(n))
}

/** What is drawn: each vessel's newest benches, the oldest first, under the vessel's own id. */
export function benchNodes(deck: ShipDeckResult, read: Iterable<NodeInfo>): NodeInfo[] {
  const turns = new Map<string, { of: string; at: number; row?: DeckTurn; nodes: NodeInfo[] }>()
  const newest = new Map<string, number>()
  for (const row of deck.turns) {
    turns.set(row.turn_id, { of: row.place ? THESEUS : row.session_id, at: row.at_ms, row, nodes: [] })
    newest.set(row.session_id, Math.max(newest.get(row.session_id) ?? 0, row.at_ms))
  }
  const boats = new Set(deck.boats.map((b) => b.session_id))
  for (const n of read) {
    if (!n.turn_id) continue
    const t = turns.get(n.turn_id)
    if (t) { t.nodes.push(n); continue }
    // No row yet: it runs now, unless it is older than the deck.
    const now = deck.now[n.session_id]
    const of = boats.has(n.session_id) ? n.session_id : now?.startsWith('place:') ? THESEUS : undefined
    if (of && n.at_unix_ms > (newest.get(n.session_id) ?? 0)) turns.set(n.turn_id, { of, at: Infinity, nodes: [n] })
  }
  const vessels = new Map<string, { at: number; nodes: NodeInfo[] }[]>()
  for (const t of turns.values()) {
    // Read in part, a turn is told by its row.
    const nodes = !t.row || (t.nodes.length && calls(t.nodes).length >= t.row.calls) ? trimmed(t.nodes) : plain(t.row)
    vessels.set(t.of, [...(vessels.get(t.of) ?? []), { at: t.at, nodes }])
  }
  let position = 0
  return [...vessels].flatMap(([of, all]) => all.sort((a, b) => a.at - b.at).slice(of === THESEUS ? -BENCHES_N : -BOAT_BENCHES_N)
    .flatMap((t) => t.nodes.map((n) => ({ ...n, session_id: of, position: ++position }))))
}

export type Span = 'out' | 'day' | 'week'
/** How many boats each span holds, as the daemon counts them: its buttons, its title and its chart say the same. */
export const spanCounts = (d: ShipDeckResult): Record<Span, number> => ({ out: d.out, day: d.out + d.back_day, week: d.out + d.back_week })

export interface Deck {
  deck: ShipDeckResult
  said: PlaceSaid[]
  planks: Plank[]
  read: Iterable<NodeInfo>
  span: Span
  /** Her turns and dollars of today, as the daemon adds them up; absent until it has. */
  today?: { turns: number; usd: number }
  /** A session as it was at the time machine's moment. */
  then?: (id: string) => SessionInfo | undefined
}

/** The places, the one spoken in last first. */
export function portsOf({ deck, said }: Pick<Deck, 'deck' | 'said'>, now: number): Port[] {
  const talks = new Set(Object.values(deck.now))
  const ports = new Map<string, Port>()
  for (const p of said) ports.set(p.place, { key: p.place, name: p.name, at: p.at_ms, yours: p.yours, line: p.line, session: p.session, lit: false })
  for (const t of deck.turns) {
    const p = t.place === undefined ? undefined : ports.get(t.place)
    if (p) p.at = Math.max(p.at, t.at_ms)
    else if (t.place) ports.set(t.place, { key: t.place, name: deck.places[t.place] ?? t.place, at: t.at_ms, session: t.session_id, lit: false })
  }
  const colour = pennants(said.map((p) => p.place))
  for (const p of ports.values()) Object.assign(p, { colour: colour(p.key), lit: talks.has(`place:${p.key}`) || now - p.at < LIT_MS })
  return [...ports.values()].sort((a, b) => b.at - a.at).slice(0, PORTS_N)
}

/** A boat further out, before the chart gives it its place. */
function sailOf(s: DeckSail): Sail {
  const { word, tone } = stateWord({ kind: 'task', rig: rigOf(s.state, undefined, 0), state: s.state, sentBack: s.sent_back })
  return { id: s.session_id, title: s.title, at: s.at_ms, out: s.out, word, tone, x: 0, z: 0, size: 1 }
}

/** The chart's model: one ship, her boats and her ports. `input` is what is known beside the deck. */
export function shipModel(d: Deck, input: Omit<ShipInput, 'sessions' | 'nodes' | 'ports' | 'planks' | 'boats'>): ShipModel {
  const { deck } = d
  const info = new Map(deck.sessions.map((s) => [s.session_id, d.then?.(s.session_id) ?? s]))
  // The daemon tells them in order, those out first and then the newest back, so a span is the first so many.
  const held = spanCounts(deck)[d.span]
  const boats = deck.boats.slice(0, held)
  const sails = deck.far.slice(0, Math.max(0, held - deck.boats.length)).map(sailOf)
  const isBoat = new Set(deck.boats.map((b) => b.session_id))
  const hers = [...info.values()].filter((s) => !isBoat.has(s.session_id))
  const talks = (key: (k: string) => boolean) => Object.keys(deck.now).filter((s) => key(deck.now[s]))
  const aboard = talks((k) => k.startsWith('place:'))
  const last = hers.reduce<SessionInfo | undefined>((a, s) => (!a || s.last_active_ms > a.last_active_ms ? s : a), undefined)
  const sessions: SessionInfo[] = !last ? [] : [{
    ...last, session_id: THESEUS, kind: 'conversation', title: 'Theseus', label: null, execution_id: undefined, limit_usd: undefined, parent_session_id: undefined,
    retired: undefined, superseded_by: undefined, supersedes: undefined, title_was: undefined, state: 'live',
    created_at_unix_ms: 0, turns: d.today?.turns ?? 0, cost_usd: d.today?.usd ?? 0, tool_calls: 0,
    execution_state: aboard.length ? 'running' : 'waiting', pending_confirms: hers.reduce((n, s) => n + s.pending_confirms, 0),
    attention: hers.map((s) => s.attention).find((a) => a?.level === 'needs_you') ?? hers.map((s) => s.attention).find((a) => a?.level === 'working'),
  }]
  for (const b of boats) {
    const s = info.get(b.session_id)
    if (s) sessions.push({ ...s, kind: 'task', state: 'live', parent_session_id: last ? THESEUS : undefined })
  }
  const active = new Map(input.active)
  const running = aboard.map((s) => active.get(s)).find(Boolean)
  if (running) active.set(THESEUS, running)
  const m = buildModel({
    ...input, active, sessions, nodes: benchNodes(deck, d.read), ports: portsOf(d, input.now), planks: d.planks, sails,
    boats: new Map(boats.map((b) => [b.session_id, { out: b.out, project: b.project, sentBack: b.sent_back }])),
  })
  tell(m, deck, new Map([...d.read].map((n) => [n.turn_id, n.session_id])))
  // What runs in a place runs aboard her, and a helper where it helps.
  for (const s of hers) m.byId.set(s.session_id, 0)
  for (const [hand, boat] of Object.entries(deck.hands)) { const i = m.byId.get(boat); if (i !== undefined && !m.byId.has(hand)) m.byId.set(hand, i) }
  for (const v of m.vessels) v.talks = v.id === THESEUS ? aboard : talks((k) => k === `work:${v.id}`)
  m.names = new Map(deck.turns.flatMap((t) => (t.place ? [[t.session_id, deck.places[t.place] ?? t.place]] : [])))
  for (const s of aboard) { const at = deck.now[s].slice(6); m.names.set(s, deck.places[at] ?? at) }
  // A boat that is back is no longer on her line.
  m.tethers = m.tethers.filter((t) => m.vessels[t.to].out)
  return m
}

/** Each bench told by its row, whose numbers may be more than is drawn, and numbered as the daemon counts its vessel's
 *  turns; and what is drawn from a row says so. */
function tell(m: ShipModel, deck: ShipDeckResult, sessionOf: Map<string | undefined, string>): void {
  const by = new Map(deck.turns.map((t) => [t.turn_id, t]))
  for (const l of m.lights) l.plain = l.id.startsWith(PLAIN)
  for (const v of m.vessels) {
    const ended = v.benches.filter((b) => by.has(m.benches[b].turnId)).length
    v.benches.forEach((bi, i) => {
      const b = m.benches[bi]
      const t = by.get(b.turnId)
      b.n = v.turns - ended + i + 1
      if (!t) {
        b.session = sessionOf.get(b.turnId)
        b.place = deck.now[b.session ?? '']?.replace(/^place:|^work:.*/, '') || undefined
        b.running = true
        return
      }
      Object.assign(b, { session: t.session_id, place: t.place, models: t.loops, calls: t.calls, cost: t.usd, at: t.at_ms - t.ms, end: t.at_ms, failed: Math.max(b.failed, t.failed ? 1 : 0), model: t.model ?? b.model })
    })
  }
}

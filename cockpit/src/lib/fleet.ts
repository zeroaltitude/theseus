// The fleet's decks, its words, and the tree of who launched whom (343), from the daemon's `fleet.list`. Pure: `npm test`.
import type { FleetDeck, FleetHand, FleetRow, FleetState } from '../protocol.gen/index.ts'
import type { Tone } from './taxonomy.ts'

/** The decks in the page's order, and the chips over them. */
export const DECKS: readonly FleetDeck[] = ['ship', 'out', 'back', 'older', 'port', 'before']
export const SHOWS = ['out', 'asks', 'back', 'port', 'older'] as const
export type Show = (typeof SHOWS)[number]
export const SHOW_WORD: Record<Show, string> = { out: 'out now', asks: 'asks you', back: 'back in 7 days', port: 'ports', older: 'older boats' }

export const STANDS: Record<FleetState, [word: string, tone: Tone]> = {
  asks: ['asks you', 'wait'], working: ['working', 'live'], waiting: ['waiting', 'idle'], out: ['out', 'live'], reported: ['reported', 'ok'],
  failed: ['failed', 'fault'], stopped: ['stopped', 'idle'], talking: ['talking', 'live'], quiet: ['quiet', 'idle'], over: ['over', 'idle'],
}

/** How many boats that are back stand there before the rest is a press. */
export const BACK_FIRST = 5

export type Key = 'state' | 'name' | 'turns' | 'tools' | 'tokens_in' | 'tokens_out' | 'cache' | 'usd' | 'at_ms'
export interface Sort { k: Key; desc: boolean }
const of = (r: FleetRow, k: Key): number | string => (k === 'state' ? STANDS[r.state][0] : k === 'name' ? r.name.toLowerCase() : k === 'cache' ? r.cached / Math.max(1, r.tokens_in) : r[k])

export const counted = (rows: readonly FleetRow[], older: number): Record<Show, number> => {
  const n = (on: (r: FleetRow) => boolean) => rows.filter(on).length
  return { out: n((r) => r.deck === 'out'), asks: n((r) => r.state === 'asks'), back: n((r) => r.deck === 'back'), port: n((r) => r.deck === 'port'), older }
}

export interface Deck { deck: FleetDeck; rows: FleetRow[]; n: number; usd: number }

/** What is drawn: each deck with its rows sorted, its count and its sum over all of them, and no empty one. */
export function decksOf(rows: readonly FleetRow[], { show, q, sort }: { show: Show | null; q: string; sort: Sort }): Deck[] {
  const needle = q.trim().toLowerCase()
  const on = rows.filter((r) => (show === 'asks' ? r.state === 'asks' : show ? r.deck === show : needle || r.deck !== 'older') && `${r.name} ${r.line}`.toLowerCase().includes(needle))
  return DECKS.flatMap((deck) => {
    const its = on.filter((r) => r.deck === deck)
    if (!its.length) return []
    // What waits for him stands first, until he sorts by something himself.
    const asks = (r: FleetRow) => Number(sort.k === 'at_ms' && r.state === 'asks')
    const sorted = its.sort((a, b) => {
      const [x, y] = [of(a, sort.k), of(b, sort.k)]
      return asks(b) - asks(a) || (x < y ? -1 : x > y ? 1 : 0) * (sort.desc ? -1 : 1)
    })
    return [{ deck, n: its.length, usd: its.reduce((a, r) => a + r.usd, 0), rows: deck === 'back' && !show && !needle ? sorted.slice(0, BACK_FIRST) : sorted }]
  })
}

export const headWords = ({ deck, n }: Deck): [head: string, sub: string] => {
  const many = (one: string) => `${n} ${one}${n === 1 ? '' : 's'}`
  switch (deck) {
    case 'ship': return ['The ship', 'one stream, whatever the place']
    case 'out': return ['Boats out', many('task')]
    case 'back': return ['Back in the last 7 days', many('task')]
    case 'older': return ['Older boats', many('task')]
    case 'port': return ['Ports', many('place')]
    case 'before': return ['Before', 'one line each, for the sums']
  }
}

// ---------------------------------------------------------------- who launched whom

/** One of the tree: the ship, a boat or a hand. Its id is what opens it: a row's key, or a hand's session. */
export interface Leaf extends Pick<FleetRow, 'name' | 'state' | 'turns' | 'tools' | 'usd' | 'limit_usd' | 'left_usd'> { id: string; under?: string; x: number; y: number }
const W = 260, H = 86

/** The ship, the boats on the page to her right, and each one's hands to the right of what started them: a boat stands
 *  halfway down its hands. The order is the list's. */
export function treeOf(rows: readonly FleetRow[]): Leaf[] {
  const ship = rows.find((r) => r.deck === 'ship')
  const all: Leaf[] = ship ? [{ ...ship, id: ship.key, x: 0, y: 0 }] : []
  for (const b of rows.filter((r) => r.part === 'work' && r.deck !== 'before')) {
    const hands = b.hands ?? []
    all.push({ ...b, id: b.key, under: ship?.key, x: 0, y: 0 })
    // What no other hand started hangs under the boat.
    for (const h of hands) all.push({ ...h, id: h.session, under: hands.some((o) => o.session === h.under) ? h.under : b.key, x: 0, y: 0 })
  }
  let line = 0
  const put = (l: Leaf, depth: number) => {
    const its = all.filter((x) => x.under === l.id)
    for (const x of its) put(x, depth + 1)
    l.x = depth * W
    l.y = its.length ? (its[0].y + its[its.length - 1].y) / 2 : line++ * H
  }
  for (const l of all.filter((x) => !x.under)) put(l, 0)
  return all
}

/** What `?open=` names: a row by its key or its session, or a hand, with the session to read. One session can speak in two
 *  places, so a port is never told by its session. */
export function openedOf(rows: readonly FleetRow[], open: string): { row?: FleetRow; hand?: FleetHand; sid?: string } {
  const row = rows.find((r) => r.key === open) ?? rows.find((r) => r.part === 'work' && r.open === open)
  if (row) return { row, sid: row.open }
  const over = rows.find((r) => r.hands?.some((h) => h.session === open))
  return { row: over, hand: over?.hands?.find((h) => h.session === open), sid: /ses_\w+$/.exec(open)?.[0] }
}

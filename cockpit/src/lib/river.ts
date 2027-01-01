// The money river's arithmetic (342): the daemon says what every dollar was for (`ledger.spend` by `part`: a place, work
// or upkeep, each name with its models), and this splits it by token kind and says what is drawn. The daemon's sums are
// the record, so what leaves the three parts is what reaches the sea.
import type { SpendGroup } from '@protocol'
import { split, type Price } from './money.ts'
import { OTHER, TOKEN_KINDS } from './viz.ts'

/** The parts in the order they are always shown. */
export const PARTS = ['place', 'work', 'upkeep'] as const
export type PartKey = (typeof PARTS)[number]
export const PART_WORD: Record<PartKey, string> = { place: 'Places', work: 'Work', upkeep: 'Upkeep' }
export const PART_TIP: Record<PartKey, string> = { place: 'where somebody talks with him', work: 'his tasks and routines', upkeep: 'what he does to stay himself' }

export const WHAT: Record<PartKey, string> = { place: 'a place', work: 'work', upkeep: 'his upkeep' }
/** A group's name where no heading says its part: of the small ones together, whose they are. */
export const nameIn = (groups: ReadonlyMap<string, SpendGroup>, key: string) => { const g = groups.get(key); return g?.folded ? `${g.label}, ${WHAT[g.part as PartKey]}` : g?.label ?? key }

/** The token kinds, and the dollars whose record has no tokens: speech, and some of upkeep. */
export const KINDS = [...TOKEN_KINDS, { key: 'uncounted', word: 'no token count', color: OTHER }] as const
export type Kind = (typeof KINDS)[number]['key']
export type Measure = 'dollars' | 'tokens'

/** One name's dollars and tokens of one kind on one model. */
export interface Share { key: string; model: string; kind: Kind; usd: number; tokens: number }

export const partOf = (key: string) => key.slice(0, key.indexOf(':')) as PartKey
const BEFORE = 'work:self-before'
const REST: Record<PartKey, [string, string]> = { place: ['quieter place', 'quieter places'], work: ['smaller task', 'smaller tasks'], upkeep: ['smaller cost', 'smaller costs'] }

/** Each flow by token kind: the catalog's rates say how its dollars share out, scaled to what was paid; a model with no
 *  price shares them by tokens. */
export function sharesOf(groups: readonly SpendGroup[], prices: ReadonlyMap<string, Price>): Share[] {
  return groups.flatMap((g) => (g.flows ?? []).flatMap((f) => {
    const u = f.usage
    const w1h = Math.min(u.cache_creation_1h_input_tokens ?? 0, u.cache_creation_input_tokens)
    const tokens: Record<Kind, number> = { input: u.input_tokens, cacheRead: u.cache_read_input_tokens, cacheWrite: u.cache_creation_input_tokens - w1h, cacheWrite1h: w1h, output: u.output_tokens, uncounted: 0 }
    const sum = (of: Record<Kind, number>) => KINDS.reduce((a, k) => a + of[k.key], 0)
    const priced = { ...split(f, prices.get(f.model)), uncounted: 0 }
    const by = [priced, tokens, { ...tokens, uncounted: 1 }].find((x) => sum(x) > 0)!
    return KINDS.map((k) => ({ key: g.key, model: f.model, kind: k.key, usd: (f.usd * by[k.key]) / sum(by), tokens: tokens[k.key] }))
  }))
}

/** `values` in cents that add up to `total`'s own, so that a person who adds the three gets the sum that stands there. */
export function toTheCent(values: readonly number[], total: number): number[] {
  const cents = values.map((v) => Math.floor(v * 100 + 1e-6))
  let left = Math.round(total * 100) - cents.reduce((a, b) => a + b, 0)
  const most = values.map((v, i) => [v * 100 - cents[i], i]).sort((a, b) => b[0] - a[0])
  for (const [, i] of most) if (left > 0) { cents[i]++; left-- }
  return cents.map((c) => c / 100)
}

/** What is drawn: `links` by `from\u0000to`, and each node's words and value. A node is `p:` a part, `s:` a name, `m:` a
 *  model, `k:` a token kind, or the sea. */
export interface Drawn { links: Map<string, number>; word: Map<string, string>; value: Map<string, number> }

/** A part shows its three costliest names, and more from a hundredth of the river, at most nine; then its rest as one, and
 *  the old loop last. `narrow` leaves the names and the kinds out. */
export function drawn(groups: readonly SpendGroup[], shares: readonly Share[], measure: Measure, narrow = false): Drawn {
  const of = (s: Share) => (measure === 'dollars' ? s.usd : s.tokens)
  const sum = new Map<string, number>()
  for (const s of shares) sum.set(s.key, (sum.get(s.key) ?? 0) + of(s))
  const all = [...sum.values()].reduce((a, b) => a + b, 0)
  const names = groups.filter((g) => (sum.get(g.key) ?? 0) > 0).sort((a, b) => PARTS.indexOf(partOf(a.key)) - PARTS.indexOf(partOf(b.key)) || sum.get(b.key)! - sum.get(a.key)!)
  const word = new Map<string, string>([['sea', 'the sea'], ...PARTS.map((p) => [`p:${p}`, PART_WORD[p]] as const), ...KINDS.map((k) => [`k:${k.key}`, k.word] as const)])
  const node = new Map<string, string>()
  const seen = { place: 0, work: 0, upkeep: 0 }, rest = { place: 0, work: 0, upkeep: 0 }
  for (const g of names) {
    const p = partOf(g.key)
    const shown = g.key === BEFORE || (!g.folded && (seen[p] < 3 || (seen[p] < 9 && sum.get(g.key)! >= all * 0.01)))
    if (!shown) rest[p] += g.folded ?? 1
    else if (g.key !== BEFORE) seen[p]++
    node.set(g.key, shown ? `s:${g.key}` : `s:${p}:rest`)
    word.set(node.get(g.key)!, shown ? g.label : `${rest[p]} ${REST[p][rest[p] === 1 ? 0 : 1]}`)
  }
  const late = (g: SpendGroup) => (g.key === BEFORE ? 2 : node.get(g.key)!.endsWith(':rest') ? 1 : 0)
  const links = new Map<string, number>(), value = new Map<string, number>()
  for (const p of PARTS) for (const g of names.filter((n) => partOf(n.key) === p).sort((a, b) => late(a) - late(b))) for (const s of shares) {
    const x = of(s)
    if (s.key !== g.key || x <= 0) continue
    const way = narrow ? [`p:${p}`, `m:${s.model}`, 'sea'] : [`p:${p}`, node.get(g.key)!, `m:${s.model}`, `k:${s.kind}`, 'sea']
    way.forEach((n, i) => {
      value.set(n, (value.get(n) ?? 0) + x)
      if (i) links.set(`${way[i - 1]}\u0000${n}`, (links.get(`${way[i - 1]}\u0000${n}`) ?? 0) + x)
    })
  }
  return { links, word, value }
}

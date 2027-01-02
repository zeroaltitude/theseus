// The money river (theseus-logs, round two; what it was for, 342): where every dollar went, as a river. From the three
// parts (the places, his work, his upkeep) and their names, through the models they ran on, into the token kinds they
// bought, out to the sea: the dollars spent. Beside it, the spend's pace on a brass dial, every budget against its limit
// with the calls in flight held as pools, and what the cache saved.
//
// The river is the daemon's one sum (`ledger.spend` by `part`), never the rows in the page, so it is whole from the first
// second; `lib/river.ts` splits it. The pace is the ledger's own rows. The range ends at the time machine's moment when it
// is set, so the river shows the money as it stood then.
import { useDeferredValue, useEffect, useMemo } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { keepPreviousData } from '@tanstack/react-query'
import { Coins, Landmark, PiggyBank, Timer, Waves } from 'lucide-react'
import type { ActionInfo, CatalogList, LedgerSpendResult, SpendGroup } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { useSettled, useTick } from '@/lib/hooks'
import { backTo, DAY_MS, useKindRows } from '@/lib/history'
import { useWorld } from '@/lib/world'
import { CALL_ROWS, providerCalls, type ProviderCall } from '@/lib/derive'
import { pricing, split } from '@/lib/money'
import { KINDS, PARTS, PART_TIP, PART_WORD, drawn, partOf, sharesOf, toTheCent, type Measure, type PartKey, type Share } from '@/lib/river'
import type { EChartsOption } from '@/lib/chart'
import { clock, pct, stamp, tokens, usd } from '@/lib/format'
import { CHROME, FONTS, OTHER, TIP_FRAME, slots, slotColor } from '@/lib/viz'
import { tip } from '@/lib/viztip'
import { useWidth } from '@/lib/chartview'
import { Echart } from '@/components/Echart'
import { ChartPanel, StatTile, TipArea, TipBody, TipTarget, type LegendItem, type TableSpec } from '@/components/ChartPanel'
import { Segmented } from '@/components/ui'
import { BudgetQuestions, Budgets } from '@/components/Budgets'
import { Dial, Engraved, Needle, Ticks, arc, polar } from '@/ship/instruments'

const C = CHROME.dark
/** The sea: the dollars spent, the theme's gold. */
const SEA = '#d6a548'
/** The old page's and the new one's phone: the parts, the models and the sea alone. */
const NARROW = 900

const RANGES = ['1h', '6h', '1d', '7d', 'all'] as const
type Range = (typeof RANGES)[number]
const RANGE_MS: Record<Range, number> = { '1h': 3_600_000, '6h': 21_600_000, '1d': 86_400_000, '7d': 604_800_000, all: Infinity }
const MEASURES = ['dollars', 'tokens'] as const

export default function Money() {
  const nav = useNavigate()
  const tick = useTick(10_000)
  // Deferred: the river lays itself out again for each moment, and a scrub's needle never waits for it.
  const world = useDeferredValue(useWorld())
  const end = world?.t ?? tick
  const { data: cat } = useRpc<CatalogList>('catalog.list', undefined, 60_000)
  const { data: al } = useRpc<{ actions: ActionInfo[] }>('action.list', { n: 500 }, 3000)
  // The river's range, measure, part, and table live in the address (?range=1h&measure=tokens&part=work&table=river).
  const [params, setParams] = useSearchParams()
  const range: Range = (RANGES as readonly string[]).includes(params.get('range') ?? '') ? (params.get('range') as Range) : 'all'
  // A day of calls, whatever the range: the pace and the budgets' burn are of the last hours, and the river is the daemon's sum.
  const { rows } = useKindRows(CALL_ROWS, DAY_MS + (world ? backTo(world.t) : 0))
  const measure: Measure = params.get('measure') === 'tokens' ? 'tokens' : 'dollars'
  const only = PARTS.find((p) => p === params.get('part'))
  const puts = (all: Record<string, string | null>) => setParams((p) => { for (const [k, v] of Object.entries(all)) if (v) p.set(k, v); else p.delete(k); return p }, { replace: true })
  const put = (k: string, v: string | null) => puts({ [k]: v })
  const setRange = (r: Range) => put('range', r === 'all' ? null : r)
  const setMeasure = (m: Measure) => put('measure', m === 'dollars' ? null : m)
  // An address from before the chart method said `table=1` for the river's table: it still opens it.
  useEffect(() => { if (params.get('table') === '1') put('table', 'river') })
  const prices = useMemo(() => pricing(cat), [cat])

  const calls = useMemo(() => providerCalls(rows), [rows])
  // A scrub asks when the needle rests, never at every step.
  const until = useSettled(world?.t)
  const start = range === 'all' ? undefined : Math.floor(((until ?? tick) - RANGE_MS[range]) / 60_000) * 60_000
  const { data: spend } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', since_ms: start, until_ms: until, limit: 200 }, 15_000, { placeholderData: keepPreviousData })
  const groups = useMemo(() => spend?.groups ?? [], [spend])
  const shares = useMemo(() => sharesOf(groups, prices), [groups, prices])
  const inRiver = useMemo(() => shares.filter((s) => !only || partOf(s.key) === only), [shares, only])
  // A model's colour is its slot, in the order the record first names it: Economics' colours.
  const modelSlot = useMemo(() => slots([...calls, ...shares].map((c) => c.model)).slot, [calls, shares])
  const spent = (spend?.total_usd ?? 0) + (spend?.beside_usd ?? 0)
  const totals = useMemo(() => ({
    saved: groups.flatMap((g) => g.flows ?? []).reduce((a, f) => a + split(f, prices.get(f.model)).saved, 0),
    tok: shares.reduce((a, s) => a + s.tokens, 0),
  }), [groups, shares, prices])
  const reading = !spend || spend.building
  const counting = !reading && spend.beside_usd === undefined
  // The pace: dollars an hour over the 15 minutes before the range's end.
  const pace = useMemo(() => {
    let last15 = 0, lastHour = 0
    for (const c of calls) {
      if (c.at > end || c.at <= end - 3_600_000) continue
      lastHour += c.cost
      if (c.at > end - 900_000) last15 += c.cost
    }
    return { perHour: last15 * 4, lastHour }
  }, [calls, end])

  const reservedBy = useMemo(() => {
    if (world) return world.reserved
    const m = new Map<string, number>()
    for (const a of al?.actions ?? []) if (!a.settled_at_ms && a.reserved_usd > 0) m.set(a.execution_id, (m.get(a.execution_id) ?? 0) + a.reserved_usd)
    return m
  }, [world, al])
  const held = [...reservedBy.values()].reduce((a, b) => a + b, 0)
  const callsHeld = world ? world.actions.filter((a) => !a.settled_at_ms && a.reserved_usd > 0).length : (al?.actions ?? []).filter((a) => !a.settled_at_ms && a.reserved_usd > 0).length

  return (
    <div className="flex flex-col gap-3">
      {/* A budget question waiting at its limit comes first, above the river, while it waits (theseus-v6vc). */}
      <BudgetQuestions past={world ? world.t : null} />
      <div className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-5">
        <StatTile label={`Spent · ${range === 'all' ? 'all time' : `last ${range}`}`} icon={<Coins size={12} />} value={spent} format={(n) => (reading ? '—' : usd(n))} tone="money"
          hint={reading ? 'reading the ledger…' : `${spend.turns} turns${counting ? '; upkeep is still being counted' : ' and his upkeep'}${spend.at_most_usd ? `; ${usd(spend.at_most_usd)} of it may have cost less: calls that a restart cut off` : ''}${world ? ` · as of ${stamp(end)}` : ''}`} />
        <StatTile label="Saved by the cache" icon={<PiggyBank size={12} />} value={totals.saved} format={(n) => usd(n)} tone="ok"
          hint={spent + totals.saved > 0 ? `${pct(totals.saved / (spent + totals.saved))} off the uncached price` : 'no cache reads in range'} />
        <StatTile label="Pace · dollars an hour" icon={<Timer size={12} />} value={pace.perHour} format={(n) => usd(n)} tone="live"
          hint={`over the 15 minutes before ${world ? stamp(end) : 'now'} · ${usd(pace.lastHour)} in the last hour`} />
        <StatTile label="Held by calls in flight" icon={<Landmark size={12} />} value={held} format={(n) => usd(n)} tone={held > 0 ? 'wait' : undefined}
          hint={callsHeld ? `${callsHeld} call${callsHeld === 1 ? '' : 's'} reserved and not settled` : 'nothing reserved now'} />
        <StatTile label="Tokens in range" icon={<Waves size={12} />} value={totals.tok} format={tokens} tone="model"
          hint="of every model, his upkeep's too" />
      </div>

      <div className="grid grid-cols-1 gap-3 2xl:grid-cols-[1fr_360px]">
        <ChartPanel id="river" help="money.river" title={<>The money river · what it was for → models → token kinds → the sea</>} icon={<Waves size={13} />} height={560}
          actions={<>
            <Segmented value={measure} options={MEASURES} onChange={setMeasure} />
            <Segmented value={range} options={RANGES} onChange={setRange} />
          </>}
          legend={RIVER_LEGEND} table={riverTable(groups, inRiver, measure)}
          empty={inRiver.length ? undefined : spend && !spend.building ? 'nothing was spent in this range' : 'reading the ledger…'}>
          <River groups={groups} shares={inRiver} measure={measure} slot={modelSlot} onOpen={(sid) => nav(`/session/${sid}`)}
            onPart={(p, narrow) => puts({ part: p === only ? null : p, ...(narrow ? { table: 'river' } : {}) })} />
        </ChartPanel>
        <ChartPanel id="pace" help="money.pace" title="The pace" icon={<Timer size={13} />} height={560} table={lastHourTable(calls, end)}>
          <div className="speed-wall flex h-full flex-col items-center justify-center gap-2 px-3 py-4">
            <PaceDial perHour={pace.perHour} />
            <div className="max-w-[34ch] text-center text-[12px] leading-snug text-ink-dim">
              {usd(pace.perHour)} an hour, from the model calls of the 15 minutes before {world ? stamp(end) : 'now'}; {usd(pace.lastHour)} in the last hour
            </div>
            <LastHour calls={calls} end={end} now={!world} />
          </div>
        </ChartPanel>
      </div>

      <Budgets rows={rows} past={world ? world.t : null} />
    </div>
  )
}

const fmt = (measure: Measure, x: number) => (measure === 'dollars' ? usd(x) : `${tokens(x)} tokens`)

/** The river's key: the token kinds, and the sea. */
const RIVER_LEGEND: LegendItem[] = [
  ...KINDS.map((k) => ({ key: k.key, label: k.word, color: k.color, mark: 'rect' as const })),
  { key: 'sea', label: 'the sea: the dollars spent', color: SEA, mark: 'rect' },
]

/** The river after the chart method: what it was for in the de-emphasis gray, each model in its slot (Economics' colours),
 *  the token kinds in theirs, the sea in the theme's gold; every name in the ink, in the sans. The order is fixed: the three
 *  parts, and each one's names the costliest first. A model or a kind too thin to hold its name keeps it in the tip and the table. */
function River({ groups, shares, measure, slot, onOpen, onPart }: { groups: SpendGroup[]; shares: Share[]; measure: Measure; slot: Map<string, number>; onOpen: (sid: string) => void; onPart: (p: PartKey, narrow: boolean) => void }) {
  const [ref, width] = useWidth<HTMLDivElement>()
  const narrow = width > 0 && width < NARROW
  const opens = useMemo(() => new Map(groups.map((g) => [`s:${g.key}`, g.open])), [groups])
  const option = useMemo<EChartsOption>(() => {
    const d = drawn(groups, shares, measure, narrow)
    const at = (n: string) => d.value.get(n) ?? 0
    const total = at('sea')
    const cents = measure === 'dollars' ? toTheCent(PARTS.map((p) => at(`p:${p}`)), total) : PARTS.map((p) => at(`p:${p}`))
    const word = (n: string) => d.word.get(n) ?? n.slice(2)
    const col = (n: string) => (n === 'sea' ? 4 : 'psmk'.indexOf(n[0]))
    const label = (n: string) => (n === 'sea' ? `the sea · ${fmt(measure, total)}` : col(n) === 0 ? `${word(n)} · ${fmt(measure, cents[PARTS.indexOf(n.slice(2) as PartKey)])}` : word(n))
    const color = (n: string) => (n === 'sea' ? SEA : col(n) === 3 ? KINDS.find((k) => `k:${k.key}` === n)!.color : col(n) === 2 ? slotColor(slot, n.slice(2)) : OTHER)
    // A name's words stop before the next column.
    const room = Math.max(90, ((width || 1200) - 150) / 4 - 24)
    const share = (v: number) => (total > 0 ? `${pct(v / total, 1)} of the sea` : '')
    return {
      tooltip: {
        ...TIP_FRAME, trigger: 'item',
        formatter: (p: any) => {
          if (p.dataType === 'edge') {
            return tip(`${word(p.data.source)} → ${word(p.data.target)}`, [{ value: fmt(measure, p.data.value), label: 'along this stream', color: p.data.lineStyle?.color, mark: 'line' }], share(p.data.value))
          }
          const n: string = p.name
          const kind = ['', PART_WORD[partOf(n.slice(2))] ?? '', 'a model', 'a token kind', 'the sea'][col(n)] || PART_TIP[n.slice(2) as PartKey]
          return tip(kind, [{ value: fmt(measure, at(n)), label: word(n), color: color(n), mark: 'rect' }], `${share(at(n))}${opens.get(n) ? ' · a click opens it' : col(n) === 0 ? ' · a click shows it alone, or all again' : ''}`)
        },
      },
      series: [{
        type: 'sankey',
        left: 8, right: narrow ? 8 : 150, top: 10, bottom: 10,
        nodeWidth: 12, nodeGap: 13, nodeAlign: 'justify', layoutIterations: 0, draggable: false,
        emphasis: { focus: 'adjacency' },
        data: [...d.value.keys()].map((n) => ({
          name: n, depth: narrow ? [0, 1, 1, 2, 2][col(n)] : col(n),
          itemStyle: { color: color(n), borderColor: C.surface, borderWidth: 1 },
          label: {
            // The gap between two names holds the thinnest one's words.
            show: n === 'sea' || col(n) <= 1 || at(n) >= total * 0.012, ...(narrow && n === 'sea' ? { position: 'left' as const } : {}),
            formatter: () => label(n), color: [0, 3, 4].includes(col(n)) ? C.text : C.secondary,
            fontFamily: FONTS.sans, fontSize: n === 'sea' ? 13 : col(n) === 0 ? 12 : 11, fontWeight: [0, 3, 4].includes(col(n)) ? 600 : 400,
            ...(col(n) === 1 ? { width: room, overflow: 'truncate' as const, ellipsis: '…' } : {}),
          },
        })),
        links: [...d.links.entries()].map(([k, value]) => {
          const [source, target] = k.split('\u0000')
          // Into the kinds and out to the sea, each stream wears its kind; into a model, the model's colour.
          const own = target === 'sea' ? source : target
          return { source, target, value, lineStyle: { color: color(own), opacity: col(own) === 3 ? 0.42 : col(own) === 1 ? 0.22 : 0.3, curveness: 0.5 } }
        }),
      }],
    }
  }, [groups, shares, measure, slot, width, narrow, opens])
  const pick = (p: any) => {
    const n: string = p?.dataType === 'node' ? String(p.name) : ''
    const sid = opens.get(n)
    if (sid) onOpen(sid)
    else if (n.startsWith('p:')) onPart(n.slice(2) as PartKey, narrow)
  }
  return <div ref={ref} className="h-full w-full"><Echart option={option} onClick={pick} /></div>
}

/** The same streams as a table: each name's spend (or tokens) by kind, and its total, in the parts' order. */
function riverTable(groups: SpendGroup[], shares: Share[], measure: Measure): TableSpec<[SpendGroup, Record<string, number>]> {
  type R = [SpendGroup, Record<string, number>]
  const rows = groups.map((g): R => {
    const r: Record<string, number> = { total: 0 }
    for (const s of shares) if (s.key === g.key) { const x = measure === 'dollars' ? s.usd : s.tokens; r[s.kind] = (r[s.kind] ?? 0) + x; r.total += x }
    return [g, r]
  })
  return {
    caption: `what the ${measure} were for, by token kind, the costliest first in each part`, rows: rows.filter((r) => r[1].total > 0), rowKey: (r: R) => r[0].key,
    columns: [
      { key: 'name', label: 'what it was for', cell: (r: R) => r[0].label, title: (r: R) => r[0].label },
      { key: 'part', label: 'part', cell: (r: R) => PART_WORD[partOf(r[0].key)] },
      ...KINDS.map((k) => ({ key: k.key, label: k.word, num: true, cell: (r: R) => (r[1][k.key] ? fmt(measure, r[1][k.key]) : '—') })),
      { key: 'total', label: 'total', num: true, cell: (r: R) => fmt(measure, r[1].total) },
    ],
  }
}

/** The last hour's twelve five-minute bins, oldest first. */
function lastHourBins(calls: ProviderCall[], end: number): number[] {
  const b = new Array<number>(12).fill(0)
  for (const c of calls) if (c.at <= end && c.at > end - 3_600_000) b[Math.min(11, Math.floor((c.at - (end - 3_600_000)) / 300_000))] += c.cost
  return b
}

function lastHourTable(calls: ProviderCall[], end: number): TableSpec<number> {
  const bins = lastHourBins(calls, end)
  const hm = (t: number) => clock(t).slice(0, 5)
  return {
    caption: 'the last hour\'s spend, five minutes a row, the newest first', rows: bins.map((_, i) => i).reverse(), rowKey: (i: number) => String(i),
    columns: [
      { key: 'from', label: 'from', cell: (i: number) => hm(end - 3_600_000 + i * 300_000) },
      { key: 'to', label: 'to', cell: (i: number) => hm(end - 3_600_000 + (i + 1) * 300_000) },
      { key: 'spent', label: 'spent', num: true, cell: (i: number) => usd(bins[i]) },
    ],
  }
}

/** The last hour's spend, five minutes a column, in the sea's gold: the pace's own history, each column's dollars on
 *  hover and focus. */
function LastHour({ calls, end, now }: { calls: ProviderCall[]; end: number; now: boolean }) {
  const bins = useMemo(() => lastHourBins(calls, end), [calls, end])
  const max = Math.max(...bins)
  const hm = (t: number) => clock(t).slice(0, 5)
  return (
    <TipArea className="mt-1 w-full px-2">
      <div className="mb-1.5 text-center text-[11px] text-ink-faint">the last hour, five minutes a column</div>
      <div className="flex h-16 items-end gap-[2px]" role="group" aria-label="the last hour's spend, five minutes a column">
        {bins.map((v, i) => {
          const from = end - 3_600_000 + i * 300_000
          return (
            <TipTarget key={i} className="viz-mark flex h-full flex-1 items-end" label={`${hm(from)} to ${hm(from + 300_000)}: ${usd(v)}`}
              tip={<TipBody head={`${hm(from)} – ${hm(from + 300_000)}`} rows={[{ value: usd(v), label: 'spent', color: SEA, mark: 'rect' }]} />}>
              <span className="block w-full" style={{ height: `${max > 0 ? (v / max) * 100 : 0}%`, minHeight: v > 0 ? 2 : 0, background: SEA, borderRadius: '3px 3px 0 0' }} />
            </TipTarget>
          )
        })}
      </div>
      <div className="num mt-0.5 flex justify-between border-t border-line pt-0.5 text-[10px] text-ink-faint">
        <span>{hm(end - 3_600_000)}</span><span>{max > 0 ? `the tallest ${usd(max)}` : 'nothing spent'}</span><span>{now ? 'now' : hm(end)}</span>
      </div>
    </TipArea>
  )
}

/** The pace on a brass dial: dollars an hour, on a scale that grows with it (a dollar, ten, a hundred). */
function PaceDial({ perHour }: { perHour: number }) {
  const max = perHour <= 1 ? 1 : perHour <= 10 ? 10 : perHour <= 100 ? 100 : Math.ceil(perHour / 100) * 100
  const deg = -120 + (Math.min(perHour, max) / max) * 240
  return (
    <Dial title={`The spend's pace: ${usd(perHour)} an hour, from the model calls of the last 15 minutes.`} label="Pace" sub={`${usd(perHour)} / hour`} glow={perHour > 0 ? '#22d3ee' : undefined}>
      {() => (
        <g>
          <path d={arc(-120, 120, 44)} fill="none" stroke="#2b3d52" strokeWidth="4" />
          <path d={arc(-120, -120 + Math.max(0.5, (Math.min(perHour, max) / max) * 240), 44)} fill="none" stroke="#d6a548" strokeOpacity="0.8" strokeWidth="4" />
          <Ticks a0={-120} a1={120} n={10} major={5} r={41} />
          {[0, 0.5, 1].map((f) => {
            const [x, y] = polar(-120 + f * 240, 29)
            return <Engraved key={f} x={x} y={y + 2.3} size={6.6}>{`$${(max * f).toFixed(max < 10 ? 1 : 0)}`}</Engraved>
          })}
          <Engraved x={60} y={86} size={5.6} color="#b8a77f">PER HOUR</Engraved>
          <Needle deg={deg} color="#22d3ee" len={38} />
        </g>
      )}
    </Dial>
  )
}

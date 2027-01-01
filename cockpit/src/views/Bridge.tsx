// The Bridge: the whole harness at a glance. Everything here is live; everything clicks through.
//
// The charts follow the chart method (`lib/viz.ts`, theseus-hnof): each one's form by its job, the method's axes and
// marks, a model in its slot's colour (the same as on Economics), a state's colour only with a shape and a word, the
// figures in the ink, a tooltip built as DOM, and a table of the same numbers behind each panel's toggle. One range, in
// the address (`?range=`), scopes every chart under it; the tiles above it each say what they count. The rows are the
// page's one copy of the ledger (`useHistoryRows`): the Bridge keeps no ledger loop of its own, and opens on the
// newest rows.
import { useCallback, useDeferredValue, useMemo } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import {
  Activity, Bot, Brain, Clock, Coins, Flame, Gauge, Hourglass, Radar, Rocket, ShieldCheck, Timer, Wrench,
} from 'lucide-react'
import { ContextRanks, Startup, TokenMix, ToolBoard, TurnsChart } from '@/components/instruments'
import { STARTUP_LEGEND, TOKEN_LEGEND, TURNS_LEGEND, contextTable, startupTable, tokenMixTable, turnsTable } from '@/components/instrumentTables'
import { NowStrip } from '@/components/NowStrip'
import type { CatalogList, FleetListResult, Health, LedgerEntry, SpendGroup } from '@protocol'
import { partWords } from '@/lib/atwork'
import { STANDS, withWaits, type Row } from '@/lib/fleet'
import { allSpent, providersOf } from '@/lib/money'
import { PARTS, PART_TIP, PART_WORD, WHAT, nameIn, partOf, toTheCent, type PartKey } from '@/lib/river'
import { midnight, useAtWork, useNames, useParts, useWaiting, type NameOf } from '@/lib/useAtWork'
import { useRpc } from '@/lib/rpc'
import { isContextCompile, providerCalls, spendCurve, totalIn, turnRows, type ProviderCall, type RateLimit } from '@/lib/derive'
import { DAY_MS, useHistoryRows } from '@/lib/history'
import { ago, clock, monthDay, ms, pct, stamp, tokens, usd } from '@/lib/format'
import { ledgerKind, type Tone } from '@/lib/taxonomy'
import { Echart } from '@/components/Echart'
import type { EChartsOption } from '@/lib/chart'
import {
  CATEGORICAL, CHROME, FONTS, MARK, OTHER, TIME_LABELS, TIP_FRAME, TONE_MARK, barRadius, baseAxis, binByKey, countTick, msLogTick,
  quantile, slots, spendTree, valueAxis, type Bins,
} from '@/lib/viz'
import { tip, type TipRow } from '@/lib/viztip'
import { ChartPanel, StatTile, Swatch, TipArea, TipBody, TipTarget, type LegendItem, type TableSpec } from '@/components/ChartPanel'
import { textWidth, useWidth } from '@/lib/chartview'
import { Panel, Pill, Segmented } from '@/components/ui'
import { useHistory, useTick } from '@/lib/hooks'

const C = CHROME.dark
const ACCENT = CATEGORICAL.dark[0]

const RANGES = ['30m', '6h', '24h', '7d', 'all'] as const
type Range = (typeof RANGES)[number]
const RANGE_MS: Record<Exclude<Range, 'all'>, number> = { '30m': 30 * 60_000, '6h': 6 * 3600_000, '24h': 24 * 3600_000, '7d': 7 * 86400_000 }
const RANGE_WORDS: Record<Range, string> = { '30m': 'the last 30 minutes', '6h': 'the last 6 hours', '24h': 'the last 24 hours', '7d': 'the last 7 days', all: 'all of the record' }

/** The smallest window with enough to see: a busy daemon opens on its last half hour, an idle one on its history. */
function autoRange(rows: LedgerEntry[], now: number): Range {
  for (const r of ['30m', '6h', '24h', '7d'] as const) {
    let n = 0
    for (let i = rows.length - 1; i >= 0 && n < 25; i--) if (rows[i].at_unix_ms > now - RANGE_MS[r]) n++
    if (n >= 25) return r
  }
  return 'all'
}

export function Bridge() {
  const nav = useNavigate()
  const { data: h } = useRpc<Health>('health', undefined, 2000)
  // Who is at work, as the bars count it; every place and boat with its cost; what waits for him, by the one count.
  const atWork = useAtWork()
  const { data: fl } = useRpc<FleetListResult>('fleet.list', {}, 0)
  const { ids: waiting, needs, confirms } = useWaiting()
  const fleet = useMemo(() => withWaits(fl?.rows ?? [], waiting, needs), [fl, waiting, needs])
  // The ledger's newest rows, shared and followed, the newest read first. Deferred, so they never hold up a click.
  const history = useHistoryRows()
  const rows = useDeferredValue(history.rows)
  const calls = useMemo(() => providerCalls(rows), [rows])
  const k = h?.kernel
  const inFlight = Object.entries(k?.actions_by_state ?? {})
    .filter(([s]) => !['succeeded', 'failed', 'cancelled', 'denied', 'settled'].includes(s))
    .reduce((a, [, n]) => a + n, 0)
  const usage = h?.usage_total
  const cacheRate = usage ? usage.cache_read_input_tokens / Math.max(1, totalIn(usage)) : 0
  const now = useTick(5000)
  const today = useParts(midnight(now), 1)
  const lastHour = useMemo(() => calls.filter((c) => c.at > now - 3600_000), [calls, now])
  const tokHour = lastHour.reduce((a, c) => a + totalIn(c.usage) + c.usage.output_tokens, 0)
  // The last hour's tokens in twelve five-minute bins: the tile's sparkline.
  const tokSpark = useMemo(() => {
    const bins = new Array<number>(12).fill(0)
    for (const c of lastHour) bins[Math.min(11, Math.floor((c.at - (now - 3600_000)) / 300_000))] += totalIn(c.usage) + c.usage.output_tokens
    return bins
  }, [lastHour, now])
  const spendHist = useMemo(() => { const v = spendCurve(calls).map(([, x]) => x); const step = Math.max(1, Math.ceil(v.length / 40)); return v.filter((_, i) => i % step === 0 || i === v.length - 1) }, [calls])
  const runHist = useHistory(atWork.length)
  const flightHist = useHistory(inFlight)

  // The range every chart below reads, in the address (?range=); unset, the smallest window with enough to see.
  const [params, setParams] = useSearchParams()
  const picked = RANGES.find((r) => r === params.get('range'))
  const range = picked ?? (rows.length ? autoRange(rows, now) : '30m')
  // A longer range than the day the page opens with reads further back.
  const { ready } = useHistoryRows(false, range === 'all' ? Infinity : Math.max(DAY_MS, RANGE_MS[range]))
  const setRange = (r: Range) => setParams((p) => { p.set('range', r); return p }, { replace: true })
  const start = range === 'all' ? Math.min(now - 60_000, rows[0]?.at_unix_ms ?? now) : now - RANGE_MS[range]
  const span = useMemo(() => [start, now] as const, [start, now])
  const inRange = useMemo(() => rows.filter((r) => r.at_unix_ms >= start), [rows, start])
  const callsIn = useMemo(() => calls.filter((c) => c.at >= start), [calls, start])
  const turns = useMemo(() => turnRows(inRange), [inRange])
  const { name: title } = useNames(inRange)
  // What the range's dollars were for, by the river's own sums, asked again each minute.
  const { groups } = useParts(range === 'all' ? undefined : Math.floor(start / 60_000) * 60_000, FLOW_NAMES)
  const { data: cat } = useRpc<CatalogList>('catalog.list', undefined, 60_000)
  const tree = useMemo(() => spendTree(groups, providersOf(cat)), [groups, cat])
  const named = useMemo(() => new Map(groups.map((g) => [g.key, g])), [groups])
  // A model's colour is its slot over the whole record, in the order it first names the models: Economics' colours.
  const modelSlot = useMemo(() => slots(calls.map((c) => c.model)).slot, [calls])

  return (
    <div className="flex flex-col gap-3">
      <div className="grid grid-cols-2 gap-3 md:grid-cols-4 2xl:grid-cols-7">
        <StatTile label="Working now" icon={<Rocket size={12} />} value={atWork.length} format={(n) => n.toFixed(0)} tone={atWork.length ? 'live' : undefined}
          hint={[partWords(atWork.map((w) => w.key), undefined, ' · ') || 'nothing at work', waiting.length > 0 && `${waiting.length} ask${waiting.length === 1 ? 's' : ''} you`].filter(Boolean).join(' · ')}
          spark={runHist} onClick={() => nav('/fleet')} title="the places he talks in now and the tasks at work, as the bar above counts them; a click opens the fleet" />
        <StatTile label="Tools in flight" icon={<Wrench size={12} />} value={inFlight} format={(n) => n.toFixed(0)} tone={inFlight ? 'tool' : undefined}
          hint={`${k?.actions_by_state?.succeeded ?? 0} succeeded · ${k?.actions_by_state?.failed ?? 0} failed`} spark={flightHist} onClick={() => nav('/actions')}
          title="tool calls planned and not yet settled; a click opens the actions" />
        <StatTile label="Spent" icon={<Coins size={12} />} value={allSpent(h) ?? 0} format={(n) => usd(n)} tone="money"
          hint={[today.ready && `today ${usd(today.total)}`, k?.spend_limit_usd && `a place or a task asks at ${usd(k.spend_limit_usd)}`].filter(Boolean).join(' · ') || undefined} spark={spendHist} onClick={() => nav('/economics')}
          title="all he has spent, his upkeep and speech too; the line is his model calls of the last day, or of the longer range picked; a click opens Economics" />
        <StatTile label="Tokens · last hour" icon={<Bot size={12} />} value={tokHour} format={tokens} tone="model"
          hint={`${lastHour.length} model calls`} spark={tokSpark} onClick={() => nav('/economics')}
          title="tokens in and out of the last hour's model calls, in five-minute bins; a click opens Economics" />
        <StatTile label="Cache hit" icon={<Brain size={12} />} value={cacheRate} format={(n) => pct(n, 1)} tone="think"
          hint={usage ? `${tokens(usage.cache_read_input_tokens)} read from cache` : undefined} onClick={() => nav('/economics')} />
        <StatTile label="Waiting for you" icon={<ShieldCheck size={12} />} value={waiting.length} format={(n) => n.toFixed(0)}
          tone={waiting.length ? 'wait' : 'ok'} hint={waiting.length ? needs?.[waiting[0]]?.what ?? confirms[0]?.tool : 'nothing waits'} onClick={() => nav('/ops')} title="what waits for your word, the same count on every page; a click opens the list" />
        <StatTile label="Wakes due" icon={<Hourglass size={12} />} value={h?.wakes?.length ?? 0} format={(n) => n.toFixed(0)} tone={h?.wakes?.length ? 'live' : undefined}
          hint={h?.wakes?.[0] ? `next ${h.wakes[0].due_local}` : 'none set'} onClick={() => nav('/ops?lens=timeline')} title="the wakes, routines and watches are on the Timeline; a click opens it" />
      </div>

      <NowStrip atWork={atWork} rows={fleet} />

      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-1" title="every chart below reads this range; the tiles above say what each counts">
        <span className="ship-engraved text-[9.5px]">the charts below</span>
        <Segmented value={range} options={RANGES} onChange={setRange} />
        <span className="num text-[11px] text-ink-faint">
          {RANGE_WORDS[range]}{picked ? '' : ' (chosen for you: the smallest window with 25 rows)'} · {inRange.length.toLocaleString()} of {rows.length.toLocaleString()} ledger rows read
          {!ready && ' · reading…'}
        </span>
      </div>

      <div className="grid grid-cols-1 gap-3 xl:grid-cols-3">
        <PulsePanel rows={inRange} span={span} ready={history.ready || rows.length > 0} />
        <FleetPanel rows={fleet} today={today} ready={!!fl && !fl.building} />
      </div>

      <div className="grid grid-cols-1 gap-3 lg:grid-cols-2 2xl:grid-cols-4">
        <FuelPanel calls={calls} />
        <ChartPanel id="latency" help="bridge.latency" title="Latency · first token and total" icon={<Clock size={13} />} height={250}
          legend={latencyLegend(callsIn, modelSlot)} empty={callsIn.length ? undefined : 'no model calls in this range'} table={latencyTable(callsIn, title)}>
          <div className="flex h-full flex-col">
            <div className="num px-2 pt-0.5 text-[11px] text-ink-dim">{latencyLine(callsIn)}</div>
            <div className="min-h-0 flex-auto"><Latency calls={callsIn} slot={modelSlot} title={title} span={span} /></div>
          </div>
        </ChartPanel>
        <ChartPanel id="flow" help="bridge.flow" title="Spend · provider → model → what for" icon={<Flame size={13} />} height={FLOW_H}
          empty={tree.length ? undefined : 'no spend in this range'} table={flowTable(tree, named)}>
          <SpendFlow tree={tree} slot={modelSlot} named={named} onPick={(sid) => nav(`/session/${sid}`)} />
        </ChartPanel>
        <ChartPanel id="start" help="bridge.start" title="Last start · its phases" icon={<Rocket size={13} />} height={250}
          legend={STARTUP_LEGEND} empty={h ? undefined : 'reading health…'} table={startupTable(h?.startup ?? [])}>
          <Startup phases={h?.startup ?? []} />
        </ChartPanel>
      </div>

      <div className="grid grid-cols-1 gap-3 lg:grid-cols-2 2xl:grid-cols-4">
        <ChartPanel id="turns" help="bridge.turns" title="Turns · duration, loops, and cost" icon={<Timer size={13} />} height={260}
          legend={TURNS_LEGEND} empty={turns.some((t) => t.elapsed_ms !== undefined) ? undefined : 'no finished turns in this range'} table={turnsTable(turns, title)}>
          <TurnsChart turns={turns} title={title} span={span} onPick={(sid) => nav(`/session/${sid}`)} />
        </ChartPanel>
        <Panel help="bridge.tools" title="Tools · calls, failures, and time" icon={<Wrench size={13} />} bodyClassName="h-[260px]">
          <ToolBoard rows={inRange} />
        </Panel>
        <ChartPanel id="context" help="bridge.context" title="Context · prompt size, largest first" icon={<Brain size={13} />} height={260}
          empty={inRange.some((r) => isContextCompile(r.kind)) ? undefined : 'no context compiles in this range'}
          table={contextTable(inRange, title)}>
          <ContextRanks rows={inRange} title={title} onPick={(sid) => nav(`/session/${sid}?tab=context`)} />
        </ChartPanel>
        <ChartPanel id="mix" help="bridge.mix" title="Token mix · the newest 48 calls" icon={<Bot size={13} />} height={260}
          legend={TOKEN_LEGEND} empty={callsIn.length ? undefined : 'no model calls in this range'} table={tokenMixTable(callsIn, title)}>
          <TokenMix calls={callsIn} title={title} />
        </ChartPanel>
      </div>
    </div>
  )
}

// ---------------------------------------------------------------- the pulse

/** The ledger's nine families, the agent's own work first. Nine is past the method's ceiling for colours that must tell
 *  series apart, and as stacked neighbours the tones collide (turns and tools are 5 apart for any reader): so the pulse
 *  draws each family on its own row, named where it is, and a row's colour (its tone's step for marks) only echoes the
 *  cockpit's language. */
const FAMILIES: { tone: Tone; word: string }[] = [
  { tone: 'live', word: 'turns & executions' }, { tone: 'model', word: 'model' }, { tone: 'tool', word: 'tools' },
  { tone: 'think', word: 'context' }, { tone: 'wait', word: 'policy & places' }, { tone: 'ok', word: 'discord' },
  { tone: 'money', word: 'budget' }, { tone: 'fault', word: 'faults' }, { tone: 'idle', word: 'other' },
]
const PULSE_BINS = 60
const PULSE_H = 236

/** The span's bins, in words: the time, with the day when the span crosses one. */
function binWords(b: Bins, i: number): string {
  const long = b.ends[b.ends.length - 1] - b.starts[0] > 20 * 3600_000
  const day = monthDay
  return long ? `${day(b.starts[i])} ${clock(b.starts[i]).slice(0, 5)} – ${day(b.ends[i])} ${clock(b.ends[i]).slice(0, 5)}` : `${clock(b.starts[i])} – ${clock(b.ends[i])}`
}

function PulsePanel({ rows, span, ready }: { rows: LedgerEntry[]; span: readonly [number, number]; ready: boolean }) {
  const bins = useMemo(() => binByKey(rows, (r) => r.at_unix_ms, (r) => ledgerKind(r.kind).tone, FAMILIES.map((f) => f.tone), span[0], span[1], PULSE_BINS), [rows, span])
  const present = FAMILIES.filter((f) => bins.counts[f.tone].some((n) => n > 0))
  return (
    <ChartPanel id="pulse" help="bridge.pulse" title="Pulse · ledger events, a row per family" icon={<Activity size={13} />} className="xl:col-span-2" height={PULSE_H}
      empty={!ready ? 'reading the ledger…' : rows.length ? undefined : 'no ledger rows in this range'} table={pulseTable(bins, present)}>
      <Pulse bins={bins} families={present} />
    </ChartPanel>
  )
}

/** The pulse as small multiples: a row per family with its name and its rows in range said beside it, each row's
 *  columns on its own scale (a quiet family's rhythm reads as well as a busy one's), every row on the one time axis. The
 *  crosshair runs through all of them, and its tip lists every family in the bin with the bin's total. */
function Pulse({ bins, families }: { bins: Bins; families: { tone: Tone; word: string }[] }) {
  const option = useMemo<EChartsOption>(() => {
    const mids = bins.starts.map((s, i) => (s + bins.ends[i]) / 2)
    const n = Math.max(1, families.length)
    const top = 6, axisBand = 22
    const rowH = Math.min(40, Math.floor((PULSE_H - 16 - top - axisBand) / n))
    const axis = baseAxis()
    const total = (t: Tone) => bins.counts[t].reduce((a, b) => a + b, 0)
    return {
      grid: families.map((_, i) => ({ left: 156, right: 16, top: top + i * rowH, height: rowH - 5 })),
      title: families.map((f, i) => ({
        text: `{w|${f.word}}  {n|${countTick(total(f.tone))}}`, left: 6, top: top + i * rowH + (rowH - 5) / 2 - 7,
        textStyle: { rich: { w: { color: C.secondary, fontSize: 11, fontFamily: FONTS.sans }, n: { color: C.muted, fontSize: 10, fontFamily: FONTS.mono } } },
      })),
      axisPointer: { link: [{ xAxisIndex: 'all' }] },
      tooltip: {
        ...TIP_FRAME, trigger: 'axis', axisPointer: { type: 'line', lineStyle: { color: C.axis, width: 1, type: 'solid' } },
        formatter: (ps: any) => {
          const i = (Array.isArray(ps) ? ps[0] : ps)?.dataIndex
          if (i === undefined || bins.starts[i] === undefined) return ''
          const rows: TipRow[] = families.filter((f) => bins.counts[f.tone][i] > 0)
            .map((f) => ({ value: countTick(bins.counts[f.tone][i]), label: f.word, color: TONE_MARK[f.tone], mark: 'rect' }))
          rows.push({ value: countTick(bins.totals[i]), label: bins.totals[i] === 1 ? 'row in all' : 'rows in all' })
          return tip(binWords(bins, i), rows)
        },
      },
      xAxis: families.map((_, i) => ({
        type: 'time' as const, gridIndex: i, min: bins.starts[0], max: bins.ends[bins.ends.length - 1], ...axis,
        axisLabel: { ...axis.axisLabel, show: i === families.length - 1, formatter: TIME_LABELS },
      })),
      yAxis: families.map((f, i) => ({ type: 'value' as const, gridIndex: i, min: 0, max: Math.max(1, ...bins.counts[f.tone]), show: false })),
      series: families.map((f, i) => ({
        name: f.word, type: 'bar' as const, xAxisIndex: i, yAxisIndex: i, barWidth: '70%', barMaxWidth: MARK.bar,
        itemStyle: { color: TONE_MARK[f.tone], borderRadius: barRadius(false, 2) },
        data: mids.map((m, j) => [m, bins.counts[f.tone][j]]),
      })),
    }
  }, [bins, families])
  return <Echart key={families.map((f) => f.tone).join('|')} option={option} />
}

function pulseTable(b: Bins, families: { tone: Tone; word: string }[]): TableSpec<number> {
  const rows = b.starts.map((_, i) => i).filter((i) => b.totals[i] > 0).reverse()
  return {
    caption: 'ledger rows a bin, by family, the newest first', rows, rowKey: (i: number) => String(b.starts[i]),
    columns: [
      { key: 'when', label: 'when', cell: (i: number) => binWords(b, i) },
      ...families.map((f) => ({ key: f.tone, label: f.word, num: true, cell: (i: number) => countTick(b.counts[f.tone][i]) })),
      { key: 'all', label: 'in all', num: true, cell: (i: number) => countTick(b.totals[i]) },
    ],
  }
}

// ---------------------------------------------------------------- the fleet

/** What each part cost today, as one bar over its words, then what goes on, what waits for him, and what was active last. */
function FleetPanel({ rows, today, ready }: { rows: Row[]; today: ReturnType<typeof useParts>; ready: boolean }) {
  const nav = useNavigate()
  const now = useTick(5000)
  const things = useMemo(() => rows.filter((r) => r.deck !== 'ship' && r.deck !== 'before').sort((a, b) => rank(a) - rank(b) || b.at_ms - a.at_ms), [rows])
  const n = (on: (r: Row) => boolean) => rows.filter(on).length
  const asks = (part: PartKey) => { const w = rows.reduce((a, r) => a + (r.part === part && r.deck !== 'ship' ? r.waits : 0), 0); return w > 0 && `${w} ask${w === 1 ? 's' : ''} you` }
  const talking = n((r) => r.deck === 'port' && r.state === 'talking'), back = n((r) => r.deck === 'back' && r.at_ms >= midnight(now))
  const words: Record<PartKey, string> = {
    place: [n((r) => r.deck === 'port'), talking > 0 && `${talking} talking`, asks('place')].filter((x) => x !== false).join(' · '),
    work: [`${n((r) => r.deck === 'out')} out`, back > 0 && `${back} back today`, asks('work')].filter(Boolean).join(' · '),
    upkeep: PART_TIP.upkeep,
  }
  const cents = toTheCent(PARTS.map((p) => today.of[p]), today.total)
  return (
    <ChartPanel id="fleet" help="bridge.fleet" title="Fleet · today" icon={<Radar size={13} />} height={230} table={fleetTable(things, now)}
      empty={things.length ? undefined : ready ? 'nothing has sailed yet' : 'reading…'}>
      <div className="flex h-full flex-col">
        <TipArea className="border-b border-line px-1.5 pb-2 pt-1">
          <div className="flex h-2.5 w-full gap-[2px]" role="group" aria-label="what each part cost today">
            {PARTS.map((p, i) => today.of[p] > 0 && (
              <TipTarget key={p} label={`${PART_WORD[p]}: ${usd(cents[i])}`} className="viz-mark h-full min-w-[2px]" style={{ flex: `${today.of[p]} 1 0`, background: PART_COLOR[p] }}
                tip={<TipBody rows={[{ value: usd(cents[i]), label: PART_WORD[p], color: PART_COLOR[p], mark: 'rect' }]} foot={`${pct(today.of[p] / today.total)} of today's ${usd(today.total)}`} />} />
            ))}
          </div>
          <div className="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-[11.5px]">
            {PARTS.map((p, i) => (
              <span key={p} className="num inline-flex items-center gap-1.5 text-ink-dim"><Swatch color={PART_COLOR[p]} /><span className="font-sans font-semibold text-ink">{PART_WORD[p].toLowerCase()}</span> {words[p]} <span className="text-money">{today.ready ? usd(cents[i]) : '—'}</span></span>
            ))}
          </div>
        </TipArea>
        <div className="min-h-0 flex-1 overflow-auto">
          {things.slice(0, 6).map((r) => (
            <button key={r.key} onClick={() => nav(`/fleet?open=${encodeURIComponent(r.key)}`)}
              className="flex w-full items-center gap-2 border-b border-line/60 px-2 py-1.5 text-left text-[12px] hover:bg-white/[0.03]">
              <Pill tone={STANDS[r.state][1]}>{STANDS[r.state][0]}</Pill>
              <span className="min-w-0 flex-1 truncate text-ink" title={r.name}>{r.name} <span className="text-[10.5px] text-ink-faint">{kindOf(r)}</span></span>
              <span className="num text-[11px] text-ink-faint">{r.turns}t</span>
              <span className="num w-14 text-right text-[11px] text-ink">{usd(r.usd)}</span>
              <span className="num w-14 text-right text-[11px] text-ink-faint">{r.at_ms ? ago(r.at_ms, now) : '—'}</span>
            </button>
          ))}
        </div>
      </div>
    </ChartPanel>
  )
}

/** What goes on, what waits for him, then the rest. */
const rank = (r: Row) => { const i = ['talking', 'working', 'asks'].indexOf(r.state); return i < 0 ? 3 : i }
/** The parts' colours, as the drawing has them: none of them a state. */
const PART_COLOR: Record<PartKey, string> = { place: TONE_MARK.live, work: 'var(--color-gold)', upkeep: TONE_MARK.model }
const kindOf = (r: Row) => (r.part === 'work' ? 'task' : 'place')

function fleetTable(things: Row[], now: number): TableSpec<Row> {
  return {
    caption: 'every place, every task that is out, and those back in the last seven days', rows: things, rowKey: (r) => r.key,
    columns: [
      { key: 'state', label: 'state', cell: (r) => STANDS[r.state][0] },
      { key: 'title', label: 'name', cell: (r) => r.name, title: (r) => r.line },
      { key: 'kind', label: 'a', cell: kindOf },
      { key: 'turns', label: 'turns', num: true, cell: (r) => r.turns },
      { key: 'cost', label: 'cost in all', num: true, cell: (r) => usd(r.usd) },
      { key: 'active', label: 'active', num: true, cell: (r) => (r.at_ms ? ago(r.at_ms, now) : '—') },
    ],
  }
}

// ---------------------------------------------------------------- fuel

/** Each provider's rate-limit headroom, from its newest call's headers: requests and tokens left of their limits, as a
 *  meter whose fill is the accent while there is room, then the wait and fault tones' steps with their words. */
function FuelPanel({ calls }: { calls: ProviderCall[] }) {
  const latest = useMemo(() => {
    const m = new Map<string, ProviderCall>()
    for (const c of calls) if (c.rate) m.set(c.provider, c)
    return [...m.values()]
  }, [calls])
  return (
    <ChartPanel id="fuel" help="bridge.fuel" title="Fuel · rate-limit headroom" icon={<Gauge size={13} />} height={250}
      empty={latest.length ? undefined : 'no model call has reported its limits yet'} table={fuelTable(latest)}>
      <div className="flex h-full flex-col gap-3 overflow-auto px-2 py-1">
        {latest.map((c) => {
          const r = c.rate!
          const gauges: [string, number | undefined, number | undefined][] = [['requests', r.requests_remaining, r.requests_limit], ['tokens', r.tokens_remaining, r.tokens_limit]]
          return (
            <div key={c.provider}>
              <div className="mb-1 flex items-baseline justify-between">
                <span className="text-[12px] font-semibold text-ink">{c.provider}</span>
                <span className="num text-[10px] text-ink-faint">as of {ago(c.at)}</span>
              </div>
              {gauges.map(([label, rem, lim]) => rem !== undefined && lim ? <Headroom key={label} label={label} rem={rem} lim={lim} /> : null)}
              {r.input_tokens_remaining != null && r.output_tokens_remaining != null && (
                <div className="num text-[11px] text-ink-faint">input left {tokens(r.input_tokens_remaining)} · output left {tokens(r.output_tokens_remaining)}</div>
              )}
              {gauges.every(([, rem, lim]) => rem == null || !lim) && r.input_tokens_remaining == null && (
                <div className="text-[11px] text-ink-faint">this provider sends no rate-limit headers</div>
              )}
            </div>
          )
        })}
      </div>
    </ChartPanel>
  )
}

function Headroom({ label, rem, lim }: { label: string; rem: number; lim: number }) {
  const f = Math.max(0, Math.min(1, rem / lim))
  const [color, word] = f > 0.5 ? [ACCENT, ''] : f > 0.15 ? [TONE_MARK.wait, 'running low'] : [TONE_MARK.fault, 'nearly out']
  return (
    <div className="mb-2">
      <div className="mb-1 flex justify-between text-[11px]">
        <span className="text-ink-faint">{label}{word && <span className="text-ink"> · {word}</span>}</span>
        <span className="num text-ink">{tokens(rem)} / {tokens(lim)} <span className="text-ink-faint">({pct(f, 1)})</span></span>
      </div>
      <div className="h-1.5 w-full rounded-r-[3px]" style={{ background: `${color}33` }}>
        <div className="h-full rounded-r-[3px]" style={{ width: `${f * 100}%`, background: color }} />
      </div>
    </div>
  )
}

function fuelTable(latest: ProviderCall[]): TableSpec<ProviderCall> {
  type R = ProviderCall
  const left = (rem?: number, lim?: number) => (rem !== undefined && lim ? `${tokens(rem)} of ${tokens(lim)} (${pct(rem / lim, 1)})` : '—')
  const rate = (r: R): RateLimit => r.rate ?? {}
  return {
    caption: 'each provider\'s rate-limit headroom, from its newest call', rows: latest, rowKey: (r: R) => r.provider,
    columns: [
      { key: 'provider', label: 'provider', cell: (r: R) => r.provider },
      { key: 'at', label: 'as of', cell: (r: R) => stamp(r.at) },
      { key: 'requests', label: 'requests left', num: true, cell: (r: R) => left(rate(r).requests_remaining, rate(r).requests_limit) },
      { key: 'tokens', label: 'tokens left', num: true, cell: (r: R) => left(rate(r).tokens_remaining, rate(r).tokens_limit) },
      { key: 'in', label: 'input left', num: true, cell: (r: R) => tokens(rate(r).input_tokens_remaining) },
      { key: 'out', label: 'output left', num: true, cell: (r: R) => tokens(rate(r).output_tokens_remaining) },
    ],
  }
}

// ---------------------------------------------------------------- latency

/** A scatter carries three series at most (the method's all-pairs cap): the models in the first three slots keep their
 *  colours, and the rest fold into "other models", in the de-emphasis gray. */
const SCATTER_SLOTS = 3
const modelColor = (slot: Map<string, number>, model: string) => { const i = slot.get(model); return i !== undefined && i < SCATTER_SLOTS ? CATEGORICAL.dark[i] : OTHER }

function latencyLegend(calls: ProviderCall[], slot: Map<string, number>): LegendItem[] {
  const models = [...new Set(calls.map((c) => c.model))].sort((a, b) => (slot.get(a) ?? 99) - (slot.get(b) ?? 99))
  const items: LegendItem[] = models.filter((m) => (slot.get(m) ?? 99) < SCATTER_SLOTS).map((m) => ({ key: m, label: m, color: modelColor(slot, m), mark: 'dot' }))
  if (models.some((m) => (slot.get(m) ?? 99) >= SCATTER_SLOTS)) items.push({ key: 'other', label: 'other models', color: OTHER, mark: 'dot' })
  // Then the two measures, in the neutral: the colour is the model; the shape is the measure.
  return [...items, { key: 'first', label: 'first token', color: C.secondary, mark: 'ring' }, { key: 'total', label: 'total', color: C.secondary, mark: 'dot' }]
}

/** Each model call over time on one log axis of milliseconds: its first token a ring and its total a dot, in its model's
 *  colour; the range's p50 of each a hairline, said in words over the chart. The hover target is wider than the mark. */
function Latency({ calls, slot, title, span }: { calls: ProviderCall[]; slot: Map<string, number>; title: NameOf; span: readonly [number, number] }) {
  const option = useMemo<EChartsOption>(() => {
    const first = calls.filter((c) => typeof c.first_token_ms === 'number')
    const total = calls.filter((c) => typeof c.total_ms === 'number')
    const f50 = quantile(first.map((c) => c.first_token_ms!), 0.5), t50 = quantile(total.map((c) => c.total_ms!), 0.5)
    const vaxis = valueAxis(), axis = baseAxis()
    const hits = [
      ...first.map((c) => ({ value: [c.at, Math.max(0.01, c.first_token_ms!)], c, which: 'first' as const })),
      ...total.map((c) => ({ value: [c.at, Math.max(0.01, c.total_ms!)], c, which: 'total' as const })),
    ]
    // The p50s are hairlines; their words are the line over the chart (latencyLine), never on the dots.
    const p50 = (v: number | undefined) => (v === undefined ? [] : [{ yAxis: Math.max(0.01, v), lineStyle: { color: C.secondary, opacity: 0.5, width: 1, type: 'solid' as const }, label: { show: false } }])
    return {
      grid: { left: 12, right: 18, top: 12, bottom: 22, containLabel: true },
      tooltip: {
        ...TIP_FRAME, trigger: 'item',
        formatter: (x: any) => {
          const c: ProviderCall | undefined = x.data?.c
          if (!c) return ''
          const color = modelColor(slot, c.model)
          return tip(c.model, [
            { value: ms(c.first_token_ms), label: 'to the first token', color, mark: 'ring' },
            { value: ms(c.total_ms), label: 'in all', color, mark: 'dot' },
          ], `${stamp(c.at)} · ${title(c.session_id, c.turn_id)}`)
        },
      },
      xAxis: { type: 'time', min: span[0], max: span[1], ...axis, axisLabel: { ...axis.axisLabel, formatter: TIME_LABELS } },
      yAxis: { ...vaxis, type: 'log', logBase: 10, axisLabel: { ...vaxis.axisLabel, formatter: msLogTick } },
      series: [
        {
          type: 'scatter', name: 'first token', silent: true, symbolSize: MARK.marker + MARK.ring,
          data: first.map((c) => ({ value: [c.at, Math.max(0.01, c.first_token_ms!)], itemStyle: { color: C.surface, borderColor: modelColor(slot, c.model), borderWidth: MARK.ring } })),
        },
        {
          type: 'scatter', name: 'total', silent: true, symbolSize: MARK.marker + MARK.ring,
          data: total.map((c) => ({ value: [c.at, Math.max(0.01, c.total_ms!)], itemStyle: { color: modelColor(slot, c.model), borderColor: C.surface, borderWidth: MARK.ring } })),
        },
        {
          type: 'scatter', name: 'hit', symbolSize: 22, z: 5, itemStyle: { color: 'rgba(0,0,0,0)' }, emphasis: { disabled: true }, data: hits,
          markLine: { silent: true, symbol: 'none', data: [...p50(t50), ...p50(f50)] },
        },
      ],
    }
  }, [calls, slot, title, span])
  return <Echart option={option} />
}

/** The range's p50s, in words: what the two hairlines mark. */
function latencyLine(calls: ProviderCall[]): string {
  const f = quantile(calls.flatMap((c) => (typeof c.first_token_ms === 'number' ? [c.first_token_ms] : [])), 0.5)
  const t = quantile(calls.flatMap((c) => (typeof c.total_ms === 'number' ? [c.total_ms] : [])), 0.5)
  return `p50 first token ${ms(f)} · total ${ms(t)} (the hairlines) · ${calls.length} calls`
}

function latencyTable(calls: ProviderCall[], title: NameOf): TableSpec<ProviderCall> {
  type R = ProviderCall
  return {
    caption: 'each model call\'s first token and total, the newest first', rows: [...calls].reverse(), rowKey: (r: R) => String(r.position),
    columns: [
      { key: 'at', label: 'when', cell: (r: R) => stamp(r.at) },
      { key: 'model', label: 'model', cell: (r: R) => r.model },
      { key: 'session', label: 'what for', cell: (r: R) => title(r.session_id, r.turn_id), title: (r: R) => title(r.session_id, r.turn_id) },
      { key: 'first', label: 'first token', num: true, cell: (r: R) => ms(r.first_token_ms) },
      { key: 'total', label: 'total', num: true, cell: (r: R) => ms(r.total_ms) },
    ],
  }
}

// ---------------------------------------------------------------- spend flow

/** The spend as a flow: each provider into its models (in their slots' colours, Economics' too), each model into its
 *  what it was for, a link's width its dollars. The names get the right margin they need, up to two fifths of the
 *  panel, and a name longer than that ends in an ellipsis (never a cut), whole in the tip and the table. */
function SpendFlow({ tree, slot, named: groupOf, onPick }: { tree: ReturnType<typeof spendTree>; slot: Map<string, number>; named: Named; onPick: (sid: string) => void }) {
  const [ref, width] = useWidth<HTMLDivElement>()
  const opens = useCallback((n: string) => (n.startsWith('s:') ? groupOf.get(n.slice(2))?.open : undefined), [groupOf])
  const option = useMemo<EChartsOption>(() => {
    const total = tree.reduce((a, p) => a + p.cost, 0)
    const value = new Map<string, number>()
    const links: { source: string; target: string; value: number; lineStyle: { color: string; opacity: number } }[] = []
    const names = new Map<string, string>()
    for (const p of tree) {
      value.set(`p:${p.key}`, p.cost)
      for (const m of p.children) {
        value.set(`m:${m.key}`, (value.get(`m:${m.key}`) ?? 0) + m.cost)
        const hue = slotHue(slot, m.key)
        links.push({ source: `p:${p.key}`, target: `m:${m.key}`, value: m.cost, lineStyle: { color: hue, opacity: 0.32 } })
        for (const s of m.children) {
          const id = `s:${s.key}`
          value.set(id, (value.get(id) ?? 0) + s.cost)
          names.set(id, nameIn(groupOf, s.key))
          links.push({ source: `m:${m.key}`, target: id, value: s.cost, lineStyle: { color: hue, opacity: 0.32 } })
        }
      }
    }
    const room = Math.min(Math.max(...[...names.values()].map((t) => textWidth(t, `11px ${FONTS.sans}`)), 40) + 14, Math.max(80, (width || 400) * 0.44))
    // A node too thin to hold its name keeps it in the tip and the table, so names never pile up: the names' column,
    // the one with the most nodes, sets the scale a dollar is drawn at.
    const gaps = Math.max(0, names.size - 1) * FLOW_GAP
    const perDollar = total > 0 ? Math.max(0, FLOW_H - 12 - gaps) / total : 0
    const named = (n: string) => !n.startsWith('s:') || (value.get(n) ?? 0) * perDollar >= 12
    const nameOf = (n: string) => (n.startsWith('s:') ? names.get(n) ?? n.slice(2) : n.slice(2))
    const share = (v: number) => (total > 0 ? ` · ${pct(v / total, 1)} of the spend` : '')
    return {
      tooltip: {
        ...TIP_FRAME, trigger: 'item',
        formatter: (x: any) => {
          if (x.dataType === 'edge') {
            return tip(`${nameOf(x.data.source)} → ${nameOf(x.data.target)}`, [{ value: usd(x.data.value), label: 'spent along this link', color: x.data.lineStyle?.color, mark: 'line' }], share(x.data.value).replace(/^ · /, ''))
          }
          const v = value.get(x.name) ?? 0
          const kind = x.name.startsWith('p:') ? 'a provider' : x.name.startsWith('m:') ? 'a model' : WHAT[partOf(x.name.slice(2))] ?? ''
          return tip(kind, [{ value: usd(v), label: nameOf(x.name), color: x.data?.itemStyle?.color, mark: 'rect' }], `${share(v).replace(/^ · /, '')}${opens(x.name) ? ' · a click opens what was said' : ''}`)
        },
      },
      series: [{
        type: 'sankey', left: 4, right: room, top: 6, bottom: 6, nodeWidth: 8, nodeGap: FLOW_GAP, draggable: false, layoutIterations: 32,
        emphasis: { focus: 'adjacency' },
        lineStyle: { curveness: 0.5 },
        label: { color: C.secondary, fontSize: 11, fontFamily: FONTS.sans },
        data: [...value.keys()].map((n) => ({
          name: n,
          itemStyle: { color: n.startsWith('m:') ? slotHue(slot, n.slice(2)) : n.startsWith('p:') ? C.muted : OTHER, borderWidth: 0 },
          label: {
            show: named(n), formatter: () => nameOf(n),
            ...(n.startsWith('s:') ? { width: room - 12, overflow: 'truncate' as const, ellipsis: '…' } : { color: C.text }),
          },
        })),
        links,
      }],
    }
  }, [tree, slot, groupOf, width, opens])
  return <div ref={ref} className="h-full w-full"><Echart option={option} onClick={(x: any) => { const sid = x?.dataType === 'node' ? opens(String(x.name)) : undefined; if (sid) onPick(sid) }} /></div>
}

const FLOW_H = 250
const FLOW_GAP = 10
/** How many names the flow asks for; each part's others come as one. */
const FLOW_NAMES = 9
type Named = ReadonlyMap<string, SpendGroup>

/** A model's colour in the flow: its slot (the Sankey's nodes are labelled, so all eight slots are safe), or "other". */
const slotHue = (slot: Map<string, number>, model: string) => { const i = slot.get(model); return i === undefined ? OTHER : CATEGORICAL.dark[i] }

function flowTable(tree: ReturnType<typeof spendTree>, named: Named): TableSpec<{ key: string; provider: string; model: string; session: string; calls: number; cost: number }> {
  type R = { key: string; provider: string; model: string; session: string; calls: number; cost: number }
  const rows: R[] = tree.flatMap((p) => p.children.flatMap((m) => m.children.map((s) => ({ key: `${p.key}/${m.key}/${s.key}`, provider: p.key, model: m.key, session: nameIn(named, s.key), calls: s.calls, cost: s.cost }))))
  return {
    caption: 'the spend by provider, model, and what it was for', rows, rowKey: (r: R) => r.key,
    columns: [
      { key: 'provider', label: 'provider', cell: (r: R) => r.provider },
      { key: 'model', label: 'model', cell: (r: R) => r.model },
      { key: 'session', label: 'what for', cell: (r: R) => r.session, title: (r: R) => r.session },
      { key: 'calls', label: 'turns or calls', num: true, cell: (r: R) => r.calls },
      { key: 'cost', label: 'spent', num: true, cell: (r: R) => usd(r.cost) },
    ],
  }
}

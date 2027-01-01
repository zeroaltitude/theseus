// Telemetry, the board: the instruments that matter most, one pane each, in the order an operator reads them. What is
// running, what has gone wrong, how fast the model answers, how much room the providers have left, what it costs, and
// the machine itself. Every pane has its "?" and its table view (the same numbers as rows, `?table=<id>`); the Ship's
// own instrument pages are the other tabs, one click behind. Nothing here is its own measurement: the numbers are
// `board.ts`'s reading of what `health`, `fleet.now`, `ledger.spend`, `confirm.list` and the ledger already say,
// so a figure here is the figure on the Ship's page.
import { useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useSearchParams } from 'react-router'
import { AlertTriangle, ArrowLeft, ChartColumn, Clock, Coins, Cpu, Gauge, ListEnd, Rocket } from 'lucide-react'
import type { ConfirmRequest, FleetNowResult, FleetTurn, Health, LedgerEntry } from '@protocol'
import { ChartPanel, type TableSpec } from '@/components/ChartPanel'
import { KindTile } from '@/components/KindTile'
import { TurnSaid } from '@/components/TurnSaid'
import { HeldTalk } from '@/ops/HeldTalk'
import { Segmented } from '@/components/ui'
import { allSpent } from '@/lib/money'
import { providerCalls } from '@/lib/derive'
import { ago, bytes, ms, pct, stamp, tokens, uptime, usd } from '@/lib/format'
import { DAY_MS, useHistoryRows } from '@/lib/history'
import { useRpc } from '@/lib/rpc'
import { summarize } from '@/lib/summary'
import { PARTS, PART_TIP, PART_WORD, toTheCent } from '@/lib/river'
import { midnight, useAtWork, useNames, useParts, type NameOf } from '@/lib/useAtWork'
import { useTick } from '@/lib/hooks'
import { Stat } from '../kit'
import {
  RANGES, RANGE_MS, RANGE_WORDS, WHAT_WORD, autoRange, cameOf, countedOf, failuresOf, headroomOf, hoursOf, latencyOf, machineOf, rangeStart, runningOf, spendOf, foldTurns,
  type Counted, type FailureKind, type HeadroomRow, type HourRow, type LatencyRow, type MachineFact, type Range, type RunningFact, type SpendRow,
} from './board'

const EMPTY: LedgerEntry[] = []
const NONE: never[] = []

/** A bar of a share, in a state's colour. The words beside it say the state, so colour is never the only signal. */
function Meter({ fraction, tone = 'live' }: { fraction: number; tone?: string }) {
  return (
    <div className="h-1.5 w-full rounded-full" style={{ background: 'color-mix(in srgb, var(--color-ink-faint) 25%, transparent)' }}>
      <div className="h-full rounded-full" style={{ width: `${Math.max(0, Math.min(1, fraction)) * 100}%`, background: `var(--color-${tone})` }} />
    </div>
  )
}

export default function TelemetryBoard() {
  const { data: h } = useRpc<Health>('health', undefined, 2000)
  const atWork = useAtWork()
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 2000)
  const history = useHistoryRows()
  const rows = useDeferredValue(history.ready || history.rows.length ? history.rows : EMPTY)
  const now = useTick(5000)
  const [params, setParams] = useSearchParams()
  const picked = RANGES.find((r) => r === params.get('range'))
  const range: Range = picked ?? (rows.length ? autoRange(rows, now) : '30m')
  const setRange = (r: Range) => setParams((p) => { p.set('range', r); return p }, { replace: true })
  // A longer range than the day the page opens with reads further back.
  const { ready } = useHistoryRows(false, range === 'all' ? Infinity : Math.max(DAY_MS, RANGE_MS[range]))
  const start = rangeStart(range, now, rows)
  const inRange = useMemo(() => rows.filter((r) => r.at_unix_ms >= start), [rows, start])
  const calls = useMemo(() => providerCalls(rows), [rows])
  const callsIn = useMemo(() => calls.filter((c) => c.at >= start), [calls, start])
  const today = useParts(midnight(now), 1)
  const failures = useMemo(() => failuresOf(inRange), [inRange])
  const newest = useRpc<FleetNowResult>('fleet.now', { turns: 40 }, 0).data?.turns ?? NONE
  // The turn that was pressed is held: newer ones push it off the list, and he may be writing beside it. Its talk, with the box,
  // is there where it is the newest of that talk, or goes on; an older one is read by itself.
  const asked = params.get('turn')
  const found = newest.find((t) => t.turn.turn_id === asked)
  const [held, hold] = useState<{ t: FleetTurn; talk: boolean } | null>(null)
  if (found && held?.t.turn.turn_id !== asked) hold({ t: found, talk: !!found.runs || newest.find((t) => t.turn.session_id === found.turn.session_id) === found })
  if (!asked && held) hold(null)
  const turn = held?.t.turn.turn_id === asked ? found ?? held?.t : undefined
  const openTurn = (id: string | null) => setParams((p) => { if (id) p.set('turn', id); else p.delete('turn'); return p })
  // The failures and the questions are named by the place or the task each was for.
  const { name: title } = useNames(useMemo(() => [...failures.all.slice().reverse(), ...(cl?.confirms ?? NONE)], [failures, cl]))
  const running = useMemo(() => runningOf(h, atWork, cl?.confirms.length ?? 0), [h, atWork, cl])
  const counted = useMemo(() => countedOf(h, atWork, cl?.confirms ?? NONE, title), [h, atWork, cl, title])
  const latency = useMemo(() => latencyOf(callsIn), [callsIn])
  const headroom = useMemo(() => headroomOf(calls), [calls])
  const spend = useMemo(() => spendOf(calls, callsIn, now), [calls, callsIn, now])
  const hours = useMemo(() => hoursOf(calls, rows, now), [calls, rows, now])
  const machine = useMemo(() => machineOf(h, { bytes, uptime }), [h])

  return (
    <div className="sf-fillpage">
      <div className="flex flex-none flex-wrap items-center gap-x-3 gap-y-1" title="the failures, latency, spend and the table views read this range; what is running, the headroom and the machine are as of now">
        <span className="simple-eyebrow">Failures, speed and spend over</span>
        <Segmented value={range} options={RANGES} onChange={setRange} />
        <span className="text-[12px] text-ink-faint">
          {RANGE_WORDS[range]}{picked ? '' : ' (chosen for you: the smallest window with 25 rows)'} · {inRange.length.toLocaleString('en-US')} of {rows.length.toLocaleString('en-US')} ledger rows
          {!ready && ' read so far'}
        </span>
      </div>

      <div className="sf-charts">
        <RunningPane facts={running} counted={counted} today={today} />
        <FailuresPane failures={failures} errors={h?.provider_errors ?? 0} title={title} />
        <HoursPane id="t-hours-spend" what="cost" hours={hours} className="sf-double" />
        <SpendPane spend={spend} today={today} limit={h?.kernel.spend_limit_usd} total={allSpent(h)} />
        <LatencyPane rows={latency} n={callsIn.length} />
        <HeadroomPane rows={headroom} now={now} />
        <MachinePane facts={machine} host={h?.machine?.host} />
        <HoursPane id="t-hours-turns" what="turns" hours={hours} className="sf-double-extra" />
        <NewestPane turns={newest} now={now} open={turn} onOpen={openTurn} className="sf-double-extra" />
      </div>
      {turn && <TurnAside key={turn.turn.turn_id} t={turn} talk={!!held?.talk} h={h} onClose={() => openTurn(null)} />}
    </div>
  )
}

// ---------------------------------------------------------------- what is running

/** The things behind a number, in the pane the number stands in, as many as it says; and the way back to the numbers. */
function Behind({ name, n, onBack, children }: { name: string; n: number; onBack: () => void; children: ReactNode }) {
  return (
    <div className="sf-behind">
      <button type="button" onClick={onBack} className="sf-behind-h" aria-label="Back to the numbers"><ArrowLeft size={14} aria-hidden /> {name} <span className="num" data-count={n}>{n}</span></button>
      <div className="sf-newest">{children}</div>
    </div>
  )
}

function RunningPane({ facts, counted, today }: { facts: RunningFact[]; counted: Record<string, Counted[]>; today: ReturnType<typeof useParts> }) {
  const [open, setOpen] = useState<string | null>(null)
  // A figure opens its list only where Theseus lists as many as it counts; the others do not look as if they would.
  const listed = (f: RunningFact) => (f.n > 0 && counted[f.key]?.length === f.n ? counted[f.key] : undefined)
  const at = facts.find((f) => f.key === open)
  const list = at && listed(at)
  // The three, with what each cost today: the river's own sums, to the cent.
  const cents = toTheCent(PARTS.map((p) => today.of[p]), today.total)
  const parts = PARTS.map((p, i) => ({ key: p, label: `${PART_WORD[p]} today`, n: today.ready ? usd(cents[i]) : '—', note: PART_TIP[p], tone: 'money' as const }))
  const table: TableSpec<RunningFact | (typeof parts)[number]> = {
    caption: 'what is running now, and what the three parts cost today', rows: [...facts, ...parts], rowKey: (r) => r.key,
    columns: [
      { key: 'what', label: 'what', cell: (r) => r.label },
      { key: 'n', label: 'now', num: true, cell: (r) => r.n },
      { key: 'note', label: 'and', cell: (r) => r.note },
    ],
  }
  return (
    <ChartPanel id="t-running" help="simple.telemetry.running" title="What is running now" icon={<Rocket size={13} />} height={190} table={table}>
      {at && list ? (
        <Behind name={at.label} n={list.length} onBack={() => setOpen(null)}>
          {list.map((c) => <Link key={c.id} to={c.to}><KindTile kind={c.kind} /><b title={c.title}>{c.title}</b><span>{c.sub}</span></Link>)}
        </Behind>
      ) : (
        <div className="sf-figures">
          {facts.map((f) => <Stat key={f.key} n={f.n} label={f.label} tone={f.tone} title={f.note} onClick={listed(f) ? () => setOpen(f.key) : undefined} />)}
          {parts.map((p) => <Stat key={p.key} n={p.n} label={p.label} tone={p.tone} title={p.note} />)}
        </div>
      )}
    </ChartPanel>
  )
}

// ---------------------------------------------------------------- failures

function FailuresPane({ failures, errors, title }: { failures: ReturnType<typeof failuresOf>; errors: number; title: NameOf }) {
  const table: TableSpec<LedgerEntry> = {
    caption: 'the newest failures in this range, whole', rows: failures.recent, rowKey: (r) => String(r.position),
    columns: [
      { key: 'at', label: 'when', cell: (r) => stamp(r.at_unix_ms) },
      { key: 'kind', label: 'what', cell: (r) => r.kind },
      { key: 'session', label: 'in', cell: (r) => title(r.session_id, r.turn_id), title: (r) => title(r.session_id, r.turn_id) },
      { key: 'words', label: 'says', cell: (r) => summarize(r), title: (r) => summarize(r), className: 'max-w-[34ch] truncate' },
    ],
  }
  const [open, setOpen] = useState<string | null>(null)
  const at = open === 'all' ? { kind: 'Failed', rows: failures.all } : failures.kinds.find((k) => k.kind === open)
  const errorWords = errors ? ` · ${errors} model ${errors === 1 ? 'error' : 'errors'} since Theseus started` : ''
  return (
    <ChartPanel id="t-failures" help="simple.telemetry.failures" title="What went wrong" icon={<AlertTriangle size={13} />} height={190} table={table}
      empty={failures.total ? undefined : `no failures in this range${errorWords}`}>
      {at ? (
        <Behind name={at.kind} n={at.rows.length} onBack={() => setOpen(null)}>
          {at.rows.map((r) => { const body = <><b title={summarize(r)}>{summarize(r) || r.kind}</b><span className="truncate">{title(r.session_id, r.turn_id)}</span><time>{ago(r.at_unix_ms)}</time></>; return r.session_id ? <Link key={r.position} to={r.turn_id ? `/session/${r.session_id}/turn/${r.turn_id}` : `/session/${r.session_id}`}>{body}</Link> : <div key={r.position}>{body}</div> })}
        </Behind>
      ) : <div className="flex h-full flex-col gap-1 overflow-auto">
        <div className="text-[13px] text-ink"><button type="button" className="sf-n" onClick={() => setOpen('all')} title="Show each of them"><span className="num font-semibold" style={{ color: 'var(--color-fault)' }}>{failures.total}</span> failed</button>, in {failures.kinds.length} {failures.kinds.length === 1 ? 'kind' : 'kinds'}{errorWords}</div>
        {failures.kinds.slice(0, 6).map((k: FailureKind) => (
          <button type="button" key={k.kind} onClick={() => setOpen(k.kind)} title={`Show each ${k.kind}`} className="sf-n sf-n-row">
            <span className="num w-8 text-right font-semibold text-ink">{k.n}</span>
            <span className="min-w-0 flex-1 truncate text-ink-dim" title={k.kind}>{k.kind}</span>
            <span className="text-[11.5px] text-ink-faint">{ago(k.last)}</span>
          </button>
        ))}
      </div>}
    </ChartPanel>
  )
}

// ---------------------------------------------------------------- latency

function LatencyPane({ rows, n }: { rows: LatencyRow[]; n: number }) {
  const slowest = Math.max(1, ...rows.map((r) => r.total50 ?? 0))
  const table: TableSpec<LatencyRow> = {
    caption: 'how long each model took over the calls in this range', rows, rowKey: (r) => r.model,
    columns: [
      { key: 'model', label: 'model', cell: (r) => r.model },
      { key: 'calls', label: 'calls', num: true, cell: (r) => r.calls },
      { key: 'f50', label: 'first word, typical', num: true, cell: (r) => ms(r.first50) },
      { key: 'f95', label: 'first word, slow', num: true, cell: (r) => ms(r.first95) },
      { key: 't50', label: 'whole answer, typical', num: true, cell: (r) => ms(r.total50) },
      { key: 't95', label: 'whole answer, slow', num: true, cell: (r) => ms(r.total95) },
    ],
  }
  return (
    <ChartPanel id="t-latency" help="simple.telemetry.latency" title="How fast it answers" icon={<Clock size={13} />} height={230} table={table}
      empty={rows.length ? undefined : 'no model calls in this range'}>
      <div className="flex h-full flex-col gap-2.5 overflow-auto px-1">
        <div className="text-[12px] text-ink-faint">{n} model {n === 1 ? 'call' : 'calls'}. Typical is the middle call; slow is the one in twenty that took longest.</div>
        {rows.map((r) => (
          <div key={r.model}>
            <div className="flex items-baseline justify-between gap-2 text-[12.5px]">
              <span className="min-w-0 truncate font-semibold text-ink" title={r.model}>{r.model}</span>
              <span className="num shrink-0 text-ink-dim">{ms(r.first50)} to the first word · {ms(r.total50)} in all</span>
            </div>
            <Meter fraction={(r.total50 ?? 0) / slowest} tone="live" />
            <div className="num mt-0.5 text-[11.5px] text-ink-faint">slow: {ms(r.first95)} to the first word · {ms(r.total95)} in all · {r.calls} {r.calls === 1 ? 'call' : 'calls'}</div>
          </div>
        ))}
      </div>
    </ChartPanel>
  )
}

// ---------------------------------------------------------------- headroom

function HeadroomPane({ rows, now }: { rows: HeadroomRow[]; now: number }) {
  const left = (r: HeadroomRow, label: string) => {
    const g = r.gauges.find((x) => x.label === label)
    return g ? `${tokens(g.remaining)} of ${tokens(g.limit)} (${pct(g.fraction, 1)})` : '—'
  }
  const table: TableSpec<HeadroomRow> = {
    caption: 'each provider’s room left, from the headers of its newest call', rows, rowKey: (r) => r.provider,
    columns: [
      { key: 'provider', label: 'provider', cell: (r) => r.provider },
      { key: 'at', label: 'as of', cell: (r) => stamp(r.at) },
      { key: 'requests', label: 'requests left', num: true, cell: (r) => left(r, 'requests') },
      { key: 'tokens', label: 'tokens left', num: true, cell: (r) => left(r, 'tokens') },
      { key: 'word', label: 'so', cell: (r) => r.word },
    ],
  }
  return (
    <ChartPanel id="t-headroom" help="simple.telemetry.headroom" title="Room left with each provider" icon={<Gauge size={13} />} height={230} table={table}
      empty={rows.length ? undefined : 'no model call has reported its limits yet'}>
      <div className="flex h-full flex-col gap-3 overflow-auto px-1">
        {rows.map((r) => (
          <div key={r.provider}>
            <div className="flex items-baseline justify-between text-[12.5px]">
              <span className="font-semibold text-ink">{r.provider}</span>
              <span className="text-[11.5px] text-ink-faint">{r.word} · as of {ago(r.at, now)}</span>
            </div>
            {r.gauges.map((g) => (
              <div key={g.label} className="mt-1">
                <div className="flex justify-between text-[11.5px] text-ink-faint"><span>{g.label}</span><span className="num text-ink-dim">{tokens(g.remaining)} of {tokens(g.limit)} ({pct(g.fraction, 1)})</span></div>
                <Meter fraction={g.fraction} tone={g.fraction > 0.5 ? 'live' : g.fraction > 0.15 ? 'wait' : 'fault'} />
              </div>
            ))}
          </div>
        ))}
      </div>
    </ChartPanel>
  )
}

// ---------------------------------------------------------------- spend

function SpendPane({ spend, today, limit, total }: { spend: ReturnType<typeof spendOf>; today: ReturnType<typeof useParts>; limit?: number; total?: number }) {
  const top = Math.max(0.0001, ...spend.byModel.map((r) => r.cost))
  const table: TableSpec<SpendRow> = {
    caption: 'the spend by model over this range', rows: spend.byModel, rowKey: (r) => r.model,
    columns: [
      { key: 'model', label: 'model', cell: (r) => r.model },
      { key: 'calls', label: 'calls', num: true, cell: (r) => r.calls },
      { key: 'tokens', label: 'tokens', num: true, cell: (r) => tokens(r.tokens) },
      { key: 'cost', label: 'spent', num: true, cell: (r) => usd(r.cost) },
    ],
  }
  return (
    <ChartPanel id="t-spend" help="simple.telemetry.spend" title="What it costs" icon={<Coins size={13} />} height={230} table={table}
      empty={spend.byModel.length ? undefined : 'no model calls in this range'}>
      <div className="flex h-full flex-col gap-2 overflow-auto px-1">
        <div className="grid grid-cols-3 gap-2">
          <Stat n={today.ready ? usd(today.total) : '—'} label="today" tone="money" title="all of today, his upkeep too; the others are the model calls" />
          <Stat n={usd(spend.hour)} label="last hour" tone="money" />
          <Stat n={usd(spend.total)} label="in this range" tone="money" />
        </div>
        <div className="text-[11.5px] text-ink-faint">{total !== undefined ? `${usd(total)} since Theseus began` : ''}{limit ? ` · a place or a task stops for your answer at ${usd(limit)}` : ''}</div>
        {spend.byModel.slice(0, 5).map((r) => (
          <div key={r.model}>
            <div className="flex items-baseline justify-between gap-2 text-[12.5px]"><span className="min-w-0 truncate text-ink" title={r.model}>{r.model}</span><span className="num text-ink-dim">{usd(r.cost)}</span></div>
            <Meter fraction={r.cost / top} tone="money" />
          </div>
        ))}
      </div>
    </ChartPanel>
  )
}

// ---------------------------------------------------------------- the day, hour by hour

const hourWord = (at: number) => `${String(new Date(at).getHours()).padStart(2, '0')}:00`

/** The last day by the hour: a bar an hour, the parts of an hour at either end lighter. */
function HoursPane({ id, what, hours, className }: { id: string; what: 'cost' | 'turns'; hours: HourRow[]; className?: string }) {
  const top = Math.max(what === 'cost' ? 0.0001 : 1, ...hours.map((h) => h[what]))
  const say = (h: HourRow) => (what === 'cost' ? usd(h.cost, 2) : `${h.turns} ${h.turns === 1 ? 'turn' : 'turns'}`)
  const all = hours.reduce((n, h) => n + h[what], 0)
  const most = hours.reduce((a, h) => (h[what] > a[what] ? h : a), hours[0])
  const table: TableSpec<HourRow> = {
    caption: 'the last day by the hour', rows: hours, rowKey: (r) => String(r.at),
    columns: [
      { key: 'at', label: 'hour from', cell: (r) => stamp(r.at) },
      { key: 'cost', label: 'spent', num: true, cell: (r) => usd(r.cost) },
      { key: 'calls', label: 'model calls', num: true, cell: (r) => r.calls },
      { key: 'turns', label: 'turns ended', num: true, cell: (r) => r.turns },
    ],
  }
  const common = { height: 230, table, className, empty: all ? undefined : 'nothing in the last day', icon: <ChartColumn size={13} /> }
  const body = (
    <div className="sf-hours" data-what={what}>
      <p><span className="num">{what === 'cost' ? usd(all, 2) : all}</span> in 24 hours, the most from {hourWord(most.at)}: {say(most)}</p>
      <div className="sf-bars" role="img" aria-label={`${what === 'cost' ? 'spend' : 'turns'} by the hour over the last day; the table has every figure`}>
        {hours.map((h, i) => <span key={h.at} title={`${hourWord(h.at)}: ${say(h)}`} data-now={i === hours.length - 1 || i === 0 ? '' : undefined}><i style={{ height: `${(h[what] / top) * 100}%` }} /></span>)}
      </div>
      <div className="sf-axis" aria-hidden>{[0, 6, 12, 18].map((i) => <span key={i}>{hourWord(hours[i].at)}</span>)}<span>now</span></div>
    </div>
  )
  return what === 'cost'
    ? <ChartPanel id={id} help="simple.telemetry.hours" title="What each hour cost" {...common}>{body}</ChartPanel>
    : <ChartPanel id={id} help="simple.telemetry.turns" title="When it worked" {...common}>{body}</ChartPanel>
}

// ---------------------------------------------------------------- the newest turns

/** One turn: what came of it over where it was, then how long it took, what it cost and how long ago. */
function TurnRow({ t, now, open, onOpen }: { t: FleetTurn; now: number; open?: FleetTurn; onOpen: (id: string) => void }) {
  return (
    <button type="button" aria-current={open?.turn.turn_id === t.turn.turn_id} onClick={() => onOpen(t.turn.turn_id)} className="sf-turn">
      <span className="sf-turn-w">
        <b title={t.said}>{cameOf(t)}</b>
        <small>{t.what === 'place' && <i className="sf-flag" aria-hidden />}{t.name} · {WHAT_WORD[t.what] ?? t.what}{t.turn.failed && <em> · failed</em>}</small>
      </span>
      <span className="num">{ms(t.runs ? now - t.turn.at_ms : t.turn.ms)}</span><span className="num">{t.runs ? '—' : usd(t.turn.usd, 2)}</span><time>{t.runs ? 'now' : ago(t.turn.at_ms, now)}</time>
    </button>
  )
}

function NewestPane({ turns, now, open, onOpen, className }: { turns: readonly FleetTurn[]; now: number; open?: FleetTurn; onOpen: (id: string) => void; className?: string }) {
  const [laid, setLaid] = useState<string | null>(null)
  const table: TableSpec<FleetTurn> = {
    caption: 'the newest turns, whole', rows: [...turns], rowKey: (r) => r.turn.turn_id,
    columns: [
      { key: 'at', label: 'ended', cell: (r) => (r.runs ? 'goes on' : stamp(r.turn.at_ms)) },
      { key: 'said', label: 'what came of it', cell: cameOf, title: cameOf, className: 'max-w-[44ch] truncate' },
      { key: 'where', label: 'where', cell: (r) => r.name, title: (r) => r.name },
      { key: 'what', label: 'a', cell: (r) => WHAT_WORD[r.what] ?? r.what },
      { key: 'model', label: 'model', cell: (r) => r.turn.model ?? '—' },
      { key: 'took', label: 'took', num: true, cell: (r) => (r.runs ? '—' : ms(r.turn.ms)) },
      { key: 'cost', label: 'cost', num: true, cell: (r) => (r.runs ? '—' : usd(r.turn.usd)) },
      { key: 'end', label: 'so', cell: (r) => (r.runs ? 'goes on' : r.turn.failed ? 'failed' : 'ended') },
    ],
  }
  return (
    <ChartPanel id="t-newest" help="simple.telemetry.newest" title="The newest turns: each time he woke, worked and stopped" icon={<ListEnd size={13} />} className={className} height={230} table={table} empty={turns.length ? undefined : 'no turn has ended yet'}>
      <div className="sf-newest">
        {foldTurns(turns).map((its) => {
          const id = its[its.length - 1].turn.turn_id
          return (
            <div key={id} className="sf-turns">
              <TurnRow t={its[0]} now={now} open={open} onOpen={onOpen} />
              {its.length > 1 && <button type="button" className="sf-turn-n" aria-expanded={laid === id} onClick={() => setLaid(laid === id ? null : id)}>{its.length} turns in a row{laid === id ? ': fold them' : ''}</button>}
              {laid === id && its.slice(1).map((t) => <TurnRow key={t.turn.turn_id} t={t} now={now} open={open} onOpen={onOpen} />)}
            </div>
          )
        })}
      </div>
    </ChartPanel>
  )
}

/** That very turn at the right, on a phone over the page: in its talk, to go on in, or by itself. */
function TurnAside({ t, talk, h, onClose }: { t: FleetTurn; talk: boolean; h?: Health; onClose: () => void }) {
  const box = useRef<HTMLElement>(null)
  const id = t.turn.turn_id
  useEffect(() => {
    // The talk comes after the panel, and goes to its own end first.
    let tries = 0
    const look = window.setInterval(() => {
      const el = box.current?.querySelector<HTMLElement>(`[data-turn="${CSS.escape(id)}"]`)
      if (el) { el.scrollIntoView({ block: 'start' }); el.dataset.linked = '1' }
      if (el ? ++tries > 3 : ++tries > 60) window.clearInterval(look)
    }, 150)
    return () => window.clearInterval(look)
  }, [id])
  return (
    <aside ref={box} className="sf-turnside" aria-label="The turn">
      <header>
        <button type="button" onClick={onClose} aria-label="Close" className="sf-turnside-x"><ArrowLeft size={15} aria-hidden /></button>
        <span><b>{t.name}</b><small>{WHAT_WORD[t.what] ?? t.what} · {t.runs ? 'goes on' : `${ms(t.turn.ms)} · ${usd(t.turn.usd, 2)} · ended ${stamp(t.turn.at_ms)}`} · <Link to={`/session/${t.turn.session_id}/turn/${id}`}>what it was shown</Link></small></span>
      </header>
      {talk ? <HeldTalk sid={t.turn.session_id} /> : <TurnSaid turn={t.turn} h={h} />}
    </aside>
  )
}

// ---------------------------------------------------------------- the machine

function MachinePane({ facts, host }: { facts: MachineFact[]; /** the name of the machine: the page may be read on another */ host?: string }) {
  const table: TableSpec<MachineFact> = {
    caption: `Theseus and the machine it runs on${host ? `, ${host}` : ''}, as it reports them`, rows: facts, rowKey: (r) => r.key,
    columns: [
      { key: 'of', label: 'of', cell: (r) => (r.of === 'theseus' ? 'Theseus' : 'the machine') },
      { key: 'what', label: 'what', cell: (r) => r.label },
      { key: 'value', label: 'now', cell: (r) => r.value },
      { key: 'state', label: 'state', cell: (r) => (r.state === 'ok' ? 'fine' : r.state === 'wait' ? 'worth a look' : 'wrong') },
    ],
  }
  return (
    <ChartPanel id="t-machine" help="simple.telemetry.machine" title={host ? `The machine: ${host}` : 'The machine'} icon={<Cpu size={13} />} height={250} table={table}
      empty={facts.length ? undefined : 'reading health…'}>
      <div className="sf-machine">
        {([['theseus', 'Theseus itself'], ['machine', 'The machine it runs on']] as const).map(([of, name]) => (facts.some((f) => f.of === of) ? (
          <section key={of} aria-label={name}>
            <h3 className="simple-eyebrow">{name}</h3>
            <div className="sf-machine-of">
              {facts.filter((f) => f.of === of).map((f) => (
                <div key={f.key} className="text-[12.5px]" data-wide={f.key.startsWith('disk') ? '' : undefined}>
                  <div className="flex items-baseline justify-between gap-2">
                    <span className="text-ink-faint">{f.label}</span>
                    <span className="num text-right text-ink" style={f.state === 'ok' ? undefined : { color: `var(--color-${f.state})` }}>{f.value}{f.state === 'ok' ? '' : f.state === 'wait' ? ' · worth a look' : ' · wrong'}</span>
                  </div>
                  {f.fraction !== undefined && <Meter fraction={f.fraction} tone={f.state === 'ok' ? 'live' : f.state} />}
                </div>
              ))}
            </div>
          </section>
        ) : null))}
      </div>
    </ChartPanel>
  )
}

// The telemetry board's numbers (issue 17): what each pane of the one board says, worked out from what the Ship's own
// reads already return (`health`, `session.list`, `execution.list`, `confirm.list`) and the ledger's `provider.call`
// rows, which `lib/calls.ts` already reads. Pure, so `npm test` runs it; the panes draw these and their table views
// list the same rows.
import type { ConfirmRequest, ExecutionInfo, Health, LedgerEntry, MachineStatus } from '@protocol'
import type { Kind } from '../../lib/kinds.ts'
import type { ProviderCall } from '../../lib/calls.ts'
import { totalIn } from '../../lib/calls.ts'
import { ledgerKind } from '../../lib/taxonomy.ts'
import { quantile } from '../../lib/viz.ts'

// The quantile is the Ship's own (`lib/viz.ts`), so a typical or slow figure here is the figure on the Bridge and Economics.
export { quantile }

export const RANGES = ['30m', '6h', '24h', '7d', 'all'] as const
export type Range = (typeof RANGES)[number]
export const RANGE_MS: Record<Exclude<Range, 'all'>, number> = { '30m': 30 * 60_000, '6h': 6 * 3600_000, '24h': 24 * 3600_000, '7d': 7 * 86400_000 }
export const RANGE_WORDS: Record<Range, string> = { '30m': 'the last 30 minutes', '6h': 'the last 6 hours', '24h': 'the last 24 hours', '7d': 'the last 7 days', all: 'all of the record' }

/** The window a range names, as its first millisecond (`all` reaches back to the first row). */
export function rangeStart(range: Range, now: number, rows: LedgerEntry[]): number {
  return range === 'all' ? Math.min(now - 60_000, rows[0]?.at_unix_ms ?? now) : now - RANGE_MS[range]
}

/** The smallest window with at least 25 rows in it, as the Bridge chooses: a busy Theseus opens on its last half hour,
 *  an idle one on its history. */
export function autoRange(rows: LedgerEntry[], now: number): Range {
  for (const r of ['30m', '6h', '24h', '7d'] as const) {
    let n = 0
    for (let i = rows.length - 1; i >= 0 && n < 25; i--) if (rows[i].at_unix_ms > now - RANGE_MS[r]) n++
    if (n >= 25) return r
  }
  return 'all'
}

// ---------------------------------------------------------------- what is running

export interface RunningFact { key: string; label: string; n: number; note: string; tone?: 'live' | 'wait' | 'ok' | 'fault' }

const SETTLED = ['succeeded', 'failed', 'cancelled', 'denied', 'settled']

/** What is running now, from the kernel's counts: the same numbers the Bridge's tiles show. */
export function runningOf(h: Health | undefined, executions: ExecutionInfo[], approvals: number): RunningFact[] {
  const k = h?.kernel
  const states = k?.executions_by_state ?? {}
  const running = states.running ?? 0
  const others = Object.entries(states).filter(([s, n]) => s !== 'running' && n > 0).map(([s, n]) => `${n} ${s}`).join(' · ')
  const flight = Object.entries(k?.actions_by_state ?? {}).filter(([s]) => !SETTLED.includes(s)).reduce((a, [, n]) => a + n, 0)
  const wakes = h?.wakes?.length ?? 0
  return [
    { key: 'running', label: 'Working now', n: running, note: others || 'nothing else', tone: running ? 'live' : undefined },
    { key: 'tools', label: 'Tool calls in flight', n: flight, note: `${k?.actions_by_state?.succeeded ?? 0} done · ${k?.actions_by_state?.failed ?? 0} failed` },
    { key: 'approvals', label: 'Approvals waiting', n: approvals, note: approvals ? 'something is stopped until you answer' : 'nothing waits', tone: approvals ? 'wait' : 'ok' },
    { key: 'held', label: 'Turns held', n: k?.turns_held ?? 0, note: `of ${k?.admission_ceiling ?? '?'} Theseus will run at once` },
    { key: 'wakes', label: 'Wakes due', n: wakes, note: h?.wakes?.[0] ? `next ${h.wakes[0].due_local}` : 'none set', tone: wakes ? 'live' : undefined },
    { key: 'executions', label: 'Executions in all', n: executions.length, note: 'every conversation or task with a run, working or not' },
  ]
}

/** One thing a figure counts: what it is, a line about it, and where it is opened. */
export interface Counted { id: string; kind: Kind; title: string; sub: string; to: string }

/** The things behind the figures of "What is running now", for each that Theseus lists. A figure opens its list only when
 *  the list holds as many as the figure says: the kernel's own counts of tool calls and held turns have none. */
export function countedOf(h: Health | undefined, executions: readonly ExecutionInfo[], confirms: readonly ConfirmRequest[], title: (sid: string | null | undefined) => string): Record<string, Counted[]> {
  const run = (e: ExecutionInfo): Counted => ({ id: e.execution_id, kind: e.kind === 'task' ? 'run' : 'conversation', title: title(e.session_id), sub: [e.state, `${e.turns} ${e.turns === 1 ? 'turn' : 'turns'}`].join(' · '), to: `/session/${e.session_id}` })
  return {
    running: executions.filter((e) => e.state === 'running').map(run),
    approvals: confirms.map((c) => ({ id: c.correlation_id, kind: 'run', title: c.tool, sub: `asked in ${title(c.session_id)}`, to: `/?sel=${encodeURIComponent(`q:${c.correlation_id}`)}` })),
    wakes: (h?.wakes ?? []).map((w) => ({ id: w.wake_id, kind: 'reminder', title: w.note || 'A wake with no note', sub: w.due_local, to: '/ops?lens=timeline' })),
    executions: [...executions].sort((a, b) => b.updated_at_ms - a.updated_at_ms).map(run),
  }
}

// ---------------------------------------------------------------- latency

export interface LatencyRow { model: string; calls: number; first50?: number; first95?: number; total50?: number; total95?: number }

/** Each model's time to first token and total time over its calls in range, the slowest median first. */
export function latencyOf(calls: ProviderCall[]): LatencyRow[] {
  const by = new Map<string, ProviderCall[]>()
  for (const c of calls) by.set(c.model, [...(by.get(c.model) ?? []), c])
  const num = (xs: (number | undefined)[]) => xs.filter((x): x is number => typeof x === 'number')
  return [...by.entries()].map(([model, cs]) => {
    const first = num(cs.map((c) => c.first_token_ms)), total = num(cs.map((c) => c.total_ms))
    return { model, calls: cs.length, first50: quantile(first, 0.5), first95: quantile(first, 0.95), total50: quantile(total, 0.5), total95: quantile(total, 0.95) }
  }).sort((a, b) => (b.total50 ?? 0) - (a.total50 ?? 0) || a.model.localeCompare(b.model))
}

// ---------------------------------------------------------------- rate-limit headroom

export interface Gauge { label: string; remaining: number; limit: number; fraction: number }
export interface HeadroomRow { provider: string; at: number; gauges: Gauge[]; fraction: number | undefined; word: string }

/** The word for a share left: plenty above half, low to 15 per cent, then nearly out. */
export function headroomWord(f: number): string { return f > 0.5 ? 'plenty left' : f > 0.15 ? 'running low' : 'nearly out' }

/** Each provider's headroom from its newest call that reported limits; the tightest provider first. */
export function headroomOf(calls: ProviderCall[]): HeadroomRow[] {
  const latest = new Map<string, ProviderCall>()
  for (const c of calls) if (c.rate) latest.set(c.provider, c)
  return [...latest.values()].map((c) => {
    const r = c.rate!
    const gauges: Gauge[] = ([['requests', r.requests_remaining, r.requests_limit], ['tokens', r.tokens_remaining, r.tokens_limit]] as const)
      .flatMap(([label, remaining, limit]) => (remaining !== undefined && limit ? [{ label, remaining, limit, fraction: Math.max(0, Math.min(1, remaining / limit)) }] : []))
    const fraction = gauges.length ? Math.min(...gauges.map((g) => g.fraction)) : undefined
    return { provider: c.provider, at: c.at, gauges, fraction, word: fraction === undefined ? 'this provider sends no limits' : headroomWord(fraction) }
  }).sort((a, b) => (a.fraction ?? 2) - (b.fraction ?? 2) || a.provider.localeCompare(b.provider))
}

// ---------------------------------------------------------------- spend

export interface SpendRow { model: string; calls: number; tokens: number; cost: number }
export interface Spend { total: number; hour: number; today: number; byModel: SpendRow[] }

/** Spend: the range's by model, and the running windows (the last hour, since local midnight) over every call given. */
export function spendOf(all: ProviderCall[], inRange: ProviderCall[], now: number): Spend {
  const midnight = new Date(now); midnight.setHours(0, 0, 0, 0)
  const sum = (cs: ProviderCall[]) => cs.reduce((a, c) => a + c.cost, 0)
  const by = new Map<string, SpendRow>()
  for (const c of inRange) {
    const r = by.get(c.model) ?? { model: c.model, calls: 0, tokens: 0, cost: 0 }
    r.calls++; r.tokens += totalIn(c.usage) + c.usage.output_tokens; r.cost += c.cost
    by.set(c.model, r)
  }
  return {
    total: sum(inRange), hour: sum(all.filter((c) => c.at > now - 3600_000)), today: sum(all.filter((c) => c.at >= midnight.getTime())),
    byModel: [...by.values()].sort((a, b) => b.cost - a.cost || a.model.localeCompare(b.model)),
  }
}

// ---------------------------------------------------------------- the day, hour by hour

export interface HourRow { at: number; cost: number; calls: number; turns: number }

/** The last 24 hours by the clock's hours, oldest first: what the model calls cost and how many turns ended. The first and
 *  the last are parts of an hour, unless it is exactly the hour: the sum is the last 24 hours', no more and no less. */
export function hoursOf(calls: readonly Pick<ProviderCall, 'at' | 'cost'>[], rows: readonly Pick<LedgerEntry, 'kind' | 'at_unix_ms'>[], now: number): HourRow[] {
  const start = now - 24 * 3600_000
  const first = new Date(start)
  first.setMinutes(0, 0, 0)
  const from = first.getTime()
  const n = Math.floor((now - from) / 3600_000) + 1
  const inside = (at: number) => at >= start && at <= now
  const out: HourRow[] = Array.from({ length: n }, (_, i) => ({ at: from + i * 3600_000, cost: 0, calls: 0, turns: 0 }))
  const hour = (at: number) => out[Math.floor((at - from) / 3600_000)]
  for (const c of calls) { const h = inside(c.at) ? hour(c.at) : undefined; if (h) { h.cost += c.cost; h.calls++ } }
  for (const r of rows) if (r.kind === 'turn.ended' && inside(r.at_unix_ms)) { const h = hour(r.at_unix_ms); if (h) h.turns++ }
  return out
}

// ---------------------------------------------------------------- the newest turns

export interface NewestTurn { id: string; session: string | null; at: number; took?: number; cost?: number; model?: string; failed: boolean }

/** The last `n` turns that ended or failed, the newest first. */
export function newestTurns(rows: readonly LedgerEntry[], n = 12): NewestTurn[] {
  const out: NewestTurn[] = []
  for (let i = rows.length - 1; i >= 0 && out.length < n; i--) {
    const r = rows[i]
    if ((r.kind !== 'turn.ended' && r.kind !== 'turn.failed') || !r.turn_id) continue
    const d = (r.data ?? {}) as { elapsed_ms?: number; cost_usd?: number; model?: string }
    out.push({ id: r.turn_id, session: r.session_id, at: r.at_unix_ms, took: d.elapsed_ms, cost: d.cost_usd, model: d.model, failed: r.kind === 'turn.failed' })
  }
  return out
}

// ---------------------------------------------------------------- failures

export interface FailureKind { kind: string; n: number; last: number; /** each of them, the newest first */ rows: LedgerEntry[] }

/** The ledger's fault rows in range (the cockpit's own reading of a kind: failed, denied, refused, error and the like),
 *  counted by kind, the most frequent first, and the newest ones whole. */
export function failuresOf(rows: LedgerEntry[]): { kinds: FailureKind[]; recent: LedgerEntry[]; total: number; /** every one, the newest first */ all: LedgerEntry[] } {
  const faults = rows.filter((r) => ledgerKind(r.kind).tone === 'fault')
  const by = new Map<string, FailureKind>()
  for (const r of faults) {
    const k = by.get(r.kind) ?? { kind: r.kind, n: 0, last: 0, rows: [] }
    k.n++; k.rows.unshift(r); k.last = Math.max(k.last, r.at_unix_ms)
    by.set(r.kind, k)
  }
  return { kinds: [...by.values()].sort((a, b) => b.n - a.n || b.last - a.last), recent: faults.slice(-12).reverse(), total: faults.length, all: [...faults].reverse() }
}

// ---------------------------------------------------------------- the machine

export interface MachineFact { key: string; /** of Theseus itself, or of the machine it runs on */ of: 'theseus' | 'machine'; label: string; value: string; state: 'ok' | 'wait' | 'fault'; fraction?: number }

/** The state dir's own disk, in the daemon's words for it (`DiskStatus.state`). */
const LEGACY: Readonly<Record<string, MachineFact['state']>> = { ok: 'ok', low: 'wait', below_floor: 'fault', unknown: 'wait' }
const DISK_STATE: Readonly<Record<string, MachineFact['state']>> = { ok: 'ok', low: 'wait', short: 'fault', unknown: 'wait' }

/** Room, as it is read at a glance: whole GiB, and TiB for a large disk. */
const room = (n: number): string => (n >= 1024 ** 4 ? `${(n / 1024 ** 4).toFixed(1)} TiB` : n >= 10 * 1024 ** 3 ? `${Math.round(n / 1024 ** 3)} GiB` : `${(n / 1024 ** 3).toFixed(1)} GiB`)

/** The machine Theseus runs on: its memory, its load by its cores, and each of its disks. */
function hostFacts(m: MachineStatus | undefined): MachineFact[] {
  if (!m) return []
  const out: MachineFact[] = []
  if (m.memory_total_bytes && m.memory_available_bytes != null) {
    const free = m.memory_available_bytes / m.memory_total_bytes
    out.push({ key: 'host_memory', of: 'machine', label: 'Memory free', value: `${room(m.memory_available_bytes)} of ${room(m.memory_total_bytes)}`, state: free < 0.05 ? 'fault' : free < 0.1 ? 'wait' : 'ok', fraction: free })
  }
  if (m.load && m.cores) out.push({ key: 'load', of: 'machine', label: 'Load, last 5 minutes', value: `${m.load[1].toFixed(1)} on ${m.cores} ${m.cores === 1 ? 'core' : 'cores'}`, state: m.load[1] > m.cores * 1.5 ? 'wait' : 'ok' })
  for (const d of m.disks ?? []) {
    const use = [d.records && 'records', d.builds && 'builds'].filter(Boolean).join(' and ')
    out.push({ key: `disk:${d.point}`, of: 'machine', label: `Disk free on ${d.point}${use ? `, Theseus\u2019s ${use}` : ''}`, value: d.state === 'unknown' ? 'it did not answer' : `${room(d.free_bytes)} of ${room(d.total_bytes)}`, state: DISK_STATE[d.state] ?? 'ok', fraction: d.total_bytes ? d.free_bytes / d.total_bytes : undefined })
  }
  if (m.more_disks) out.push({ key: 'more_disks', of: 'machine', label: 'More disks, not shown', value: String(m.more_disks), state: 'ok' })
  return out
}

/** How it stands, in the words a person reads: Theseus itself (its time since the last start, its memory, store, secrets and
 *  configuration), and the machine it runs on. Each has a state. A fact it did not report is not listed. */
export function machineOf(h: Health | undefined, fmt: { bytes: (n: number) => string; uptime: (s: number) => string }): MachineFact[] {
  if (!h) return []
  const out: MachineFact[] = []
  out.push({ key: 'up', of: 'theseus', label: 'Running since its last start', value: fmt.uptime(h.uptime_secs), state: 'ok' })
  out.push({ key: 'accepting', of: 'theseus', label: 'Taking new work', value: h.kernel.accepting ? 'yes' : 'no, held', state: h.kernel.accepting ? 'ok' : 'wait' })
  // Before the machine has been told, the one disk that is known.
  if (h.disk && !h.machine) {
    const known = h.disk.state !== 'unknown' && h.disk.total_mb > 0
    out.push({ key: 'disk', of: 'machine', label: 'Disk free, Theseus\u2019s records', value: known ? `${room(h.disk.free_mb * 1024 ** 2)} of ${room(h.disk.total_mb * 1024 ** 2)}` : 'it could not be read', state: LEGACY[h.disk.state] ?? 'ok', fraction: known ? h.disk.free_mb / h.disk.total_mb : undefined })
  }
  if (h.resident) out.push({ key: 'memory', of: 'theseus', label: 'Memory in use', value: fmt.bytes(h.resident.rss_bytes), state: 'ok' })
  if (h.store) {
    const refused = h.store.refused_records
    out.push({ key: 'store', of: 'theseus', label: 'Store', value: refused ? `${refused} records refused` : 'every record accepted', state: refused ? 'fault' : 'ok' })
  }
  if (h.secrets) {
    const failed = h.secrets.failed.length
    out.push({ key: 'secrets', of: 'theseus', label: 'Secrets', value: failed ? `${failed} did not resolve` : `${h.secrets.ready.length} ready`, state: failed ? 'fault' : h.secrets.resolving.length ? 'wait' : 'ok' })
  }
  if (h.config) out.push({ key: 'config', of: 'theseus', label: 'Configuration', value: h.config.state, state: h.config.state === 'held' ? 'wait' : 'ok' })
  out.push({ key: 'ledger', of: 'theseus', label: 'Ledger rows', value: h.ledger_rows.toLocaleString('en-US'), state: 'ok' })
  out.push({ key: 'errors', of: 'theseus', label: 'Model errors since start', value: String(h.provider_errors), state: h.provider_errors ? 'wait' : 'ok' })
  return [...out, ...hostFacts(h.machine)]
}

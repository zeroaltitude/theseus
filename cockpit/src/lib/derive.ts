// Series and summaries derived from the ledger: the cockpit's instruments read the same append-only record the
// daemon writes, so every number on screen can be traced back to rows.
import { useMemo } from 'react'
import type { Decode, LedgerEntry, TurnFallback, TurnNudge, TurnPromise, Usage } from '@protocol'
import { useRpc } from './rpc'
import { ledgerKind, type Tone } from './taxonomy'
import { providerCalls, type ProviderCall } from './calls'
import { endedRoute, routedOf, type TurnRouted } from './route'

// A billed call's shape and its reading are pure (calls.ts), so the tested modules can name them.
export { providerCalls, totalIn, type ProviderCall, type RateLimit } from './calls'
// The context compiles' series is pure too (contextRows.ts): one row kind, the per-call one.
export { contextSeries, isContextCompile } from './contextRows'

export interface LedgerTail { rows: LedgerEntry[]; total: number }

/** The newest `n` ledger rows, polled. `enabled: false` reads nothing (an inspector that isn't open). */
export function useLedger(n = 2000, interval = 3000, kind?: string, sessionId?: string, enabled = true) {
  const params: Record<string, unknown> = { n }
  if (kind) params.kind = kind
  if (sessionId) params.session_id = sessionId
  return useRpc<LedgerTail>('ledger.tail', params, interval, { enabled })
}

/** Events per bucket, split by tone, for the last `spanMs`. */
export function pulse(rows: LedgerEntry[] | undefined, spanMs: number, buckets: number, now = Date.now()) {
  const size = spanMs / buckets
  const start = now - spanMs
  const tones: Tone[] = ['live', 'model', 'tool', 'think', 'wait', 'ok', 'money', 'fault', 'idle']
  const series: Record<Tone, number[]> = Object.fromEntries(tones.map((t) => [t, new Array(buckets).fill(0)])) as Record<Tone, number[]>
  for (const r of rows ?? []) {
    if (r.at_unix_ms < start) continue
    const i = Math.min(buckets - 1, Math.floor((r.at_unix_ms - start) / size))
    series[ledgerKind(r.kind).tone][i] += 1
  }
  const times = Array.from({ length: buckets }, (_, i) => start + i * size)
  return { times, series, tones }
}

/** Cumulative spend over time from provider calls: [time, usd]. */
export function spendCurve(calls: ProviderCall[]): [number, number][] {
  let acc = 0
  return calls.map((c) => { acc += c.cost; return [c.at, Number(acc.toFixed(6))] as [number, number] })
}

export interface TurnRow {
  turn_id: string; session_id: string | null; start: number; end?: number; elapsed_ms?: number; first_token_ms?: number
  loops?: number; tool_calls?: number; cost?: number; model?: string; stop?: string; failed?: boolean
  /** A failed turn's error and its class (`turn.failed`). */
  error?: string; errorClass?: string | null
  /** The turn's own tokens (`turn.ended`'s `usage`). */
  usage?: Usage
  /** Its calls' output tokens and time after each first token, the header's rate (`turn.ended`'s `decode`, issue 133). */
  decode?: Decode
  /** A refusal moved the turn to its model's fallback (`turn.ended`'s `fallback`, theseus-7gir.18). */
  fallback?: TurnFallback
  /** The harness nudged it once after an announced stop (`turn.ended`'s `nudged`, theseus-fh0u). */
  nudged?: TurnNudge
  /** What the harness did about a promise the reply ended on (`turn.ended`'s `promised`, issue 73). */
  promised?: TurnPromise
  /** How routing placed it (`route.decided`): its mode, and route.v3's effort (theseus-qe3v). */
  route?: TurnRouted
}

/** Turns from turn.started / turn.ended / turn.failed, oldest first. */
export function turnRows(rows: LedgerEntry[] | undefined): TurnRow[] {
  const m = new Map<string, TurnRow>()
  for (const r of rows ?? []) {
    if (!r.turn_id) continue
    const d = (r.data ?? {}) as Record<string, any>
    if (r.kind === 'turn.started') m.set(r.turn_id, { turn_id: r.turn_id, session_id: r.session_id, start: r.at_unix_ms })
    else if (r.kind === 'route.decided') {
      const t = m.get(r.turn_id)
      if (t) t.route = routedOf(r)
    }
    else if (r.kind === 'turn.ended' || r.kind === 'turn.failed') {
      const t = m.get(r.turn_id) ?? { turn_id: r.turn_id, session_id: r.session_id, start: r.at_unix_ms - Number(d.elapsed_ms ?? 0) }
      Object.assign(t, {
        end: r.at_unix_ms, elapsed_ms: d.elapsed_ms ?? r.at_unix_ms - t.start, first_token_ms: d.first_token_ms,
        loops: d.loops, tool_calls: d.tool_calls, cost: d.cost_usd, model: d.model, stop: d.stop_reason, failed: r.kind === 'turn.failed',
        usage: d.usage ?? undefined, decode: d.decode ?? undefined, fallback: d.fallback ?? undefined, nudged: d.nudged ?? undefined, promised: d.promised ?? undefined,
        ...(r.kind === 'turn.failed' ? { error: d.error ?? d.reason ?? d.message, errorClass: d.class ?? null } : {}),
      })
      // A detour sent back says where the turn ended (build 259).
      t.route = endedRoute(t.route, d)
      m.set(r.turn_id, t)
    }
  }
  return [...m.values()].sort((a, b) => a.start - b.start)
}

export interface ToolStat { tool: string; calls: number; ok: number; failed: number; denied: number; durations: number[]; producers: Set<string> }

/** Per-tool counts and durations, from the action lifecycle rows. */
export function toolStats(rows: LedgerEntry[] | undefined): ToolStat[] {
  const toolOf = new Map<string, string>()
  const stats = new Map<string, ToolStat>()
  const get = (tool: string) => {
    let s = stats.get(tool)
    if (!s) { s = { tool, calls: 0, ok: 0, failed: 0, denied: 0, durations: [], producers: new Set() }; stats.set(tool, s) }
    return s
  }
  for (const r of rows ?? []) {
    const d = (r.data ?? {}) as Record<string, any>
    if (r.kind === 'action.planned' && d.correlation_id && d.tool) { toolOf.set(d.correlation_id, d.tool); get(d.tool).calls++ }
    else if (r.kind === 'action.succeeded' || r.kind === 'action.failed') {
      const tool = toolOf.get(d.correlation_id) ?? String(d.producer ?? '?').replace(/^[a-z]+:/, '')
      const s = get(tool)
      if (r.kind === 'action.succeeded') s.ok++; else s.failed++
      if (typeof d.duration_ms === 'number') s.durations.push(d.duration_ms)
      if (d.producer) s.producers.add(String(d.producer).split(':')[0])
    } else if (r.kind === 'tool.denied' && d.tool) get(d.tool).denied++
  }
  return [...stats.values()].sort((a, b) => b.calls - a.calls)
}

export function quantile(xs: number[], q: number): number | undefined {
  if (!xs.length) return undefined
  const s = [...xs].sort((a, b) => a - b)
  return s[Math.min(s.length - 1, Math.floor(q * s.length))]
}

export function useDerived(n = 2000) {
  const q = useLedger(n, 3000)
  const rows = q.data?.rows
  const calls = useMemo(() => providerCalls(rows), [rows])
  return { ...q, rows, calls }
}

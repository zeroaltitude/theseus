// Series and summaries derived from the ledger: the cockpit's instruments read the same append-only record the
// daemon writes, so every number on screen can be traced back to rows.
import { useMemo } from 'react'
import type { LedgerEntry } from '@protocol'
import { useRpc } from './rpc'
import { ledgerKind, type Tone } from './taxonomy'
import { providerCalls, type ProviderCall } from './calls'

// A billed call's shape and its reading are pure (calls.ts), so the tested modules can name them.
export { CALL_ROWS, providerCalls, totalIn, type ProviderCall, type RateLimit } from './calls'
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

// A turn's row and the rows that make it are pure (turns.ts), so the tested modules can name them (bundle 260).
export { turnRows, type TurnRow } from './turns'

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

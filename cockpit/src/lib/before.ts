// What stood before the rows the page holds (branch 339). The time machine folds the ledger from its first row; the page
// holds the newest day of it, so the fold starts here instead: each list as the daemon says it now, with what the rows
// since have changed taken back. Pure, so `npm test` runs it (test/before.test.ts).
//
// What the lists cannot say is left at its plainest: a session or an execution the rows changed was waiting for its next
// input, as one is between two turns, and a call that started before the rows and has ended is not among the calls.
import type { ActionInfo, ConfirmRequest, ExecutionInfo, HealthResult, LedgerEntry, SessionInfo, Usage } from '@protocol'
import type { Snap } from './timemachine'

export interface Now { sessions: SessionInfo[]; executions: ExecutionInfo[]; unsettled: ActionInfo[]; confirms: ConfirmRequest[]; health: HealthResult }

type D = Record<string, any>
const USAGE = ['input_tokens', 'output_tokens', 'cache_read_input_tokens', 'cache_creation_input_tokens', 'cache_creation_1h_input_tokens'] as const

/** `total` without what `parts` add to it. */
function less(total: Usage, parts: readonly D[]): Usage {
  const out = { ...total }
  for (const k of USAGE) if (out[k] !== undefined) out[k] = Math.max(0, parts.reduce((n, u) => n - Number(u[k] ?? 0), out[k] as number))
  return out
}

/** The fold's state just before `rows`, laid over `empty`. */
export function before(empty: Snap, rows: readonly LedgerEntry[], now: Now): Snap {
  if (!rows.length) return empty
  const first = rows[0].at_unix_ms
  const s = { ...empty, judge: { ...empty.judge, since: first } }
  // What the rows say of each session and each execution.
  const by = new Map<string, LedgerEntry[]>()
  for (const r of rows) {
    const exec = (r.data as D | null)?.execution_id
    for (const id of [r.session_id, r.kind.startsWith('execution.') || r.kind.startsWith('budget.') ? exec : null]) {
      if (typeof id !== 'string') continue
      const l = by.get(id)
      if (l) l.push(r)
      else by.set(id, [r])
    }
  }
  const data = (rs: readonly LedgerEntry[], kind: string): D[] => rs.filter((r) => r.kind === kind).map((r) => (r.data ?? {}) as D)
  const sum = (ds: readonly D[], k: string): number => ds.reduce((n, d) => n + Number(d[k] ?? 0), 0)
  const spentIn = new Map<string, number>()
  for (const x of now.sessions) {
    const mine = by.get(x.session_id) ?? []
    const calls = data(mine, 'provider.call')
    spentIn.set(x.session_id, sum(calls, 'cost_usd'))
    for (const [k, life] of [['retired', x.retired], ['supersededBy', x.superseded_by], ['supersedes', x.supersedes]] as const) {
      if (life && life.at_ms < first) s.lives.set(x.session_id, { ...s.lives.get(x.session_id), [k]: life })
    }
    if (x.created_at_unix_ms >= first) continue
    const ends = [...data(mine, 'turn.ended'), ...data(mine, 'turn.failed')]
    s.sessions.set(x.session_id, {
      created: x.created_at_unix_ms, turns: Math.max(0, x.turns - ends.length), usage: less(x.usage, calls.map((d) => d.usage ?? {})),
      cost: Math.max(0, x.cost_usd - sum(calls, 'cost_usd')), toolCalls: Math.max(0, x.tool_calls - sum(ends, 'tool_calls')),
      lastActive: Math.min(x.last_active_ms, first), execId: x.execution_id, profile: x.profile, model: x.model,
    })
  }
  for (const e of now.executions) {
    if (e.created_at_ms >= first) continue
    const mine = by.get(e.execution_id) ?? []
    const resets = data(mine, 'budget.reset').length
    const limits = data(mine, 'budget.limit_changed')
    const moved = mine.some((r) => r.kind.startsWith('execution.'))
    s.execs.set(e.execution_id, {
      session: e.session_id, kind: e.kind, state: moved ? 'waiting' : e.state, turns: Math.max(0, e.turns - data(mine, 'execution.running').length),
      limit: Number(limits[0]?.from_usd ?? e.budget.limit_usd), spent: resets ? 0 : Math.max(0, e.budget.spent_usd - (spentIn.get(e.session_id) ?? 0)),
      resets: Math.max(0, e.budget.resets - resets), created: e.created_at_ms, updated: Math.min(e.updated_at_ms, first),
      interrupted: Math.max(0, e.interrupted - data(mine, 'execution.interrupted').length), wakeOn: moved ? 'input' : e.waiting_on?.on ?? 'input',
      ...(moved || !e.ended_reason ? {} : { endedReason: e.ended_reason }),
    })
  }
  for (const a of now.unsettled) {
    if (a.planned_at_ms >= first) continue
    s.acts.set(a.correlation_id, {
      exec: a.execution_id, session: a.session_id ?? '', tool: a.tool, state: a.state, retry: a.retry_class, planned: a.planned_at_ms, authorized: a.authorized_at_ms,
      dispatched: a.dispatched_at_ms, deadline: a.deadline_at_ms, reserved: a.reserved_usd, confirmed: a.confirmed, cancel: a.cancel, verdict: a.verdict,
    })
    if (a.dispatched_at_ms && a.tool === 'proc.run') s.jobs.add(a.correlation_id)
  }
  for (const c of now.confirms) if (c.requested_at_ms < first) s.asks.set(c.correlation_id, c)
  for (const t of now.health.tightenings ?? []) if (t.at_ms < first) s.tight.set(t.tool, t)
  const calls = data(rows, 'provider.call')
  s.costTotal = Math.max(0, now.health.cost_usd_total - sum(calls, 'cost_usd'))
  s.usageTotal = less(now.health.usage_total, calls.map((d) => d.usage ?? {}))
  s.startedAt = Math.min(first, Date.now() - now.health.uptime_secs * 1000)
  s.profile = (rows.find((r) => r.kind === 'profile.changed')?.data as D | undefined)?.previous ?? now.health.profile
  return s
}

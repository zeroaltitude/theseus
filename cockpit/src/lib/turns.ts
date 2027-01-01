// A turn's row from its ledger rows (`turn.started`, `route.decided`, `turn.ended`, `turn.failed`): what a transcript's
// turn header and the Bridge read. Moved out of derive.ts in bundle 260 so `node --test` can run it with the header
// that draws it (test/turnheader.test.ts); derive.ts re-exports it.
import type { Decode, LedgerEntry, NodeInfo, TurnFallback, TurnNudge, TurnPromise, Usage } from '@protocol'
import { endedRoute, routedOf, type TurnRouted } from './route.ts'

export interface TurnRow {
  turn_id: string; session_id: string | null; start: number; end?: number; elapsed_ms?: number; first_token_ms?: number
  /** Its number in the session, where the page knows it. */
  n?: number
  loops?: number; tool_calls?: number; cost?: number; model?: string; stop?: string; failed?: boolean
  /** The thinking level the call that wrote the reply was sent with (`turn.ended`'s `level`, issue 147). */
  level?: string
  /** A failed turn's error and its class (`turn.failed`). */
  error?: string; errorClass?: string | null
  /** The turn's own tokens (`turn.ended`'s `usage`). */
  usage?: Usage
  /** Its calls' output tokens and the tokens written inside each call's writing window, the header's rate (`turn.ended`'s
   *  `decode`, issue 133). */
  decode?: Decode
  /** A refusal moved the turn to its model's fallback (`turn.ended`'s `fallback`, theseus-7gir.18). */
  fallback?: TurnFallback
  /** The harness nudged it once after an announced stop (`turn.ended`'s `nudged`, theseus-fh0u). */
  nudged?: TurnNudge
  /** What the harness did about a promise the reply ended on (`turn.ended`'s `promised`, issue 73). */
  promised?: TurnPromise
  /** How routing placed it (`route.decided`): its mode, and route.v3's effort (theseus-qe3v). */
  route?: TurnRouted
  /** The loops whose words are the turn's planning, as its `turn.ended` row says (issue 153); none for a turn that runs,
   *  failed or was stopped, which has no reply to fold them under. */
  planning?: number[]
}

/** The history's planning list, for the moment shown: now, or none while the time machine shows the past, since the list
 *  does not say when each turn ended (a turn whose row is here says it itself). */
export const planningNow = (planning: string[] | undefined, asOf: number | null): string[] | undefined => (asOf === null ? planning : undefined)

/** Whether a message is its turn's planning, which the transcript folds: by the turn's own row, which a moment before its
 *  end does not have (the time machine), else by the history's list (`known`), for a turn whose rows are not here. */
export const isPlanning = (t: TurnRow | undefined, n: Pick<NodeInfo, 'node_id' | 'kind' | 'loop_index'>, known?: string[]): boolean =>
  n.kind === 'assistant_message' && n.loop_index !== undefined && (t ? !!t.planning?.includes(n.loop_index) : !!known?.includes(n.node_id))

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
        loops: d.loops, tool_calls: d.tool_calls, cost: d.cost_usd, model: d.model, level: d.level ?? undefined, stop: d.stop_reason, failed: r.kind === 'turn.failed',
        usage: d.usage ?? undefined, decode: d.decode ?? undefined, fallback: d.fallback ?? undefined, nudged: d.nudged ?? undefined, promised: d.promised ?? undefined, planning: Array.isArray(d.planning) ? d.planning : undefined,
        ...(r.kind === 'turn.failed' ? { error: d.error ?? d.reason ?? d.message, errorClass: d.class ?? null } : {}),
      })
      // A detour sent back says where the turn ended (build 259).
      t.route = endedRoute(t.route, d)
      m.set(r.turn_id, t)
    }
  }
  return [...m.values()].sort((a, b) => a.start - b.start)
}

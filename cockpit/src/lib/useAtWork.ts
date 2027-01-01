// The small reads behind the bars, the Bridge and the boards (348): who is at work, what a turn was for, what waits for him,
// and what the three parts cost. No list of every session, execution or task is read for any of them.
import { useMemo } from 'react'
import { keepPreviousData } from '@tanstack/react-query'
import type { ConfirmRequest, FleetNowResult, LedgerSpendResult, SpendGroup, TaskListResult } from '@protocol'
import { waitingIds } from '@/ops/waits'
import { answered, asked, type Named } from './atwork'
import { short } from './format'
import { PARTS, type PartKey } from './river'
import { call, useRpc } from './rpc'

const NONE: never[] = []

/** Each place he talks in now and each task at work, once. */
export const useAtWork = () => useRpc<FleetNowResult>('fleet.now', undefined, 0).data?.at_work ?? NONE

export type NameOf = (session?: string | null, turn?: string | null) => string

/** What each of `rows` was for: its place's or its task's name, and the key it has in the sums. */
export function useNames(rows: readonly Named[]): { name: NameOf; keyOf: (session?: string | null, turn?: string | null) => string | undefined } {
  const of = useMemo(() => asked(rows), [rows])
  // The names stay with what they were asked for: while the next are read, the last ones stand.
  const queryFn = async () => ({ of, names: (await call<FleetNowResult>('fleet.now', { of })).names })
  const { data } = useRpc<Awaited<ReturnType<typeof queryFn>>>('fleet.now', { of }, 0, { queryFn, enabled: of.length > 0, placeholderData: keepPreviousData })
  return useMemo(() => {
    const get = answered(data?.of ?? NONE, data?.names ?? NONE)
    return { name: (s, t) => get(s, t)?.[1] ?? (s ? short(s) : '—'), keyOf: (s, t) => get(s, t)?.[0] }
  }, [data])
}

/** What waits for him, by the one count of every page, and the daemon's words on each. */
export function useWaiting() {
  const confirms = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 0).data?.confirms ?? NONE
  const needs = useRpc<TaskListResult>('task.list', { needs: true, bare: true }, 0).data?.needs
  return useMemo(() => ({ ids: waitingIds(needs, confirms), needs, confirms }), [needs, confirms])
}

/** What it was all for since `since`: the river's own sums, `limit` names of them by themselves. */
export function useParts(since: number | undefined, limit = 200): { groups: SpendGroup[]; of: Record<PartKey, number>; total: number; ready: boolean } {
  const { data } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', since_ms: since, limit }, 15_000, { placeholderData: keepPreviousData })
  return useMemo(() => {
    const groups = data?.groups ?? []
    const of = Object.fromEntries(PARTS.map((p) => [p, groups.filter((g) => g.part === p).reduce((a, g) => a + g.usd, 0)])) as Record<PartKey, number>
    return { groups, of, total: PARTS.reduce((a, p) => a + of[p], 0), ready: !!data && !data.building }
  }, [data])
}

/** This browser's midnight before `now`. */
export const midnight = (now: number) => new Date(now).setHours(0, 0, 0, 0)

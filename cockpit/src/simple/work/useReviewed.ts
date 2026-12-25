// Finished work marked reviewed from Work (GitHub issue 157): the daemon's one mark (`list.clear`), as on Ops, on Discord and
// in the terminal. What it would not clear it says why.
import { useCallback, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { ListClearResult } from '@protocol'
import { call } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { usePlanSaid } from '@/plan/usePlan'
import { wordsOf } from '@/ops/refusal'

export function useReviewed(): { mark: (executions: readonly string[]) => void; busy: boolean } {
  const qc = useQueryClient()
  const past = useAsOf((s) => s.t !== null)
  const [busy, setBusy] = useState(false)
  const say = usePlanSaid((s) => s.say)
  const mark = useCallback((executions: readonly string[]) => {
    setBusy(true)
    const told = (ok: boolean, words: string) => say({ ok, words, ids: [], at: Date.now() })
    void call<ListClearResult>('list.clear', { executions }).then(
      (r) => told(r.cleared.length > 0, r.cleared.length ? 'Marked reviewed. It is out of every list of what is finished, and stays on record.' : `Not marked: ${r.refused?.[0]?.why ?? 'there was nothing to mark'}.`),
      (e) => told(false, wordsOf(e)),
    ).finally(() => { setBusy(false); void qc.invalidateQueries({ queryKey: ['task.list'] }) })
  }, [qc, say])
  return { mark, busy: busy || past }
}

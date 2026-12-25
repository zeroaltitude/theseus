// The drawers he keeps open (GitHub issue 166): the daemon holds which, so the web, Discord and the terminal agree
// (`list.kept`, `list.keep`). One is changed at a time, so two pages do not take back what the other did.
import { useCallback, useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { ListKeptResult, Shelf } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { useOpsUi } from '@/ops/ui'
import { wordsOf } from '@/ops/refusal'
import { readDrawers } from '@/lib/shelf'

const NONE: Shelf[] = []
const EVERY = {}
const KEY = ['list.kept', EVERY]
/** Where this browser kept them before the daemon did: what is there is told to the daemon once, and is gone from here. */
const WAS = 'ops.drawers'
function takeOld(): Shelf[] {
  try { const raw = localStorage.getItem(WAS); if (raw === null) return []; localStorage.removeItem(WAS); return readDrawers(raw) } catch { return [] }
}

export function useKept(): { pinned: readonly Shelf[]; pin: (d: Shelf, keep: boolean) => void } {
  const qc = useQueryClient()
  const { data } = useRpc<ListKeptResult>('list.kept', EVERY, 0)
  const past = useAsOf((s) => s.t !== null)
  const pin = useCallback((drawer: Shelf, keep: boolean) => {
    if (past) return
    void call<ListKeptResult>('list.keep', { drawer, keep }).then((r) => qc.setQueryData(KEY, r), (e) => useOpsUi.getState().say(wordsOf(e)))
  }, [qc, past])
  const read = !!data && !past
  useEffect(() => { if (read) for (const d of takeOld()) pin(d, true) }, [read, pin])
  return { pinned: data?.kept ?? NONE, pin }
}

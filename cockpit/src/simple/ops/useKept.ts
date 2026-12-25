// The drawers he keeps open (GitHub issue 166): the daemon holds which, so the web, Discord and the terminal agree
// (`list.kept`, `list.keep`). One is changed at a time, so two pages do not take back what the other did.
import { useCallback, useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { ListKeptResult, Shelf } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { useOpsUi } from '@/ops/ui'
import { wordsOf } from '@/ops/refusal'
import { readDrawers, writeDrawers } from '@/lib/shelf'

const NONE: Shelf[] = []
const EVERY = {}
const KEY = ['list.kept', EVERY]
/** Where this browser kept them before the daemon did: each is told to the daemon, and is gone from here once that has it. */
const WAS = 'ops.drawers'
const old = (): Shelf[] => { try { return readDrawers(localStorage.getItem(WAS)) } catch { return [] } }
const forget = (d: Shelf) => { try { const left = old().filter((x) => x !== d); if (left.length) localStorage.setItem(WAS, writeDrawers(left)); else localStorage.removeItem(WAS) } catch { /* it is asked again the next time */ } }

export function useKept(): { pinned: readonly Shelf[]; pin: (d: Shelf, keep: boolean) => void } {
  const qc = useQueryClient()
  const { data } = useRpc<ListKeptResult>('list.kept', EVERY, 0)
  const past = useAsOf((s) => s.t !== null)
  const pin = useCallback((drawer: Shelf, keep: boolean) => {
    if (past) return
    void call<ListKeptResult>('list.keep', { drawer, keep }).then((r) => qc.setQueryData(KEY, r), (e) => useOpsUi.getState().say(wordsOf(e)))
  }, [qc, past])
  const read = !!data && !past
  useEffect(() => { if (read) for (const drawer of old()) void call<ListKeptResult>('list.keep', { drawer, keep: true }).then((r) => { forget(drawer); qc.setQueryData(KEY, r) }, () => {}) }, [read, qc])
  return { pinned: data?.kept ?? NONE, pin }
}

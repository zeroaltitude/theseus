// The one way a page changes what the owner plans (GitHub issue 157): `project.act`, then the reads the change touches
// read again, and what came of it kept to be said where the task stands, with its Undo, until he goes elsewhere.
import { useCallback, useState } from 'react'
import { create } from 'zustand'
import { useQueryClient } from '@tanstack/react-query'
import type { ChangesResult, PlanAct, PlanActResult, PlanChange, TaskRecord } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { actCall } from '@/lib/plans'
import { wordsOf } from '@/ops/refusal'

export interface SaidOf { ok: boolean; words: string; undo?: string; /** the tasks it is about */ ids: string[]; /** it put them somewhere else: where they are now is marked */ moved?: boolean; at: number }

/** The last act's sentence, and every task an act of this visit touched: such a task keeps its line, wherever its list
 *  would put it now, until the page is left. */
export const usePlanSaid = create<{ last: SaidOf | null; touched: Readonly<Record<string, SaidOf>>; say: (s: SaidOf) => void; hush: () => void; /** he goes elsewhere: what was said of the project he comes to goes with him */ leave: (to?: string | null) => void }>((set) => ({
  last: null,
  touched: {},
  say: (s) => set((x) => ({ last: s, touched: s.ok ? { ...x.touched, ...Object.fromEntries(s.ids.map((id) => [id, s])) } : x.touched })),
  hush: () => set({ last: null }),
  leave: (to) => set((x) => ({ last: x.last && to && x.last.ids.includes(to) ? x.last : null, touched: {} })),
}))

const TOUCHED = ['task.list', 'project.list', 'project.show', 'project.changes', 'project.next', 'project.links', 'project.week', 'project.habits']

const EVERY = {}
const NONE: readonly PlanChange[] = []
/** What was changed since he looked by another hand than his, the newest first: read on a push, never on a timer. */
export const useChanges = (): readonly PlanChange[] => useRpc<ChangesResult>('project.changes', EVERY, 0).data?.changes ?? NONE

export function usePlan() {
  const qc = useQueryClient()
  // The past is only looked at.
  const past = useAsOf((s) => s.t !== null)
  const [busy, setBusy] = useState(false)
  const say = usePlanSaid((s) => s.say)
  /** One act. `seen` are the records as the page shows them; the answer is null where it was refused, which is said. */
  const act = useCallback(async (a: PlanAct, seen: readonly Pick<TaskRecord, 'id' | 'version'>[] = [], key?: string): Promise<PlanActResult | null> => {
    setBusy(true)
    try {
      const r = await call<PlanActResult>('project.act', actCall(a, seen, key))
      for (const m of TOUCHED) void qc.invalidateQueries({ queryKey: [m] })
      say({ ok: true, words: r.said, undo: r.undo, ids: r.changed.map((t) => t.id), moved: a.do === 'move' || a.do === 'undo' || a.do === 'reopen', at: Date.now() })
      return r
    } catch (e) {
      say({ ok: false, words: wordsOf(e), ids: seen.map((t) => t.id), at: Date.now() })
      return null
    } finally { setBusy(false) }
  }, [qc, say])
  const undo = useCallback((id: string) => act({ do: 'undo', id }), [act])
  return { act, undo, busy, past }
}

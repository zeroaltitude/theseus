// What the Log has read (352): the last 24 hours, or from the day a link names; then what is new since its newest row, when
// the daemon says that something changed; and each older day, which is read before he asks for it, so that the button says
// what is in it. No timer, and nothing while the page is out of sight.
import { useCallback, useEffect, useRef, useState } from 'react'
import type { LogResult } from '@protocol'
import { joined, lastDay, midnightOf } from './log'
import { call, client, inSight, useConn, usePaused } from './rpc'

interface Older { since: number; read: LogResult }
interface State { since: number; head?: LogResult; /** the days before, the newest first; the last of them is not shown yet */ older: Older[]; error?: string }
/** Two reads of what is new are this far apart. */
const PAUSE_MS = 1000

const fresh = (now: number, at?: number): State => ({ since: Math.min(lastDay(now), at ? midnightOf(at) : Infinity), older: [] })

/** `then` is the time machine's moment, and nothing after it is shown; `at` what a link asks for. Another moment is another
 *  page (its `key`): what was read stands for one. */
export function useLog(then: number | undefined, at: number | undefined) {
  const open = useConn((s) => s.status === 'open')
  const [state, set] = useState<State>(() => fresh(then ?? Date.now(), at))
  const [days, show] = useState(0)
  const from = useRef(state.since)

  useEffect(() => {
    if (!open) return
    let over = false, busy = false, more = false, last = 0
    let timer: ReturnType<typeof setTimeout> | undefined
    const fail = (e: { message?: string }) => { if (!over) set((s) => ({ ...s, error: e?.message ?? String(e) })) }
    const read = async () => {
      const whole = last === 0
      const got = await call<LogResult>('log.read', { since_ms: from.current, ...(then ? { until_ms: then } : {}), ...(whole ? {} : { after: last }) })
      if (over) return
      last = got.last
      set((s) => ({ ...s, head: whole || !s.head ? got : joined(s.head, got), error: undefined }))
    }
    const again = () => {
      more = true
      if (over || busy || then || !inSight() || usePaused.getState().paused) return
      busy = true
      timer = setTimeout(() => { more = false; void read().catch(fail).finally(() => { busy = false; if (more) again() }) }, PAUSE_MS)
    }
    const seen = () => { if (more) again() }
    void read().catch(fail)
    const off = client.onNotify((m) => { if (m === 'execution.changed' || m === 'task.changed' || m === 'turn.ended' || m === 'confirm.resolved' || m === 'events.lost') again() })
    document.addEventListener('visibilitychange', seen)
    const go = usePaused.subscribe(seen)
    return () => { over = true; go(); clearTimeout(timer); off(); document.removeEventListener('visibilitychange', seen) }
  }, [open, then])

  // The next day back, once all that was read is shown.
  const back = state.older.at(-1)?.read ?? state.head
  const next = state.older.length === days ? back?.older : undefined
  const end = state.older.at(-1)?.since ?? state.since
  useEffect(() => {
    if (!open || !next) return
    let over = false
    const p = { since_ms: midnightOf(next[1]), until_ms: end - 1, to: next[0] }
    call<LogResult>('log.read', p).then((read) => { if (!over) set((s) => ({ ...s, older: [...s.older, { since: p.since_ms, read }] })) }).catch(() => {})
    return () => { over = true }
  }, [open, next, end])

  const shown = state.older.slice(0, days)
  // An hour further back than what is shown: the days are read on until it is there.
  const since = shown.at(-1)?.since ?? state.since
  if (at && at < since && state.older.length > days) show(days + 1)
  return {
    since,
    read: state.head && shown.reduce((newer, o) => ({ ...joined(o.read, newer), last: newer.last }), state.head),
    /** The day before all that is shown, for its button. */
    day: state.older[days], more: useCallback(() => show((n) => n + 1), []), error: state.error,
  }
}

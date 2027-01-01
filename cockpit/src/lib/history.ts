// The ledger's rows, in the page (theseus-logs, round two; the newest first, branch 339). One copy of the newest rows for
// every view that reads the ledger as a whole, and one of some kinds for a view that needs those alone, however old.
//
// - Newest first: a copy starts at the ledger's end and reads back as far as its views ask: a day, and at least `LEAST`
//   rows, unless one asks for more (the ship's log's picker, a page's range). A longer view reads on from where the copy
//   stands, never again what it has.
// - Cheap growth: what is read back joins the copy in steps, each as large as the copy, so a long read is copied, and
//   every view computed again, a few times in all and not at each page.
// - Following: every few seconds the rows after the last one. A copy of some kinds reads when the whole copy gained a
//   row of them. A page out of sight reads nothing, unless its sound is on.
// - Rows of the kinds in `BRIEF` come without their large fields: a third of a day's bytes, which no view of the whole
//   copy reads. A copy of traces or of one session has its rows whole, and the Ledger reads the one it opens.
import { useEffect, useMemo } from 'react'
import { create } from 'zustand'
import type { LedgerEntry, LedgerTailResult } from '@protocol'
import { call, inSight, useConn, usePaused } from './rpc'
import { enough, joined, Shelf, type Ask } from './walk.ts'

export const DAY_MS = 86_400_000
const LEAST = 2000
const FOLLOW_MS = 2500

/** The kinds whose large fields the whole copy leaves out. */
const BRIEF = ['judge.call', 'judge.report', 'turn.trace', 'memory.gated', 'memory.labeled', 'tool.notified', 'resident.peak', 'server.started']

interface Rows {
  /** The rows read, oldest first (by WAL position). */
  rows: LedgerEntry[]
  /** The last position read: the next read's `after`. */
  last: number
  /** `rows` begin at the ledger's first row, or its first of the copy's kinds. */
  whole: boolean
  /** The ledger's row count, as the last answer said. */
  total: number
  error?: string
}

export interface LedgerHistory extends Rows {
  /** What this view asked for is read. */
  ready: boolean
}

class Copy {
  readonly store = create<Rows>(() => ({ rows: [], last: 0, whole: false, total: 0 }))
  readonly asks = new Set<Ask>()
  /** The next page back ends before this position: at first past every one, undefined once the first row is read. */
  private cursor: number | undefined = Number.MAX_SAFE_INTEGER
  private reading = { on: false, back: false }
  private timer: ReturnType<typeof setTimeout> | undefined
  /** The rows this copy holds: of some kinds, of one session, or every one. */
  private readonly of: { kinds?: readonly string[]; session_id?: string }
  readonly part: boolean
  constructor(of: Copy['of'] = {}) { this.of = of; this.part = !!(of.kinds ?? of.session_id) }
  private readonly holds = (r: LedgerEntry) => (!this.of.kinds || this.of.kinds.includes(r.kind)) && (!this.of.session_id || r.session_id === this.of.session_id)

  private page(at: { before: number } | { after: number }) {
    // As many as a reader wants at least, when it says: a turn's trace is about 80 KB, and the daemon closes a connection
    // that has too much to send.
    const n = this.part ? Math.min(1000, Math.max(...[...this.asks].map((a) => a.least)) || 1000) : 1000
    return call<LedgerTailResult>('ledger.tail', { n, ...at, ...this.of, ...(!this.of.session_id && !this.of.kinds?.includes('turn.trace') && { brief: BRIEF }) })
  }

  /** Read one way at a time each: back from the oldest row, and on from the last. */
  private async once(way: 'on' | 'back', read: () => Promise<void>): Promise<void> {
    if (this.reading[way]) return
    this.reading[way] = true
    try { await read() } catch (e) {
      this.store.setState({ error: String((e as { message?: string })?.message ?? e) })
    } finally { this.reading[way] = false }
  }

  /** Read back until every reader has what it asked for. */
  private back = () => this.once('back', async () => {
    let pages: LedgerEntry[][] = []
    let { length: n, 0: oldest } = this.store.getState().rows
    const join = (total?: number) => this.store.setState((st) => {
      const rows = joined(pages, st.rows)
      pages = []
      return { rows, last: Math.max(st.last, rows.at(-1)?.position ?? 0), whole: this.cursor === undefined, ...(total === undefined ? {} : { total, error: undefined }) }
    })
    try {
      while (this.cursor !== undefined && this.asks.size && !enough(this.asks, n, oldest?.at_unix_ms)) {
        const r = await this.page({ before: this.cursor })
        this.cursor = r.older
        pages.push(r.rows)
        n += r.rows.length
        oldest = r.rows[0] ?? oldest
        if (n >= 2 * this.store.getState().rows.length || r.older === undefined || enough(this.asks, n, oldest?.at_unix_ms)) join(r.total)
      }
    } finally { if (pages.length) join() }
  })

  /** Read the rows after the last one. */
  private on = () => this.once('on', async () => {
    for (let after: number | undefined = this.store.getState().last; after !== undefined;) {
      const r: LedgerTailResult = await this.page({ after })
      after = r.next
      // Nothing new: no new state, so no view draws again for a quiet read.
      this.store.setState((st) => {
        const fresh = r.rows.filter((x) => x.position > st.last)
        return fresh.length || st.error ? { rows: st.rows.concat(fresh), last: fresh.at(-1)?.position ?? st.last, total: r.total, error: undefined } : st
      })
    }
  })

  /** Read what is asked for, then follow: one loop, which a second view never doubles. */
  follow = (): void => {
    clearTimeout(this.timer)
    this.timer = undefined
    if (!this.asks.size) return
    const st = this.store.getState()
    void Promise.all([st.last || st.whole ? this.on() : undefined, this.back()]).then(() => {
      if (this.asks.size && !this.timer && !this.part && !usePaused.getState().paused && inSight()) this.timer = setTimeout(this.follow, FOLLOW_MS)
    })
  }

  /** The whole copy gained rows: this one reads on when some are its own. */
  heard(rows: LedgerEntry[]): void { if (this.asks.size && rows.some(this.holds)) this.follow() }

  /** A view reads this copy, until the returned call. */
  hold(ask: Ask, later = 0): () => void {
    this.asks.add(ask)
    const wait = later && !this.store.getState().rows.length ? setTimeout(this.follow, later) : undefined
    if (!wait) this.follow()
    return () => {
      this.asks.delete(ask)
      clearTimeout(wait)
      if (!this.asks.size) { clearTimeout(this.timer); this.timer = undefined }
    }
  }
}

const whole = new Copy()
export const useLedgerHistory = whole.store
/** The copies of some kinds or of a session, each let go five minutes after its last reader; the whole copy stays. */
const copies = new Shelf((key) => new Copy(JSON.parse(key) as ConstructorParameters<typeof Copy>[0]), 5 * 60_000)

/** Read the rows after the last one now: the heartbeat bar's refresh, paused or not. */
export const readNow = (): void => whole.follow()

// Going on after a pause, and a page back in sight: follow again. (A new connection mounts its views' reads anew.)
usePaused.subscribe((s, prev) => { if (prev.paused && !s.paused) readNow() })
document.addEventListener('visibilitychange', () => { if (inSight()) readNow() })
onNewRows((rows) => { for (const c of copies.values()) c.heard(rows) })

/** How far back `t` lies, in whole days: a number that stands while a drag moves the moment. */
export const backTo = (t: number): number => Math.max(1, Math.ceil((Date.now() - t) / DAY_MS)) * DAY_MS

/** How long the ship's log lets a page land before its first read: the landing view's own reads and first frame (the
 *  Ship's) come first. */
const UNHURRIED_MS = 300

/** Hold a copy while mounted: what it reads is asked for, and nothing draws again for it. */
const useAsk = (c: Copy, back: number, least: number, later = 0): Ask => {
  const open = useConn((s) => s.status === 'open')
  const ask = useMemo<Ask>(() => ({ since: Date.now() - back, least }), [back, least])
  useEffect(() => (open ? c.hold(ask, later) : undefined), [open, c, ask, later])
  return ask
}

const useCopy = (c: Copy, back: number, least: number, later = 0): LedgerHistory => {
  const ask = useAsk(c, back, least, later)
  const st = c.store()
  return useMemo(() => ({ ...st, ready: st.whole || (st.rows.length > 0 && enough([ask], st.rows.length, st.rows[0].at_unix_ms)) }), [st, ask])
}

/** The ledger's newest rows, kept fresh while mounted: those of the last `back` ms (Infinity is every row). Every caller
 *  shares one copy and one follower. `unhurried` (the ship's log, on every page) starts the first read only after the
 *  page has landed, unless a view needs it sooner. */
export const useHistoryRows = (unhurried = false, back = DAY_MS): LedgerHistory => useCopy(whole, back, LEAST, unhurried ? UNHURRIED_MS : 0)

/** With a session: its rows of every kind. */
export const NO_KINDS: readonly string[] = []

/** The rows of some kinds, kept fresh while mounted: those of the last `back` ms (Infinity is every one), and
 *  at least the newest `least` however old; of one session, when it is named. With neither, the whole copy. */
export function useKindRows(kinds: readonly string[], back = Infinity, least = 0, session?: string): LedgerHistory {
  // The whole copy says when a row of them came.
  useAsk(whole, 0, 1, UNHURRIED_MS)
  const key = kinds.length || session ? JSON.stringify({ kinds: kinds.length ? kinds : undefined, session_id: session }) : undefined
  useEffect(() => (key ? copies.use(key) : undefined), [key])
  return useCopy(key ? copies.get(key) : whole, back, least)
}

/** Hear the rows the page's copy gains at its end from now on, each batch oldest first: for a hook that acts on new rows
 *  (the Ship's horn and flare) without drawing again on every read. It reads nothing itself: the copy is followed while a
 *  view holds `useHistoryRows`. Returns the unsubscribe. */
export function onNewRows(fn: (rows: LedgerEntry[]) => void): () => void {
  let seen = useLedgerHistory.getState().last
  return useLedgerHistory.subscribe((st) => {
    if (st.last <= seen) return
    const fresh: LedgerEntry[] = []
    for (let i = st.rows.length - 1; i >= 0 && st.rows[i].position > seen; i--) fresh.push(st.rows[i])
    seen = st.last
    fn(fresh.reverse())
  })
}

// The Ship's data (theseus-logs; one read for the whole chart, 344): the existing protocol reads and pushes, composed.
// Nothing here is invented: a flare is a node that arrived, a gear is a job dispatched and not settled, a stream is a
// model.delta.
//
// - `ship.deck`: her benches, the boats and who helps them, with their sessions. The push reads it again. No list of every
//   session, execution or task is read, but under the time machine, whose fold is made from them.
// - Lights: a session that works or waits for him is watched (session.watch) and its newest nodes read, again at each
//   node.written; and the nodes of the one bench he goes close to. Every other bench is told by its turn's row.
// - L1 and jobs: a call node's gate decision (`class: "l1"`), tool.started and tool.ended, and the actions in flight:
//   action.list's newest 500, and every action not settled however old (theseus-hnof.3). Both are read again when a push
//   says a call started or ended, at most once a second.
// - The ports: place.list. The planks: the ledger's rows of what main took and of each start (`planks.ts`).
// - Flares: a failure's push (turn.failed, or execution.changed into failed), or its turn.failed row in the page's one
//   copy of the ledger; once a failure, whichever comes first (`flares.ts`).
//
// What the pushes say lives in a small store per mounted Ship, replaced (never mutated) on each change, so a render
// reads only state.
import { useEffect, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { createStore, useStore } from 'zustand'
import { keepPreviousData } from '@tanstack/react-query'
import type {
  ActionInfo, ConfirmRequest, ExecutionView, Health, LedgerSpendResult, NodeInfo, PlaceListResult, SessionHistoryResult, ShipDeckResult,
} from '@protocol'
import { backTo, DAY_MS, onNewRows, useKindRows, useLedgerHistory } from '@/lib/history'
import { call, client, useConn, useRpc } from '@/lib/rpc'
import type { World } from '@/lib/timemachine'
import { shipModel, type Span } from './benches.ts'
import { flareOf, flaresOfRows, isStoppingFailure, newFlares } from './flares.ts'
import { buildModel, type ShipModel } from './model'
import { PLANK_ROWS, planksOf } from './planks.ts'
import { tpmOf } from './sea.ts'
import { mergeActions } from './watch.ts'
import { endsJob, jobsRunning } from './jobs.ts'

type D = Record<string, unknown>

export interface ShipData {
  model: ShipModel | null
  /** How much of the graph is read, 0 to 1: the plank strip fills with it. */
  progress: number
  health?: Health
  /** Tokens a minute, from the provider.call rows of the last minute. */
  tpm: number | null
  /** Facts that arrived live in the last minute: the plank strip's gold. */
  arrivals: number
  synthetic: boolean
  error?: string
  /** The time machine's moment, when the Ship shows the past: the gauges read the fold, not health. */
  past?: World
  /** The calls: action.list's newest and every one not settled however old, or the fold's at the time machine's
   *  moment. The watch reads them. */
  actions?: ActionInfo[]
  /** The questions waiting for the operator (confirm.list), or the fold's. */
  confirms?: ConfirmRequest[]
  /** The daemon's deck: how many boats came back, and who works now. */
  deck?: ShipDeckResult
  /** How many planks came in the seven days before the moment; absent until they are read. */
  freshPlanks?: number
  /** What today cost, by the three parts and their names. */
  today?: LedgerSpendResult
}

const NONE = new Map<string, number>()

/** How often the calls are read when no push says to, and how many of a session's newest nodes are read. */
const ACTIONS_MS = 10_000
const NEW_NODES_N = 200
/** How much of a node's text is read: its light's hover card shows 160 characters of it. */
const NODE_CLIP = 200
const MINUTE = 60_000

interface Live {
  nodes: Map<string, NodeInfo>
  /** The sessions whose nodes were read. */
  read: Set<string>
  born: Map<string, number>
  l1: Set<string>
  running: Set<string>
  /** Jobs a `tool.ended` ended (not a background placeholder): a stale action list must not run them again. */
  ended: Set<string>
  streaming: Map<string, number>
  failedAt: Map<string, number>
  reports: Map<string, number>
  /** Session id → the turn it runs now (turn.started, until turn.ended or turn.failed): its bench rows. */
  active: Map<string, string>
  knownSessions: Set<string> | null
  bornSessions: Map<string, number>
  arrivals: number[]
  /** A slow clock (the gold planks of the last hour, a stream gone quiet). */
  now: number
}

const fresh = (): Live => ({
  nodes: new Map(), read: new Set(), born: new Map(), l1: new Set(), running: new Set(), ended: new Set(), streaming: new Map(), failedAt: new Map(),
  reports: new Map(), active: new Map(), knownSessions: null, bornSessions: new Map(), arrivals: [], now: Date.now(),
})

/** Merge nodes into the store; with `arrivals`, those it did not have arrived live (their flare). */
function mergeNodes(s: Live, list: NodeInfo[], arrivals = true): Partial<Live> | Live {
  let nodes: Map<string, NodeInfo> | null = null
  let born: Map<string, number> | null = null
  const t = Date.now()
  for (const n of list) {
    const o = s.nodes.get(n.node_id)
    if (o && o.text === n.text && JSON.stringify(o.detail) === JSON.stringify(n.detail)) continue
    nodes ??= new Map(s.nodes)
    nodes.set(n.node_id, n)
    if (!o && arrivals) {
      born ??= new Map(s.born)
      born.set(n.node_id, t)
    }
  }
  if (!nodes) return s
  return born ? { nodes, born, arrivals: [...s.arrivals, t] } : { nodes }
}

/** A session's nodes merged, and the session marked read; a first read of it is history, a later one news. */
function mergeRead(s: Live, sid: string, list: NodeInfo[]): Partial<Live> {
  const m = mergeNodes(s, list, s.read.has(sid))
  const read = withSet(s.read, sid, true)
  return m === s ? { read } : { ...m, read }
}

const withSet = <T,>(set: Set<T>, v: T, on: boolean): Set<T> => {
  if (set.has(v) === on) return set
  const n = new Set(set)
  if (on) n.add(v)
  else n.delete(v)
  return n
}
const withMap = <K, V>(m: Map<K, V>, k: K, v: V | undefined): Map<K, V> => {
  const n = new Map(m)
  if (v === undefined) n.delete(k)
  else n.set(k, v)
  return n
}

/** The live fleet, from the daemon; or, with the time machine's `world`, the fleet as it was at its moment: the
 *  sessions, executions, questions, jobs, and shields folded from the ledger, and the lights up to that moment. */
export function useShipLive(near: { session: string; position: number } | undefined, world: World | null, span: Span = 'day'): ShipData {
  const queries = useQueryClient()
  const open = useConn((s) => s.status === 'open')
  const [store] = useState(() => createStore<Live>(fresh))
  const st = useStore(store)

  // The deck, and today's sums: at the time machine's moment, to the minute, so a drag asks a few times and no more.
  const at = world ? Math.ceil(world.t / MINUTE) * MINUTE : undefined
  const { data: deck } = useRpc<ShipDeckResult>('ship.deck', at ? { at_ms: at } : {}, 0, { placeholderData: keepPreviousData })
  const midnight = new Date(world?.t ?? st.now).setHours(0, 0, 0, 0)
  const { data: today } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', since_ms: midnight, ...(at ? { until_ms: at } : {}), limit: 200 }, MINUTE, { placeholderData: keepPreviousData })
  const { data: pl } = useRpc<PlaceListResult>('place.list', undefined, 0)
  // A week of them before the moment, and a day more, for the start that the first of them followed.
  const planks = useKindRows(PLANK_ROWS, 8 * DAY_MS + (world ? backTo(world.t) : 0), 120)
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 2000)
  const { data: health } = useRpc<Health>('health', undefined, 2000)
  // The jobs in the sandbox and the model calls of the last minute: from the page's one copy of the ledger, which the
  // watch holds. The set is the same object until a job joins it, so a new row alone builds no new model.
  const rows = useLedgerHistory((s) => s.rows)
  const boxed = useMemo(() => rows.flatMap((r) => { const d = r.kind === 'tool.job_started' ? r.data as D | null : null; return d?.class === 'l1' && typeof d.correlation_id === 'string' ? [d.correlation_id] : [] }).join(), [rows])
  const { data: al } = useRpc<{ actions: ActionInfo[] }>('action.list', { execution_id: null, n: 500 }, ACTIONS_MS)
  // The newest 500 count model calls too: after 500 later calls a job running for hours drops out of them. Every
  // action not settled, however old, read beside them, keeps it (and every question waiting) on the Ship.
  const { data: ul } = useRpc<{ actions: ActionInfo[] }>('action.list', { unsettled: true }, ACTIONS_MS)
  const actions = useMemo(() => mergeActions(al?.actions, ul?.actions), [al, ul])

  // A session's newest nodes, read again shortly after it says it wrote one (debounced per session).
  const pending = useRef(new Map<string, ReturnType<typeof setTimeout>>())
  const [readSession] = useState(() => (sid: string, delay = 120) => {
    if (pending.current.has(sid)) return
    pending.current.set(sid, setTimeout(() => {
      pending.current.delete(sid)
      call<{ nodes: NodeInfo[] }>('node.list', { session_id: sid, kind: null, n: NEW_NODES_N, clip: NODE_CLIP })
        .then((r) => store.setState((s) => mergeRead(s, sid, r.nodes)))
        .catch(() => {})
    }, delay))
  })

  // Every session on the chart that works or waits for him: those are watched, and their nodes read.
  const working = useMemo(() => {
    const ids = new Set(Object.keys(deck?.now ?? {}))
    for (const s of deck?.sessions ?? []) if (s.attention?.level === 'working' || s.attention?.level === 'needs_you') ids.add(s.session_id)
    return [...ids].sort().join(',')
  }, [deck])

  // The bench he goes close to: the nodes before its row are its own. They are its history, and flare nothing.
  const { data: close } = useRpc<SessionHistoryResult>('session.history', { session_id: near?.session, n: NEW_NODES_N, before: (near?.position ?? 0) + 1 }, 0, { enabled: !!near })
  useEffect(() => { if (close) store.setState((s) => mergeNodes(s, close.nodes, false)) }, [close, store])

  // What the pushes say.
  const turnSession = useRef(new Map<string, string>())
  // The failures flared (`flares.ts`): the pushes and the ledger's rows say some of them twice.
  const [flares] = useState(newFlares)
  useEffect(() => {
    const arrive = (s: Live) => [...s.arrivals, Date.now()]
    let asked: ReturnType<typeof setTimeout> | undefined
    const off = client.onNotify((method, params) => {
      if (method === 'tool.started' || method === 'tool.ended' || method === 'execution.changed') asked ??= setTimeout(() => { asked = undefined; void queries.invalidateQueries({ queryKey: ['action.list'] }) }, 1000)
      const p = (params ?? {}) as D
      const sid = typeof p.session_id === 'string' ? p.session_id : undefined
      const cid = typeof p.correlation_id === 'string' ? p.correlation_id : undefined
      switch (method) {
        case 'node.written':
          if (sid) readSession(sid)
          break
        case 'turn.started':
          if (sid && typeof p.turn_id === 'string') turnSession.current.set(p.turn_id, sid)
          store.setState((s) => ({ arrivals: arrive(s), active: sid && typeof p.turn_id === 'string' ? withMap(s.active, sid, p.turn_id) : s.active }))
          break
        case 'model.delta': {
          const s0 = typeof p.turn_id === 'string' ? turnSession.current.get(p.turn_id) : undefined
          if (!s0) break
          // At most a few updates a second: the stream's light pulses on its own.
          const was = store.getState().streaming.get(s0) ?? 0
          if (Date.now() - was > 1500) store.setState((s) => ({ streaming: withMap(s.streaming, s0, Date.now()) }))
          break
        }
        case 'tool.started':
          if (cid) {
            store.setState((s) => ({
              l1: p.class === 'l1' ? withSet(s.l1, cid, true) : s.l1,
              running: p.backend === 'job' ? withSet(s.running, cid, true) : s.running,
              arrivals: arrive(s),
            }))
          }
          break
        case 'tool.ended':
          store.setState((s) => ({
            running: cid ? withSet(s.running, cid, false) : s.running,
            ended: cid && endsJob(p.status) ? withSet(s.ended, cid, true) : s.ended,
            streaming: sid && s.streaming.has(sid) ? withMap(s.streaming, sid, undefined) : s.streaming,
          }))
          break
        case 'turn.ended':
          if (sid) store.setState((s) => ({
            streaming: s.streaming.has(sid) ? withMap(s.streaming, sid, undefined) : s.streaming, arrivals: arrive(s),
            active: s.active.get(sid) === p.turn_id ? withMap(s.active, sid, undefined) : s.active,
          }))
          break
        case 'turn.failed':
          if (sid) {
            const flare = !isStoppingFailure(p) && flareOf(flares, { session: sid, turn: typeof p.turn_id === 'string' ? p.turn_id : null, heard: Date.now() })
            store.setState((s) => ({
              failedAt: flare ? withMap(s.failedAt, sid, Date.now()) : s.failedAt, streaming: withMap(s.streaming, sid, undefined), arrivals: arrive(s),
              active: s.active.has(sid) ? withMap(s.active, sid, undefined) : s.active,
            }))
          }
          break
        case 'execution.changed': {
          const v = p as unknown as ExecutionView
          const failed = v.state === 'failed' && !!v.previous && v.previous !== 'failed'
            && flareOf(flares, { session: v.session_id, heard: Date.now(), at: typeof v.at_ms === 'number' ? v.at_ms : undefined })
          const reported = v.kind === 'task' && (v.state === 'complete' || v.state === 'succeeded') && !!v.previous && v.previous !== v.state
          if (failed || reported) {
            store.setState((s) => ({
              failedAt: failed ? withMap(s.failedAt, v.session_id, Date.now()) : s.failedAt,
              reports: reported ? withMap(s.reports, v.session_id, Date.now()) : s.reports,
            }))
          }
          if (v.session_id) readSession(v.session_id, 300)
          break
        }
        case 'events.lost':
          for (const id of watched.current.keys()) readSession(id, 0)
          void queries.invalidateQueries()
          break
      }
    })
    return () => { off(); clearTimeout(asked) }
  }, [store, queries, readSession, flares])

  // A turn that fails in a session the Ship does not watch (a model the daemon cannot price fails before it runs) says
  // so only in the ledger: its row in the page's one copy (it reads nothing more for this) flares the ship a few
  // seconds later, once with the push that may have said it first. Only rows from when the Ship opened.
  useEffect(() => {
    const since = Date.now()
    return onNewRows((rows) => {
      const now = Date.now()
      const sids = flaresOfRows(flares, rows, since, now)
      if (sids.length) store.setState((s) => ({ failedAt: sids.reduce((m, sid) => withMap(m, sid, now), s.failedAt) }))
    })
  }, [store, flares])

  // Watch every one of them; let go a little after it stops.
  const watched = useRef(new Map<string, ReturnType<typeof setTimeout> | null>())
  useEffect(() => {
    if (!open) return
    const want = new Set(working ? working.split(',') : [])
    for (const id of want) {
      const w = watched.current.get(id)
      if (w === undefined) {
        watched.current.set(id, null)
        client.call('session.watch', { session_id: id }).then(() => readSession(id, 0)).catch(() => {})
      } else if (w) { clearTimeout(w); watched.current.set(id, null) }
    }
    for (const [id, w] of watched.current) {
      if (want.has(id) || w) continue
      watched.current.set(id, setTimeout(() => {
        watched.current.delete(id)
        client.call('session.unwatch', { session_id: id }).catch(() => {})
      }, 15_000))
    }
  }, [working, open, readSession])
  // A reconnect forgets every watch: start again.
  useEffect(() => client.onOpen(() => { watched.current.clear() }), [])

  // A boat that is launched while we watch flares in.
  useEffect(() => {
    if (!deck || world) return
    store.setState((s) => {
      const ids = deck.boats.map((b) => b.session_id)
      if (!s.knownSessions) return { knownSessions: new Set(ids) }
      const fresh = ids.filter((x) => !s.knownSessions!.has(x))
      if (!fresh.length) return s
      const born = new Map(s.bornSessions)
      for (const x of fresh) born.set(x, Date.now())
      return { knownSessions: new Set([...s.knownSessions, ...fresh]), bornSessions: born, arrivals: [...s.arrivals, Date.now()] }
    })
  }, [deck, world, store])

  // The slow clock: often while something streams, else twice a minute. It also lets old arrivals go.
  const streamingNow = st.streaming.size > 0
  useEffect(() => {
    const t = setInterval(() => {
      const now = Date.now()
      store.setState((s) => ({ now, arrivals: s.arrivals.filter((a) => a > now - 60_000) }))
    }, streamingNow ? 2000 : 30_000)
    return () => clearInterval(t)
  }, [streamingNow, store])

  // Jobs a cancel verified gone (18a's verdicts on the actions): collapsed shields, at the time the job settled. The
  // engine animates a collapse that settles while the page is open, and draws an older one collapsed.
  const cancelled = useMemo(() => {
    const m = new Map<string, number>()
    for (const a of actions ?? []) {
      if (a.verdict?.state === 'termination_verified') m.set(a.correlation_id, a.settled_at_ms ?? 0)
    }
    return m
  }, [actions])

  const wood = useMemo(() => planksOf(planks.rows, (world?.t ?? st.now) - 7 * DAY_MS, world?.t), [planks.rows, world?.t, st.now])
  const model = useMemo(() => {
    if (!deck) return null
    const mine = today?.groups.filter((g) => g.part === 'place')
    const d = {
      deck, said: world ? [] : pl?.places ?? [], planks: wood.drawn, read: [...st.nodes.values()], span,
      ...(today && !today.building && mine ? { today: { turns: mine.reduce((n, g) => n + g.turns, 0), usd: mine.reduce((n, g) => n + g.usd, 0) } } : {}),
    }
    if (world) {
      // The past: nothing flares or streams; the fold says what ran, waited, and was shielded then.
      const then = new Map(world.sessions.map((s) => [s.session_id, s]))
      return shipModel({ ...d, then: (id) => then.get(id) }, {
        executions: world.executions, tasks: world.tasks, confirms: world.confirms, l1: world.l1, jobsRunning: world.jobsRunning,
        streaming: NONE, failedAt: NONE, reports: NONE, born: NONE, bornSessions: NONE, reserved: world.reserved,
        cancelled: new Map(world.actions.filter((a) => a.verdict?.state === 'termination_verified').map((a) => [a.correlation_id, a.settled_at_ms ?? 0])),
        reach: [], now: world.t, asOf: world.t,
      })
    }
    const l1 = new Set([...st.l1, ...boxed.split(',')])
    // Jobs running: dispatched and not settled (the action list), and those tool.started said began.
    const run = jobsRunning(st.running, st.ended, cancelled, actions ?? [])
    const reserved = new Map<string, number>()
    for (const a of actions ?? []) {
      if (!a.settled_at_ms && a.reserved_usd > 0) reserved.set(a.execution_id, (reserved.get(a.execution_id) ?? 0) + a.reserved_usd)
    }
    return shipModel(d, {
      executions: [], tasks: [], confirms: cl?.confirms ?? [], l1, jobsRunning: run, streaming: st.streaming, failedAt: st.failedAt, reports: st.reports,
      born: st.born, bornSessions: st.bornSessions, reserved, cancelled, reach: [], active: st.active, now: st.now,
    })
  }, [world, deck, today, pl, wood, span, cl, boxed, actions, cancelled, st.nodes, st.l1, st.running, st.ended, st.streaming, st.failedAt, st.reports, st.born, st.bornSessions, st.active, st.now])

  const tpm = useMemo(() => (rows.length ? tpmOf(rows, Math.max(st.now, rows[rows.length - 1].at_unix_ms)) : null), [rows, st.now])

  return {
    model, progress: deck ? 1 : 0.3, health, tpm: world ? world.gauges.tpm : tpm, arrivals: world ? 0 : st.arrivals.length,
    synthetic: false, ...(world ? { past: world } : {}), deck, today, ...(planks.ready ? { freshPlanks: wood.fresh } : {}),
    actions: world ? world.actions : actions, confirms: world ? world.confirms : cl?.confirms,
  }
}

/** The dev-only synthetic fleet (10,000 nodes in 200 sessions), for measuring. Never in a production build. */
export function useShipSynthetic(): ShipData {
  const [model, setModel] = useState<ShipModel | null>(null)
  useEffect(() => {
    if (!(import.meta.env.DEV || import.meta.env.MODE === 'bench')) return
    let gone = false
    import('./synth').then(({ synthInput }) => {
      if (!gone) setModel(buildModel(synthInput(Date.now())))
    })
    return () => { gone = true }
  }, [])
  return { model, progress: model ? 1 : 0.3, tpm: null, arrivals: 0, synthetic: true }
}

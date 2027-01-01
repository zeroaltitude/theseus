// The Ship's data (theseus-logs): the existing protocol reads and pushes, composed. Nothing here is invented: a
// flare is a node that arrived, a gear is a job dispatched and not settled, a stream is a model.delta.
//
// - The fleet: session.list, execution.list, task.list, and confirm.list, which the push keeps fresh
//   (executions.watch, bound in rpc.ts).
// - The benches: the turns' own rows of the last week (`benches.ts`), for the ships the page shows and no others: the
//   newest twenty of the state chosen, the rest on "Load all" (`readplan.ts`, GitHub issue 37). The lights: node.list,
//   for a session that works, waits for him or is selected. A session that works is watched (session.watch) while it works, and each
//   node.written reads its nodes again.
// - L1 and jobs: a call node's gate decision (`class: "l1"`); for a node from before, tool.job_started rows and
//   tool.started pushes; and tool.ended and the actions in flight: action.list's newest 500, and every action not
//   settled however old (its `unsettled` read, theseus-hnof.3), so a job that has run for hours keeps its gear. Both are
//   read again when a push says a call started or ended, at most once a second.
// - Reach: node.reach for the selected vessel's nodes, read only while it is selected.
// - Flares: a failure's push (turn.failed, or execution.changed into failed), or its turn.failed row in the page's one
//   copy of the ledger, for a session the Ship does not watch; once a failure, whichever comes first (`flares.ts`).
//
// What the pushes say lives in a small store per mounted Ship, replaced (never mutated) on each change, so a render
// reads only state.
import { useEffect, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { createStore, useStore } from 'zustand'
import type {
  ActionInfo, ConfirmRequest, ExecutionInfo, ExecutionView, Health, NodeInfo, NodeReachResult, ProfileListResult,
  SessionInfo, TaskInfo,
} from '@protocol'
import { backTo, onNewRows, useKindRows, useLedgerHistory } from '@/lib/history'
import { call, client, useConn, useRpc } from '@/lib/rpc'
import type { ShipFilter } from '@/lib/sessionState'
import type { World } from '@/lib/timemachine'
import { benchNodes, tellPlain, TURN_ROWS } from './benches.ts'
import { flareOf, flaresOfRows, isStoppingFailure, newFlares } from './flares.ts'
import { buildModel, type ReachLink, type ShipModel } from './model'
import { tpmOf } from './sea.ts'
import { mergeActions } from './watch.ts'
import { endsJob, jobsRunning } from './jobs.ts'
import { createReader, NODE_CLIP, readPlan, SESSION_NODES_N, type Reader } from './readplan.ts'

type D = Record<string, unknown>

export interface ShipData {
  model: ShipModel | null
  /** How much of the graph is read, 0 to 1: the plank strip fills with it. */
  progress: number
  health?: Health
  profiles?: ProfileListResult
  /** Tokens a minute, from the provider.call rows of the last minute. */
  tpm: number | null
  /** Facts that arrived live in the last minute: the plank strip's gold. */
  arrivals: number
  synthetic: boolean
  error?: string
  /** The time machine's moment, when the Ship shows the past: the gauges read the fold, not health. */
  past?: World
  /** The selected vessel's currents come from its newest `read` nodes of `total`, when it has more than that. */
  reachCap?: { read: number; total: number }
  /** The calls: action.list's newest and every one not settled however old, or the fold's at the time machine's
   *  moment. The watch reads them. */
  actions?: ActionInfo[]
  /** The questions waiting for the operator (confirm.list), or the fold's. */
  confirms?: ConfirmRequest[]
  /** The sessions whose nodes were read: the Ship draws these, and the visitors. Absent: all of them (synthetic). */
  readIds?: ReadonlySet<string>
  /** Of the chosen state's conversations, how many there are and how many wait for `loadAll`. */
  reads?: { total: number; rest: number; loadAll: () => void }
  /** How much of a later read (another state, "Load all") is done, 0 to 1; absent when none is under way. */
  batch?: number
}

const NONE = new Map<string, number>()

/** How often the calls are read when no push says to, and how many of a read session's newest nodes a push reads
 *  again. */
const ACTIONS_MS = 10_000
const WEEK_MS = 604_800_000
const NEW_NODES_N = 200

/** The nodes of the selected vessel whose reach is read (`node.reach` is one call a node): the newest. */
export const REACH_N = 160

interface Live {
  nodes: Map<string, NodeInfo>
  /** The node ids of the first read: anything not among them arrived while we watched. */
  known: Set<string> | null
  /** The sessions whose nodes were read (the Ship draws these), and how much of a later read is done. */
  read: Set<string>
  batch?: number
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
  reach: ReachLink[]
  /** How many of the selected vessel's nodes the reach read covers, of how many it has. */
  reachOf: { read: number; total: number } | null
  progress: number
  error?: string
  /** A slow clock (the gold planks of the last hour, a stream gone quiet). */
  now: number
}

const fresh = (): Live => ({
  nodes: new Map(), known: null, read: new Set(), born: new Map(), l1: new Set(), running: new Set(), ended: new Set(), streaming: new Map(), failedAt: new Map(),
  reports: new Map(), active: new Map(), knownSessions: null, bornSessions: new Map(), arrivals: [], reach: [], reachOf: null, progress: 0, now: Date.now(),
})

/** Merge nodes into the store; ids the first read did not have arrived live (their flare), unless `arrivals` is off:
 *  the nodes of a session read for the first time are its history, not news. */
function mergeNodes(s: Live, list: NodeInfo[], arrivals = true): Partial<Live> | Live {
  let nodes: Map<string, NodeInfo> | null = null
  let born: Map<string, number> | null = null
  const t = Date.now()
  for (const n of list) {
    const o = s.nodes.get(n.node_id)
    if (o && o.text === n.text && JSON.stringify(o.detail) === JSON.stringify(n.detail)) continue
    nodes ??= new Map(s.nodes)
    nodes.set(n.node_id, n)
    if (!o && arrivals && s.known && !s.known.has(n.node_id)) {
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
export function useShipLive(selected: string | undefined, world: World | null, filter: ShipFilter = 'live'): ShipData {
  const queries = useQueryClient()
  const open = useConn((s) => s.status === 'open')
  const [store] = useState(() => createStore<Live>(fresh))
  const st = useStore(store)
  // Where each harbour was last placed, so it stays there as its ships grow (model.ts, `placesSeen`).
  const [placesSeen] = useState(() => new Map<string, { x: number; z: number }>())

  const { data: sl } = useRpc<{ sessions: SessionInfo[] }>('session.list', undefined, 3000)
  const { data: el } = useRpc<{ executions: ExecutionInfo[] }>('execution.list', undefined, 3000)
  const { data: tl } = useRpc<{ tasks: TaskInfo[] }>('task.list', {}, 3000)
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 2000)
  const { data: health } = useRpc<Health>('health', undefined, 2000)
  const { data: profiles } = useRpc<ProfileListResult>('profile.list', undefined, 10_000)
  // The jobs in the sandbox and the model calls of the last minute: from the page's one copy of the ledger, which the
  // watch holds. The set is the same object until a job joins it, so a new row alone builds no new model.
  const rows = useLedgerHistory((s) => s.rows)
  const boxed = useMemo(() => rows.flatMap((r) => { const d = r.kind === 'tool.job_started' ? r.data as D | null : null; return d?.class === 'l1' && typeof d.correlation_id === 'string' ? [d.correlation_id] : [] }).join(), [rows])
  const { data: al } = useRpc<{ actions: ActionInfo[] }>('action.list', { execution_id: null, n: 500 }, ACTIONS_MS)
  // The newest 500 count model calls too: after 500 later calls a job running for hours drops out of them. Every
  // action not settled, however old, read beside them, keeps it (and every question waiting) on the Ship.
  const { data: ul } = useRpc<{ actions: ActionInfo[] }>('action.list', { unsettled: true }, ACTIONS_MS)
  const actions = useMemo(() => mergeActions(al?.actions, ul?.actions), [al, ul])

  // A session's nodes, read again shortly after it says it wrote one (debounced per session).
  const pending = useRef(new Map<string, ReturnType<typeof setTimeout>>())
  const [readSession] = useState(() => (sid: string, delay = 120) => {
    if (pending.current.has(sid)) return
    pending.current.set(sid, setTimeout(() => {
      pending.current.delete(sid)
      // Once read, only what is new of it: its newest nodes.
      call<{ nodes: NodeInfo[] }>('node.list', { session_id: sid, kind: null, n: store.getState().read.has(sid) ? NEW_NODES_N : SESSION_NODES_N, clip: NODE_CLIP })
        .then((r) => store.setState((s) => mergeRead(s, sid, r.nodes)))
        .catch(() => {})
    }, delay))
  })

  // Every session that works or waits for you, and the selected one: those are watched, and their nodes read.
  const working = useMemo(() => {
    const ids = new Set<string>()
    for (const s of sl?.sessions ?? []) {
      if (s.attention?.level === 'working' || s.attention?.level === 'needs_you' || s.execution_state === 'running' || s.execution_state === 'queued') ids.add(s.session_id)
    }
    if (selected) ids.add(selected)
    return [...ids].sort().join(',')
  }, [sl, selected])

  // What is drawn (GitHub issue 37): the newest twenty of the state chosen, and the rest on "Load all". Their benches come
  // from their turns' rows; the nodes of those at work, and of the one selected, are read, four ships at a time. Under the time machine the same plan runs over the fleet as it was then. The
  // history of a session read for the first time is not news (no flare, no arrival).
  const planned = world ? world.sessions : sl?.sessions
  const [loadedAll, setLoadedAll] = useState<ReadonlySet<ShipFilter>>(() => new Set())
  const all = loadedAll.has(filter)
  const plan = useMemo(() => (planned ? readPlan(planned, filter, all) : null), [planned, filter, all])
  const near = useMemo(() => new Set(working.split(',')), [working])
  const planKey = plan ? plan.ids.filter((id) => near.has(id)).join(',') : null
  const turns = useKindRows(TURN_ROWS, WEEK_MS + (world ? backTo(world.t) : 0), 300)
  const reader = useRef<Reader | null>(null)
  const freshReader = useRef(false)
  const [epoch, setEpoch] = useState(0)
  useEffect(() => {
    if (!open) return
    store.setState({ progress: 0.08 })
    const r = createReader({
      call: (method, params) => call<{ nodes: NodeInfo[] }>(method, params),
      merge: (sid, nodes) => store.setState((s) => mergeRead(s, sid, nodes)),
      progress: (f) => store.setState((s) => (s.known ? { batch: f ?? undefined } : { progress: f === null ? s.progress : 0.1 + 0.9 * f })),
      idle: () => store.setState((s) => ({ progress: 1, batch: undefined, ...(s.known ? {} : { known: new Set(s.nodes.keys()) }) })),
    })
    reader.current = r
    freshReader.current = true
    return () => { r.stop(); reader.current = null }
  }, [open, store, epoch])
  // After the reader's own effect, so a reconnect's new reader is asked again for what the plan names.
  useEffect(() => {
    if (!open || planKey === null) return
    const have = store.getState().read
    const ids = planKey ? planKey.split(',') : []
    reader.current?.enqueue(freshReader.current ? ids : ids.filter((id) => !have.has(id)))
    freshReader.current = false
  }, [open, planKey, store, epoch])
  const loadAll = useMemo(() => () => setLoadedAll((a) => (a.has(filter) ? a : new Set(a).add(filter))), [filter])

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
          setEpoch((n) => n + 1)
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

  // Reach: where the selected vessel's nodes went (node.reach), read while it is selected.
  const loaded = st.known !== null
  useEffect(() => {
    store.setState({ reach: [], reachOf: null })
    if (!selected || !open || !loaded) return
    let gone = false
    const all = [...store.getState().nodes.values()].filter((n) => n.session_id === selected)
    const mine = all.slice(-REACH_N)
    store.setState({ reachOf: { read: mine.length, total: all.length } })
    ;(async () => {
      const out: ReachLink[] = []
      const queue = [...mine]
      const worker = async () => {
        for (let n = queue.shift(); n && !gone; n = queue.shift()) {
          try {
            const r = await call<NodeReachResult>('node.reach', { node_id: n.node_id, max_generations: 2 })
            for (const d of r.descendants) {
              if (d.session_id !== selected) out.push({ fromSession: selected, fromNode: n.node_id, toSession: d.session_id, toNode: d.node_id, via: d.via })
            }
          } catch { /* a node with no reach */ }
        }
      }
      await Promise.all([worker(), worker(), worker()])
      if (!gone && out.length) store.setState({ reach: out })
    })()
    return () => { gone = true }
  }, [selected, open, loaded, store])

  // Sessions that open while we watch flare in.
  useEffect(() => {
    if (!sl) return
    store.setState((s) => {
      if (!s.knownSessions) return { knownSessions: new Set(sl.sessions.map((x) => x.session_id)) }
      const fresh = sl.sessions.filter((x) => !s.knownSessions!.has(x.session_id))
      if (!fresh.length) return s
      const known = new Set(s.knownSessions)
      const born = new Map(s.bornSessions)
      for (const x of fresh) { known.add(x.session_id); born.set(x.session_id, Date.now()) }
      return { knownSessions: known, bornSessions: born, arrivals: [...s.arrivals, Date.now()] }
    })
  }, [sl, store])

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

  // A ship is drawn once its turns' rows are here (or its nodes).
  const some = turns.ready || turns.rows.length > 0
  const readIds = useMemo(() => new Set([...(some ? plan?.ids ?? [] : []), ...st.read]), [some, plan, st.read])
  const nodes = useMemo(() => benchNodes(readIds, turns.rows, st.nodes.values()), [readIds, turns.rows, st.nodes])

  const model = useMemo(() => {
    if (world) {
      // The past: nothing flares or streams; the fold says what ran, waited, and was shielded then.
      return tellPlain(buildModel({
        sessions: world.sessions,
        executions: world.executions,
        tasks: world.tasks,
        nodes,
        confirms: world.confirms,
        l1: world.l1,
        jobsRunning: world.jobsRunning,
        streaming: NONE,
        failedAt: NONE,
        reports: NONE,
        born: NONE,
        bornSessions: NONE,
        reserved: world.reserved,
        cancelled: new Map(world.actions.filter((a) => a.verdict?.state === 'termination_verified').map((a) => [a.correlation_id, a.settled_at_ms ?? 0])),
        reach: st.reach,
        now: world.t,
        asOf: world.t,
        placesSeen,
      }), turns.rows)
    }
    if (!sl || !el) return null
    const l1 = new Set([...st.l1, ...boxed.split(',')])
    // Jobs running: dispatched and not settled (the action list), and those tool.started said began.
    const run = jobsRunning(st.running, st.ended, cancelled, actions ?? [])
    const reserved = new Map<string, number>()
    for (const a of actions ?? []) {
      if (!a.settled_at_ms && a.reserved_usd > 0) reserved.set(a.execution_id, (reserved.get(a.execution_id) ?? 0) + a.reserved_usd)
    }
    return tellPlain(buildModel({
      sessions: sl.sessions,
      executions: el.executions,
      tasks: tl?.tasks ?? [],
      nodes,
      confirms: cl?.confirms ?? [],
      l1,
      jobsRunning: run,
      streaming: st.streaming,
      failedAt: st.failedAt,
      reports: st.reports,
      born: st.born,
      bornSessions: st.bornSessions,
      reserved,
      cancelled,
      reach: st.reach,
      active: st.active,
      now: st.now,
      placesSeen,
    }), turns.rows)
  }, [world, sl, el, tl, cl, boxed, actions, cancelled, nodes, turns.rows, st.l1, st.running, st.ended, st.streaming, st.failedAt, st.reports, st.born, st.bornSessions, st.reach, st.active, st.now, placesSeen])

  const tpm = useMemo(() => (rows.length ? tpmOf(rows, Math.max(st.now, rows[rows.length - 1].at_unix_ms)) : null), [rows, st.now])

  return {
    model, progress: some ? st.progress : Math.min(st.progress, 0.5), reachCap: !world && st.reachOf && st.reachOf.total > st.reachOf.read ? st.reachOf : undefined, health, profiles, tpm: world ? world.gauges.tpm : tpm, arrivals: world ? 0 : st.arrivals.length,
    synthetic: false, error: st.error, ...(world ? { past: world } : {}),
    actions: world ? world.actions : actions, confirms: world ? world.confirms : cl?.confirms,
    readIds, ...(plan ? { reads: { total: plan.total, rest: plan.rest, loadAll } } : {}), ...(st.batch !== undefined ? { batch: st.batch } : {}),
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

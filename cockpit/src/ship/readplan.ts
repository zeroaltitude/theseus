// What the Ship reads, and when (GitHub issue 37). Pure but for the reader's one `call`: `npm test` runs it
// (test/ship-readplan.test.ts).
//
// - The Ship always opens on Live. Of any state the newest `STATE_READ_N` ships by last activity are drawn, and the rest
//   only when "Load all" is pressed; one that works or waits for him is always drawn.
// - Their benches come from their turns' rows (`benches.ts`); nodes are read of a ship at work or selected.
// - A conversation that waits on the operator or works is busy, and a busy session reads as live (`busyOf`), so a
//   waiting question never leaves the sea because its conversation is old.
// - What is drawn is what was read: `drawnIds` keeps the ships whose nodes arrived, and the visitors (the selected
//   session, one the address flies to, a flaring ship).
import type { NodeInfo, SessionInfo } from '@protocol'
import { busyOf, shownIds, stateOf, type ShipFilter } from '../lib/sessionState.ts'

/** How many ships of a state are drawn before "Load all": the newest by last activity (design 340's ceiling). */
export const STATE_READ_N = 20

/** How many nodes of one session are read (`node.list`'s newest). */
export const SESSION_NODES_N = 2000

/** How much of a node's text is read: its light's hover card shows 160 characters of it. */
export const NODE_CLIP = 200

/** How long ships that arrive wait for each other. */
const MERGE_MS = 400

/** How many sessions are read at once. */
export const READ_PARALLEL = 4

/** The filter the Ship opens on, whatever the address says: the choice is the address's `st`, never kept. */
export function openAddress(search: URLSearchParams): { filter: ShipFilter; search: URLSearchParams; dropped: boolean } {
  if (!search.has('st')) return { filter: 'live', search, dropped: false }
  const next = new URLSearchParams(search)
  next.delete('st')
  return { filter: 'live', search: next, dropped: true }
}

export interface ReadPlan {
  /** The sessions whose nodes are read for this filter, newest first: the conversations and their tasks. */
  ids: string[]
  /** The conversations the filter shows. */
  total: number
  /** The conversations the plan leaves for "Load all". */
  rest: number
}

type Planned = Pick<SessionInfo, 'session_id' | 'kind' | 'state' | 'parent_session_id' | 'last_active_ms' | 'execution_state' | 'pending_confirms' | 'attention'>

/** The sessions to draw under `filter`: every busy one, and at most `STATE_READ_N` conversations of the live and of the
 *  others (the newest) unless `all`. A task is read with the conversation that started it. */
export function readPlan(sessions: Planned[], filter: ShipFilter, all: boolean): ReadPlan {
  const lived = sessions.map((s) => ({ ...s, state: busyOf(s) ? ('live' as const) : stateOf(s) }))
  const shown = shownIds(lived, filter)
  const byId = new Map(lived.map((s) => [s.session_id, s]))
  const newest = (a: Planned, b: Planned) => b.last_active_ms - a.last_active_ms || a.session_id.localeCompare(b.session_id)
  const convs = lived.filter((s) => s.kind !== 'task' && shown.has(s.session_id))
  const some = (of: typeof convs) => of.sort(newest).filter((s, i) => all || i < STATE_READ_N || busyOf(s))
  const taken = [...some(convs.filter((s) => s.state === 'live')), ...some(convs.filter((s) => s.state !== 'live'))]
  const chosen = new Set(taken.map((s) => s.session_id))
  const rootOf = (s: Planned): string => {
    let r = s
    for (let i = 0; i < 16 && r.parent_session_id; i++) {
      const p = byId.get(r.parent_session_id)
      if (!p) break
      r = p
    }
    return r.session_id
  }
  const ids = lived.filter((s) => shown.has(s.session_id) && chosen.has(s.kind === 'task' ? rootOf(s) : s.session_id)).sort(newest).map((s) => s.session_id)
  return { ids, total: convs.length, rest: convs.length - taken.length }
}

type Fleetish = Parameters<typeof shownIds>[0][number]

/** The sessions the Ship draws: those the filter shows whose nodes were read, and the visitors, read or not. */
export function drawnIds(sessions: Fleetish[], filter: ShipFilter, visitors: (string | null | undefined)[], read: ReadonlySet<string>): Set<string> {
  const out = new Set<string>()
  for (const id of shownIds(sessions, filter)) if (read.has(id)) out.add(id)
  // The visitors and the sessions that started them: `shownIds` with nothing matching names only these.
  for (const id of shownIds(sessions.map((s) => ({ ...s, state: 'retired' as const })), 'live', visitors)) out.add(id)
  return out
}

/** The count line when some ships of a state wait for "Load all": "20 of 312 quiet ships shown". */
export function readLine(word: string, total: number, rest: number): string | null {
  if (rest <= 0) return null
  return `${total - rest} of ${total} ${word ? `${word} ` : ''}ships shown`
}

export interface Reader {
  /** Read these sessions' nodes, four at a time in the order given; one already asked for is not read again. */
  enqueue(ids: string[]): void
  /** Stop: nothing more is started and nothing more is merged. */
  stop(): void
}

export interface ReaderOpts {
  call: (method: string, params: Record<string, unknown>) => Promise<{ nodes: NodeInfo[] }>
  merge: (sid: string, nodes: NodeInfo[]) => void
  /** How much of the work asked for so far is done, 0 to 1 (`null` when it is all done). */
  progress: (fraction: number | null) => void
  /** Nothing is queued or running. Called after every batch, and after an `enqueue` that had nothing to read. */
  idle: () => void
}

/** The page's one reader of nodes by session. */
export function createReader(o: ReaderOpts): Reader {
  const asked = new Set<string>()
  const queue: string[] = []
  let active = 0
  let total = 0
  let done = 0
  let gone = false
  // The first ship is drawn at once, and then those that came meanwhile together: each merge builds the model again.
  const came: [string, NodeInfo[]][] = []
  let merged = -Infinity
  const merge = () => {
    merged = Date.now()
    for (const [sid, nodes] of came.splice(0)) o.merge(sid, nodes)
  }
  const finish = () => {
    if (active > 0 || queue.length > 0) return
    merge()
    total = 0
    done = 0
    o.progress(null)
    o.idle()
  }
  const pump = () => {
    while (!gone && active < READ_PARALLEL && queue.length > 0) {
      const sid = queue.shift()!
      active++
      o.call('node.list', { session_id: sid, kind: null, n: SESSION_NODES_N, clip: NODE_CLIP })
        .then((r) => { if (gone) return; came.push([sid, r.nodes]); if (Date.now() - merged >= MERGE_MS) merge() })
        .catch(() => { asked.delete(sid) }) // a session that went away: asked again when the plan next names it
        .finally(() => {
          active--
          done++
          if (gone) return
          o.progress(done / Math.max(1, total))
          pump()
          finish()
        })
    }
  }
  return {
    enqueue(ids) {
      if (gone) return
      for (const id of ids) {
        if (asked.has(id)) continue
        asked.add(id)
        queue.push(id)
        total++
      }
      pump()
      finish()
    },
    stop() { gone = true },
  }
}

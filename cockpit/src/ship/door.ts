// What a ship drawn from his one stream reads (branch 339), three small reads, each one call:
// - the newest turns of a stream with their calls: `useNewestTurns`;
// - the tasks open now and those that ended lately: `useTasksLately`;
// - the places with a line of the last seven days: `place.list` (branch 338), which needs no door.
// None grows with the store. The turns are read again when a node is written in the stream, the tasks when a task changes.
import { useEffect, useMemo } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { NodeInfo, TaskListResult } from '@protocol'
import { client, useRpc } from '@/lib/rpc'
import { NODE_CLIP } from './readplan.ts'
import { turnsOf, type Turn } from './turns.ts'

/** A turn has about a dozen nodes: read for a few more, and at most what one read gives. */
const NODES_A_TURN = 30
const MOST = 2000

/** The newest `n` turns of a stream, the oldest first, each with its nodes: its message, its calls and their results. */
export function useNewestTurns(session: string | undefined, n: number): Turn[] | undefined {
  const queries = useQueryClient()
  const asked = Math.min(MOST, n * NODES_A_TURN)
  const { data } = useRpc<{ nodes: NodeInfo[] }>('node.list', { session_id: session, kind: null, n: asked, clip: NODE_CLIP }, 0, { enabled: !!session })
  useEffect(() => {
    let wait: ReturnType<typeof setTimeout> | undefined
    const off = client.onNotify((method, params) => {
      if (method !== 'node.written' || (params as { session_id?: string } | null)?.session_id !== session) return
      wait ??= setTimeout(() => { wait = undefined; void queries.invalidateQueries({ queryKey: ['node.list'] }) }, 250)
    })
    return () => { off(); clearTimeout(wait) }
  }, [queries, session])
  return useMemo(() => data && turnsOf(data.nodes, n, data.nodes.length === asked), [data, n, asked])
}

/** The tasks open now, and those that ended in the last `ms`. */
export function useTasksLately(ms: number): TaskListResult | undefined {
  // The time stands for ten minutes, so that the read is the same one meanwhile.
  const since = Math.floor((Date.now() - ms) / 600_000) * 600_000
  return useRpc<TaskListResult>('task.list', { since_ms: since, open: true }, 0).data
}

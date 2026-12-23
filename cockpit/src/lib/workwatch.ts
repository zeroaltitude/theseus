// The work board on the page: one `work.watch` on the page's connection, kept by the position rule (`workboard.ts`).
// The page asks only while a view that reads the board is mounted (`useWorkBoard`), and stops asking when the last one
// goes: the watch is dropped with `work.unwatch`.
import { useEffect } from 'react'
import { create } from 'zustand'
import type { WorkChanged, WorkWatchResult } from '@protocol'
import { client, useConn } from './rpc'
import { applyChanged, applySnapshot, EMPTY, type BoardState } from './workboard'

interface WatchState { board: BoardState; ready: boolean; error: string | null }

const useWatch = create<WatchState>(() => ({ board: EMPTY, ready: false, error: null }))

/** The finished tasks not reviewed that the snapshot brings, for the panels and the list of what to review. */
const ENDED_READ = 60

let users = 0
let off: Array<() => void> = []

async function read(reset: boolean) {
  try {
    const snap = await client.call<WorkWatchResult>('work.watch', { limit: 0, interactive: true, ended: ENDED_READ })
    useWatch.setState((s) => ({ board: applySnapshot(reset ? EMPTY : s.board, snap), ready: true, error: null }))
  } catch (e) {
    useWatch.setState({ ready: true, error: e instanceof Error ? e.message : String(e) })
  }
}

function start() {
  off = [
    // After a (re)connect the first snapshot is the truth, whatever positions the last daemon had.
    client.onOpen(() => void read(true)),
    client.onNotify((method, params) => {
      if (method === 'work.changed') useWatch.setState((s) => ({ board: applyChanged(s.board, params as WorkChanged) }))
      else if (method === 'events.lost') void read(false)
    }),
  ]
  if (useConn.getState().status === 'open') void read(true)
}

function stop() {
  off.forEach((f) => f())
  off = []
  useWatch.setState({ board: EMPTY, ready: false, error: null })
  if (useConn.getState().status === 'open') client.call('work.unwatch').catch(() => {})
}

/** The board's work while the calling view is mounted. */
export function useWorkBoard() {
  useEffect(() => {
    if (users++ === 0) start()
    return () => {
      if (--users === 0) stop()
    }
  }, [])
  return useWatch()
}

// What was said and done in one turn, and nothing else: the same in the Ship's panel and beside the newest turns. It is read by
// its own row, so a long turn after it does not push it out.
import { useMemo } from 'react'
import type { DeckTurn, Health, SessionHistoryResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { Transcript } from './Transcript'

export function TurnSaid({ turn: t, h }: { turn: DeckTurn; h?: Health }) {
  // The same read as the Ship's lights' (useShipData.ts).
  const { data } = useRpc<SessionHistoryResult>('session.history', { session_id: t.session_id, n: 200, before: t.position + 1 }, 0)
  const nodes = useMemo(() => (data?.nodes ?? []).filter((n) => n.turn_id === t.turn_id), [data, t.turn_id])
  const rows = useMemo(() => new Map(), [])
  const tightened = useMemo(() => new Map((h?.tightenings ?? []).map((x) => [x.tool, x])), [h])
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-3 py-2">
      {nodes.length ? <Transcript nodes={nodes} turns={rows} tightened={tightened} deck={t.session_id} partial /> : <p className="p-3 text-[12px] text-ink-faint">{data ? 'Nothing of it is among the nodes read.' : 'Reading…'}</p>}
    </div>
  )
}

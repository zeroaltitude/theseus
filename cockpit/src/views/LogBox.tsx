// The box in an open talk of the Log (358). It holds the session of that talk, whatever begins in the place while he writes,
// and says where the words go and who reads them. Where nothing can be written it says why.
import { useEffect, useMemo } from 'react'
import type { Health, SessionListResult } from '@protocol'
import { Transcript, type TranscriptProps } from '@/components/Transcript'
import { dropDraft, useDrafts } from '@/lib/drafts'
import { shutWhy, wordsGo, type Talk } from '@/lib/log'
import { usePush, useRpc } from '@/lib/rpc'
import { Composer } from '@/ops/Composer'
import { liveOf } from '@/ops/live'
import { useWatchedSession } from '@/ops/watch'

const NONE = new Map<string, never>()

export interface BoxProps {
  talk: Talk; /** the talks in its place that began after it */ later: readonly Talk[]; colour: string; past: boolean
  tightened: TranscriptProps['tightened']; onSent: () => void
}

export function LogBox({ talk, later, colour, past, tightened, onSent }: BoxProps) {
  const sid = talk.session
  const { data: list } = useRpc<SessionListResult>('session.list', { ids: [sid] }, 0)
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  useWatchedSession(past ? undefined : sid)
  const events = usePush((s) => s.events)
  const live = useMemo(() => liveOf(events, sid), [events, sid])
  const all = useDrafts((s) => s.drafts)
  const drafts = useMemo(() => all.filter((d) => d.session === sid), [all, sid])
  // What he sent is on the page once a talk here begins with it, or the one that goes on took it in.
  useEffect(() => {
    const heard = [...later, talk].flatMap((t) => t.turns).filter((t) => t.turn.session_id === sid)
    for (const d of drafts) if (!d.error && heard.some((t) => t.turn.at_ms >= d.at - 5_000 && (t.more || (t.said && d.text.startsWith(t.said.slice(0, 40)))))) dropDraft(d.id)
  }, [drafts, later, talk, sid])
  const session = list?.sessions.find((s) => s.session_id === sid)
  if (!list || !health) return null
  const place = health.places?.places.find((p) => `place:${p.place}` === talk.key)
  const why = shutWhy(talk, session, !!place, past)
  if (why) return <p className="lg-shut">{why}</p>
  const shared = place?.class === 'shared' || !!place?.others?.length
  return (
    <>
      {drafts.length > 0 && <Transcript nodes={[]} turns={NONE} drafts={drafts} tightened={tightened} deck={sid} partial bare />}
      <div className="lg-box" data-shared={shared || undefined} style={shared ? undefined : { borderColor: `color-mix(in srgb, ${colour} 55%, transparent)` }}>
        <div className="lg-to">
          <i className="lg-pen" style={{ background: colour }} /> You write in <b>{talk.name}</b> · {shared ? <strong>others there see his answer, not your words</strong> : 'only you two read it'}
          <span>{wordsGo(talk, later)}</span>
        </div>
        <Composer sid={sid} session={session} running={!!live || session?.execution_state === 'running'} to={talk.name.replace(/^The /, 'the ')} onSent={onSent} />
      </div>
    </>
  )
}

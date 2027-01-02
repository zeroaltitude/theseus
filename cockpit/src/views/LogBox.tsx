// The box in an open talk of the Log (358). It holds the session of that talk, whatever begins in the place while he writes,
// and says where the words go and who reads them. Where nothing can be written it says why.
import { useEffect, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import type { Health, SessionHistoryResult, SessionListResult } from '@protocol'
import { Transcript, type TranscriptProps } from '@/components/Transcript'
import { admitted, dropDraft, LINK_DROPPED, useDrafts } from '@/lib/drafts'
import { readBy, shutWhy, wordsGo, type Talk } from '@/lib/log'
import { useConn, usePush, useRpc } from '@/lib/rpc'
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
  // What he sent goes from here once its message is written, as in every other box: by this talk while it runs, else by a new
  // one at the foot, and only then the page goes there. What is refused stays in view, with his words.
  const qc = useQueryClient()
  const link = useConn((s) => s.openedAt)
  const [n, deeper] = useState(12)
  const { data: newest } = useRpc<SessionHistoryResult>('session.history', { session_id: sid, n }, 0, { enabled: drafts.length > 0 })
  const news = events.findLast((e) => e.method === 'node.written' && e.params.session_id === sid)?.seq
  useEffect(() => { void qc.invalidateQueries({ queryKey: ['session.history', { session_id: sid, n }] }) }, [news, link, drafts.length, sid, n, qc])
  const [pressed] = useState(() => new Set<number>())
  const failed = useRef<HTMLDivElement>(null)
  useEffect(() => {
    for (const d of admitted(drafts, newest?.nodes ?? [])) dropDraft(d.id)
    // What the link dropped may lie further back: as far as when he sent it.
    if (newest?.nodes.length === n && drafts.some((d) => d.error === LINK_DROPPED && d.at < newest.nodes[0].at_unix_ms)) deeper(n * 4)
  }, [drafts, newest, n])
  useEffect(() => {
    for (const id of pressed) {
      const d = drafts.find((x) => x.id === id)
      if (d && !d.error) continue
      pressed.delete(id)
      if (d) failed.current?.scrollIntoView({ block: 'nearest' })
      else if (!talk.runs) onSent()
    }
  }, [drafts, pressed, talk.runs, onSent])
  const session = list?.sessions.find((s) => s.session_id === sid)
  if (!list || !health) return null
  const place = health.places?.places.find((p) => `place:${p.place}` === talk.key)
  const why = shutWhy(talk, session, !!place, past)
  if (why) return <p className="lg-shut">{why}</p>
  // The place posts for the conversation it runs on now alone: of an older one it gets neither his words nor the answer.
  const older = talk.key.startsWith('place:discord:') && session?.place !== place?.place
  const reads = older ? { others: false, words: `an older conversation: nobody in ${talk.name} sees this or his answer` } : readBy(place)
  return (
    <>
      {drafts.length > 0 && <div ref={failed}><Transcript nodes={[]} turns={NONE} drafts={drafts} tightened={tightened} deck={sid} partial bare /></div>}
      <div className="lg-box" style={reads.others ? undefined : { borderColor: `color-mix(in srgb, ${colour} 55%, transparent)` }}>
        <div className="lg-to">
          <i className="lg-pen" style={{ background: colour }} /> You write in <b>{talk.name}</b> · {reads.others ? <strong title={place?.unchecked}>{reads.words}</strong> : reads.words}
          <span>{wordsGo(talk, later)}</span>
        </div>
        <Composer sid={sid} session={session} running={!!live || session?.execution_state === 'running'} to={older ? undefined : talk.name.replace(/^The /, 'the ')} told={reads.others} onSent={(id) => pressed.add(id)} />
      </div>
    </>
  )
}

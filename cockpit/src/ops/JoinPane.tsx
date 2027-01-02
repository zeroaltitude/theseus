// The Join pane (theseus-jid7t.6): join any session or task and talk to it from the Operations page. It reuses
// the deck's transcript and the deck's drafts, and its box is `Composer.tsx`'s. With `compact` it is the inspector's
// composer: the last turns and the box.
import { useEffect, useMemo } from 'react'
import { Link } from 'react-router'
import { useQueryClient } from '@tanstack/react-query'
import type { Health, SessionHistoryResult, SessionInfo, SessionModeResult } from '@protocol'
import { useRpc, usePush } from '@/lib/rpc'
import { turnRows } from '@/lib/derive'
import { NO_KINDS, useKindRows } from '@/lib/history'
import { admitted, dropDraft, useDrafts } from '@/lib/drafts'
import { cn, ago } from '@/lib/format'
import { Transcript } from '@/components/Transcript'
import { Empty } from '@/components/ui'
import { Told } from '@/plan/Acts'
import { Readers, useReaders } from '@/components/Readers'
import { Composer } from './Composer'
import { liveOf } from './live'
import { transcriptTail } from './sections'
import { useOpsAct } from './act'
import { FilingOf } from '@/components/Filing'
import { StickyChip } from './ModelMenu'
import { useWatchedSession } from './watch'
import { usePlaceName } from './usePlaces'
import { plainTitle } from '@/lib/panel'

export function JoinPane({ sessionId, compact = false, session, focus = false, onMenu }: { sessionId?: string; compact?: boolean; session?: SessionInfo; focus?: boolean; onMenu?: (m: 'model' | 'mode', sid: string) => void }) {
  const qc = useQueryClient()
  const { on } = useOpsAct()
  const sid = sessionId
  useWatchedSession(sid)
  const place = usePlaceName(session)
  const { data: hist } = useRpc<SessionHistoryResult>('session.history', { session_id: sid, n: compact ? 12 : 60 }, 0, { enabled: !!sid })
  const { data: mode } = useRpc<SessionModeResult>('session.mode', { session_id: sid }, 0, { enabled: !!sid })
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  const tightened = useMemo(() => new Map((health?.tightenings ?? []).map((t) => [t.tool, t])), [health])
  const events = usePush((s) => s.events)
  const last = events[events.length - 1]
  useEffect(() => {
    if (last && ['node.written', 'turn.ended', 'turn.steered', 'tool.ended'].includes(last.method)) void qc.invalidateQueries({ queryKey: ['session.history'] })
  }, [last, qc])
  const live = useMemo(() => (sid ? liveOf(events, sid) : null), [events, sid])
  const running = !!live || session?.execution_state === 'running'
  const all = useDrafts((x) => x.drafts)
  const drafts = useMemo(() => all.filter((d) => d.session === sid), [all, sid])
  useEffect(() => { for (const d of admitted(drafts, hist?.nodes ?? [])) dropDraft(d.id) }, [drafts, hist])
  // The turns' headers (time, loops, cost, the speed of issue 133) come from the session's newest ledger rows, as the deck
  // reads them.
  const { rows: own } = useKindRows(NO_KINDS, 0, 1000, sid)
  const turns = useMemo(() => new Map(turnRows(sid ? own : []).map((t) => [t.turn_id, t])), [own, sid])
  const readers = useReaders(hist?.session ?? session)
  const nodes = hist?.nodes ?? []
  const tail = transcriptTail(nodes, 4)
  return (
    <div className={cn('flex min-h-0 flex-col', compact ? 'rounded-md ring-1 ring-line' : 'h-full')} data-testid="join-pane">
      {!compact && (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-line px-3 py-1.5 text-[12px]">
          <span className="panel-title">join</span>
          {!place && <span className="truncate text-ink">{plainTitle(session?.title || sid || '')}</span>}
          {sid && <StickyChip sessionId={sid} />}
          {mode && <span className="num rounded bg-white/5 px-1.5 text-[11px] text-ink-dim" title="⇧⇥ in the box cycles it">{mode.mode}</span>}
          {sid && onMenu && <button onClick={() => onMenu('model', sid)} disabled={!on('model_menu')} title="m: the model menu (outside the box)" className="rounded px-1.5 text-[11px] text-model ring-1 ring-line hover:text-ink">◇ model</button>}
          {sid && onMenu && <button onClick={() => onMenu('mode', sid)} disabled={!on('mode_menu')} title="M: the mode menu (outside the box)" className="rounded px-1.5 text-[11px] text-ink-dim ring-1 ring-line hover:text-ink">mode</button>}
          {sid && <Link to={`/session/${sid}`} className="ml-auto text-[11px] text-live hover:underline">open the deck</Link>}
          {sid && session?.kind === 'conversation' && <FilingOf sessionId={sid} className="basis-full pb-0.5" label="New work from here goes to" />}
        </div>
      )}
      {/* The transcript gets `deck` because this page draws no model or tool drawer (theseus-gi8o2): without it an
          inspect press here only wrote `?msg=`/`?call=` into the Operations address, which nothing on it reads. */}
      <div className={cn('min-h-0 overflow-auto', compact ? 'max-h-52 p-2' : 'flex-1 p-3')}>
        {compact
          ? (tail.length === 0 ? <div className="text-[12px] text-ink-faint">No messages yet.</div>
            : <ol className="space-y-1.5 text-[12px]">{tail.map((m) => <li key={m.id}><span className="text-ink-faint">{m.who === 'you' ? 'You' : 'Theseus'} · {ago(m.at)}</span><div className="line-clamp-3 whitespace-pre-wrap text-ink">{m.text}</div></li>)}</ol>)
          : !sid ? <Empty>Select a place or a task.</Empty>
            : <Transcript partial={(compact ? 12 : 60) <= nodes.length} nodes={nodes} planning={hist?.planning} turns={turns} live={live} drafts={drafts} tightened={tightened} deck={sid} />}
        {compact && live?.text && <div className="mt-1 whitespace-pre-wrap text-[12px] text-live">{live.text.slice(-300)}</div>}
      </div>
      {!compact && sid && <Told session={sid} since={nodes.findLast((n) => n.kind === 'user_message')?.at_unix_ms ?? Infinity} />}
      <Readers of={readers} />
      <Composer sid={sid} session={session} running={running} focus={focus} told={readers.others} />
    </div>
  )
}

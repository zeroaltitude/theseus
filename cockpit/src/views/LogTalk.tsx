// One talk of the Log, opened where it stands (352): all that was said in it, and when and why he went on. The calls of each
// turn are one line until they are asked for. It reads the nodes of this talk alone, by where they stand in its session.
import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router'
import { ChevronRight, Link2, MessagesSquare, Sailboat, Search } from 'lucide-react'
import { useQueryClient } from '@tanstack/react-query'
import type { Health, LogTurn, NodeInfo, SessionHistoryResult } from '@protocol'
import { Transcript, type LiveTurn, type TranscriptProps } from '@/components/Transcript'
import { cn } from '@/lib/format'
import { many, type Talk } from '@/lib/log'
import { usePush, useRpc } from '@/lib/rpc'
import { callSummary } from '@/lib/toolwords'
import { hm } from '@/ops/calendar'
import { liveOf } from '@/ops/live'
import { useWatchedSession } from '@/ops/watch'
import { Belongs } from '@/components/Filing'
import { LogBox, type BoxProps } from './LogBox'

const PAGE = 200
type D = { tool?: string; tool_use_id?: string; late?: boolean; input?: unknown; plan?: { summary?: string } } | null
const of = (n: NodeInfo) => n.detail as D
const NO_ROWS = new Map<string, never>()

/** Why he went on: the result that came late, by what its call was for. */
function why(mine: readonly NodeInfo[], nodes: readonly NodeInfo[]): string {
  const late = mine.filter((n) => n.kind === 'tool_result' && of(n)?.late === true)
  if (!late.length) return ''
  const made = nodes.find((n) => n.kind === 'tool_call' && of(n)?.tool_use_id === of(late[0])?.tool_use_id)
  const tool = of(late[0])?.tool ?? (made && of(made)?.tool) ?? 'a call'
  const what = (made && (of(made)?.plan?.summary ?? callSummary(tool, of(made)?.input))) || tool
  return `: ${what} came back${late.length > 1 ? `, and ${late.length - 1} more` : ''}`
}

function TurnOf({ t, nodes, known, talk, data, tightened, live }: { t: LogTurn; nodes: readonly NodeInfo[]; /** the row above it says these words already */ known?: string; talk: Talk; data: SessionHistoryResult; tightened: TranscriptProps['tightened']; live?: LiveTurn | null }) {
  const [all, showAll] = useState(false)
  const mine = nodes.filter((n) => n.turn_id === t.turn.turn_id)
  const calls = mine.filter((n) => n.kind === 'tool_call')
  const said = mine.filter((n) => (n.kind === 'user_message' ? n.text !== known && !n.author?.startsWith('wake:') : n.kind === 'assistant_message' && !!n.text?.trim()))
  const kinds = [...new Set(calls.map((n) => of(n)?.tool ?? ''))].filter(Boolean)
  const shown = all ? mine : said
  return (
    <>
      {t.on && <div className="lg-step"><span>{hm(t.turn.at_ms - t.turn.ms)}</span> he went on{why(mine, nodes)}</div>}
      {(shown.length > 0 || live) && <Transcript nodes={shown} turns={NO_ROWS} live={live} deck={talk.session} planning={data.planning} cites={data.cites} tightened={tightened} partial bare />}
      {calls.length > 0 && (
        <button type="button" className="lg-did" aria-expanded={all} onClick={() => showAll(!all)}>
          <ChevronRight size={12} className={cn(all && 'rotate-90')} /> {many(calls.length, 'call')}: {kinds.slice(0, 2).join(', ')}{kinds.length > 2 && `, and ${many(kinds.length - 2, 'more kind')}`}
        </button>
      )}
      {t.cut && <div className="lg-step">a restart came between</div>}
      {t.turn.failed && <p className="lg-note text-fault">This turn failed: its page says how.</p>}
    </>
  )
}

export function LogTalk({ talk, bench, ...box }: { talk: Talk; /** its newest turn that is still a bench on the Ship */ bench?: string } & Omit<BoxProps, 'talk' | 'tightened'>) {
  const qc = useQueryClient()
  const [n, more] = useState(PAGE)
  const [copied, copy] = useState(false)
  const [first, last] = [talk.turns[0], talk.turns[talk.turns.length - 1]]
  // Of one whose beginning nobody wrote down, what stands before its last row.
  const span = { ...(first.from ? { after: first.from - 1 } : {}), ...(talk.runs || last.cut ? {} : { before: last.turn.position }) }
  const { data, error } = useRpc<SessionHistoryResult>('session.history', { session_id: talk.session, n, ...span }, 0)
  useWatchedSession(talk.runs ? talk.session : undefined)
  const events = usePush((s) => s.events)
  const live = useMemo(() => (talk.runs ? liveOf(events, talk.session) : null), [events, talk.runs, talk.session])
  const news = events[events.length - 1]
  useEffect(() => {
    if (talk.runs && news?.method === 'node.written' && news.params.session_id === talk.session) void qc.invalidateQueries({ queryKey: ['session.history'] })
  }, [news, talk.runs, talk.session, qc])
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  const tightened = useMemo(() => new Map((health?.tightenings ?? []).map((x) => [x.tool, x])), [health])
  const nodes = data?.nodes ?? []
  // What was read ends among another talk's nodes: of one that was answered late, its own are further on; else this is all.
  const ours = talk.turns.some((t) => t.turn.turn_id === nodes.at(-1)?.turn_id)
  if (data?.next && !ours && !last.cut && !talk.runs && n < 10 * PAGE && nodes.length >= n) more(n + PAGE)
  return (
    <div className="lg-body">
      {error && <p className="lg-note text-fault">It could not be read: {String((error as { message?: string }).message ?? error)}</p>}
      {!data ? !error && <p className="lg-note">Reading…</p>
        : talk.turns.map((t) => <TurnOf key={t.turn.turn_id} t={t} nodes={nodes} known={t === first ? talk.said : undefined} talk={talk} data={data} tightened={tightened} live={t.runs ? live : null} />)}
      {data?.next && ours && <button type="button" className="lg-did text-live" onClick={() => more(n + PAGE)}>This talk is longer: read on</button>}
      {!talk.runs && <Belongs talk={talk} className="lg-belongs" />}
      <div className="lg-doors">
        <Link to={`/session/${talk.session}/turn/${first.turn.turn_id}`}><Search size={13} /> Inspect</Link>
        {bench && <Link to={`/ship?b=${encodeURIComponent(bench)}`}><Sailboat size={13} /> On the Ship</Link>}
        <Link to={`/session/${talk.session}`}><MessagesSquare size={13} /> All of {talk.name}</Link>
        <button type="button" onClick={() => { void navigator.clipboard?.writeText(location.href); copy(true) }}><Link2 size={13} /> {copied ? 'Copied' : 'Link'}</button>
      </div>
      <LogBox key={talk.id} talk={talk} tightened={tightened} {...box} />
    </div>
  )
}

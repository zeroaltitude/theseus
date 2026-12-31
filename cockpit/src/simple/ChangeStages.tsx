// Each change to Theseus in flight, or finished in the last day, and the stage it is at (`work.changes`;
// docs/design/change-stages.md). The Work and Ops pages draw this one component. The stage, its time and what it waits
// on are the daemon's, read from evidence; what it cannot know it says, and this shows that as it is.
import { Link } from 'react-router'
import { GitMerge } from 'lucide-react'
import type { ReactNode } from 'react'
import type { ChangeRow, WorkChangesResult } from '@protocol'
import { askKey, sinceWords, stageOf, stageWords, STEPS, waitsWords } from '@/lib/changestages'
import { useRpc } from '@/lib/rpc'
import { Panel } from '@/components/ui'
import { wordsOf } from '@/ops/refusal'
import { opsHref } from './work/ops'
import './changes.css'

/** One read for the page, asked again every 20 seconds while it is looked at. */
export const useChangeStages = () => useRpc<WorkChangesResult>('work.changes', undefined, 20_000, { retry: false })

export function ChangeStages({ now, answerAt, className, bodyClassName, icon, actions }: { now: number; /** where this page answers an entry of what waits for him: a change that waits on him leads there, and is no second entry */ answerAt: (key: string) => string; className?: string; bodyClassName?: string; icon?: ReactNode; actions?: ReactNode }) {
  const { data, error } = useChangeStages()
  const rows = data?.in_flight ?? []
  const done = data?.finished ?? []
  return (
    <Panel help="simple.changes" className={className} bodyClassName={bodyClassName} actions={actions} icon={icon ?? <GitMerge size={14} />}
      title={<span className="flex items-baseline gap-2">Changes<span className="num text-[11.5px] font-medium text-ink-faint">{data ? rows.length : ''}</span></span>}>
      {error && <p className="ch-say" role="status">The changes could not be read: {wordsOf(error)}</p>}
      {data?.unread?.map((u) => <p key={u} className="ch-say" role="status">{u}</p>)}
      {!data && !error && <p className="ch-none">Reading…</p>}
      {data && !rows.length && <p className="ch-none">No change is in flight.</p>}
      {rows.length > 0 && <ul className="ch-list" aria-label="Changes in flight">{rows.map((r) => <Row key={r.id} r={r} now={now} answerAt={answerAt} />)}</ul>}
      {done.length > 0 && <>
        <h3 className="simple-eyebrow ch-h">Finished in the last day <span className="num">{done.length}</span></h3>
        <ul className="ch-list" aria-label="Changes finished in the last day">{done.map((r) => <Row key={r.id} r={r} now={now} answerAt={answerAt} />)}</ul>
      </>}
    </Panel>
  )
}

/** One change: its stage first on a phone's narrow line as on a wide one, then its name, then what is true of it. */
function Row({ r, now, answerAt }: { r: ChangeRow; now: number; answerAt: (key: string) => string }) {
  const ask = askKey(r)
  const to = ask ? answerAt(ask) : r.session_id && opsHref(r.session_id)
  const { tone, step } = stageOf(r)
  const waits = waitsWords(r)
  const body = <>
    <span className="ch-top">
      <span className="ch-title">{r.title}</span>
      <span className="ch-stage" style={{ '--ch': `var(--color-${tone})` } as React.CSSProperties}>{stageWords(r)}</span>
    </span>
    {step != null && <span className="ch-way" aria-hidden style={{ '--ch': `var(--color-${tone})`, '--at': step / STEPS } as React.CSSProperties} />}
    <span className="ch-sub">{sinceWords(r, now)}{waits && <> · {ask ? <b className="ch-ask">{waits}</b> : waits}</>}</span>
    {r.note && <span className="ch-sub">{r.note}</span>}
  </>
  const name = [r.branch, r.commit?.slice(0, 12)].filter(Boolean).join(' at ')
  return (
    <li data-stage={r.stage} data-ask={ask}>
      {to
        ? <Link className="ch-row" to={to} title={name || undefined}>{body}</Link>
        : <div className="ch-row" title={name || undefined}>{body}</div>}
    </li>
  )
}

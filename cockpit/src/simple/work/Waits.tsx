// What waits for him, on the Work page: the same entries as on Ops, under the same number (`ops/waits.ts`), each answered where it
// is shown. A question stands whole, its answers in sight; what it is about is one press away. Its words, its suggestion and its
// buttons are Ops's own (`ItemAnswers`), so the two pages cannot say or do different things.
import { Link } from 'react-router'
import { ArrowUpRight, MessagesSquare } from 'lucide-react'
import type { TaskListResult } from '@protocol'
import { ago } from '@/lib/figures'
import { fullName } from '@/lib/panel'
import { KindTile } from '@/components/KindTile'
import type { Kind } from '@/lib/kinds'
import { Panel } from '@/components/ui'
import { ItemAnswers } from '@/ops/Inspector'
import { NeedsLines, NeedsWhyOf } from '@/ops/NeedsWhy'
import type { Wait } from '@/ops/waits'
import { ITEM_LOOK } from '@/ops/facts'
import { FullWidth } from '../frame/Columns'
import { opsHref } from './ops'
import { Back } from './ItemPane'

/** What an answer needs beside the thing itself: the lists it was read with, and the words he has typed for each so far. */
export interface Answering { needs: TaskListResult['needs']; stages: TaskListResult['stages']; records: TaskListResult['records']; notes: Readonly<Record<string, string>>; onNote: (key: string, text: string | null) => void }

const up = (t: string): string => t[0].toUpperCase() + t.slice(1)
const kindOfWait = (w: Wait): Kind => (w.record && !w.record.session ? 'task' : w.item?.kind === 'failure' || w.record ? 'run' : 'conversation')
/** What it is about: the ticket or the task by its title, else the run or the conversation that asks. */
export const nameOfWait = (w: Wait): string => w.record?.title ?? w.item?.owner ?? (w.view ? fullName(w.view) : w.id)

/** One line of the list. */
export function WaitLine({ w, now, current, onPick }: { w: Wait; now: number; current: boolean; onPick: (key: string) => void }) {
  return (
    <button type="button" className="simple-row wk-line wk-wait" data-id={w.key} data-stand="needs" aria-current={current ? 'true' : undefined} onClick={() => onPick(w.key)}>
      <KindTile kind={kindOfWait(w)} />
      <span className="min-w-0 flex-1">
        {w.need ? <NeedsLines need={w.need} title={nameOfWait(w)} age={ago(w.since, now)} />
          : <><span className="simple-row-title block">{w.item?.title ?? nameOfWait(w)}</span><span className="wk-line-s">{nameOfWait(w)} · {ago(w.since, now)}</span></>}
      </span>
    </button>
  )
}

/** The question itself, with its answers; for work that has no question, why it waits and the buttons for that. */
export function AskOf({ w, a }: { w: Wait; a: Answering }) {
  if (w.item) return <ItemAnswers i={w.item} cx={a} past={null} note={a.notes[w.key] ?? null} onNote={(n) => a.onNote(w.key, n ? n.text : null)} />
  return w.need && w.view ? <NeedsWhyOf need={w.need} of={{ run: w.view.id, name: fullName(w.view) }} view={w.view} /> : null
}

/** What waits, open: the question and its answers over everything else, then the way to what it is about. */
export function WaitPane({ id, w, a, now, onPick, onBack }: { id: 'item' | 'beside'; w: Wait; a: Answering; now: number; /** what it is about, opened on this page */ onPick: (id: string) => void; onBack?: () => void }) {
  const sid = w.item?.sessionId ?? w.view?.session_id
  const about = w.record
  return (
    <Panel help="simple.work.item" className="sf-fill wk-item" title={<span className="wk-crumbs">{w.item ? up(ITEM_LOOK[w.item.kind].word) : 'It failed'}</span>} icon={onBack && <Back onBack={onBack} />} bodyClassName="flex min-h-0 flex-col overflow-hidden" actions={<FullWidth id={id} />}>
      <div className="op-ask border-b border-line p-3" data-one="" data-testid="work-ask">
        <div className="simple-eyebrow mb-1">Needs you · {ago(w.since, now)}</div>
        <AskOf key={w.key} w={w} a={a} />
      </div>
      <div className="wk-about">
        <p><span className="wk-quiet !p-0">About </span>{about ? <button type="button" className="pl-link" onClick={() => onPick(about.id)}>{about.title}</button> : <b>{nameOfWait(w)}</b>}</p>
        <p className="wk-doors">
          <Link to={opsHref(w.key)} className="brass-button">Open on Ops <ArrowUpRight size={13} aria-hidden /></Link>
          {sid && <Link to={`/session/${sid}`} className="brass-button"><MessagesSquare size={13} aria-hidden /> Its transcript</Link>}
        </p>
      </div>
    </Panel>
  )
}

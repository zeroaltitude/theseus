// The Work page's few small pieces: a state's mark, a project's ring, a line of facts, the four answers of finished work.
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Circle, CircleAlert, CircleCheck, CircleDashed, CircleDot, CircleMinus, CirclePause, CircleSlash, CircleX, Clock, type LucideIcon } from 'lucide-react'
import type { TaskCard } from '@protocol'
import { ago, clock, cn, monthDay, usd } from '@/lib/format'
import { isOver, overAt, STAND_WORDS, type Entry, type Stand } from './model'
import type { Panel } from './outline'

/** Each state's shape and tone: the shape always goes with the colour. */
const LOOK: Readonly<Record<Stand, { Icon: LucideIcon; tone: string }>> = {
  needs: { Icon: CircleAlert, tone: 'wait' }, working: { Icon: CircleDot, tone: 'live' }, paused: { Icon: CirclePause, tone: 'idle' }, waiting: { Icon: Clock, tone: 'think' },
  open: { Icon: Circle, tone: 'idle' }, blocked: { Icon: CircleSlash, tone: 'idle' }, proposed: { Icon: CircleDashed, tone: 'idle' },
  done: { Icon: CircleCheck, tone: 'ok' }, failed: { Icon: CircleX, tone: 'fault' }, stopped: { Icon: CircleMinus, tone: 'idle' },
}
export const toneOf = (s: Stand): string => `var(--color-${LOOK[s].tone})`

/** True for a moment after `v` turns into something else while the page is open: the one motion here says "this changed". */
function useTurned(v: string): boolean {
  const was = useRef(v)
  const [on, setOn] = useState(false)
  useEffect(() => {
    if (was.current === v) return
    was.current = v
    setOn(true)
    const t = setTimeout(() => setOn(false), 1600)
    return () => clearTimeout(t)
  }, [v])
  return on
}

export function Mark({ stand, size = 15 }: { stand: Stand; size?: number }) {
  const { Icon } = LOOK[stand]
  const turned = useTurned(stand)
  return <span className="wk-mark" data-stand={stand} data-turned={turned ? '' : undefined} style={{ color: toneOf(stand) }}><Icon size={size} aria-hidden /><span className="sr-only">{STAND_WORDS[stand]}: </span></span>
}

/** How much of a project is done, as a ring: one glance, one row high. No steps is an empty ring. */
export function Ring({ done, total, size = 26, over }: { done: number; total: number; size?: number; over?: boolean }) {
  const r = size / 2 - 2.5
  const len = 2 * Math.PI * r
  const f = total > 0 ? Math.min(1, done / total) : 0
  return (
    <svg className="wk-ring" data-over={over ? '' : undefined} width={size} height={size} viewBox={`0 0 ${size} ${size}`} role="img" aria-label={total > 0 ? `${done} of ${total} done` : 'nothing counted yet'}>
      <circle cx={size / 2} cy={size / 2} r={r} />
      {f > 0 && <circle className="wk-ring-f" cx={size / 2} cy={size / 2} r={r} strokeDasharray={`${f * len} ${len}`} transform={`rotate(-90 ${size / 2} ${size / 2})`} />}
      {over && <path d={`M${size * 0.32} ${size * 0.52}l${size * 0.13} ${size * 0.13}l${size * 0.24} -${size * 0.27}`} />}
    </svg>
  )
}

/** When it finished; where there is no end time, when it was last touched, and it says so. */
export function When({ e, now, long }: { e: Entry; now: number; long?: boolean }) {
  const { at, ended } = overAt(e)
  const over = ended || e.stand === 'done' || e.stand === 'failed' || e.stand === 'stopped'
  const word = ended ? 'ended' : over ? 'last update' : 'updated'
  return <time dateTime={new Date(at).toISOString()} title={`${word} ${monthDay(at)}, ${clock(at)}`}>{long || (over && !ended) ? `${word} ${ago(at, now)}` : ago(at, now)}</time>
}

export const Money = ({ v, className }: { v: number | undefined; className?: string }) => (v == null ? null : <span className={cn('num', className)} title="what its session cost, as recorded">{usd(v, v > 0 && v < 0.01 ? undefined : 2)}</span>)

/** What was asked, what came of it, what is left for the owner, what it changed: finished work read without opening it. */
export function Answers({ c, large }: { c: TaskCard; large?: boolean }) {
  return (
    <dl className="wk-qa" data-large={large ? '' : undefined}>
      {c.asked && <><dt>Asked</dt><dd>{c.asked}</dd></>}
      <dt>Came of it</dt><dd className="wk-came">{c.outcome}</dd>
      {c.left && <><dt>Left for you</dt><dd className="wk-left">{c.left}</dd></>}
      <dt>Changed</dt><dd>{c.changed}</dd>
    </dl>
  )
}

/** A round of a role, as a colour: a check that did not pass is a fault though its task is done. */
export const roundTone = (e: Entry): string => (e.task?.panel?.passed === false || e.stand === 'failed' ? 'fault' : e.stand === 'needs' ? 'wait' : e.stand === 'working' ? 'live' : isOver(e.stand) ? 'ok' : 'idle')
/** A bar for each round of a role, the first on the left. */
export const RoundBars = ({ r }: { r: Panel['roles'][number] }) => <>{[...r.earlier].reverse().concat(r.newest).map((t) => <u key={t.id} style={{ background: `var(--color-${roundTone(t.entry)})` }} />)}</>

/** Its report's first line, where the daemon wrote no card for it. */
export const cardOf = (e: Entry): TaskCard | undefined => e.view?.card ?? e.task?.card

export function Empty({ icon: Icon, children }: { icon?: LucideIcon; children: ReactNode }) {
  return <div className="wk-empty">{Icon && <Icon size={22} strokeWidth={1.5} aria-hidden />}<p>{children}</p></div>
}

/** A section of the open item. */
export function Section({ name, note, children, className }: { name: string; note?: string; children: ReactNode; className?: string }) {
  return <section className={cn('wk-sec', className)}><h3 className="simple-eyebrow">{name}{note && <span className="wk-note"> {note}</span>}</h3>{children}</section>
}

/** A list that starts short: the rest on request. */
export function More<T>({ list, first, draw, what }: { list: readonly T[]; first: number; draw: (x: T, i: number) => ReactNode; /** `more finished` */ what: string }) {
  const [n, setN] = useState(first)
  return (
    <>
      {list.slice(0, n).map(draw)}
      {list.length > n && <button type="button" className="wk-more" onClick={() => setN(n + Math.max(first, 40))}>{list.length - n} {what}</button>}
    </>
  )
}

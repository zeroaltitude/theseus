// The Work page's few small pieces: a state's mark, a project's ring, a line of facts, the four answers of finished work.
import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { ChevronsDown, ChevronsUp, type LucideIcon } from 'lucide-react'
import type { Pill, PlanPlace, TaskCard } from '@protocol'
import { placeWords } from '@/lib/plans'
import { usePlanSaid } from '@/plan/usePlan'
import { ago, clock, cn, monthDay, usd } from '@/lib/format'
import { KindTile, kindOf } from '@/components/KindTile'
import { isOver, overAt, PILL_OF, pillWords, type Entry, type Stand } from './model'
import type { Panel } from './outline'

/** Each pill's tone, and how far on the way to live it is. */
const LOOK: Readonly<Record<Pill, { tone: string; step?: number }>> = {
  coding: { tone: 'live', step: 1 }, testing: { tone: 'live', step: 2 }, in_review: { tone: 'think', step: 3 }, landing: { tone: 'live', step: 4 }, live: { tone: 'ok', step: 5 }, not_landed: { tone: 'wait', step: 3 },
  working: { tone: 'live' }, not_started: { tone: 'idle' }, waiting_for_you: { tone: 'wait' }, waits_for: { tone: 'think' }, paused: { tone: 'idle' }, stuck: { tone: 'fault' }, done: { tone: 'ok' }, wont_do: { tone: 'idle' },
}
const STEPS = 5
export const toneOf = (s: Stand): string => `var(--color-${LOOK[PILL_OF[s]].tone})`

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

/** Where a place leads, on the page that draws it. */
export const GoTo = createContext<((p: PlanPlace, of?: string) => void) | null>(null)

/** Where a task is, on its line; a press goes there. It is marked for a moment when an act has just put it there. (It is
 *  no button: it lies in one. By keyboard the open task's own way up does the same.) */
export function At({ place, of }: { place: PlanPlace; /** the task, by its record's id */ of?: string }) {
  const go = useContext(GoTo)
  const did = usePlanSaid((s) => (of ? s.touched[of] : undefined))
  return <span key={did?.moved ? did.at : 0} className="wk-at" data-moved={did?.moved ? '' : undefined} title={go ? (place.drawer ? 'Show it where it lies now' : 'Go there') : undefined} onClick={go ? (e) => { e.stopPropagation(); go(place, of) } : undefined}>{placeWords(place)}</span>
}

/** A number that an act of his has just changed says so for a moment. */
export function Count({ n, className }: { n: number | string; className?: string }) {
  const acted = usePlanSaid((s) => (s.last?.ok ? s.last.at : 0))
  const turned = useTurned(String(n)) && Date.now() - acted < 6000
  return <span className={cn('num', className)} data-turned={turned ? '' : undefined}>{n}</span>
}

/** How it stands, in the one pill every list has. `of` is a piece of work; without one, a stand alone. */
export function State({ of, stand = of?.stand ?? 'open', word, className }: { of?: Pick<Entry, 'stand' | 'pill' | 'beside'>; stand?: Stand; /** a truer word where the page has one */ word?: string; className?: string }) {
  const pill = of?.pill ?? PILL_OF[stand]
  const said = word ?? pillWords(pill, of?.beside)
  const turned = useTurned(pill)
  return of && !of.pill ? null : <span className={cn('wk-st', className)} data-stand={stand} data-pill={pill} data-turned={turned ? '' : undefined} title={pill === 'waits_for' ? said : undefined} style={{ '--c': `var(--color-${LOOK[pill].tone})` } as React.CSSProperties}>{said}</span>
}

/** A piece of work's name with its pill beside it, and the line that says how far a change is on its way to live. */
export function Top({ of, children }: { of: Entry; children: ReactNode }) {
  const look = of.pill && LOOK[of.pill]
  return <>
    <span className="wk-top"><span className="simple-row-title">{children}</span><State of={of} /></span>
    {look?.step && <span className="wk-way" aria-hidden style={{ '--c': `var(--color-${look.tone})`, '--at': look.step / STEPS } as React.CSSProperties} />}
  </>
}

/** A project's tile inside a ring of how much of it is done: what it is and how far, in one glance. */
export function ProjectRing({ done, total, over }: { done: number; total: number; over?: boolean }) {
  const len = 2 * Math.PI * 14.5
  const f = total > 0 ? Math.min(1, done / total) : 0
  return (
    <span className="wk-ring" data-over={over ? '' : undefined} {...kindOf('project')} role="img" aria-label={`Project, ${total > 0 ? `${done} of ${total} done` : 'nothing counted yet'}`}>
      <svg width="32" height="32" viewBox="0 0 32 32" aria-hidden><circle cx="16" cy="16" r="14.5" />{f > 0 && <circle className="wk-ring-f" cx="16" cy="16" r="14.5" strokeDasharray={`${f * len} ${len}`} transform="rotate(-90 16 16)" />}</svg>
      <KindTile kind="project" say={false} />
    </span>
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

/** How soon he wants it, where he said more than nothing, and when it starts: small, and after its name. */
export function Soon({ e, now, said }: { e: Pick<Entry, 'more' | 'stand' | 'stage'>; now: number; /** what Theseus does about it is said beside this already */ said?: boolean }) {
  const { priority, start_at_ms: start } = e.more ?? {}
  if (isOver(e.stand)) return null
  return <>
    {(priority === 'first' || priority === 'later') && <span className="wk-soon" data-soon={priority}>{priority === 'first' ? <ChevronsUp size={12} aria-hidden /> : <ChevronsDown size={12} aria-hidden />}{priority === 'first' ? 'First' : 'Later'}</span>}
    {start != null && start > now && <span>from {monthDay(start)}</span>}
    {!said && e.stage?.helps && (e.more?.help?.look || e.more?.help?.remind) && <span data-helps="">{e.stage.helps}</span>}
  </>
}

/** A section of the open item. */
export function Section({ name, note, children, className }: { name: string; note?: string; children: ReactNode; className?: string }) {
  return <section className={cn('wk-sec', className)}><h3 className="simple-eyebrow">{name}{note && <span className="wk-note"> {note}</span>}</h3>{children}</section>
}

/** A list that starts short: all the rest on request, as many as the button says. */
export function More<T>({ list, first, draw, what }: { list: readonly T[]; first: number; draw: (x: T, i: number) => ReactNode; /** `more finished` */ what: string }) {
  const [all, setAll] = useState(false)
  return (
    <>
      {(all ? list : list.slice(0, first)).map(draw)}
      {!all && list.length > first && <button type="button" className="wk-more" onClick={() => setAll(true)}>{list.length - first} {what}</button>}
    </>
  )
}

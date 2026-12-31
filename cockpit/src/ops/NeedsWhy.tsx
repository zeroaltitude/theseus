// Why a thing waits for the owner, whole, at the top of what is open: what it is, why, and what Theseus suggests, with the
// button for that first and marked. It is advice: nothing is sent before a press.
import type { ReactNode } from 'react'
import { Lightbulb } from 'lucide-react'
import type { NeedsPress, NeedsReason, WorkView } from '@protocol'
import { routineVerbs } from '@/lib/agenda'
import { ActBtn } from './ActBtn'
import { useOpsAct } from './act'
import { callOf, shortSuggest, type Of } from './needs'
import './needs.css'

/** `button` draws the suggested press, and `also` the others, where they are the task's own (`TaskActs`). */
export function NeedsWhy({ need, button, also }: { need: NeedsReason; button?: ReactNode; also?: ReactNode }) {
  return (
    <section className="nw" aria-label="Why it needs you" data-testid="needs-why">
      <h4 className="nw-what">{need.what}</h4>
      <dl>
        <dt>Why</dt><dd>{need.why}</dd>
        <dt>Theseus suggests</dt><dd>{need.suggest}</dd>
      </dl>
      {need.press && button && <div className="nw-press"><span className="nw-mark"><Lightbulb size={12} aria-hidden /> Suggested</span>{button}<span className="nw-does">{need.press.does}</span></div>}
      {also}
    </section>
  )
}

/** A press that is one call to the daemon, or nothing where it has nothing to be about. */
export function NeedsButton({ p, of }: { p: NeedsPress; of: Of }) {
  const { act, busy, on } = useOpsAct()
  const call = callOf(p.act, of)
  if (!call) return null
  const verb = p.act === 'bring_back' || p.act === 'dismiss' || p.act === 'retry' ? p.act : 'retry'
  const key = `need:${of.record ?? of.run}:${p.act}`
  return <ActBtn verb={verb} on={on} tone="live" busy={busy === key} onClick={() => void act(verb, key, call.method, call.params, call.ask)} title={p.does}>{p.word}</ActBtn>
}

/** The same for a run or a question: its presses are calls. */
export function NeedsWhyOf({ need, of, view }: { need: NeedsReason; of: Of; /** what it is about, where that has buttons of its own */ view?: WorkView }) {
  return <NeedsWhy need={need} button={need.press && callOf(need.press.act, of) ? <NeedsButton p={need.press} of={of} /> : undefined} also={view?.kind === 'routine' ? <RoutineActs v={view} /> : undefined} />
}

/** What a routine whose last run failed can be told, where that is shown (`horizon::routine_failed_answers`): run it now, or hold it. */
function RoutineActs({ v }: { v: WorkView }) {
  const { act, busy, on } = useOpsAct()
  const verbs = { run_now: 'mark_run', pause: 'mark_pause' } as const
  return (
    <div className="nw-press" data-testid="routine-acts">
      {routineVerbs(v).flatMap((x) => (x.key === 'run_now' || x.key === 'pause' ? [
        <ActBtn key={x.key} verb={verbs[x.key]} on={on} tone={x.tone} busy={busy === `need:${v.id}:${x.key}`} onClick={() => void act(verbs[x.key as 'run_now' | 'pause'], `need:${v.id}:${x.key}`, x.method, x.params, x.ask)} title={x.label}>{x.label}</ActBtn>,
      ] : []))}
    </div>
  )
}

/** A row's three parts, short: what it is over the thing's own name, why, and the suggestion. */
export function NeedsLines({ need, title, age }: { need: NeedsReason; title: string; age: string }) {
  return (
    <span className="nw-row" data-testid="needs-row">
      <span className="nw-row-what">{need.what}</span>
      <span className="nw-row-title" title={title}>{title}</span>
      <span className="nw-row-why" title={need.why}>{need.why}</span>
      <span className="nw-row-sug"><Lightbulb size={11} aria-hidden /> Suggested: <b>{shortSuggest(need)}</b><i>{age}</i></span>
    </span>
  )
}

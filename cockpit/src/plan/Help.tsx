// What Theseus does about a task of his (GitHub issue 167): the one question about each new task it wrote down for him, what
// looking into one found, and what is assumed of a kind of thing, which he reads and changes here.
import { useId, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { ExternalLink, Telescope } from 'lucide-react'
import type { Found as FoundOf, Habit, HabitsResult, PlanChange } from '@protocol'
import { ago } from '@/lib/format'
import { askAct, askedOf, linesWithLinks } from '@/lib/plans'
import { useRpc } from '@/lib/rpc'
import { usePlan } from './usePlan'

/** The question about each new task: a press is the answer, and no answer keeps it as it is. */
export function Asks({ of }: { of: Pick<PlanChange, 'id' | 'asks' | 'undone' | 'lines'> }) {
  const { act, busy, past } = usePlan()
  const list = askedOf(of.asks)
  if (past || of.undone || !list.length) return null
  // One of several that is asked about is named, as every surface does (`theseus_protocol::help::asked`).
  const several = (of.asks?.length ?? 0) > 1 || of.lines.reduce((n, l) => n + l.ids.length, 0) > 1
  return <>{list.map(({ ask, question }) => (
    <div key={ask.task} className="pl-ask" role="group" aria-label={`${ask.title}: ${question}`} data-testid="plan-ask">
      <span>{several && <b>{ask.title}: </b>}{question}</span>
      {ask.choices.map((c, i) => <button key={i} type="button" className="pl-btn" data-lead={i === 0 ? '' : undefined} disabled={busy} onClick={() => void act(askAct(of.id, ask.task, i))}>{c.label}</button>)}
    </div>
  ))}</>
}

/** What looking into a task found: its lines as they were written, each address one that can be followed. */
export function Found({ of, now }: { of: FoundOf; now: number }) {
  return (
    <div className="wk-box pl-found" data-testid="found" style={{ '--c': of.failed ? 'var(--color-wait)' : 'var(--color-brass)' } as React.CSSProperties}>
      <p className="wk-quiet !p-0"><Telescope size={13} aria-hidden /> Theseus looked into it, {ago(of.at_ms, now)}</p>
      {linesWithLinks(of.text).map((line, i) => <p key={i}>{line.map((p, j) => (p.url ? <a key={j} href={p.url} target="_blank" rel="noreferrer noopener" title={p.url}>{p.text}<ExternalLink size={11} aria-hidden /></a> : <span key={j}>{p.text}</span>))}</p>)}
    </div>
  )
}

const TIMES: ReadonlyArray<[string, string]> = [['this_evening', 'this evening'], ['tomorrow', 'tomorrow morning'], ['weekend', 'Saturday morning'], ['next_week', 'next Monday'], ['hour_before', 'an hour before'], ['evening_before', 'the evening before'], ['then', 'at its time']]
/** What is chosen for a kind, as one word: `ask`, `keep`, `look`, or `remind:weekend`. */
const chosen = (h: Habit): string => (h.assumed ? (h.assumed.how === 'remind' ? `remind:${h.assumed.slot ?? 'then'}` : h.assumed.how) : 'ask')

/** What Theseus assumes: a line for each kind of thing he was asked about, and what is done with the next one. Shut until he
 *  opens it, and not there while there is nothing. */
export function Assumes() {
  const { data } = useRpc<HabitsResult>('project.habits', {}, 0)
  const { act, busy, past } = usePlan()
  // Another surface may have changed the list since.
  const qc = useQueryClient()
  const [open, setOpen] = useState(false)
  const id = useId()
  const all = data?.habits ?? []
  if (past || !all.length) return null
  const set = (h: Habit, to: string) => { const [how, slot] = to.split(':'); void act({ do: 'habit', kind: h.kind, how, ...(slot ? { slot } : {}) }) }
  return (
    <details className="pl-assumes" data-testid="assumes" open={open} onToggle={(e) => { setOpen(e.currentTarget.open); if (e.currentTarget.open) void qc.invalidateQueries({ queryKey: ['project.habits'] }) }}>
      <summary>What Theseus assumes <span className="num">{all.filter((h) => h.assumed).length}</span></summary>
      <p className="pl-hint">After the same answer three times for a kind of thing, it is done without asking you, and you are told.</p>
      {all.map((h, i) => (
        <div key={h.kind} className="pl-assume">
          <label htmlFor={`${id}${i}`}><b>{h.kind}</b> <span>{h.titles.slice(-3).reverse().join(', ')}</span></label>
          <select id={`${id}${i}`} className="pl-field" value={chosen(h)} disabled={busy} onChange={(e) => set(h, e.target.value)}>
            <option value="ask">Ask me</option>
            <option value="keep">Just keep it</option>
            <option value="look">Look into it</option>
            {TIMES.map(([v, words]) => <option key={v} value={`remind:${v}`}>Remind me {words}</option>)}
          </select>
        </div>
      ))}
    </details>
  )
}

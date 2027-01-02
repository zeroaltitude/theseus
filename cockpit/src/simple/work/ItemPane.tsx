// One piece of work, open: where it sits, how it stands, what came of it, then what it is for and what is on record. A
// task, a milestone and a project are acted on right here (`plan/Acts.tsx`); a run on Ops, which its first button opens; every other address
// here is one of the page's own. All words from the records are drawn as plain text: no markup, no link, no picture.
import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { ArrowLeft, ArrowUpRight, Check, FileText, MessagesSquare, Square, SquareCheckBig, X } from 'lucide-react'
import type { NeedsReason, ProjectInfo, TaskRecord } from '@protocol'
import { clock, cn, monthDay, short, usd } from '@/lib/format'
import { lead, roundsTold, standing } from '@/lib/panel'
import { KindTile, kindOf } from '@/components/KindTile'
import { KINDS, type Kind } from '@/lib/kinds'
import { Panel } from '@/components/ui'
import { TaskActs } from '@/plan/Acts'
import { Order } from '@/plan/Order'
import { Found } from '@/plan/Help'
import { Links, useMore } from '@/plan/More'
import { PRIORITY_WORD } from '@/lib/planmore'
import { FullWidth } from '../frame/Columns'
import { Land, Passes } from './Land'
import { useReviewed } from './useReviewed'
import { besideOf, dayWords, daysTo, isOver, nameOf, overAt, PILL_OF, pillWords, starterFact, toReview, type Book, type Entry } from './model'
import { opsHref } from './ops'
import type { Panel as PanelOf } from './outline'
import { AskOf, type Answering } from './Waits'
import type { Wait } from '@/ops/waits'
import { Answers, At, cardOf, Empty, Money, More, RoundBars, roundTone, Section, State, toneOf, When } from './parts'


export function ItemPane({ id, e, book, projects, now, onPick, onBeside, onProject, onClose, onBack, active, missing, records, asks, a, need }: {
  /** The questions about it that are open, and what answering them needs. */ asks: readonly Wait[]; a: Answering; /** why it waits for him, or why it stands still where it is Theseus's own */ need?: NeedsReason
  records: readonly TaskRecord[]; id: 'item' | 'beside'; e: Entry | undefined; book: Book; projects: readonly ProjectInfo[]; now: number; onPick: (id: string) => void
  /** Open something next to this one; the same as `onPick` where there is no room for two. */
  onBeside: (id: string) => void; onProject: (id: string) => void; onClose?: () => void; onBack?: () => void; active?: boolean; missing?: boolean
}) {
  if (!e) return <Panel help="simple.work.item" title="Nothing open" className="sf-fill" icon={onBack && <Back onBack={onBack} />}><Empty icon={FileText}>{missing ? 'That piece of work is not in what Theseus lists now.' : 'Choose any piece of work and it opens here.'}</Empty></Panel>
  const project = e.project ? projects.find((p) => p.id === e.project) : undefined
  const panel = book.panelOf.get(e.id)
  const kind = e.kind
  const crumbs = crumbsOf(e, book, project, panel)
  return (
    <Panel help="simple.work.item" className="sf-fill wk-item" title={<Crumbs of={crumbs} none={e.kind === 'project' ? 'Project' : e.place?.drawer ? 'From the Inbox' : e.record && !e.task ? 'Inbox' : 'In no project'} onPick={onPick} onProject={onProject} />} icon={onBack && <Back onBack={onBack} />} bodyClassName="sf-scroll"
      actions={<>
        {onClose && <button type="button" className="sf-icon" onClick={onClose} aria-label="Close it" title="Close it"><X size={14} aria-hidden /></button>}
        <FullWidth id={id} />
      </>}>
      <article key={e.id} className="wk-open" data-active={active ? '' : undefined}>
        {asks.length > 0 && <div className="wk-its-asks" data-testid="work-ask">{asks.map((w) => <AskOf key={w.key} w={w} a={a} />)}</div>}
        <header className="wk-open-h" {...kindOf(kind)}>
          <p className="wk-kind"><KindTile kind={kind} size="l" say={false} /><span><b>{KINDS[kind].word}</b>{e.place?.drawer ? <>, {pillWords(PILL_OF[e.stand]).toLowerCase()} {onDay(overAt(e).at, now)}, <At place={e.place} of={e.id} /></> : placeWords(crumbs, e)}</span></p>
          <h2>{nameOf(e)}</h2>
          <p className="wk-state">
            <State of={e} />
            {besideOf(e) && <span>{besideOf(e)}</span>}
            {!isOver(e.stand) && e.stand !== 'needs' && e.line && <span>{e.line}</span>}
            {e.stage?.helps && <span data-testid="helps">{e.stage.helps}</span>}
            <span><When e={e} now={now} long /></span>
            <Money v={e.costUsd} />
          </p>
          {e.left && <Passes left={e.left} />}
          <p className="wk-doors">
            {(e.task || !e.record) && <Link to={opsHref(e.talk ?? e.id)} className="brass-button" title="Its controls are there: answer, steer, pause, stop, run again">{e.talk ? 'Open the conversation in Ops' : 'Open on Ops'} <ArrowUpRight size={13} aria-hidden /></Link>}
            {(e.task || e.talk) && <Link to={`/session/${e.talk ?? e.id}`} className="brass-button"><MessagesSquare size={13} aria-hidden /> Its transcript</Link>}
            {e.left && <Land key={e.left.id} title={nameOf(e)} left={e.left} book={book} />}
            <Reviewed of={toReview(e, book)} />
          </p>
          {e.record && !e.task && <TaskActs key={e.id} r={e.record} stage={e.stage} projects={projects} records={records} need={need} />}
          {e.record && !e.task && <Order r={e.record} records={records} className="pl-row pl-rest pl-order" />}
        </header>
        <Body e={e} book={book} panel={panel} now={now} onPick={onPick} onBeside={onBeside} />
      </article>
    </Panel>
  )
}

/** That he has looked at finished work: it leaves the finished lists here, on Ops, on Discord and in the terminal, and stays
 *  on record. */
function Reviewed({ of }: { of: readonly string[] }) {
  const { mark, busy } = useReviewed()
  return of.length ? <button type="button" className="brass-button" disabled={busy} onClick={() => mark(of)} title="It leaves every list of what is finished, here, on Ops, on Discord and in the terminal"><Check size={13} aria-hidden /> Reviewed</button> : null
}

export const Back = ({ onBack }: { onBack: () => void }) => <button type="button" className="sf-back" onClick={onBack} aria-label="Back"><ArrowLeft size={15} aria-hidden /></button>

/** The day something ended: `today`, `yesterday`, `12 Dec`. */
const onDay = (at: number, now: number): string => { const d = daysTo(at, now); return d === 0 ? 'today' : d === -1 ? 'yesterday' : `on ${monthDay(at)}` }

interface Crumb { kind: Kind; name: string; id?: string }

/** Where it sits, from the outside in: the project, what it is under, and the panel it is a role of. */
function crumbsOf(e: Entry, book: Book, project: ProjectInfo | undefined, panel: PanelOf | undefined): Crumb[] {
  const out: Crumb[] = []
  const seen = new Set<string>([e.id])
  for (let at = e.record?.parent; at;) { const p = book.byRecord.get(at); if (!p || seen.has(p.id)) break; seen.add(p.id); out.unshift({ kind: p.kind, name: nameOf(p), id: p.id }); at = p.record?.parent }
  if (project && project.id !== e.id && !out.some((c) => c.id === project.id)) out.unshift({ kind: 'project', name: project.title, id: project.id })
  if (panel) out.push({ kind: 'panel', name: panel.title })
  return out
}

/** `, in the project A tide table anyone can read`: what holds it, in words. A role says its panel; the path above says the rest. */
function placeWords(crumbs: readonly Crumb[], e: Entry): string {
  const at = crumbs.find((c) => c.kind === 'panel') ?? crumbs.find((c) => c.kind === 'project') ?? crumbs[crumbs.length - 1]
  if (!at) return e.kind === 'project' ? '' : e.record && !e.task ? ', in the Inbox' : ', in no project'
  return `, ${at.kind === 'project' || at.kind === 'panel' ? 'in' : 'under'} the ${KINDS[at.kind].word.toLowerCase()} ${at.name}`
}

function Crumbs({ of, none, onPick, onProject }: { /** where it is when nothing holds it */ none: string; of: readonly Crumb[]; onPick: (id: string) => void; onProject: (id: string) => void }) {
  if (!of.length) return <span className="wk-crumbs">{none}</span>
  return (
    <span className="wk-crumbs">
      {of.map((c, i) => {
        const body = <><KindTile kind={c.kind} size="s" /><span>{c.name}</span></>
        return <span key={i} className="wk-crumb">{i > 0 && <i aria-hidden>›</i>}{c.id ? <button type="button" title={`${KINDS[c.kind].word}: ${c.name}`} onClick={() => (c.kind === 'project' ? onProject(c.id!) : onPick(c.id!))}>{body}</button> : <span title={`${KINDS[c.kind].word}: ${c.name}`}>{body}</span>}</span>
      })}
    </span>
  )
}

function Body({ e, book, panel, now, onPick, onBeside }: { e: Entry; book: Book; panel: PanelOf | undefined; now: number; onPick: (id: string) => void; onBeside: (id: string) => void }) {
  const card = cardOf(e)
  const r = e.record
  const after = (r?.deps ?? []).map((d) => book.byRecord.get(d)).filter((d): d is Entry => !!d)
  const inside = r ? [...book.entries, ...(e.kind === 'project' ? book.holders : [])].filter((x) => x.record?.parent === r.id && !(panel && x.task?.panel?.id === panel.id)).sort((a, b) => (a.startedMs ?? 0) - (b.startedMs ?? 0)) : []
  // What Theseus's run came to, or the one at work: over everything else, since that is what his answer is about.
  const run = e.stage?.run ? book.byId.get(e.stage.run) : undefined
  const came = run && isOver(run.stand) ? cardOf(run) : undefined
  const more = useMore(r?.id ?? '')
  const history = r ? [...r.evidence].sort((a, b) => b.at_ms - a.at_ms) : []
  return (
    <div className="wk-body">
      <div className="wk-body-a">
        {run && (
          <div className="wk-box" style={{ '--c': toneOf(run.stand) } as React.CSSProperties}>
            {came ? <Answers c={came} large /> : <p className="wk-ask !mb-0">{isOver(run.stand) ? run.line ?? 'Its run ended.' : run.line ?? 'Theseus is on it.'}</p>}
            <p className="wk-quiet !p-0"><button type="button" className="pl-link" onClick={() => onBeside(run.id)}>{isOver(run.stand) ? 'Its last run' : 'Its run'}</button> · <Link to={opsHref(run.id)} className="pl-link">{isOver(run.stand) ? 'on Ops' : 'answer, steer or stop it on Ops'}</Link></p>
          </div>
        )}
        {isOver(e.stand) && (card || e.line) && (
          <div className="wk-box" style={{ '--c': toneOf(e.stand) } as React.CSSProperties}>
            {card ? <Answers c={card} large /> : <dl className="wk-qa" data-large=""><dt>Its report begins</dt><dd className="wk-came">{e.line}</dd></dl>}
          </div>
        )}
        {more?.found && <Found of={more.found} now={now} />}
        {panel && <PanelBox p={panel} at={e.id} onPick={onPick} />}
        {after.length > 0 && (
          <Section name="Comes after">
            {after.map((d) => <Ref key={d.id} e={d} onPick={onBeside} say={isOver(d.stand) ? undefined : d.line} />)}
          </Section>
        )}
        {(r?.acceptance.length ?? 0) > 0 && (
          <Section name="Done means">
            <ul className="wk-checks">{r!.acceptance.map((a, i) => <li key={i}>{e.stand === 'done' ? <SquareCheckBig size={14} aria-hidden style={{ color: 'var(--color-ok)' }} /> : <Square size={14} aria-hidden />}<span>{a}</span></li>)}</ul>
          </Section>
        )}
        {r?.objective && r.objective.trim() !== e.title.trim() && (isLong(r.objective)
          // What is written for whoever builds it is long, and is asked for.
          ? <details className="wk-details"><summary>Details</summary><p className="wk-words">{r.objective.trim()}</p></details>
          : <Section name="What it is for"><Words text={r.objective} lines={10} /></Section>)}
        {more?.notes && <Section name="Notes"><Words text={more.notes} lines={14} /></Section>}
        {r && (more?.links?.length ?? 0) > 0 && <Section name="Links"><Links id={r.id} links={more!.links!} /></Section>}
        {inside.length > 0 && <Section name="Under it" note={String(inside.length)}><More list={inside} first={12} what="more" draw={(x) => <Ref key={x.id} e={x} onPick={onBeside} say={x.line} cost />} /></Section>}
      </div>
      <div className="wk-body-b">
        <Section name="Facts">
          <dl className="wk-facts">
            {e.task && <Fact k="Who started it">{starterFact(e)}</Fact>}
            {r && r.owner !== 'agent' && <Fact k="Whose it is">{r.owner === 'theseus' ? 'Theseus’s' : r.owner === 'owner' ? 'Yours' : r.owner}</Fact>}
            {e.startedMs ? <Fact k={e.task ? 'Started' : e.talk ? 'Since' : 'Written down'}>{stamp(e.startedMs)}</Fact> : null}
            {e.had && <Fact k="Who had it">{e.had.by}, until {stamp(e.had.at)}</Fact>}
            {!e.task && e.from && <Fact k="Where it came from">{e.from[0].toUpperCase() + e.from.slice(1)}</Fact>}
            {e.endedMs != null ? <Fact k="Ended">{stamp(e.endedMs)}</Fact> : <Fact k="Last update">{stamp(e.updatedMs)}</Fact>}
            {more?.priority && <Fact k="Priority">{PRIORITY_WORD[more.priority]}</Fact>}
            {more?.start_at_ms != null && <Fact k="Not before">{monthDay(more.start_at_ms)}, {dayWords(more.start_at_ms, now)}</Fact>}
            {r?.due_at_ms != null && <Fact k="Due" tone={!isOver(e.stand) && r.due_at_ms < now ? 'wait' : undefined}>{monthDay(r.due_at_ms)}, {dayWords(r.due_at_ms, now)}</Fact>}
            {e.task && <Fact k="Cost"><span className="num">{usd(e.task.cost_usd, 2)}</span>{e.task.limit_usd > 0 && <span className="wk-quiet !p-0"> · limit <span className="num">{usd(e.task.limit_usd, 2)}</span></span>}</Fact>}
            {!e.task && r?.cost_usd != null && <Fact k="Cost"><span className="num">{usd(r.cost_usd, 2)}</span></Fact>}
            {r?.cost_with_parts_usd != null && r.cost_with_parts_usd !== r.cost_usd && <Fact k="With its parts"><span className="num">{usd(r.cost_with_parts_usd, 2)}</span></Fact>}
            {e.task && <Fact k="Turns"><span className="num">{e.task.turns}</span></Fact>}
            {e.reviewedMs != null && <Fact k="Marked reviewed">{stamp(e.reviewedMs)}</Fact>}
            <Fact k="Id"><span className="num wk-id" title={e.id}>{short(e.id)}</span></Fact>
          </dl>
        </Section>
        {history.length > 0 && <Section name="Evidence on its record">
          <ol className="wk-hist"><More list={history} first={8} what="earlier" draw={(h, i) => <li key={i}><time className="num" dateTime={new Date(h.at_ms).toISOString()} title={`${monthDay(h.at_ms)}, ${clock(h.at_ms)}`}>{monthDay(h.at_ms)}</time><span>{h.note || h.identity}</span></li>} /></ol>
        </Section>}
      </div>
    </div>
  )
}

const stamp = (at: number) => `${monthDay(at)}, ${clock(at).slice(0, 5)}`
const Fact = ({ k, tone, children }: { k: string; tone?: string; children: ReactNode }) => <div><dt>{k}</dt><dd style={tone ? { color: `var(--color-${tone})` } : undefined}>{children}</dd></div>

/** Another piece of work, named here. */
function Ref({ e, onPick, say, cost }: { e: Entry; onPick: (id: string) => void; say?: string; cost?: boolean }) {
  return (
    <button type="button" className="wk-ref" data-stand={e.stand} data-over={isOver(e.stand) ? '' : undefined} {...kindOf(e.kind)} onClick={() => onPick(e.id)}>
      <KindTile kind={e.kind} /><span className="wk-row-t"><span>{nameOf(e)}</span><span className="wk-row-s"><State of={e} className="wk-st-in" />{say}</span></span>{cost && <Money v={e.costUsd} className="wk-row-c" />}
    </button>
  )
}

/** Instructions, and no description: more than a few lines. */
const isLong = (t: string): boolean => t.trim().length > 420 || t.trim().split('\n').length > 6

/** Someone's own words, as text, in lines a person can read; a long one starts short. */
function Words({ text, lines }: { text: string; lines: number }) {
  const t = text.trim()
  const long = t.split('\n').length > lines || t.length > lines * 90
  const [all, setAll] = useState(false)
  return (
    <div>
      <p className="wk-words" style={long && !all ? { WebkitLineClamp: lines, display: '-webkit-box', WebkitBoxOrient: 'vertical', overflow: 'hidden' } : undefined}>{t}</p>
      {long && <button type="button" className="wk-more !px-0" onClick={() => setAll(!all)}>{all ? 'Show less' : 'Show all of it'}</button>}
    </div>
  )
}

/** The panel this work is a role of: every role in the order they run, a bar for each of its rounds, and the chosen
 *  what each round came to, then the chosen role's rounds under it. */
function PanelBox({ p, at, onPick }: { p: PanelOf; at: string; onPick: (id: string) => void }) {
  const role = p.roles.find((r) => [r.newest, ...r.earlier].some((t) => t.id === at)) ?? p.roles[0]
  const rounds = [role.newest, ...role.earlier]
  const told = roundsTold(p.roles.flatMap((r) => [r.newest, ...r.earlier]))
  return (
    <section className="wk-pan" {...kindOf('panel')} aria-label={`The panel ${p.title}`}>
      <header><KindTile kind="panel" /><b>{p.title}</b><span className={cn('wk-pan-s', p.state === 'needs_you' && 'text-wait')}>{standing(p)}</span><Money v={p.spentUsd} className="ml-auto" /></header>
      <div className="wk-roles" role="group" aria-label="Its roles, in the order they run">
        {p.roles.map((r) => {
          const e = r.newest.entry
          return (
            <button key={r.role} type="button" aria-pressed={r === role} onClick={() => onPick(e.id)}>
              <b><KindTile kind="role" size="s" />{lead(r.role, 1)}</b>
              <span>{e.task?.panel?.verdict ?? pillWords(e.pill ?? PILL_OF[e.stand]).toLowerCase()}</span>
              <i aria-hidden><RoundBars r={r} /></i>
            </button>
          )
        })}
      </div>
      {told.length > 0 && <ul className="wk-told" aria-label="What each round came to">{told.map((t) => (
        <li key={t.round}><span aria-hidden className={t.passed === undefined ? 'text-ink-faint' : t.passed ? 'text-ok' : 'text-fault'}>{t.passed === undefined ? '·' : t.passed ? '✓' : '✗'}</span><span><b>Round {t.round}</b> {t.words}</span></li>
      ))}</ul>}
      {rounds.length > 1 && <div className="wk-rounds">{rounds.map((t) => (
        <button key={t.id} type="button" className="wk-ref" aria-current={t.id === at ? 'true' : undefined} onClick={() => onPick(t.id)}>
          {t.entry.task?.panel?.passed === false ? <X size={14} aria-hidden style={{ color: 'var(--color-fault)' }} /> : <Check size={14} aria-hidden style={{ color: `var(--color-${roundTone(t.entry)})` }} />}
          <span className="wk-row-t"><span>Round {t.panel?.round ?? 1}</span>{t.entry.line && <span className="wk-row-s">{t.entry.line}</span>}</span><Money v={t.entry.costUsd} className="wk-row-c" />
        </button>
      ))}</div>}
    </section>
  )
}

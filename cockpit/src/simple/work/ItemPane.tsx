// One piece of work, open: where it sits, how it stands, what came of it, then what it is for and what is on record. It
// shows only. What can be done to it is on Ops, which its first button opens at this same work; every other address
// here is one of the page's own. All words from the records are drawn as plain text: no markup, no link, no picture.
import { useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { ArrowLeft, ArrowUpRight, Check, FileText, Layers, MessagesSquare, Square, SquareCheckBig, X } from 'lucide-react'
import type { ProjectInfo } from '@protocol'
import { ago, clock, cn, monthDay, short, usd } from '@/lib/format'
import { lead, standing } from '@/lib/panel'
import { Panel } from '@/components/ui'
import { FullWidth } from '../frame/Columns'
import { dayWords, isOver, nameOf, STAND_WORDS, starterLine, type Book, type Entry } from './model'
import type { Panel as PanelOf } from './outline'
import { Answers, cardOf, Empty, Mark, Money, More, Section, toneOf, When } from './parts'

export const opsHref = (id: string): string => `/?sel=${encodeURIComponent(id)}`

export function ItemPane({ id, e, book, projects, now, onPick, onBeside, onClose, onBack, active, missing }: {
  id: 'item' | 'beside'; e: Entry | undefined; book: Book; projects: readonly ProjectInfo[]; now: number; onPick: (id: string) => void
  /** Open something next to this one; the same as `onPick` where there is no room for two. */
  onBeside: (id: string) => void; onClose?: () => void; onBack?: () => void; active?: boolean; missing?: boolean
}) {
  if (!e) return <Panel help="simple.work.item" title="Nothing open" className="sf-fill" icon={onBack && <Back onBack={onBack} />}><Empty icon={FileText}>{missing ? 'That piece of work is not in what Theseus lists now.' : 'Choose any piece of work and it opens here.'}</Empty></Panel>
  const project = e.project ? projects.find((p) => p.id === e.project) : undefined
  const panel = book.panelOf.get(e.id)
  const above = parentOf(e, book)
  const crumbs = [project?.title ?? (e.project ? 'A project' : 'In no project'), above && nameOf(above)].filter(Boolean).join('  ›  ')
  return (
    <Panel help="simple.work.item" className="sf-fill wk-item" title={<span className="wk-crumbs" title={crumbs}>{crumbs}</span>} icon={onBack && <Back onBack={onBack} />} bodyClassName="sf-scroll"
      actions={<>
        {onClose && <button type="button" className="sf-icon" onClick={onClose} aria-label="Close it" title="Close it"><X size={14} aria-hidden /></button>}
        <FullWidth id={id} />
      </>}>
      <article key={e.id} className="wk-open" data-active={active ? '' : undefined}>
        <header className="wk-open-h">
          <h2>{nameOf(e)}</h2>
          <p className="wk-state">
            <span style={{ color: toneOf(e.stand) }} className="wk-state-w"><Mark stand={e.stand} /> {STAND_WORDS[e.stand]}</span>
            {!isOver(e.stand) && e.stand !== 'needs' && e.line && <span>{e.line}</span>}
            <span><When e={e} now={now} long /></span>
            <Money v={e.costUsd} />
          </p>
          <p className="wk-doors">
            <Link to={opsHref(e.id)} className="brass-button" title="Its controls are there: answer, steer, pause, stop, run again">{e.stand === 'needs' ? 'Answer it on Ops' : 'Open on Ops'} <ArrowUpRight size={13} aria-hidden /></Link>
            {e.task && <Link to={`/session/${e.id}`} className="brass-button"><MessagesSquare size={13} aria-hidden /> Its session</Link>}
          </p>
        </header>
        <Body e={e} book={book} panel={panel} now={now} onPick={onPick} onBeside={onBeside} />
      </article>
    </Panel>
  )
}

const Back = ({ onBack }: { onBack: () => void }) => <button type="button" className="sf-back" onClick={onBack} aria-label="Back"><ArrowLeft size={15} aria-hidden /></button>

function parentOf(e: Entry, book: Book): Entry | undefined {
  return e.record?.parent ? book.byRecord.get(e.record.parent) : undefined
}

function Body({ e, book, panel, now, onPick, onBeside }: { e: Entry; book: Book; panel: PanelOf | undefined; now: number; onPick: (id: string) => void; onBeside: (id: string) => void }) {
  const card = cardOf(e)
  const q = e.view?.question
  const r = e.record
  const after = (r?.deps ?? []).map((d) => book.byRecord.get(d)).filter((d): d is Entry => !!d)
  const inside = r ? book.entries.filter((x) => x.record?.parent === r.id && !(panel && x.task?.panel?.id === panel.id)).sort((a, b) => (a.startedMs ?? 0) - (b.startedMs ?? 0)) : []
  const history = r ? [...r.evidence].sort((a, b) => b.at_ms - a.at_ms) : []
  return (
    <div className="wk-body">
      <div className="wk-body-a">
        {e.stand === 'needs' && (
          <div className="wk-box" style={{ '--c': 'var(--color-wait)' } as React.CSSProperties}>
            <p className="wk-ask">{q?.prompt ?? e.line ?? 'It waits for you.'}</p>
            {q?.detail && <Words text={q.detail} lines={6} />}
            <p className="wk-quiet !p-0">{q ? `Asked ${ago(q.asked_at_ms, now)}. ` : ''}It is answered on Ops.</p>
          </div>
        )}
        {isOver(e.stand) && (card || e.line) && (
          <div className="wk-box" style={{ '--c': toneOf(e.stand) } as React.CSSProperties}>
            {card ? <Answers c={card} large /> : <dl className="wk-qa" data-large=""><dt>Its report begins</dt><dd className="wk-came">{e.line}</dd></dl>}
          </div>
        )}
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
        {r?.objective && r.objective.trim() !== e.title.trim() && <Section name="What it is for"><Words text={r.objective} lines={10} /></Section>}
        {inside.length > 0 && <Section name="Under it" note={String(inside.length)}><More list={inside} first={12} what="more" draw={(x) => <Ref key={x.id} e={x} onPick={onBeside} say={x.line} cost />} /></Section>}
      </div>
      <div className="wk-body-b">
        <Section name="Facts">
          <dl className="wk-facts">
            <Fact k="Who started it">{sentence(starterLine(e))}</Fact>
            {r && r.owner !== 'agent' && <Fact k="Whose it is">{r.owner}</Fact>}
            {e.startedMs ? <Fact k={e.task ? 'Started' : 'Written down'}>{stamp(e.startedMs)}</Fact> : null}
            {e.endedMs != null ? <Fact k="Ended">{stamp(e.endedMs)}</Fact> : <Fact k="Last update">{stamp(e.updatedMs)}</Fact>}
            {r?.due_at_ms != null && <Fact k="Due" tone={!isOver(e.stand) && r.due_at_ms < now ? 'wait' : undefined}>{monthDay(r.due_at_ms)}, {dayWords(r.due_at_ms, now)}</Fact>}
            {e.task && <Fact k="Its session cost"><span className="num">{usd(e.task.cost_usd, 2)}</span>{e.task.limit_usd > 0 && <span className="wk-quiet !p-0"> · limit <span className="num">{usd(e.task.limit_usd, 2)}</span></span>}</Fact>}
            {e.task && <Fact k="Turns"><span className="num">{e.task.turns}</span></Fact>}
            {e.reviewedMs != null && <Fact k="Marked reviewed">{stamp(e.reviewedMs)}</Fact>}
            <Fact k="Id"><span className="num wk-id" title={e.id}>{short(e.id)}</span></Fact>
          </dl>
        </Section>
        {r && <Section name="Evidence on its record" note={history.length ? undefined : 'none yet'}>
          <ol className="wk-hist"><More list={history} first={8} what="earlier" draw={(h, i) => <li key={i}><time className="num" dateTime={new Date(h.at_ms).toISOString()} title={`${monthDay(h.at_ms)}, ${clock(h.at_ms)}`}>{monthDay(h.at_ms)}</time><span>{h.note || h.identity}</span></li>} /></ol>
        </Section>}
      </div>
    </div>
  )
}

const stamp = (at: number) => `${monthDay(at)}, ${clock(at).slice(0, 5)}`
const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)
const Fact = ({ k, tone, children }: { k: string; tone?: string; children: ReactNode }) => <div><dt>{k}</dt><dd style={tone ? { color: `var(--color-${tone})` } : undefined}>{children}</dd></div>

/** Another piece of work, named here. */
function Ref({ e, onPick, say, cost }: { e: Entry; onPick: (id: string) => void; say?: string; cost?: boolean }) {
  return (
    <button type="button" className="wk-ref" data-over={isOver(e.stand) ? '' : undefined} onClick={() => onPick(e.id)}>
      <Mark stand={e.stand} size={14} /><span className="wk-row-t"><span>{nameOf(e)}</span>{say && <span className="wk-row-s">{say}</span>}</span>{cost && <Money v={e.costUsd} className="wk-row-c" />}
    </button>
  )
}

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
 *  role's rounds under it. */
function PanelBox({ p, at, onPick }: { p: PanelOf; at: string; onPick: (id: string) => void }) {
  const role = p.roles.find((r) => [r.newest, ...r.earlier].some((t) => t.id === at)) ?? p.roles[0]
  const rounds = [role.newest, ...role.earlier]
  const bar = (e: Entry) => (e.task?.panel?.passed === false || e.stand === 'failed' ? 'fault' : e.stand === 'needs' ? 'wait' : e.stand === 'working' ? 'live' : isOver(e.stand) ? 'ok' : 'idle')
  return (
    <section className="wk-pan" aria-label={`The panel ${p.title}`}>
      <header><Layers size={14} aria-hidden /><b>{p.title}</b><span className={cn('wk-pan-s', p.state === 'needs_you' && 'text-wait')}>{standing(p)}</span><Money v={p.spentUsd} className="ml-auto" /></header>
      <div className="wk-roles" role="group" aria-label="Its roles, in the order they run">
        {p.roles.map((r) => {
          const e = r.newest.entry
          return (
            <button key={r.role} type="button" aria-pressed={r === role} onClick={() => onPick(e.id)}>
              <b>{lead(r.role, 1)}</b>
              <span>{e.task?.panel?.verdict ?? STAND_WORDS[e.stand].toLowerCase()}</span>
              <i aria-hidden>{[...r.earlier].reverse().concat(r.newest).map((t) => <u key={t.id} style={{ background: `var(--color-${bar(t.entry)})` }} />)}</i>
            </button>
          )
        })}
      </div>
      {rounds.length > 1 && <div className="wk-rounds">{rounds.map((t) => (
        <button key={t.id} type="button" className="wk-ref" aria-current={t.id === at ? 'true' : undefined} onClick={() => onPick(t.id)}>
          {t.entry.task?.panel?.passed === false ? <X size={14} aria-hidden style={{ color: 'var(--color-fault)' }} /> : <Check size={14} aria-hidden style={{ color: `var(--color-${bar(t.entry)})` }} />}
          <span className="wk-row-t"><span>Round {t.panel?.round ?? 1}</span>{t.entry.line && <span className="wk-row-s">{t.entry.line}</span>}</span><Money v={t.entry.costUsd} className="wk-row-c" />
        </button>
      ))}</div>}
    </section>
  )
}

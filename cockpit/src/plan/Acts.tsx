// What the owner can do to a task, a milestone or a project, in place (GitHub issue 157, step 2): the same on Work and in
// Ops's details, at any width. An act is one press; what it came to stands under it in Theseus's own words, with Undo.
// Only a drop that takes parts with it, and a close, show their list first.
import { Fragment, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react'
import { BellRing, Ban, Check, ChevronDown, CirclePause, CirclePlay, FolderInput, Hand, HandHelping, Inbox, Pencil, PencilLine, Plus, RotateCcw, Sailboat, Telescope, Undo2, X, type LucideIcon } from 'lucide-react'
import type { ChangesResult, NeedsPress, NeedsReason, PlanAct, PlanActResult, PlanChange, PlanMore, ProjectInfo, StageOffer, TakersResult, TaskListResult, TaskRecord, TaskStage } from '@protocol'
import { cn } from '@/lib/format'
import { call, useRpc } from '@/lib/rpc'
import { KindTile } from '@/components/KindTile'
import { addAct, answerAct, answersOf, changeSaid, DROP, OFFER_WORD, remindTimes, startAct, takenBy, draftOf, INBOX, offersOf, openParts, patchOf, seenCall, targetsOf, TITLE_MAX, tops, undoCall, withParts, type Draft, type Target } from '@/lib/plans'
import { badLink, moreDraftOf, morePatchOf, whenAct, type MoreDraft } from '@/lib/planmore'
import { callOf, OF_TASK, ownAct } from '@/ops/needs'
import { NeedsButton, NeedsWhy, NeedsWhyOf } from '@/ops/NeedsWhy'
import { CloseProject } from './Close'
import { tasksToGoUnder } from './drag'
import { Asks } from './Help'
import { MoreFields, TakeNext, useAllMore, Week } from './More'
import { usePlan, usePlanSaid } from './usePlan'
import { wordsOf } from '@/ops/refusal'
import './plan.css'

/** The sentence an act came to, with its Undo. `ids`: only where it is about one of these. */
export function Said({ ids, except, className }: { ids?: readonly string[]; /** the open task, and whatever else says it itself */ except?: ReadonlyArray<string | null | undefined>; className?: string }) {
  const last = usePlanSaid((s) => s.last)
  const hush = usePlanSaid((s) => s.hush)
  const { undo, busy, past } = usePlan()
  if (!last || (ids && !last.ids.some((id) => ids.includes(id))) || except?.some((id) => id && last.ids.includes(id))) return null
  return (
    <div role="status" className={cn('pl-said', className)} data-ok={last.ok ? '' : undefined}>
      <span>{last.words}</span>
      {last.undo && !past && <button type="button" className="pl-link" disabled={busy} onClick={() => void undo(last.undo!)}><Undo2 size={12} aria-hidden /> Undo</button>}
      <button type="button" className="pl-x" aria-label="Put this away" onClick={hush}><X size={12} aria-hidden /></button>
    </div>
  )
}

interface Near { projects: readonly (Pick<ProjectInfo, 'id' | 'title' | 'state'> & Partial<Pick<ProjectInfo, 'takes'>>)[]; records: readonly TaskRecord[] }

/** Each answer's own sign. */
const OFFER_ICON: Readonly<Record<StageOffer, LucideIcon>> = { start: Sailboat, look: Telescope, mine: Hand, remind: BellRing, done: Check, pause: CirclePause, resume: CirclePlay, drop: Ban }

/** "Have Theseus do it": what the run is told, whole; what it may cost, which he can write over; a line of his to go with
 *  it; and one button that says both. */
function Start({ of, asks, busy, onStart, onClose }: { of: readonly TaskRecord[]; /** what Start answers beside, in the task's own line */ asks?: string; busy: boolean; onStart: (budget: number, say: string, seen: readonly TaskRecord[]) => void; onClose: () => void }) {
  // What is shown is what starts: these tasks, at the versions the words were read from. One that changes before he presses
  // is refused, and a list that grows meanwhile does not grow this.
  const [ids] = useState(() => of.map((r) => r.id))
  const [data, setData] = useState<PlanActResult | null>(null)
  const [bad, setBad] = useState<string | null>(null)
  useEffect(() => { void call<PlanActResult>('project.act', { act: startAct(ids, undefined), look: true }).then(setData, (e) => setBad(wordsOf(e))) }, [ids])
  const { data: list } = useRpc<{ start_usd?: number }>('task.list', {}, 0)
  const [budget, setBudget] = useState<string | null>(null)
  const [say, setSay] = useState('')
  const id = useId()
  const shown = budget ?? (list?.start_usd ?? 0).toFixed(2)
  const usd = Number(shown.replace(/^\$/, ''))
  const good = Number.isFinite(usd) && usd > 0
  return (
    <form className="pl-sheet pl-form pl-start" onSubmit={(e) => { e.preventDefault(); if (good && data) onStart(usd, say, data.changed) }}>
      {asks && <p className="pl-asks">{asks} <strong>Start says yes to that.</strong></p>}
      <label htmlFor={`${id}s`}>Say something with it <span>if it needs an answer</span></label><input id={`${id}s`} autoFocus className="pl-field" value={say} onChange={(e) => setSay(e.target.value)} maxLength={400} />
      <label htmlFor={`${id}b`}>Budget <span>for all its tries</span></label><span className="pl-date"><span aria-hidden>$</span><input id={`${id}b`} inputMode="decimal" className="pl-field" value={shown} onChange={(e) => setBudget(e.target.value)} /></span>
      <details><summary>What Theseus is told</summary><p className="pl-told-brief">{data?.brief ?? bad ?? 'Reading…'}</p></details>
      <p className="pl-hint">What spends, sends, publishes or deletes asks you first, as always.</p>
      <div className="pl-row"><button type="submit" className="pl-btn" data-lead="" disabled={busy || !good || !data}><Sailboat size={14} aria-hidden /> Start{ids.length > 1 ? ` all ${ids.length}` : ''}{good && `, $${usd.toFixed(2)}${ids.length > 1 ? ' each' : ''}`}</button><button type="button" className="pl-btn" onClick={onClose}>Leave it</button></div>
    </form>
  )
}

/** When to be reminded: one press for the usual times, its own date, or his own time; or not at all, which is only to keep
 *  it. Of what is Theseus's it is when it starts. */
function Remind({ at, his, none, hint, busy, onPick }: { at?: number | null; his: boolean; none: string; hint?: string; busy: boolean; onPick: (at: string) => void }) {
  const [own, setOwn] = useState('')
  return (
    <form className="pl-sheet" onSubmit={(e) => { e.preventDefault(); if (own) onPick(own.replace('T', ' ')) }}>
      {hint && <p className="pl-hint">{hint}</p>}
      <div className="pl-row">
        {remindTimes(Date.now()).map((t) => <button key={t.label} type="button" className="pl-btn" disabled={busy} onClick={() => onPick(t.at)}>{t.label}</button>)}
        <input type="datetime-local" className="pl-field" aria-label="Another time" value={own} onChange={(e) => setOwn(e.target.value)} />
        <button type="submit" className="pl-btn" data-lead="" disabled={busy || !own}>Set it</button>
        {!his
          ? at != null && <button type="button" className="pl-link" disabled={busy} onClick={() => onPick('none')}>{none}</button>
          : <>
              {at != null && at > Date.now() && <button type="button" className="pl-btn" disabled={busy} onClick={() => onPick('due')}>At its date</button>}
              <button type="button" className="pl-link" disabled={busy} onClick={() => onPick('keep')}>Just keep it</button>
            </>}
      </div>
    </form>
  )
}

/** The sheet for when, as the page and the line open it: when Theseus begins its own, or (`taken`) one that its project may give it
 *  by itself; of any other, when he is reminded. */
export function WhenSheet({ r, taken, more, busy, send }: { r: TaskRecord; taken: boolean; more: PlanMore | undefined; busy: boolean; send: (a: PlanAct) => void }) {
  const begins = r.owner === 'theseus' || taken
  // Its start where it has one, else its date.
  const starts = begins && more?.start_at_ms != null
  return <Remind at={starts ? more?.start_at_ms : r.due_at_ms} his={!begins} hint={!taken ? undefined : starts ? 'Theseus begins it then at the earliest. It sets no reminder.' : 'Theseus begins it then if you have said yes to it; if not, you are reminded.'} none={!starts ? 'No date' : r.due_at_ms != null ? 'On the day it is due' : 'As soon as it can'} busy={busy} onPick={(at) => send(whenAct(r.id, begins, starts, at))} />
}

/** Whose they are, for several at once, or for one on its own line: the two answers, and nothing else to read. */
export function Whose({ of, small }: { of: readonly TaskRecord[]; small?: boolean }) {
  const { act, busy, past } = usePlan()
  const [open, setOpen] = useState(false)
  if (past || !of.length) return null
  const ids = of.map((r) => r.id)
  return (
    <div className="pl-whose" data-small={small ? '' : undefined}>
      <div className="pl-row">
        <button type="button" className="pl-btn" aria-expanded={open} disabled={busy} onClick={() => setOpen(!open)}><Sailboat size={13} aria-hidden /> {OFFER_WORD.start}…</button>
        <button type="button" className="pl-btn" disabled={busy} onClick={() => void act({ do: 'mine', ids }, of)}><Hand size={13} aria-hidden /> {OFFER_WORD.mine}</button>
      </div>
      {open && <Start of={of} busy={busy} onClose={() => setOpen(false)} onStart={(usd, say, seen) => { setOpen(false); void act(startAct(seen.map((r) => r.id), usd, say), seen) }} />}
    </div>
  )
}

/** An item of Theseus's own list: why it waits, and the answers that list takes, each with what it does over the record. The
 *  plan's own acts do not touch that list, so none of them is drawn. */
function OwnActs({ r, need, className }: { r: TaskRecord; need: NeedsReason; className?: string }) {
  const { act, busy } = usePlan()
  const button = (p: NeedsPress, first: boolean) => {
    const how = p.act
    if (how !== 'done' && how !== 'drop') return <NeedsButton p={p} of={{ record: r.id, version: r.version }} />
    const Icon = OFFER_ICON[how]
    return <button type="button" className="pl-btn" data-answer={how} data-lead={first ? '' : undefined} disabled={busy} onClick={() => void act(ownAct(r, how), [r])}><Icon size={14} aria-hidden /> {p.word}</button>
  }
  return (
    <div className={cn('pl-acts', className)} data-testid="plan-acts">
      <NeedsWhy need={need} button={need.press && button(need.press, true)}
        also={[...(need.also ?? []), ...(need.answers ?? [])].map((p) => <div key={p.act} className="nw-press">{button(p, false)}<span className="nw-does" data-testid="answer-does">{p.does}</span></div>)} />
      <Said ids={[r.id]} />
    </div>
  )
}

export function TaskActs({ r, stage, projects, records, className, need }: { r: TaskRecord; /** why it waits for him, and what is suggested */ need?: NeedsReason; /** how it stands, by the daemon */ stage?: TaskStage; className?: string } & Near) {
  const { act, busy, past } = usePlan()
  const [open, setOpen] = useState<'edit' | 'move' | 'drop' | 'add' | 'close' | 'start' | 'remind' | 'take' | 'week' | 'give' | null>(null)
  const all = useAllMore()
  const more = all?.[r.id]
  // Theseus begins its own at that hour; one that its project may give it by itself, where he has said yes to it.
  const taken = takenBy(r, all, records)
  const starts = more?.start_at_ms != null
  const project = r.kind === 'project' ? projects.find((p) => p.id === r.id) : undefined
  const offers = offersOf(r)
  const answers = answersOf(r, stage)
  // As it was asked when the sheet was opened.
  const [without, setWithout] = useState<{ id: string; line: string } | undefined>()
  const parts = openParts(r.id, records)
  const box = useRef<HTMLDivElement>(null)
  useEffect(() => setOpen(null), [r.id])
  if (past) return null
  if (need?.own) return <OwnActs r={r} need={need} className={className} />
  // A project that is closed has no act here: what closed it is said all the same.
  if (!offers.length) return need ? <><NeedsWhyOf need={need} of={{ record: r.id, version: r.version }} /><Said ids={[r.id]} className={className} /></> : <Said ids={[r.id]} className={className} />
  const has = (o: (typeof offers)[number]) => offers.includes(o)
  const flip = (w: NonNullable<typeof open>) => setOpen(open === w ? null : w)
  const shut = () => { setOpen(null); box.current?.querySelector<HTMLElement>('button')?.focus() }
  const drop = () => (parts.length ? flip('drop') : void act({ do: 'drop', ids: [r.id] }, [r]))
  // The answer that is suggested stands under why it is, and not a second time among the others.
  const lead = need?.press && OF_TASK[need.press.act]
  const led = lead === 'edit' ? has('edit') : lead ? answers.includes(lead) : false
  const answer = (o: StageOffer, first: boolean) => {
    const Icon = OFFER_ICON[o]
    const more = o === 'start' || o === 'remind' || (o === 'drop' && parts.length > 0)
    const press = () => (o === 'start' ? (setWithout(stage?.without ? { id: stage.without, line: stage.line } : undefined), flip('start')) : o === 'remind' ? flip('remind') : o === 'drop' ? drop() : void act(answerAct(o, [r.id]), [r]))
    return <button key={o} type="button" className="pl-btn" data-answer={o} data-lead={first ? '' : undefined} aria-expanded={more ? open === (o === 'start' || o === 'remind' ? o : 'drop') : undefined} disabled={busy} onClick={press}><Icon size={14} aria-hidden /> {OFFER_WORD[o]}{more && '…'}</button>
  }
  const edit = (first: boolean) => <button type="button" className="pl-btn" data-lead={first ? '' : undefined} aria-expanded={open === 'edit'} disabled={busy} onClick={() => flip('edit')}><Pencil size={13} aria-hidden /> Edit</button>
  const rest = answers.filter((o) => !(led && o === lead))
  return (
    <div ref={box} className={cn('pl-acts', className)} data-testid="plan-acts" onKeyDown={(e) => { if (e.key === 'Escape' && open) { e.stopPropagation(); shut() } }}>
      {need && <NeedsWhy need={need}
        button={led ? lead === 'edit' ? edit(true) : answer(lead as StageOffer, true) : need.press && callOf(need.press.act, { record: r.id, version: r.version }) ? <NeedsButton p={need.press} of={{ record: r.id, version: r.version }} /> : undefined}
        also={need.also?.map((p) => <div key={p.act} className="nw-press"><NeedsButton p={p} of={{ record: r.id, version: r.version }} /><span className="nw-does">{p.does}</span></div>)} />}
      <div className="pl-row">
        {rest.map((o, i) => answer(o, !need && i === 0))}
      </div>
      <div className="pl-row pl-rest">
        {has('reopen') && <button type="button" className="pl-btn" data-lead="" disabled={busy} onClick={() => void act({ do: 'reopen', ids: [r.id] }, [r])}><RotateCcw size={13} aria-hidden /> Reopen</button>}
        {has('move') && !answers.includes('remind') && <button type="button" className="pl-btn" aria-expanded={open === 'remind'} disabled={busy} onClick={() => flip('remind')}><BellRing size={13} aria-hidden /> {r.owner === 'theseus' ? 'Start on…' : taken ? (starts ? 'Not before…' : 'Its date…') : 'Remind me…'}</button>}
        {has('move') && r.state !== 'suspended' && <button type="button" className="pl-btn" aria-expanded={open === 'give'} disabled={busy} onClick={() => flip('give')}><HandHelping size={14} aria-hidden /> Give it to…</button>}
        {has('move') && <button type="button" className="pl-btn" aria-expanded={open === 'move'} disabled={busy} onClick={() => flip('move')}><FolderInput size={14} aria-hidden /> Move to…</button>}
        {has('edit') && !(led && lead === 'edit') && edit(false)}
        {has('add') && <button type="button" className="pl-btn" aria-expanded={open === 'add'} disabled={busy} onClick={() => flip('add')}><Plus size={14} aria-hidden /> {r.kind === 'milestone' ? 'Add a task' : 'Add a subtask'}</button>}
        {project && <button type="button" className="pl-btn" aria-expanded={open === 'take'} disabled={busy} onClick={() => flip('take')}><Sailboat size={13} aria-hidden /> {'takes' in project && project.takes ? 'Theseus takes the next…' : 'Have Theseus take the next…'}</button>}
        {project && <button type="button" className="pl-btn" aria-expanded={open === 'week'} onClick={() => flip('week')}>Its week</button>}
        {has('close') && <button type="button" className="pl-btn" data-far="" aria-expanded={open === 'close'} disabled={busy} onClick={() => flip('close')}>Close…</button>}
      </div>
      {open === 'start' && <Start of={[r]} asks={without?.line} busy={busy} onClose={shut} onStart={(usd, say, seen) => { setOpen(null); void act(startAct(seen.map((x) => x.id), usd, say, without?.id), seen) }} />}
      {open === 'remind' && <WhenSheet r={r} taken={taken} more={more} busy={busy} send={(a) => { setOpen(null); void act(a, [r]) }} />}
      {open === 'move' && <Targets of={[r]} projects={projects} records={records} busy={busy} onPick={(to) => { setOpen(null); void act({ do: 'move', ids: [r.id], to }, [r]) }} />}
      {open === 'give' && <Takers now={more?.given?.to} busy={busy} onPick={(to) => { setOpen(null); void act({ do: 'give', ids: [r.id], to }, [r]) }} />}
      {open === 'edit' && <Edit r={r} more={more} records={records} busy={busy} onClose={shut} onSave={async (patch, was) => { if (await act({ do: 'edit', id: r.id, patch }, [was])) shut() }} />}
      {open === 'add' && <div className="pl-sheet"><AddLine to={r.id} label={r.kind === 'milestone' ? 'A new task' : 'A new subtask'} onDone={shut} auto /></div>}
      {open === 'drop' && (
        <div className="pl-sheet">
          <p>{parts.length === 1 ? 'One open part goes' : `${parts.length} open parts go`} with it:</p>
          <Names list={parts} />
          <div className="pl-row"><button type="button" className="pl-btn" data-lead="" disabled={busy} onClick={() => { const all = withParts([r], records); setOpen(null); void act({ do: 'drop', ids: all.map((x) => x.id) }, all) }}>{DROP.act}: all {parts.length + 1}</button><button type="button" className="pl-btn" onClick={shut}>Leave it</button></div>
        </div>
      )}
      {open === 'take' && project && <TakeNext p={project} onClose={shut} />}
      {open === 'week' && project && <Week id={r.id} />}
      {open === 'close' && <CloseProject id={r.id} onClose={shut} />}
      <Said ids={[r.id]} />
    </div>
  )
}

const Names = ({ list }: { list: readonly TaskRecord[] }) => <ul className="pl-names">{list.map((t) => <li key={t.id}>{t.title}</li>)}</ul>

/** Whom to give it to: the tasks and panels that are running now, in places that are his alone. */
function Takers({ now, busy, onPick }: { /** who has it */ now?: string; busy: boolean; onPick: (to: string) => void }) {
  const { data, error } = useRpc<TakersResult>('project.takers', {}, 0)
  return (
    <div className="pl-sheet pl-targets" role="group" aria-label="Give it to">
      <p className="pl-hint">It does this beside its own work, and within its own budget. If it ends without it, the task is yours again.</p>
      <div className="pl-list">
        {(data?.takers ?? []).map((t) => (
          <button key={t.to} type="button" disabled={busy || t.to === now} onClick={() => onPick(t.to)}>
            <KindTile kind={t.panel ? 'panel' : 'task'} size="s" /><span>{t.name}{t.panel && <small> panel</small>}</span>{t.to === now && <em>it has it</em>}
          </button>
        ))}
        {!data?.takers.length && <p className="pl-none">{error ? wordsOf(error) : data ? 'No task and no panel is running that could take it.' : 'Reading…'}</p>}
      </div>
    </div>
  )
}

/** Where to: the Inbox, the open projects and their milestones, found by typing. */
export function Targets({ of, projects, records, busy, onPick }: { of: readonly TaskRecord[]; busy: boolean; onPick: (to: string) => void } & Near) {
  const [q, setQ] = useState('')
  const all = targetsOf(of, projects, records)
  const words = q.trim().toLowerCase()
  const { data } = useRpc<TaskListResult>('task.list', {}, 0)
  // His tasks are found by their words: what is moved hangs under the one he picks.
  const under = words ? tasksToGoUnder(of, records, data?.stages ?? {}, words) : []
  const list: readonly Target[] = words ? [...all.filter((t) => `${t.title} ${t.of ?? ''}`.toLowerCase().includes(words)), ...under] : all
  const walk = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
    const b = [...e.currentTarget.querySelectorAll<HTMLElement>('input, button:not(:disabled)')]
    const i = b.indexOf(document.activeElement as HTMLElement) + (e.key === 'ArrowDown' ? 1 : -1)
    b[Math.max(0, Math.min(b.length - 1, i))]?.focus()
    e.preventDefault()
  }
  return (
    <div className="pl-sheet pl-targets" role="group" aria-label="Move to" onKeyDown={walk}>
      <input autoFocus={all.length > 7} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Find a project or a task" aria-label="Find a project or a task" className="pl-field" />
      <div className="pl-list">
        {list.map((t) => (
          <button key={t.id} type="button" disabled={busy || t.here} data-kind-of={t.kind} onClick={() => onPick(t.id === INBOX ? 'inbox' : t.id)}>
            {t.kind === 'inbox' ? <Inbox size={14} aria-hidden /> : <KindTile kind={t.kind} size="s" />}<span>{t.title}{t.kind === 'task' && t.of && <small> in {t.of}</small>}</span>{t.here && <em>it is here</em>}
          </button>
        ))}
        {!list.length && <p className="pl-none">No open project or task has those words.</p>}
      </div>
    </div>
  )
}

/** A task's words and its date, in place. What was left alone is not sent. */
export function Edit({ r, more, records, busy, onSave, onClose }: { r: TaskRecord; more?: PlanMore; records: readonly TaskRecord[]; busy: boolean; onSave: (p: NonNullable<ReturnType<typeof patchOf>>, was: TaskRecord) => void; onClose: () => void }) {
  // As it was when he began to write: what he sends is told from that, and is refused where the task has changed since.
  const [was] = useState(r)
  const [d, setD] = useState<Draft>(() => draftOf(was))
  const [had] = useState<MoreDraft>(() => moreDraftOf(more, r.deps))
  const [m, setM] = useState<MoreDraft>(had)
  const id = useId()
  const beside = morePatchOf(had, m)
  const words = patchOf(was, d)
  const patch = words || Object.keys(beside).length ? { ...words, ...beside } : null
  const moved = r.version !== was.version && patchOf(was, draftOf(r)) !== null
  const set = (k: keyof Draft) => (e: { target: { value: string } }) => setD({ ...d, [k]: e.target.value })
  return (
    <form className="pl-sheet pl-form" onSubmit={(e) => { e.preventDefault(); if (patch && d.title.trim() && !badLink(m.links)) onSave(patch, was) }}>
      {moved && <p className="pl-hint" role="status">It was changed elsewhere while you wrote. Leave it to see how it is now.</p>}
      {/* What is on its way is not written on: a later word would be lost with the answer. */}
      <fieldset disabled={busy} className="contents">
      <label htmlFor={`${id}t`}>Title</label><input id={`${id}t`} autoFocus className="pl-field" value={d.title} maxLength={200} onChange={set('title')} />
      <label htmlFor={`${id}w`}>What it is for</label><textarea id={`${id}w`} className="pl-field" rows={3} value={d.objective} onChange={set('objective')} />
      <label htmlFor={`${id}a`}>What done means <span>a line each</span></label><textarea id={`${id}a`} className="pl-field" rows={2} value={d.acceptance} onChange={set('acceptance')} />
      <label htmlFor={`${id}d`}>Date</label>
      <span className="pl-date"><input id={`${id}d`} type="date" className="pl-field" value={d.due} onChange={set('due')} />{d.due && <button type="button" className="pl-link" onClick={() => setD({ ...d, due: '' })}>No date</button>}</span>
      <MoreFields r={was} d={m} onChange={setM} records={records} />
      <div className="pl-row"><button type="submit" className="pl-btn" data-lead="" disabled={busy || !patch || !d.title.trim() || !!badLink(m.links)}>Save</button><button type="button" className="pl-btn" onClick={onClose}>Leave it</button></div>
      </fieldset>
    </form>
  )
}

/** One line that becomes a task: Enter writes it, and the line is ready for the next. */
export function AddLine({ to, label, milestone, onDone, auto, placeholder }: { /** a project, a milestone, a task or `inbox` */ to: string; label: string; milestone?: boolean; onDone?: () => void; auto?: boolean; placeholder?: string }) {
  const { act, busy, past } = usePlan()
  const [text, setText] = useState('')
  // One press is one task, however often it is sent: the line's own id goes with it until it is written.
  const key = useRef(crypto.randomUUID())
  if (past) return null
  const add = async (owner?: 'owner' | 'theseus') => {
    const line = addAct(to, text, milestone, owner)
    if (!line || busy) return
    // The line may have been written on while the answer came: only what was sent goes.
    if (await act(line, [], key.current)) { key.current = crypto.randomUUID(); setText((now) => (now === text ? '' : now)) }
  }
  return (
    <form className="pl-add" onSubmit={(e) => { e.preventDefault(); void add() }}>
      <Plus size={15} aria-hidden />
      <input autoFocus={auto} value={text} maxLength={TITLE_MAX} onChange={(e) => setText(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape' && onDone) { e.stopPropagation(); onDone() } }} placeholder={placeholder ?? label} aria-label={label} />
      {text.trim() && <>
        <button type="submit" className="pl-btn" data-lead="" disabled={busy}>Add</button>
        {!milestone && <><button type="button" className="pl-btn" disabled={busy} title="It is Theseus’s to do, with the usual budget" onClick={() => void add('theseus')}>For Theseus</button><button type="button" className="pl-btn" disabled={busy} title="It is yours to do" onClick={() => void add('owner')}>For me</button></>}
      </>}
    </form>
  )
}

/** Several at once: what is chosen, by name, and the two acts for all of it. */
export function Bulk({ chosen, projects, records, onClear }: { chosen: readonly TaskRecord[]; onClear: () => void } & Near) {
  const { act, busy } = usePlan()
  const [open, setOpen] = useState<'move' | 'drop' | null>(null)
  if (!chosen.length) return null
  const all = withParts(chosen, records)
  const movable = chosen.filter((r) => (r.kind ?? 'item') === 'item')
  const heads = tops(movable, records)
  const extra = all.length - chosen.length
  const done = (r: unknown) => { if (r) { setOpen(null); onClear() } }
  return (
    <div className="pl-bulk" role="group" aria-label="What is chosen" onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); if (open) setOpen(null); else onClear() } }}>
      <div className="pl-row">
        <b className="num">{chosen.length}</b><span className="pl-bulk-n">{chosen.map((t) => t.title).join(' · ')}</span>
        <button type="button" className="pl-btn" aria-expanded={open === 'move'} disabled={busy || !heads.length} onClick={() => setOpen(open === 'move' ? null : 'move')}><FolderInput size={14} aria-hidden /> Move to…<ChevronDown size={12} aria-hidden /></button>
        <button type="button" className="pl-btn" aria-expanded={open === 'drop'} disabled={busy} onClick={() => setOpen(open === 'drop' ? null : 'drop')}><Ban size={13} aria-hidden /> {DROP.act}…</button>
        <button type="button" className="pl-x" aria-label="Choose none" onClick={onClear}><X size={14} aria-hidden /></button>
      </div>
      {open === 'move' && <Targets of={heads} projects={projects} records={records} busy={busy} onPick={(to) => void act({ do: 'move', ids: heads.map((r) => r.id), to }, heads).then(done)} />}
      {open === 'drop' && <div className="pl-sheet"><p>{all.length === 1 ? 'This one' : `These ${all.length}`} {DROP.past}{extra > 0 && `, ${extra} of them parts of what you chose`}:</p><Names list={all} /><div className="pl-row"><button type="button" className="pl-btn" data-lead="" disabled={busy} onClick={() => void act({ do: 'drop', ids: all.map((r) => r.id) }, all).then(done)}>{DROP.act}{all.length > 1 && `: all ${all.length}`}</button></div></div>}
    </div>
  )
}

/** What this conversation's last turn changed of the plan, said where he is speaking, with its Undo. Shown to him it is no
 *  news on Work any more; what was done while nobody looked stays there. */
export function Told({ session, since }: { session: string; /** when he last said something here */ since: number }) {
  const { act, busy, past } = usePlan()
  const { data } = useRpc<ChangesResult>('project.changes', { session, all: true }, 0)
  const now = (data?.changes ?? []).filter((c) => c.at_ms >= since && !c.undone && c.lines.length > 0)
  const news = now.filter((c) => !c.seen && !c.told)
  const key = news.map((c) => `${c.id}:${c.acts}`).join(' ')
  const box = useRef<HTMLDivElement>(null)
  // What a press here came to, also where it was refused; it is this conversation's alone.
  const [said, setSaid] = useState<{ session: string; words: string; at: number } | null>(null)
  const back = async (c: PlanChange) => { await act(undoCall(c)); const l = usePlanSaid.getState().last; if (l) setSaid({ session, words: l.words, at: l.at }) }
  useEffect(() => {
    const at = box.current
    if (!key || past || !at) return
    // Seen is on the screen for a moment: not in a column that is put away, nor on a page that lies behind another.
    let t = 0
    let near = false
    const look = () => { clearTimeout(t); if (near && document.visibilityState === 'visible') t = window.setTimeout(() => void call('project.act', { act: seenCall(news) }).catch(() => {}), 1500) }
    const o = new IntersectionObserver((l) => { near = l[l.length - 1].isIntersecting; look() })
    o.observe(at)
    document.addEventListener('visibilitychange', look)
    return () => { clearTimeout(t); o.disconnect(); document.removeEventListener('visibilitychange', look) }
  }, [key, past]) // eslint-disable-line react-hooks/exhaustive-deps
  const words = said?.session === session && said.at >= since ? said.words : null
  if (past || (!now.length && !words)) return null
  return (
    <div ref={box} role="status" className="pl-told" data-testid="plan-told">
      {now.map((c) => <Fragment key={c.id}><p><PencilLine size={13} aria-hidden /><span>{changeSaid(c)}</span><button type="button" className="pl-link" disabled={busy} onClick={() => void back(c)}><Undo2 size={12} aria-hidden /> Undo</button></p><Asks of={c} /></Fragment>)}
      {words && <p><Undo2 size={13} aria-hidden /><span>{words}</span></p>}
    </div>
  )
}

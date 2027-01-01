// Work, the simple page (GitHub issue 157): every project and everything in it, the Inbox, what is finished, and all the
// rest, searchable. What he plans is changed here by a press: a task, a milestone and a project by `project.act`
// (`plan/Acts.tsx`), and which project a place's new work goes to (`work/Places.tsx`). Opening, choosing and
// searching write nothing, mark nothing reviewed and ask nobody but Theseus: the reads are `project.list`,
// `work.changes`, `project.show` (the chosen project alone), `project.changes`, `project.attachments`, `project.today`, `task.list` and the
// page's one `work.watch`, read again when Theseus says something changed and after a reconnect. A run is acted on on Ops, and
// every run here leads there.
//
// The address holds only ids (`?p=` the project, `?view=` a list, `?sel=` what is open, `?beside=` a second one), so a
// link reopens the place; the words of a search stay in the page. The columns are a path: projects, the project, a
// piece of its work, and next to that another. `frame/arrange.ts` says how many of them a screen shows at once.
import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigationType, useSearchParams } from 'react-router'
import type { ConfirmListResult, PlanPlace, ProjectAttachmentsResult, ProjectListResult, ProjectShowResult, TaskListResult, TodayResult } from '@protocol'
import { ArrowLeft, GitMerge } from 'lucide-react'
import { useConn, useRpc } from '@/lib/rpc'
import { usePref } from '@/lib/usePref'
import { useTick } from '@/lib/hooks'
import { useWorkBoard } from '@/lib/workwatch'
import { clock } from '@/lib/format'
import { Panel } from '@/components/ui'
import { NewProject } from '@/plan/Close'
import { Said } from '@/plan/Acts'
import { usePlanSaid, useChanges } from '@/plan/usePlan'
import { DragPlan, useHolding, useStill } from '@/plan/Drag'
import { keepPlaces, rankOf } from '@/lib/plans'
import { ChangeStages, useChangeStages } from './ChangeStages'
import { Page, Stat } from './kit'
import { Col, Columns, FullWidth, type ColumnsHandle } from './frame/Columns'
import { useFrame } from './frame/useFrame'
import { bookOf, finishedOf, inboxOf, isReviewed, lastWeek, panelsOnce, searchBook, workingOf } from './work/model'
import { queueOf } from '@/ops/queue'
import { asksOf, owedOf, waitsOf } from '@/ops/waits'
import { keepsWords } from '@/lib/composing'
import { WaitPane, type Answering } from './work/Waits'
import { firstOf, outlineOf } from './work/outline'
import { wordsOf } from '@/ops/refusal'
import { isClosed, Rail, VIEWS, type View } from './work/Rail'
import { Outline, type Folds } from './work/Outline'
import { ItemPane } from './work/ItemPane'
import { placeIn, PlacePane, placeSel } from './work/Places'
import { opsHref, waitsHref } from './work/ops'
import { Inbox, type Choosing } from './work/Inbox'
import { Today, TodayLeft } from './work/Today'
import { countOf, tasksIn } from './work/day'
import { Changes, Feed, Finished, Found, Waiting, Working } from './work/Lists'
import { Empty, GoTo } from './work/parts'
import './work/work.css'

const NONE: never[] = []
const ALL = { all: true }
const EVERY = {}
const WEEK = { days: 7 }
const NOBODY = {}
type Place = Partial<Record<'p' | 'view' | 'week' | 'sel' | 'beside' | 'new' | 'drawer', string | null>>

export default function SimpleWork() {
  const [params, setParams] = useSearchParams()
  const { arr, more } = useFrame()
  const phone = arr === 'phone'
  const go = useCallback((patch: Place) => setParams(() => {
    const next = new URLSearchParams(window.location.search)
    // A drawer is open for the visit that a place led to it.
    if ('view' in patch) next.delete('drawer')
    for (const [k, v] of Object.entries(patch)) if (v) next.set(k, v); else next.delete(k)
    return next
  }), [setParams])

  const now = useTick(30_000)
  const linked = useConn((s) => s.status === 'open')
  const { board, ready, error } = useWorkBoard()
  const tl = useRpc<TaskListResult>('task.list', { needs: true }, 0)
  const cl = useRpc<ConfirmListResult>('confirm.list', undefined, 2000)
  const pl = useRpc<ProjectListResult>('project.list', ALL, 0)
  // The lists stand still while he holds a task: what he was shown is what letting go does.
  const list_ = useStill(tl.data)
  const holding = useHolding()
  const changed = useChanges()
  // His calendar beside his tasks: read again on a push, and every five minutes while the page is looked at.
  const td = useRpc<TodayResult>('project.today', WEEK, 5 * 60_000, { retry: false })
  const day = useStill(td.data)
  // Each change to Theseus and the stage it is at.
  const going = useChangeStages().data?.in_flight.length ?? 0
  // What the conversations are called, for where a task came from: the list the first column reads anyway.
  const at = useRpc<ProjectAttachmentsResult>('project.attachments', EVERY, 0)
  const talksBy = useMemo(() => new Map((at.data?.conversations ?? []).map((a) => [a.session, a.title])), [at.data])
  const projects = useStill(pl.data)?.projects ?? NONE
  const records = list_?.records ?? NONE
  const shelves = list_?.shelves
  const stages = list_?.stages
  const next = list_?.next ?? NONE
  // What an act ends has no place in that order any more, and keeps the one it had while the page is open.
  const [places, setPlaces] = useState<{ of: readonly string[]; all: readonly string[] }>({ of: NONE, all: NONE })
  if (places.of !== next) setPlaces({ of: next, all: keepPlaces(places.all, next) })
  const rank = useMemo(() => rankOf(places.all), [places.all])
  const still = useStill(board.views)
  const views = useMemo(() => Object.values(still), [still])

  // ---- where the page is
  const view = (params.get('view') ?? '') in VIEWS ? (params.get('view') as View) : null
  const making = params.get('new') === '1'
  const asked = params.get('p')
  const project = asked ?? (view || phone || making ? null : projects.find((p) => !isClosed(p))?.id ?? null)
  const chosen = useRpc<ProjectShowResult>('project.show', { id: project ?? '' }, 0, { enabled: linked && !!project && !view })
  // The last project's answer stands in while the next is read: never shown under the other's name.
  const shown = useStill(chosen.data)
  const show = project && shown?.project.id === project ? shown : undefined

  const confirms = cl.data?.confirms ?? NONE
  const openCards = useMemo(() => new Set(confirms.map((c) => c.correlation_id)), [confirms])
  const needs = tl.data?.needs
  // The entries of Ops, by the same steps over the same reads: what waits is one list, with one number.
  const waiting = useMemo(() => {
    const rs = tl.data?.records ?? NONE
    return waitsOf(needs, queueOf({ confirms, views, records: rs, tasks: tl.data?.tasks ?? NONE, needs, past: false, titleOf: (s) => talksBy.get(s) ?? s.slice(-6) }), rs, views)
  }, [needs, confirms, views, tl.data, talksBy])
  // The words he has typed on an ask, kept while another thing is open.
  const [notes, setNotes] = useState<Readonly<Record<string, string>>>({})
  const written = useRef(notes)
  useEffect(() => { written.current = notes })
  useEffect(() => keepsWords(() => Object.values(written.current).some((t) => t.trim() !== '')), [])
  const answering: Answering = { needs, stages: tl.data?.stages, records: tl.data?.records ?? NONE, notes, onNote: (key, text) => setNotes(({ [key]: _was, ...rest }) => (text === null ? rest : { ...rest, [key]: text })) }

  const book = useMemo(() => bookOf({ tasks: list_?.tasks ?? NONE, records, views, projects, involved: shown?.tasks, shelves, stages, more: list_?.more, late: list_?.late, talksBy, open: openCards, now }), [list_, shelves, stages, records, views, projects, shown, talksBy, openCards, now])

  // ---- the lists
  const [q, setQ] = useState('')
  const words = useDeferredValue(q.trim())
  const searching = words.length > 0
  const found = useMemo(() => searchBook(book, projects, words, new Set(day?.days[0]?.items.map((i) => i.id))), [book, projects, words, day])
  const finished = useMemo(() => finishedOf(book), [book])
  // A panel is one line, by its role at work: here, behind the number at the top, and across every project.
  const working = useMemo(() => panelsOnce(workingOf(book), book), [book])
  const touched = usePlanSaid((s) => s.touched)
  const leave = usePlanSaid((s) => s.leave)
  // The presses on where an ended task came from: each opens its drawer, and the task is told there from then on, not in the
  // place it kept in the list while he stayed.
  const [led, setLed] = useState<{ n: number; ids: ReadonlySet<string> }>({ n: 0, ids: new Set() })
  const inbox = useMemo(() => inboxOf(book, records, (id) => id in touched && !led.ids.has(id) && view === 'inbox', rank), [book, records, touched, view, led, rank])
  const once = useMemo(() => panelsOnce(finished, book), [finished, book])
  const unmarked = useMemo(() => once.filter((e) => !isReviewed(e, book)), [once, book])
  const lately = useMemo(() => lastWeek(once, now).length, [once, now])
  // The finished list leaves out what is marked reviewed until it is asked for; its number says what it will show.
  const [hide, setHide] = usePref<'yes' | 'no'>('work.reviewed.hide', (r) => (r === 'no' ? 'no' : 'yes'))
  const over = hide === 'yes' ? unmarked : once
  const week = params.get('week') === '1'
  const list = searching ? found.entries : view === 'finished' ? (week ? once : over) : view === 'working' ? working : view === 'inbox' ? inbox.rows.map((r) => r.e) : view === 'today' && day ? tasksIn(day).flatMap((id) => book.byRecord.get(id) ?? []) : null

  // ---- what is open: the address's choice, else, where its column is in sight anyway, the first thing worth reading
  const picked = params.get('sel')
  const roomy = arr === 'wide' || arr === 'extra' || arr === 'tall'
  const lists = view === 'waiting' && !searching
  const first = useMemo(() => (lists ? waiting[0] && { id: waiting[0].key } : list ? list[0] : show && firstOf(outlineOf(show, book, now, undefined, rank))), [lists, waiting, list, show, book, now, rank])
  const sel = picked ?? (roomy ? first?.id ?? null : null)
  const talk = placeIn(picked)
  const e = sel ? book.byId.get(sel) ?? book.byRecord.get(sel) : undefined
  // What waits and is no task of the book: a question, or work that failed.
  const w = sel ? waiting.find((x) => x.key === sel && (x.item || x.view)) : undefined
  const two = arr === 'extra'
  const besideId = two ? params.get('beside') : null
  const b = besideId && besideId !== e?.id ? book.byId.get(besideId) ?? book.byRecord.get(besideId) : undefined
  // What is asked for comes into sight: a column that fills the page gives it back, unless it is the one that shows it.
  const grid = useRef<ColumnsHandle>(null)
  const reveal = useCallback((...cols: string[]) => { if (grid.current?.full && !cols.includes(grid.current.full)) grid.current.restore() }, [])
  // The search is being used while something is open: on a small screen its column stands in that one's place meanwhile.
  const here = params.toString()
  const [seeking, setSeeking] = useState(false)
  const endSearch = useCallback(() => setSeeking(false), [])
  // The words go with the places they were used at: where they were typed, and what was opened from what they found. The
  // browser's own Back (or Forward) to one of those keeps them, so the results are there again; to any other ends them.
  const came = useNavigationType()
  const { key } = useLocation()
  const used = useRef({ at: new Set<string>(), key })
  useEffect(() => {
    const u = used.current
    const back = u.key !== key && came === 'POP'
    u.key = key
    if (back) setSeeking(false)
    if (back && !u.at.has(here)) setQ('')
    else if (q) u.at.add(here)
    else u.at.clear()
  }, [here, q, key, came])
  const [asks, setAsks] = useState(0)
  const pick = useCallback((id: string) => { endSearch(); go({ sel: id }) }, [go, endSearch])
  const open = (id: string) => { reveal('item'); pick(id) }
  const beside = (sel: string, id: string) => { reveal('beside'); go({ sel, beside: id }) }
  // Several chosen, for one act: they go with the list they were chosen in.
  const [chosenIds, setChosen] = useState<ReadonlySet<string>>(new Set())
  const [choosing, setChoosing] = useState(false)
  const c: Choosing = {
    chosen: chosenIds, on: choosing || chosenIds.size > 0, start: () => setChoosing(true), clear: () => { setChosen(new Set()); setChoosing(false) },
    flip: (id) => setChosen((s) => { const n = new Set(s); if (!n.delete(id)) n.add(id); return n }),
  }
  const spot = `${project ?? ''}|${view ?? ''}|${making}`
  useEffect(() => { setChosen(new Set()); setChoosing(false); leave(project) }, [spot, leave, project])
  // What he chose is of the list he chose it in: a search shows another.
  useEffect(() => { setChosen(new Set()); setChoosing(false) }, [searching])
  const onWords = (words: string) => { if (words) reveal(); setQ(words) }
  const onProject = (id: string) => { reveal('main'); endSearch(); setQ(''); go({ p: id, view: null, week: null, sel: null, beside: null, new: null }) }
  const onNew = () => { reveal('main'); endSearch(); setQ(''); go({ new: '1', p: null, view: null, week: null, sel: null, beside: null }) }
  const onView = (v: View, week = false) => { reveal('main'); endSearch(); setQ(''); go({ view: v, week: week ? '1' : null, p: null, sel: null, beside: null, new: null }) }
  // A place on a task's line leads there: the Inbox, a project, or what is right over the task in either.
  const goTo = (p: PlanPlace, of?: string) => {
    const over = book.byRecord.get(p.id)
    // One that has ended is shown where it lies: in the project's finished ones, or in the Inbox's drawer.
    if (p.drawer) {
      setLed((l) => ({ n: l.n + 1, ids: of ? new Set(l.ids).add(of) : l.ids }))
      const in_ = over?.kind === 'project' ? over.id : over?.project ?? null
      reveal('main', 'item'); endSearch(); setQ('')
      return go({ p: in_, view: in_ ? null : 'inbox', drawer: in_ ? null : p.drawer, week: null, sel: of ?? null, beside: null, new: null })
    }
    if (over?.kind === 'project') return onProject(p.id)
    reveal('main', 'item'); endSearch(); setQ('')
    go({ p: over?.project ?? null, view: over?.project ? null : 'inbox', week: null, sel: over ? over.id : null, beside: null, new: null })
  }
  // On a phone the results stand under the box they are typed in (`found`), so the words can be changed.
  const level = seeking ? (phone && !q ? 'rail' : 'found') : picked ? 'item' : q ? 'found' : view || asked || making ? 'main' : 'rail'
  const home = () => { endSearch(); setQ(''); go({ p: null, view: null, week: null, sel: null, beside: null, new: null }) }
  const back = () => { if (picked) go({ sel: null, beside: null }); else home() }

  const cancel = () => { endSearch(); setQ('') }

  // What a drop is decided by is what is drawn: of the project he looks at, its own answer, which the list may be ahead of.
  const drawn = useMemo(() => { const own = new Map((show?.records ?? NONE).map((r) => [r.id, r])); return own.size ? [...records.filter((r) => !own.has(r.id)), ...own.values()] : records }, [records, show])
  const place = useRef({ picked, back, seeking, cancel })
  useEffect(() => { place.current = { picked, back, seeking, cancel } })

  const [folds, setFolds] = useState<Omit<Folds, 'flip'>>({ turned: new Set(), over: new Set() })
  const flip: Folds['flip'] = (what, id) => setFolds((f) => { const s = new Set(f[what]); if (!s.delete(id)) s.add(id); return { ...f, [what]: s } })

  // ---- the keys: `/` the search, `j` and `k` through what the middle column draws, `o` to Ops, Escape back
  const box = useRef<HTMLInputElement>(null)
  // As soon as its column is drawn, so the first letter typed after `/` is not lost.
  useLayoutEffect(() => { if (asks) { box.current?.focus(); box.current?.select() } }, [asks])
  useEffect(() => {
    const on = (ev: KeyboardEvent) => {
      const at = ev.target as HTMLElement
      const inBox = at === box.current
      if (ev.key === 'Escape' && inBox) { place.current.cancel(); box.current?.blur(); ev.preventDefault(); return }
      if (inBox && (ev.key === 'ArrowDown' || ev.key === 'Enter')) { document.querySelector<HTMLElement>('[data-col="main"] [data-id]')?.focus(); ev.preventDefault(); return }
      if (ev.defaultPrevented || ev.metaKey || ev.ctrlKey || ev.altKey || at.closest('input, textarea, select, [contenteditable="true"], [role="dialog"], [data-drawer]')) return
      if (ev.key === '/') {
        ev.preventDefault(); reveal('rail'); setSeeking(true); setAsks((n) => n + 1)
      }
      else if (ev.key === 'o' && sel) { ev.preventDefault(); document.querySelector<HTMLAnchorElement>(`[data-col="item"] a[href="${opsHref(sel)}"]`)?.click() }
      else if (ev.key === 'Escape' && place.current.seeking) { ev.preventDefault(); place.current.cancel() }
      else if (ev.key === 'Escape' && place.current.picked) { ev.preventDefault(); place.current.back() }
      else if (ev.key === 'j' || ev.key === 'k') {
        const rows = [...document.querySelectorAll<HTMLElement>('[data-col="main"] [data-id]')]
        const i = rows.findIndex((r) => r.dataset.id === sel)
        const to = rows[i < 0 ? 0 : Math.max(0, Math.min(rows.length - 1, i + (ev.key === 'j' ? 1 : -1)))]
        if (to) { ev.preventDefault(); reveal('main', 'item'); pick(to.dataset.id!); to.scrollIntoView({ block: 'nearest' }) }
      }
    }
    window.addEventListener('keydown', on)
    return () => window.removeEventListener('keydown', on)
  }, [sel, pick, reveal])

  const whyOf = (id: string | undefined) => (id ? tl.data?.needs?.[id] : undefined)
  const common = { book, projects, now, sel: e?.id ?? null, onPick: open, onBack: back }
  const reading = !tl.data || !pl.data || !ready
  const failed = tl.error ?? pl.error ?? (project && !view ? chosen.error : null)
  const old = !linked && (tl.data || pl.data)
  const feed = two && (more || !b)
  return (
    <Page fill title="Work" sub="What you plan, what goes on in it and what came of it."
      stats={<>
        <Stat n={owedOf(waiting)} label={owedOf(waiting) === 1 ? 'waits for you' : 'wait for you'} tone={owedOf(waiting) ? 'wait' : undefined} onClick={() => onView('waiting')} />
        <Stat n={working.length} label="working" tone={working.length ? 'live' : undefined} onClick={() => onView('working')} title="what works now, in any project; a panel counts once" />
        <Stat n={lately} label="finished in 7 days" onClick={() => onView('finished', true)} title="today and the six days before it, by their end where Theseus gives one, else by their last update" />
        <Stat n={going} label={going === 1 ? 'change in flight' : 'changes in flight'} tone={going ? 'live' : undefined} onClick={() => onView('changes')} title="changes to Theseus on their way, each at its stage" />
      </>}
      level={level}>
      {old && <div role="status" className="sf-say">Not connected to Theseus. This is what was read at {clock(Math.max(tl.dataUpdatedAt, pl.dataUpdatedAt))}; the page reads again by itself when it is back.</div>}
      {linked && failed && <div role="status" className="sf-say">Part of this could not be read, so what is shown may be old or missing: {(failed as Error).message}</div>}
      {linked && error && <div role="status" className="sf-say">What works right now could not be read, so states may be behind: {error}</div>}
      <GoTo.Provider value={goTo}>
      <DragPlan records={drawn} his={stages ?? NOBODY} next={next} projects={projects} looked={project} open={picked ? e?.record?.id : undefined} beside={b?.record?.id} chosen={chosenIds} onDone={c.clear}>
      <Columns page="work" handle={grid} level={level} className={[b && more && 'has-beside', holding && 'is-holding'].filter(Boolean).join(' ') || undefined}>
        <Col id="rail" name="Projects" grip>
          <Rail projects={projects} shelves={shelves} counts={{ today: countOf(day, now), finished: over.length, waiting: owedOf(waiting), changed: changed.length, working: working.length, changes: going, inbox: inbox.n }} project={view ? null : project} view={view} q={q} onQ={onWords} onProject={onProject} onView={onView} onNew={onNew} making={making} now={now} box={box} reading={reading} talk={talk} onTalk={(p) => open(placeSel(p))} />
        </Col>
        <Col id="main" name={searching ? 'What was found' : making ? 'A new project' : view ? VIEWS[view].label : 'The project'} grip={arr !== 'tall'}>
          {searching ? <Found q={q} found={found} onProject={onProject} {...common} onBack={phone ? home : back} />
            : making ? <Panel help="simple.work.project" title="New project" className="sf-fill" bodyClassName="sf-scroll"><NewProject onMade={onProject} onClose={home} /><Said ids={['new']} className="wk-said" /></Panel>
            : view === 'finished' ? <Finished all={once} hidden={hide === 'yes' && !week} week={week} onHide={(on) => { setHide(on ? 'yes' : 'no'); go({ week: null }) }} {...common} />
            : view === 'working' ? <Working list={working} {...common} />
            : view === 'changes' ? <ChangeStages now={now} answerAt={waitsHref} className="sf-fill" bodyClassName="sf-scroll" actions={<FullWidth id="main" />} icon={<><button type="button" className="sf-back" onClick={back} aria-label="Back to the projects"><ArrowLeft size={15} aria-hidden /></button><span className="sf-hasback"><GitMerge size={14} /></span></>} />
            : view === 'inbox' ? <Inbox drawer={params.get('drawer')} asked={led.n} of={inbox} projects={projects} records={records} now={now} sel={e?.id ?? null} onPick={open} onBack={back} c={c} />
            : view === 'today' ? <Today data={day} error={td.error ? wordsOf(td.error) : undefined} book={book} now={now} sel={e?.id ?? null} onPick={open} onBack={back} onWaiting={() => onView('waiting')} />
            : view === 'changed' ? <Changes list={changed} book={book} talks={talksBy} now={now} onPick={open} onBack={back} />
            : view ? <Waiting list={waiting} book={book} now={now} sel={sel} onPick={open} onBack={back} />
            : show ? <Outline key={show.project.id} rank={rank} led={led.ids} show={show} book={book} projects={projects} records={records} c={c} now={now} sel={e?.id ?? null} beside={b?.id ?? null} folds={{ ...folds, flip }} onPick={open} onBack={back} />
            : <Panel help="simple.work.project" title="Project" className="sf-fill"><Empty>{reading || chosen.isFetching ? 'Reading…' : project ? 'Theseus has no project by that name now.' : 'No project is open. The search and the lists still hold all work.'}</Empty></Panel>}
        </Col>
        <Col id="item" name="What is open">
          {talk ? <PlacePane id={talk} onBack={back} /> : w ? <WaitPane id="item" w={w} a={answering} now={now} onPick={open} onBack={back} /> : <ItemPane id="item" asks={asksOf(waiting, e?.record?.id, e?.task?.task_id)} a={answering} need={whyOf(e?.record?.id)} records={records} e={e} missing={!!picked && !reading} book={book} projects={projects} now={now} active={two && !!b} onPick={pick} onProject={onProject} onBeside={two ? (id) => beside(e?.id ?? id, id) : open} onBack={back} />}
        </Col>
        {b && <Col id="beside" name="Beside it"><ItemPane id="beside" asks={asksOf(waiting, b.record?.id, b.task?.task_id)} a={answering} need={whyOf(b.record?.id)} records={records} e={b} book={book} projects={projects} now={now} onPick={(id) => go({ beside: id })} onProject={onProject} onBeside={(id) => beside(b.id, id)} onClose={() => go({ beside: null })} /></Col>}
        {feed && <Col id="feed" name="Across every project"><Feed today={day && view !== 'today' && <TodayLeft data={day} now={now} onOpen={() => onView('today')} />} book={book} working={working} finished={view === 'finished' && !searching ? undefined : unmarked} marked={once.length - unmarked.length} projects={projects} now={now} sel={e?.id ?? null} onPick={open} onProject={onProject} /></Col>}
      </Columns>
      </DragPlan>
      </GoTo.Provider>
    </Page>
  )
}

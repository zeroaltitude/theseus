// Ops, the simple page: what waits for the owner, what is in flight, what is planned and not yet started, and what
// finished today, as four short lists, with the selected piece of work open beside them to watch and to guide.
//
// It is the Operations page's work set read plainly (`ops/board.ts`'s rows and `ops/queue.ts`'s asks, nothing of its
// own), so a number here is the number there. It reads and does not poll: the board from the one `work.watch`,
// `task.list`, `confirm.list` and `session.list` on their pushes, and today's spend as the daemon adds it up (`ledger.spend`).
// What is selected is in the address (`?sel=`, and `?pane=details`), so a link reopens it. Every act is the
// Operations page's own: an answer is `work.answer`, a message is `turn.submit`, each confirmed where that page
// confirms it.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useSearchParams } from 'react-router'
import { keepPreviousData } from '@tanstack/react-query'
import { ArrowLeft, CalendarClock, CircleCheck, CircleDollarSign, CircleHelp, CircleX, Columns2, HeartPulse, Inbox, Keyboard, ListTodo, Loader, MessagesSquare, PencilLine, Plus, ShieldQuestion, X, type LucideIcon } from 'lucide-react'
import type { ConfirmRequest, Health, LedgerSpendResult, NeedsReason, Pill, SessionInfo, SessionListResult, Shelf, TaskListResult, TaskRecord } from '@protocol'
import { useConn, useRpc } from '@/lib/rpc'
import { DEFCON_HREF } from '@/lib/defcon'
import { useTick } from '@/lib/hooks'
import { keepsWords } from '@/lib/composing'
import { useKept } from './ops/useKept'
import { SHELF_NAME, SHELF_SAYS, readDrawers, toggled, writeDrawers } from '@/lib/shelf'
import { useHistoryRows } from '@/lib/history'
import { useWorkBoard } from '@/lib/workwatch'
import { ago, cn, short, usd } from '@/lib/format'
import { upkeepLine } from '@/lib/upkeep'
import { Panel, Empty } from '@/components/ui'
import { ConfirmCard } from '@/components/ConfirmCard'
import type { OpsRow } from '@/ops/board'
import type { QueueItem } from '@/ops/queue'
import { cardFacts, itemFacts, itemNames, ITEM_LOOK, lifeWords, waitingFacts, startedWords } from '@/ops/facts'
import { rowFor } from '@/ops/sections'
import { endOf, kindOfRow } from '@/ops/kindof'
import { Inspector, ItemAnswers } from '@/ops/Inspector'
import { failedItem, failedRow, needOfItem, needOfRow, runOfRow } from '@/ops/needs'
import { NeedsLines, NeedsWhyOf } from '@/ops/NeedsWhy'
import { Families, PanelGroupView } from '@/ops/TaskGroup'
import { othersRow } from '@/ops/board'
import { reviewOf } from '@/ops/review'
import { useOpsAct } from '@/ops/act'
import { ActBtn } from '@/ops/ActBtn'
import { fullName, tasksOf } from '@/lib/panel'
import { JoinPane } from '@/ops/JoinPane'
import { ModeMenu, ModelMenu } from '@/ops/ModelMenu'
import { NewTask } from '@/ops/NewTask'
import { Toast } from '@/ops/Toast'
import { KindTile, kindOf } from '@/components/KindTile'
import { KINDS, type Kind } from '@/lib/kinds'
import { Col, Columns, FullWidth, type ColumnsHandle } from './frame/Columns'
import { useFrame } from './frame/useFrame'
import { Page, Stat } from './kit'
import type { Stand } from './work/model'
import { State } from './work/parts'
import { Places } from './work/Places'
import { usePlaceName, usePlaces } from '@/ops/usePlaces'
import { PLACE, placeName } from '@/lib/places'
import './work/work.css'
import { INBOX, isEnded, leftBy, placeOf, placeWords } from '@/lib/plans'
import { DragPlan, Grip, useLine, useStill } from '@/plan/Drag'
import { DRAWERS, workSetOf, defaultSel, orderOf, selectedOf, type Drawer, type WorkSet } from './ops/workset'
import { useOpsKeys } from './ops/useOpsKeys'
import { KeysHelp } from './ops/KeysHelp'

/** One empty list for every absent read, so a memo over it holds. */
const NONE: never[] = []
const NOBODY = {}
/** How many rows a list shows before "show all". */
const SHORT = 8

/** How a row stands, in the Work page's own signs. */
const standOf = (r: OpsRow): { stand: Stand; word?: string } => {
  switch (r.bucket) {
    case 'needs': return { stand: 'needs' }
    case 'working': return { stand: 'working' }
    case 'scheduled': return { stand: 'scheduled' }
    case 'paused': return { stand: 'paused' }
    case 'todo': return { stand: 'open' }
    case 'rest': return { stand: 'open', word: 'At rest' }
    case 'ended': return endOf(r)
  }
}
/** The pill of a task, by the daemon's word. */
const staged = (stages: TaskListResult['stages'], id = '') => { const s = stages?.[id]; return s && { stand: 'open' as const, pill: s.pill, beside: s.beside } }
/** It has a conversation to read and to write to. */
const talksOf = (r: OpsRow): boolean => !!r.sessionId && (r.kind === 'task' || r.kind === 'conversation')
/** Each kind of ask's mark (its tone is `ITEM_LOOK`'s). */
const ASK_ICON: Readonly<Record<QueueItem['kind'], LucideIcon>> = { approval: ShieldQuestion, budget: CircleDollarSign, change: PencilLine, question: CircleHelp, failure: CircleX }
type PaneTab = 'talk' | 'details'

export default function SimpleOps() {
  const [params, setParams] = useSearchParams()
  const asked = params.get('sel')
  const pane = params.get('pane')
  const set = useCallback((patch: { sel?: string | null; pane?: PaneTab; beside?: string | null; show?: string | null }) => setParams(() => {
    const next = new URLSearchParams(window.location.search)
    if (patch.sel !== undefined) { if (patch.sel) next.set('sel', patch.sel); else next.delete('sel'); next.delete('pane') }
    if (patch.pane !== undefined) next.set('pane', patch.pane)
    if (patch.show !== undefined) { if (patch.show) next.set('show', patch.show); else next.delete('show') }
    if (patch.beside !== undefined) { if (patch.beside) next.set('beside', patch.beside); else next.delete('beside') }
    return next
  }, { replace: useFrame.getState().arr !== 'phone' }), [setParams])
  const now = useTick(15_000)
  const { board, ready, error } = useWorkBoard()
  const { data: tlNow } = useRpc<TaskListResult>('task.list', { needs: true }, 3000)
  // The lists stand still while he holds a task.
  const tl = useStill(tlNow)
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 1500)
  const { data: sl } = useRpc<SessionListResult>('session.list', undefined, 5000)
  // DEFCON (issue 87), Theseus-wide and a notice only: its number here when it is worse than 4.
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  const defcon = health?.defcon && health.defcon.level < 4 ? health.defcon : null
  const history = useHistoryRows()
  const linked = useConn((s) => s.status === 'open')

  const still = useStill(board.views)
  const views = useMemo(() => Object.values(still), [still])
  const tasks = tl?.tasks ?? NONE
  const records = tl?.records ?? NONE
  const sessions = sl?.sessions ?? NONE
  const confirms = cl?.confirms ?? NONE
  const places = usePlaces().data?.places ?? NONE

  // The one work set (`./ops/workset.ts`): the Operations page's steps, so a number here is the number there.
  const work = useMemo(() => workSetOf({ views, tasks, sessions, records, shelves: tl?.shelves, needs: tl?.needs, next: tl?.next, confirms, places, history: history.rows, now }), [views, tasks, sessions, records, tl?.shelves, tl?.needs, tl?.next, confirms, places, history.rows, now])
  const { queue, rows, waiting, next } = work
  // What today cost in all, his upkeep too: the day's one sum, as the Money river has it.
  const { data: spend } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', since_ms: new Date(now).setHours(0, 0, 0, 0), limit: 200 }, 60_000, { placeholderData: keepPreviousData })

  // What is open beside the lists: the address's choice, else the first thing that waits, else the newest work in
  // flight, else the place last spoken in.
  const sel = asked ?? defaultSel(work)
  const { item, row, session } = selectedOf(work, sessions, sel)
  // Where a task can be dropped: every open project, and the milestones of the one the open task is in.
  const projects = useMemo(() => records.filter((r) => r.kind === 'project'), [records])
  const looked = useMemo(() => { const by = new Map(records.map((r) => [r.id, r])); for (let at = row?.record, i = 0; at && i < 64; at = at.parent ? by.get(at.parent) : undefined, i++) if (at.kind === 'project') return at.id; return null }, [records, row])
  // Whatever was chosen, from a list, a panel, a link or a key, is what the keys act on from then on.
  const [at, setAt] = useState<'open' | 'beside'>('open')
  const grid = useRef<ColumnsHandle>(null)
  // What is chosen, asked for or acted on is in sight: another column that fills the page gives it back first.
  const reveal = (...cols: string[]) => { if (grid.current?.full && !cols.includes(grid.current.full)) grid.current.restore() }
  const pick = (id: string | null) => { reveal('open', 'details'); setAt('open'); set({ sel: id }) }
  useEffect(() => { setAt('open') }, [asked])
  // Finished work opens on its report, the transcript under it; anything else on its conversation (issue 156).
  const paneAsked: PaneTab = pane === 'details' || pane === 'talk' ? pane : row?.kind === 'task' && row.bucket === 'ended' ? 'details' : 'talk'
  // What is shown now, or the drawers he opened (issue 166): in the address, so the choice holds for this visit and a link
  // reopens it. One he always wants he keeps open: it stands beside what is shown now, here and on every other surface.
  const { pinned: kept_, pin } = useKept()
  const pinned = kept_.filter((d) => DRAWERS.includes(d))
  const open = useMemo(() => readDrawers(params.get('show')).filter((d) => DRAWERS.includes(d)), [params])
  const show = (d: readonly Shelf[]) => set({ show: writeDrawers(d) || null })
  // From the address as it is, not as it was last drawn: two quick presses open two.
  const flip = (d: Shelf) => show(toggled(readDrawers(new URLSearchParams(window.location.search).get('show')), d))
  const drawers = open.length ? open : pinned
  const { liveGroups: live, flight, scheduled, paused } = work
  const { unseen } = work
  // The numbers at the top are the lines of the lists they open: a panel is one line, and an ask is one.
  // What lands is at work, though the turn that called for it has ended; and what runs says how far it is.
  const far = new Map((tl?.at_work ?? []).map((w) => [w.id, w]))
  const landings = [...far.values()].filter((w) => w.title)
  const lines = { needs: queue.filter((i) => !failedItem(tl?.needs, i)).length + waiting.filter((r) => !failedRow(tl?.needs, r)).length, flight: live.length + flight.length + work.loose.length + landings.length, planned: work.planned }

  // A note for each ask: two can be open at once, and each keeps its own words.
  const [notes, setNotes] = useState<Readonly<Record<string, string>>>({})
  // They are kept while another item is open, so a page that would load itself anew asks for them (`NewBuild`).
  const written = useRef(notes)
  useEffect(() => { written.current = notes })
  useEffect(() => keepsWords(() => Object.values(written.current).some((t) => t.trim() !== '')), [])
  const noteOf = (key: string | undefined) => (key != null && notes[key] !== undefined ? notes[key] : null)
  const putNote = (key: string, n: { text: string } | null) => setNotes(({ [key]: _was, ...rest }) => (n ? { ...rest, [key]: n.text } : rest))
  const [menu, setMenu] = useState<{ kind: 'model' | 'mode'; sid: string } | null>(null)
  const [newTask, setNewTask] = useState(false)
  const [keysOpen, setKeysOpen] = useState(false)
  const menuSession = menu ? sessions.find((x) => x.session_id === menu.sid) : undefined
  const onMenu = (kind: 'model' | 'mode', sid: string) => setMenu({ kind, sid })
  // `j` and `k` walk what is drawn.
  const arr = useFrame((f) => f.arr)
  const apart = arr === 'extra' || arr === 'tall'
  const shown = orderOf(work, [], apart)
  const walked = { ...work, order: open.length ? orderOf(work, open, apart) : [...shown, ...orderOf(work, pinned).filter((id) => pinned.length > 0 && !shown.includes(id))] }
  // The choice a key moves to is scrolled into view.
  useEffect(() => { document.querySelector('.simple-row[aria-current="true"]')?.scrollIntoView({ block: 'nearest' }) }, [sel])


  // The columns (GitHub issue 158): the lists, what is open, and where there is room its details beside it; on a very
  // wide screen the lists take two columns, and one thing can be kept while another is opened next to it.
  // On a phone nothing is open until it is chosen, so nothing is marked.
  const lit = arr === 'phone' ? asked : sel
  const besideId = arr === 'extra' ? params.get('beside') : null
  const kept = besideId && besideId !== sel ? selectedOf(work, sessions, besideId) : null
  const second = kept && (kept.item || kept.row || kept.session) ? kept : null
  const [besideTab, setBesideTab] = useState<PaneTab>('talk')
  const splits = !second && !item && !session && !!row && (arr === 'wide' || arr === 'extra') && talksOf(row)
  // The keys act on the thing a person is looking at: the kept one while the pointer or the focus is in it or it fills
  // the page, else the open one; and on a phone nothing, until something is chosen.
  const beside = at === 'beside' && !!second
  const acting = beside ? besideId : lit
  const unfill = () => { if (!grid.current?.full) return false; grid.current.restore(); return true }
  const leave = () => {
    if (beside) { setAt('open'); set({ beside: null }); return true }
    if (!asked) return false
    pick(null)
    return true
  }
  // Writing to it: its conversation comes into sight first, out of its details and from behind a column that fills the page.
  const write = () => {
    const col = beside ? 'beside' : 'open'
    reveal(col)
    if (beside) setBesideTab('talk'); else set({ pane: 'talk' })
    requestAnimationFrame(() => requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(`[data-page="ops"] > [data-col="${col}"] [data-testid="join-pane"] textarea`)?.focus()))
  }
  const actingKey = beside ? kept?.item?.key : lit === sel ? item?.key : undefined
  const note = noteOf(actingKey)
  useOpsKeys({
    work: walked, sessions, sel: acting, pick, showDetails: () => { reveal(beside ? 'beside' : splits ? 'details' : 'open'); if (beside) setBesideTab('details'); else set({ pane: 'details' }) },
    note: actingKey && note !== null ? { key: actingKey, text: note } : null, setNote: (n) => { if (n) putNote(n.key, n); else if (actingKey) putNote(actingKey, null) },
    unfill, leave, write, pane: () => document.querySelector(`[data-page="ops"] > [data-col="${beside ? 'beside' : 'open'}"]`),
    modal: newTask || !!menu, keysOpen, toggleKeys: () => setKeysOpen((v) => !v), newTask: () => setNewTask(true), menu: onMenu, history: history.rows,
  })
  // A number at the top leads to its list, also while a column fills the page: the lists come back first.
  // Each press opens the list whole again, also after "Show fewer".
  const [presses, setPresses] = useState<Readonly<Record<string, number>>>({})
  const jump = (id: string) => { setPresses((p) => ({ ...p, [id]: (p[id] ?? 0) + 1 })); grid.current?.restore(); requestAnimationFrame(() => requestAnimationFrame(() => document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' }))) }

  const placeOf = (r?: OpsRow) => placeName(r?.session, places)
  const ofGroup = (g: (typeof work.groups)[number]) => <PanelGroupView key={g.id} g={g} sel={lit} onPick={pick} actions={<Reviewed r={tasksOf(g)[0].row} groups={work.groups} />} />
  const ofRow = (r: OpsRow) => <WorkRow key={r.id} r={r} all={rows} now={now} current={lit === r.id} onPick={pick} />
  const ofTalk = (x: SessionInfo) => <RowButton key={x.session_id} current={lit === x.session_id} onPick={() => pick(x.session_id)} kind="conversation" state={<State {...talkStand(x)} />} title={x.title || x.label || short(x.session_id)}
    sub={[x.started?.others && startedWords(x.started), x.profile ?? x.model, `${x.turns} ${x.turns === 1 ? 'turn' : 'turns'}`, ago(x.last_active_ms, now)].filter(Boolean).join(' · ')} />
  const talks = (
    <div id="ops-talk" className="shrink-0 scroll-mt-2">
      <Panel help="simple.places" icon={<MessagesSquare size={14} />} bodyClassName="p-1.5" title="Places">
        <Places now={now} at={(p) => p.session === lit} onPick={(p) => pick(p.session)} />
      </Panel>
    </div>
  )
  const up = health && upkeepLine(health, now)
  const upkeep = up && (
    <Link to="/telemetry?v=system" className="ops-unseen" data-testid="ops-upkeep" title="What Theseus does to stay himself: judging, memory, taking in what you gave him, and his backup. This opens Systems.">
      <HeartPulse size={14} className="shrink-0" aria-hidden /> <span><b className="mr-1.5">Upkeep</b> <span className={up.tone === 'fault' ? 'text-fault' : up.tone === 'wait' ? 'text-wait' : 'text-ink-dim'}>{up.words}</span></span>
    </Link>
  )
  const drawer = (d: Shelf) => (
    <DrawerPanel key={d} d={d} of={work.drawers[d]} pinned={pinned.includes(d)} onPin={() => pin(d, !pinned.includes(d))}
      unseen={unseen} group={ofGroup} row={ofRow} talk={ofTalk} />
  )
  // What finished and he has not looked at: it does not vanish, it is one line that opens the drawers it is in.
  const seen = unseen.n > 0 && !unseen.drawers.every((d) => drawers.includes(d)) && (
    <button type="button" onClick={() => show(unseen.drawers)} className="ops-unseen" data-testid="ops-unseen">
      <CircleCheck size={14} aria-hidden /> {unseen.n} finished since you looked
    </button>
  )

  return (
    <Page fill title="Ops" sub="What Theseus is doing right now, what waits for you, and what comes next." level={asked ? 'open' : 'lists'}
      stats={<>
        <Stat n={lines.needs} label={lines.needs === 1 ? 'needs you' : 'need you'} tone={lines.needs > 0 ? 'wait' : undefined} onClick={() => jump('ops-needs')} title="what waits for an answer or a decision of yours, a line each" />
        <Stat n={lines.flight} label="working" tone={lines.flight > 0 ? 'live' : undefined} onClick={() => jump('ops-flight')} title="what works now, a line each; a panel is one" />
        <Stat n={lines.planned} label="waiting" onClick={() => jump('ops-planned')} title="tasks that are yours to do, scheduled work, and what is blocked or paused" />
        <Stat n={unseen.n} label="finished" onClick={() => { show(unseen.drawers); jump('ops-drawers') }} title="what finished and you have not looked at yet; it opens the drawers they are in, these first" />
        <Stat n={spend && !spend.building ? usd(spend.total_usd + (spend.beside_usd ?? 0), 2) : '—'} label="spent today" tone="money" title="all that today cost: places, work and upkeep, as Money shows it" />
      </>}
      actions={<>
        <button type="button" onClick={() => setKeysOpen(true)} className="brass-button" title="The keys that work on this page (press ? too)"><Keyboard size={14} aria-hidden /> Keys</button>
        <button type="button" onClick={() => setNewTask(true)} className="brass-button"><Plus size={14} aria-hidden /> New task</button>
      </>}>
      {defcon && (
        <Link to={DEFCON_HREF} data-testid="defcon-warning" title="A notice only: nothing is closed by it. This opens the open signals and their Acknowledge."
          className={cn('block shrink-0 rounded-lg px-3 py-2 text-[12.5px] ring-1 hover:brightness-110', defcon.level === 3 ? 'bg-wait/10 text-wait ring-wait/30' : 'bg-fault/10 text-fault ring-fault/30')}>
          <span className="font-semibold">DEFCON {defcon.level}</span> ({defcon.name}): {defcon.meaning} <span className="underline decoration-dotted underline-offset-2">See the signals</span>
        </Link>
      )}
      {!linked && <div role="status" className="shrink-0 rounded-lg bg-wait/10 px-3 py-2 text-[12.5px] text-wait ring-1 ring-wait/30">Not connected to Theseus. What is shown is what was last read; the page reconnects by itself.</div>}
      {error && <div className="shrink-0 rounded-lg bg-fault/10 px-3 py-2 text-[12.5px] text-fault ring-1 ring-fault/30">The board could not be read: {error}</div>}
      <DragPlan records={records} his={tl?.stages ?? NOBODY} next={tl?.next ?? NONE} projects={projects} looked={looked} open={beside ? kept?.row?.record?.id : asked ? row?.record?.id : undefined} beside={kept?.row?.record?.id}>
      <Columns page="ops" level={asked ? 'open' : 'lists'} handle={grid} onFull={(id) => { if (id) setAt(id === 'beside' ? 'beside' : 'open') }}>
        <Col id="lists" name="What waits, works and comes next" grip={arr !== 'tall'}><div className="sf-scroll sf-stack">
          <div id="ops-needs" className="shrink-0 scroll-mt-2">
            <Panel help="simple.ops.needs" icon={<Inbox size={14} />} bodyClassName="p-1.5" title={counted('Needs you', lines.needs, lines.needs > 0)}>
              <Rows empty={ready ? 'Nothing waits for you.' : 'Reading the board…'}>
                {queue.map((i) => <ItemRow key={i.key} i={i} word={placeOf(rowFor(rows, i.sessionId ?? '')) && PLACE} kind={kindOfRow(rowFor(rows, i.sessionId ?? ''), rows)} now={now} current={lit === i.key} onPick={pick} need={needOfItem(tl?.needs ?? {}, i)} />)}
                {waiting.map((r) => { const need = needOfRow(tl?.needs ?? {}, r); const w = waitingFacts(r, now, need); return <RowButton key={r.id} need={need} age={w.age} r={r.record} current={lit === r.id} onPick={() => pick(r.id)} kind={kindOfRow(r, rows)} word={placeOf(r) && PLACE} state={<State stand="needs" />} title={placeOf(r) ?? w.title} sub={tl?.stages?.[r.recordId ?? ''] ? w.age : `${w.why} · ${w.age}`} /> })}
                {work.needsGroups.map((g) => <div key={g.id} data-context=""><PanelGroupView g={g} sel={lit} onPick={pick} /></div>)}
              </Rows>
            </Panel>
          </div>
          {!apart && talks}
          {seen}
          <Drawers work={work.drawers} open={open} onNow={() => show([])} onFlip={flip} />
          {open.length > 0 ? open.map(drawer) : <>
            <div id="ops-flight" className="shrink-0 scroll-mt-2">
              <Panel help="simple.ops.flight" icon={<Loader size={14} />} bodyClassName="p-1.5" title={counted(SHELF_NAME.in_flight, lines.flight)}>
                <Rows empty={ready ? 'Nothing is running.' : 'Reading the board…'}>
                  {live.map((g) => <PanelGroupView key={g.id} g={g} sel={lit} onPick={pick} />)}
                  {flight.length + work.loose.length > 0 && <Families rows={[...flight, ...work.loose]} all={rows} sel={lit} onPick={pick} card={(r) => <WorkRow r={r} pill={far.get(r.sessionId ?? '')?.pill ?? tl?.stages?.[r.recordId ?? '']?.pill} all={rows} now={now} current={lit === r.id} onPick={pick} />} />}
                  {landings.map((w) => <RowButton key={w.id} current={false} onPick={() => pick(w.session)} kind="task" state={<State of={{ stand: 'working', pill: w.pill }} />} title={w.title!} sub={[w.beside, w.since_ms && ago(w.since_ms, now)].filter(Boolean).join(' · ')} />)}
                </Rows>
              </Panel>
            </div>
            {!apart && upkeep}
            <Planned stages={tl?.stages} key={`planned:${presses['ops-planned'] ?? 0}`} all={!!presses['ops-planned']} next={next} scheduled={scheduled} paused={paused} pausedPanels={work.pausedGroups.map((g) => <PanelGroupView key={g.id} g={g} sel={lit} onPick={pick} />)} rows={rows} now={now} sel={lit} onPick={pick} n={lines.planned} />
            {!apart && pinned.map(drawer)}
          </>}
        </div></Col>
        {apart && <Col id="later" name="Places, and the drawers you keep open" grip={arr === 'extra'}><div className="sf-scroll sf-stack">{talks}{upkeep}{!open.length && pinned.map(drawer)}</div></Col>}
        <Col id="open" name="What is open" grip={splits}>
          <Detail stages={tl?.stages} needs={tl?.needs} item={item} row={row} session={session} rows={rows} records={records} confirms={confirms} now={now} tab={splits ? 'talk' : paneAsked} onTab={splits ? undefined : (pane) => set({ pane })}
            note={noteOf(item?.key)} onNote={(n) => { if (item) putNote(item.key, n) }} onMenu={onMenu} onPick={pick} onBack={() => pick(null)} onHere={() => setAt('open')} marked={!!second && !beside} onKeep={arr === 'extra' && sel && sel !== besideId ? () => set({ beside: sel }) : undefined} />
        </Col>
        {splits && row && <Col id="details" name="Its details"><Panel help="simple.ops.details" title="Details" className="sf-fill" bodyClassName="sf-scroll" actions={<FullWidth id="details" />}><Details stages={tl?.stages} needs={tl?.needs} row={row} rows={rows} records={records} confirms={confirms} now={now} onMenu={onMenu} onPick={pick} onTalk={write} beside /></Panel></Col>}
        {second && <Col id="beside" name="Kept beside it">
          <Detail stages={tl?.stages} needs={tl?.needs} {...second} rows={rows} records={records} confirms={confirms} now={now} tab={besideTab} onTab={setBesideTab} note={noteOf(second.item?.key)} onNote={(n) => { if (second.item) putNote(second.item.key, n) }} onMenu={onMenu} onPick={pick} onClose={() => { setAt('open'); set({ beside: null }) }} onHere={() => setAt('beside')} marked={beside} />
        </Col>}
      </Columns>
      </DragPlan>
      {keysOpen && <KeysHelp onClose={() => setKeysOpen(false)} />}
      {newTask && <NewTask home={row?.kind === 'conversation' ? row.sessionId ?? '' : ''} onClose={() => setNewTask(false)} onStarted={(id) => { setNewTask(false); pick(id) }} />}
      {menu?.kind === 'model' && menuSession && <ModelMenu session={menuSession} onClose={() => setMenu(null)} />}
      {menu?.kind === 'mode' && menuSession && <ModeMenu session={menuSession} onClose={() => setMenu(null)} />}
      <Toast />
    </Page>
  )
}

const RUNS = new Set(['running', 'queued'])
/** How a conversation stands, in the Work page's own signs. */
const talkStand = (x: SessionInfo): { stand: Stand; word?: string } => (x.pending_confirms > 0 ? { stand: 'needs' } : RUNS.has(x.execution_state ?? '') ? { stand: 'working' } : { stand: 'open', word: x.state === 'retired' ? 'Put away' : 'At rest' })

/** What is not shown now, a button each with how much is in it (issue 166): one or several open in place of the lists, and
 *  Now brings the lists back. */
function Drawers({ work, open, onNow, onFlip }: { work: Readonly<Partial<Record<Shelf, Drawer>>>; open: readonly Shelf[]; onNow: () => void; onFlip: (d: Shelf) => void }) {
  return (
    <div id="ops-drawers" className="ops-drawers" role="group" aria-label="What to show" data-testid="ops-drawers">
      <button type="button" aria-pressed={open.length === 0} onClick={onNow} title="what matters now: what waits for you, works, is planned, and the places you talk in">Now</button>
      {DRAWERS.map((d) => { const x = work[d]; return (
        <button key={d} type="button" aria-pressed={open.includes(d)} onClick={() => onFlip(d)} title={SHELF_SAYS[d]} data-drawer={d}>
          {SHELF_NAME[d]} <span className="num">{x?.n ?? 0}</span>{!!x?.working && <em>{x.working} working</em>}
        </button>) })}
    </div>
  )
}

/** One drawer, open: its rows the newest first. */
function DrawerPanel({ d, of, pinned, onPin, unseen, group, row, talk }: { d: Shelf; of?: Drawer; pinned: boolean; onPin: () => void; /** what he has not looked at stands first */ unseen: WorkSet['unseen']; group: (g: Drawer['groups'][number]) => ReactNode; row: (r: OpsRow) => ReactNode; talk: (x: SessionInfo) => ReactNode }) {
  const fresh = (of?.groups.filter(unseen.hasGroup).length ?? 0) + (of?.rows.filter(unseen.has).length ?? 0)
  return (
    <div id={`ops-drawer-${d}`} className="shrink-0 scroll-mt-2">
      <Panel help="simple.ops.drawer" icon={<Inbox size={14} />} bodyClassName="p-1.5" title={counted(SHELF_NAME[d], of?.n ?? 0)}
        actions={<button type="button" onClick={onPin} aria-pressed={pinned} className="text-[11.5px] text-live hover:underline" title={pinned ? 'It stands open here, on Discord and in the terminal; press to have it shut until you ask' : 'Have it stand open, under what is shown now: here, on Discord and in the terminal'}>{pinned ? 'Kept open' : 'Keep open'}</button>}>
        {fresh > 0 && <div data-list="unseen">
          <div className="simple-eyebrow px-3 pb-1 pt-1">Since you looked <span className="num">{fresh}</span><span className="op-hint">n next, v reviewed</span></div>
          {of?.groups.filter(unseen.hasGroup).map(group)}
          {of?.rows.filter(unseen.has).map(row)}
          {fresh < (of?.n ?? 0) && <div className="simple-eyebrow px-3 pb-1 pt-3">Before that</div>}
        </div>}
        {of?.groups.filter((g) => !unseen.hasGroup(g)).map(group)}
        <Rows empty={of?.n ? '' : `Nothing is in it: ${SHELF_SAYS[d]}.`} short>{[...(of?.rows ?? []).filter((r) => !unseen.has(r)).map(row), ...(of?.sessions ?? []).map(talk)]}</Rows>
      </Panel>
    </div>
  )
}

/** The button that marks finished work reviewed: the daemon's one clear, the same on every surface. */
function Reviewed({ r, groups }: { r: OpsRow; groups: Parameters<typeof reviewOf>[1] }) {
  const { act, on, busy } = useOpsAct()
  const c = reviewOf(r, groups)
  return c && <ActBtn verb="reviewed" on={on} tone="ok" busy={busy === `${r.id}:reviewed`} onClick={() => act('reviewed', `${r.id}:reviewed`, c.method, c.params)} title="v: it leaves every list, here, in the terminal and on Discord">Reviewed</ActBtn>
}

/** A list's name with how many it holds (the counter's number); amber when that many wait on the owner. */
const counted = (title: string, n: number, glow = false, more?: string) => (
  <span className="flex items-center gap-2">{title}<span className={cn('num rounded-full px-1.5 text-[11.5px] font-medium', glow ? 'bg-wait/15 text-wait' : 'text-ink-faint')}>{n}</span>
    {more && <span className="text-[11.5px] font-normal normal-case tracking-normal text-ink-faint" title="one piece of work can hold more than one question">{more}</span>}</span>
)

/** A list's rows (the first few, then all on request), or what an empty one means. */
function Rows({ empty, short, all: whole = false, children }: { empty: string; /** drawn whole from the start: its number was pressed */ all?: boolean; /** show only the first few until asked */ short?: boolean; children: ReactNode }) {
  const all = (Array.isArray(children) ? children.flat() : [children]).filter(Boolean)
  const [open, setOpen] = useState(whole)
  // A choice a key moved to is never hidden behind "show all".
  const chosen = all.findIndex((c) => (c as { props?: { current?: boolean } }).props?.current)
  const shown = short && !open && chosen < SHORT ? all.slice(0, SHORT) : all
  return (
    <>
      {all.length === 0 ? <div className="px-3 py-4 text-[12.5px] text-ink-faint">{empty}</div> : shown}
      {short && all.length > SHORT && chosen < SHORT && (
        <button type="button" onClick={() => setOpen(!open)} className="mt-0.5 w-full rounded-lg px-3 py-1.5 text-left text-[12px] text-live hover:underline">{open ? 'Show fewer' : `Show all ${all.length}`}</button>
      )}
    </>
  )
}

/** Begun, and left: who had it last and since when nobody is on it, where the daemon lists it as open (issue 164). */
const begun = (r: OpsRow) => (r.record && r.shelf === 'open' ? leftBy(r.record) : null)

/** What waits: what is his to do, what is on the clock, and what is blocked or held. */
function Planned({ stages, all, next, scheduled, paused, pausedPanels, rows, now, sel, onPick, n }: { stages: TaskListResult['stages']; /** opened from its number: every line of it is drawn */ all: boolean; next: readonly OpsRow[]; scheduled: readonly OpsRow[]; paused: readonly OpsRow[]; pausedPanels: readonly ReactNode[]; rows: readonly OpsRow[]; now: number; sel: string | null; onPick: (id: string) => void; n: number }) {
  const [open, setOpen] = useState(all)
  const steps = open ? next : next.slice(0, SHORT)
  const by = useMemo(() => new Map(rows.flatMap((r) => (r.record ? [[r.record.id, r.record] as const] : []))), [rows])
  const after = (r: OpsRow): string => {
    // Where it is, as every list says it; and what it comes after, where that is at work.
    const who = r.carrier ? rowFor(rows, r.carrier) : undefined
    const place = r.record && (!r.record.parent || r.record.parent === INBOX || by.has(r.record.parent)) && placeWords(placeOf(r.record.parent, by))
    const had = begun(r)
    if (had) return [place, `${rows.find((x) => x.sessionId === had.session)?.title ?? 'a conversation'} had it, ${ago(had.at, now)}`].filter(Boolean).join(' · ')
    const line = [place, who?.bucket === 'working' && `after ${who.title}`].filter(Boolean).join(', ')
    return [line, lifeWords(r, now)].filter(Boolean).join(' · ')
  }
  return (
    <div id="ops-planned" className="shrink-0 scroll-mt-2">
      <Panel help="simple.ops.planned" icon={<ListTodo size={14} />} bodyClassName="p-1.5"
        title={counted('Waiting', n)}>
        {n === 0 && <div className="px-3 py-4 text-[12.5px] text-ink-faint">Nothing waits beyond what is running.</div>}
        {next.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-2">{SHELF_NAME.open} <span className="op-hint">{SHELF_SAYS.open}</span></div>}
        {steps.map((r) => <RowButton key={r.id} r={r.record} current={sel === r.id} onPick={() => onPick(r.id)} kind={kindOfRow(r, rows)} state={<State stand={begun(r) ? 'blocked' : 'open'} of={staged(stages, r.record?.id)} />} title={r.title} sub={after(r)} />)}
        {next.length > SHORT && <button type="button" onClick={() => setOpen(!open)} className="w-full rounded-lg px-3 py-1.5 text-left text-[12px] text-live hover:underline">{open ? 'Show fewer' : `Show all ${next.length} tasks`}</button>}
        {scheduled.length > 0 && <div className="simple-eyebrow flex items-center gap-1.5 px-3 pb-1 pt-3"><CalendarClock size={11} aria-hidden /> On the clock <span className="op-hint">{SHELF_SAYS.scheduled}</span></div>}
        {scheduled.map((r) => <WorkRow key={r.id} r={r} all={rows} now={now} current={sel === r.id} onPick={onPick} aged />)}
        {paused.length + pausedPanels.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-3">{SHELF_NAME.paused} <span className="op-hint">{SHELF_SAYS.paused}</span></div>}
        {pausedPanels}
        {paused.map((r) => <WorkRow key={r.id} r={r} all={rows} now={now} current={sel === r.id} onPick={onPick} aged />)}
      </Panel>
    </div>
  )
}

function RowButton({ r, current, onPick, kind, word, state, title, sub, badge, need, age = '' }: { /** why it waits for him: its three parts in place of its state */ need?: NeedsReason; age?: string; /** its task, where it is one: it can be taken, and dropped on */ r?: TaskRecord; current: boolean; onPick: () => void; kind: Kind; /** what it is called in place of its kind */ word?: string; /** how it stands, or what it asks: a circle and a word */ state: ReactNode; title: string; sub: string; badge?: ReactNode }) {
  const line = useLine(r)
  const body = (
    <button type="button" onClick={onPick} aria-current={current ? 'true' : undefined} className="simple-row op-row" {...kindOf(kind)}>
      <KindTile kind={kind} word={word} />
      {need ? <span className="min-w-0 flex-1"><NeedsLines need={need} title={title} age={age} /></span> : <span className="min-w-0 flex-1">
        <span className="simple-row-title op-title">{title}</span>
        <span className="simple-row-sub op-sub">{state}<span>{sub}</span></span>
      </span>}
      {badge}
    </button>
  )
  return r && !r.session ? <div className="op-line" {...line}>{body}{!isEnded(r) && !r.kind && <Grip />}</div> : body
}

/** What an ask is, with its own mark: an approval, a question, a failure. */
const Asks = ({ i, word }: { i: QueueItem; word: string }) => { const Icon = ASK_ICON[i.kind]; return <span className="wk-st" style={{ '--c': `var(--color-${ITEM_LOOK[i.kind].tone})` } as React.CSSProperties}><Icon size={12} aria-hidden className="mr-1 inline align-[-2px]" />{word}</span> }

/** A piece of work as one row: what it is, what it is doing now, and when it last changed. */
function WorkRow({ r, pill, all, now, current, onPick, aged }: { r: OpsRow; /** how far its work is */ pill?: Pill; /** every row: whether a task hangs under another */ all?: readonly OpsRow[]; now: number; current: boolean; onPick: (id: string) => void; /** say how old it is and when it last changed (the Planned box's rows) */ aged?: boolean }) {
  const f = cardFacts(r, now)
  const doing = f.told ? [f.told.outcome, f.told.left && `for you: ${f.told.left}`].filter(Boolean).join(' · ') : f.doing ?? f.waitsOn ?? f.outcome ?? f.progress
  const life = aged ? lifeWords(r, now) : undefined
  const place = usePlaceName(r.kind === 'conversation' ? r.session : undefined)
  const by = r.started && othersRow(r) ? f.startedBy : undefined
  const sub = [doing, by, f.model && `◇ ${f.model}`, f.due ? `due ${f.due}` : life ? undefined : f.activity, life].filter(Boolean).join(' · ')
  return (
    <RowButton r={r.record} current={current} onPick={() => onPick(r.id)} kind={kindOfRow(r, all ?? NONE)} state={pill && r.bucket !== 'needs' ? <State of={{ stand: 'working', pill }} /> : <State {...standOf(r)} />} word={place && PLACE} title={place ?? f.title} sub={sub}
      badge={r.asks > 0 ? <span className="num mt-0.5 shrink-0 rounded-full bg-wait/15 px-1.5 text-[11px] font-medium text-wait" title={`${r.asks} ${r.asks === 1 ? 'ask waits' : 'asks wait'} on you`}>{r.asks}</span> : undefined} />
  )
}

/** Something that waits on the owner: what is asked, who asks, and for how long. */
function ItemRow({ i, kind, word, now, current, onPick, need }: { need?: NeedsReason; i: QueueItem; /** the kind of what asks */ kind: Kind; word?: string; now: number; current: boolean; onPick: (key: string) => void }) {
  const f = itemFacts(i, now)
  const sub = i.kind === 'failure' ? `${f.age} · ${f.owner}` : `${f.owner} · waiting ${f.age}`
  return <RowButton need={need} age={f.age} current={current} onPick={() => onPick(i.key)} kind={kind} word={word} state={<Asks i={i} word={i.kind === 'failure' ? 'failed' : f.kind} />} title={f.title} sub={sub} />
}

/** The selected piece of work, whole: an ask with its answers, or a session to talk to and its details. */
function Detail({ stages, needs, item, row, session, rows, records, confirms, now, tab, onTab, note, onNote, onMenu, onPick, onBack, onKeep, onClose, onHere, marked }: {
  stages: TaskListResult['stages']; needs: TaskListResult['needs']; item?: QueueItem; row?: OpsRow; session?: SessionInfo; rows: readonly OpsRow[]; records: TaskListResult['records']; confirms: readonly ConfirmRequest[]; now: number
  tab: PaneTab; /** absent where its details stand beside it, and there is nothing to choose */ onTab?: (t: PaneTab) => void; /** the words of its own ask's note */ note: string | null; onNote: (n: { key: string; text: string } | null) => void
  /** the pointer or the focus came into it: the keys are its own now */ onHere?: () => void; /** of two open things, the one the keys act on */ marked?: boolean
  onMenu: (kind: 'model' | 'mode', sid: string) => void; onPick: (id: string | null) => void; onBack?: () => void
  /** keep it beside the next one that is opened */ onKeep?: () => void; onClose?: () => void
}) {
  const sid = item?.sessionId ?? row?.sessionId ?? session?.session_id
  const talks = !!sid && (!!item || !!session || (!!row && talksOf(row)))
  // An ask shows its answers over its conversation; a session shows the conversation or its details.
  const shown: PaneTab = item || session ? 'talk' : talks && tab === 'talk' ? 'talk' : 'details'
  const title = item ? itemNames(item).title : row ? fullName(row) : session ? session.title || session.label || short(session.session_id) : 'Nothing is selected'
  // A place is told by its own name: a stream that never ends has no title.
  const place = usePlaceName((item ? rowFor(rows, item.sessionId ?? '') : row)?.session ?? session)
  const rowNeed = !item && row ? needOfRow(needs ?? {}, row) : undefined
  const mine = sid ? confirms.filter((c) => c.session_id === sid) : NONE
  const kind: Kind | undefined = item ? kindOfRow(rowFor(rows, item.sessionId ?? ''), rows) : row ? kindOfRow(row, rows) : session ? 'conversation' : undefined
  const tabs = row && talks && onTab && (
    <div role="tablist" aria-label="What to show of it" className="flex items-center gap-0.5">
      <button type="button" role="tab" aria-selected={shown === 'talk'} onClick={() => onTab('talk')} className="simple-tab !px-2 !py-0.5 !text-[12px]">Talk</button>
      <button type="button" role="tab" aria-selected={shown === 'details'} onClick={() => onTab('details')} className="simple-tab !px-2 !py-0.5 !text-[12px]">Details</button>
    </div>
  )
  return (
    <div className="op-pane" data-marked={marked ? '' : undefined} onPointerDownCapture={onHere} onFocusCapture={onHere}>
    <Panel help="simple.ops.session" className="sf-fill" title={<span className="op-head">{kind && <><b>{place ? PLACE : KINDS[kind].word}</b> </>}{(!item && place) || title}</span>}
      icon={<>{onBack && <button type="button" className="sf-back" onClick={onBack} aria-label="Back to the lists"><ArrowLeft size={15} aria-hidden /></button>}{kind && <KindTile kind={kind} say={false} word={place && PLACE} />}</>}
      actions={<>{tabs}{onKeep && <button type="button" className="sf-icon" onClick={onKeep} aria-label="Keep it beside the next one" title="Keep it beside the next one you open"><Columns2 size={14} aria-hidden /></button>}{onClose && <button type="button" className="sf-icon" onClick={onClose} aria-label="Close it" title="Close it"><X size={14} aria-hidden /></button>}<FullWidth id={onClose ? 'beside' : 'open'} /></>} bodyClassName="flex min-h-0 flex-col overflow-hidden">
      {!item && !row && !session && <Empty>Choose anything on the left to watch it and to guide it.</Empty>}
      {item && (
        <div className="op-ask border-b border-line p-3" data-one="">
          <div className="simple-eyebrow mb-1">Needs you · {itemNames(item).owner}</div>
          <ItemAnswers i={item} cx={{ records, stages, needs }} note={note} onNote={onNote} past={null} />
        </div>
      )}
      {(item || row || session) && shown === 'talk' && sid && (
        <>
          {rowNeed && row && <div className="shrink-0 border-b border-line p-3"><NeedsWhyOf need={rowNeed} of={{ run: runOfRow(row), name: `“${title}”` }} /></div>}
          {!item && mine.length > 0 && <div className="op-ask gap-2 border-b border-line p-3" data-one={mine.length === 1 ? '' : undefined}>{mine.map((c) => <ConfirmCard key={c.correlation_id} c={c} here />)}</div>}
          <div className="op-talk"><JoinPane key={sid} sessionId={sid} session={row?.session ?? session} onMenu={onMenu} /></div>
        </>
      )}
      {row && shown === 'details' && (
        <div className="min-h-0 flex-1 overflow-y-auto">
          <Details stages={stages} needs={needs} row={row} rows={rows} records={records} confirms={confirms} now={now} onMenu={onMenu} onPick={onPick} onTalk={() => onTab?.('talk')} />
        </div>
      )}
      {item && !sid && <div className="p-3 text-[12.5px] text-ink-faint">It belongs to no place and no task: answering it is all there is to do.</div>}
    </Panel>
    </div>
  )
}

/** A row's facts, its controls and its record: the Operations page's own inspector. */
function Details({ stages, needs, row, rows, records, confirms, now, onMenu, onPick, onTalk, beside }: { stages: TaskListResult['stages']; needs: TaskListResult['needs']; row: OpsRow; /** its conversation stands beside this, so it is not drawn a second time */ beside?: boolean; rows: readonly OpsRow[]; records: TaskListResult['records']; confirms: readonly ConfirmRequest[]; now: number; onMenu: (kind: 'model' | 'mode', sid: string) => void; onPick: (id: string | null) => void; onTalk: () => void }) {
  return <Inspector sel={{ kind: 'row', row }} confirms={confirms} past={null} now={now} cx={{ records, stages, needs, rows, onMenu, onParent: (id) => onPick(id), onJoin: onTalk, joined: beside ? row.sessionId ?? null : null }} />
}

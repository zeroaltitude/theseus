// Ops, the simple page: what waits for the owner, what is in flight, what is planned and not yet started, and what
// finished today, as four short lists, with the selected piece of work open beside them to watch and to guide.
//
// It is the Operations page's work set read plainly (`ops/board.ts`'s rows and `ops/queue.ts`'s asks, nothing of its
// own), so a number here is the number there. It reads and does not poll: the board from the one `work.watch`,
// `task.list`, `confirm.list` and `session.list` on their pushes, and today's spend from the ledger's one copy.
// What is selected is in the address (`?sel=`, and `?pane=details`), so a link reopens it. Every act is the
// Operations page's own: an answer is `work.answer`, a message is `turn.submit`, each confirmed where that page
// confirms it.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useSearchParams } from 'react-router'
import { ArrowLeft, CalendarClock, CircleCheck, CircleDollarSign, CircleHelp, CircleX, Columns2, Inbox, Keyboard, ListTodo, Loader, MessagesSquare, PencilLine, Plus, ShieldQuestion, X, type LucideIcon } from 'lucide-react'
import type { ConfirmRequest, Health, SessionInfo, SessionListResult, TaskListResult } from '@protocol'
import { useConn, useRpc } from '@/lib/rpc'
import { DEFCON_HREF } from '@/lib/defcon'
import { useTick } from '@/lib/hooks'
import { usePref } from '@/lib/usePref'
import { useHistoryRows } from '@/lib/history'
import { useWorkBoard } from '@/lib/workwatch'
import { ago, cn, short, usd } from '@/lib/format'
import { Panel, Empty } from '@/components/ui'
import { ConfirmCard } from '@/components/ConfirmCard'
import type { OpsRow } from '@/ops/board'
import type { QueueItem } from '@/ops/queue'
import { cardFacts, itemFacts, itemNames, ITEM_LOOK, lifeWords, waitingFacts } from '@/ops/facts'
import { plannedRecords } from '@/lib/taskboard'
import { rowFor } from '@/ops/sections'
import { endOf, kindOfRow } from '@/ops/kindof'
import { Answers } from '@/ops/Queue'
import { Inspector } from '@/ops/Inspector'
import { PanelGroupView } from '@/ops/TaskGroup'
import { othersRow, ownersRow } from '@/ops/board'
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
import './work/work.css'
import { workSetOf, defaultSel, rolesOf, selectedOf } from './ops/workset'
import { useOpsKeys } from './ops/useOpsKeys'
import { KeysHelp } from './ops/KeysHelp'

/** One empty list for every absent read, so a memo over it holds. */
const NONE: never[] = []
/** How many rows a list shows before "show all". */
const SHORT = 8

/** How a row stands, in the Work page's own signs. */
const standOf = (r: OpsRow): { stand: Stand; word?: string } => {
  switch (r.bucket) {
    case 'needs': return { stand: 'needs' }
    case 'working': return { stand: 'working' }
    case 'scheduled': return { stand: 'waiting', word: 'Scheduled' }
    case 'paused': return { stand: 'paused' }
    case 'todo': return { stand: 'open' }
    case 'rest': return { stand: 'open', word: 'At rest' }
    case 'ended': return endOf(r)
  }
}
/** It has a conversation to read and to write to. */
const talksOf = (r: OpsRow): boolean => !!r.sessionId && (r.kind === 'task' || r.kind === 'conversation')
/** Each kind of ask's mark (its tone is `ITEM_LOOK`'s). */
const ASK_ICON: Readonly<Record<QueueItem['kind'], LucideIcon>> = { approval: ShieldQuestion, budget: CircleDollarSign, change: PencilLine, question: CircleHelp, failure: CircleX }
type PaneTab = 'talk' | 'details'

export default function SimpleOps() {
  const [params, setParams] = useSearchParams()
  const asked = params.get('sel')
  const pane = params.get('pane')
  const set = useCallback((patch: { sel?: string | null; pane?: PaneTab; beside?: string | null }) => setParams(() => {
    const next = new URLSearchParams(window.location.search)
    if (patch.sel !== undefined) { if (patch.sel) next.set('sel', patch.sel); else next.delete('sel'); next.delete('pane') }
    if (patch.pane !== undefined) next.set('pane', patch.pane)
    if (patch.beside !== undefined) { if (patch.beside) next.set('beside', patch.beside); else next.delete('beside') }
    return next
  }, { replace: useFrame.getState().arr !== 'phone' }), [setParams])
  const now = useTick(15_000)
  const { board, ready, error } = useWorkBoard()
  const { data: tl } = useRpc<TaskListResult>('task.list', {}, 3000)
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 1500)
  const { data: sl } = useRpc<SessionListResult>('session.list', undefined, 5000)
  // DEFCON (issue 87), Theseus-wide and a notice only: its number here when it is worse than 4.
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  const defcon = health?.defcon && health.defcon.level < 4 ? health.defcon : null
  const history = useHistoryRows()
  const linked = useConn((s) => s.status === 'open')

  const views = useMemo(() => Object.values(board.views), [board.views])
  const tasks = tl?.tasks ?? NONE
  const records = useMemo(() => plannedRecords(tl), [tl])
  const sessions = sl?.sessions ?? NONE
  const confirms = cl?.confirms ?? NONE

  // The one work set (`./ops/workset.ts`): the Operations page's steps, so a number here is the number there.
  const work = useMemo(() => workSetOf({ views, tasks, sessions, records, confirms, history: history.rows, now }), [views, tasks, sessions, records, confirms, history.rows, now])
  const { queue, rows, cols, waiting, next, resting } = work
  const spend = { usd: work.spendUsd }

  // What is open beside the lists: the address's choice, else the first thing that waits, else the newest work in
  // flight, else the conversation last spoken in.
  const sel = asked ?? defaultSel(work)
  const { item, row, session } = selectedOf(work, sessions, sel)
  // Whatever was chosen, from a list, a panel, a link or a key, is what the keys act on from then on.
  const [at, setAt] = useState<'open' | 'beside'>('open')
  const grid = useRef<ColumnsHandle>(null)
  // A list that fills the page gives it back, so what was chosen in it is in sight.
  const reveal = () => { if (['lists', 'later'].includes(grid.current?.full ?? '')) grid.current?.restore() }
  const choose = (id: string | null) => { setAt('open'); set({ sel: id }) }
  const pick = (id: string | null) => { reveal(); choose(id) }
  useEffect(() => { setAt('open') }, [asked])
  // Finished work opens on its report, the transcript under it; anything else on its conversation (issue 156).
  const paneAsked: PaneTab = pane === 'details' || pane === 'talk' ? pane : row?.kind === 'task' && row.bucket === 'ended' ? 'details' : 'talk'
  // Whose: everything, or only what the owner started himself. What waits for him is always listed.
  const [whose, setWhose] = usePref<'all' | 'mine'>('ops.whose', (raw) => (raw === 'mine' ? 'mine' : 'all'))
  const mine = whose === 'mine'
  const his = (r: OpsRow) => !mine || ownersRow(r)
  const grouped = new Set(work.groups.flatMap((g) => tasksOf(g).map((t) => t.row.id)))
  const alone = (r: OpsRow) => !grouped.has(r.id) && his(r)
  const hisGroup = (g: (typeof work.groups)[number]) => tasksOf(g).some((t) => his(t.row)) || g.state === 'needs_you'
  const live = work.liveGroups.filter(hisGroup)
  const over = work.reviewGroups.filter(hisGroup)
  const restGroups = work.restGroups.filter(hisGroup)
  const flight = work.flight.filter(alone)
  const review = work.review.filter(alone)
  const seen = work.rest.filter(his)
  // What finished, by when: today's, to review first, then what is older and still to review.
  const ended = new Set(cols.done.map((r) => r.id))
  const isToday = (g: (typeof work.groups)[number]) => tasksOf(g).some((t) => ended.has(t.row.id))
  const today = { groups: [...over.filter(isToday), ...restGroups], rows: [...review.filter((r) => ended.has(r.id)), ...seen] }
  const older = { groups: over.filter((g) => !isToday(g)), rows: review.filter((r) => !ended.has(r.id)) }
  const paused = cols.paused.filter(alone)
  // The numbers at the top are the lines of the lists they open: a panel is one line, and an ask is one.
  const lines = {
    needs: queue.length + waiting.length, flight: live.length + flight.length + work.loose.length, planned: next.length + cols.scheduled.length + paused.length,
    talk: resting.length, today: today.groups.length + today.rows.length, older: older.groups.length + older.rows.length,
  }

  // A note for each ask: two can be open at once, and each keeps its own words.
  const [notes, setNotes] = useState<Readonly<Record<string, string>>>({})
  const noteOf = (key: string | undefined) => (key != null && notes[key] !== undefined ? notes[key] : null)
  const putNote = (key: string, n: { text: string } | null) => setNotes(({ [key]: _was, ...rest }) => (n ? { ...rest, [key]: n.text } : rest))
  const [menu, setMenu] = useState<{ kind: 'model' | 'mode'; sid: string } | null>(null)
  const [newTask, setNewTask] = useState(false)
  const [keysOpen, setKeysOpen] = useState(false)
  const menuSession = menu ? sessions.find((x) => x.session_id === menu.sid) : undefined
  const onMenu = (kind: 'model' | 'mode', sid: string) => setMenu({ kind, sid })
  // `j` and `k` walk what is drawn: under "Only mine", never a row the page leaves out.
  const drawn = new Set([...work.rows.filter(his).map((r) => r.id), ...work.groups.filter(hisGroup).flatMap((g) => tasksOf(g).map((t) => t.row.id))])
  const known = new Set(work.rows.map((r) => r.id))
  const finishedIds = [...rolesOf(today.groups), ...today.rows, ...rolesOf(older.groups), ...older.rows].map((r) => r.id)
  const last = new Set(finishedIds)
  const walked = { ...work, order: [...work.order.filter((id) => !last.has(id) && (!mine || !known.has(id) || drawn.has(id))), ...finishedIds] }
  // The choice a key moves to is scrolled into view.
  useEffect(() => { document.querySelector('.simple-row[aria-current="true"]')?.scrollIntoView({ block: 'nearest' }) }, [sel])


  // The columns (GitHub issue 158): the lists, what is open, and where there is room its details beside it; on a very
  // wide screen the lists take two columns, and one thing can be kept while another is opened next to it.
  const arr = useFrame((f) => f.arr)
  // On a phone nothing is open until it is chosen, so nothing is marked.
  const lit = arr === 'phone' ? asked : sel
  const apart = arr === 'extra' || arr === 'tall'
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
    if (grid.current?.full && grid.current.full !== col) grid.current.restore()
    if (beside) setBesideTab('talk'); else set({ pane: 'talk' })
    requestAnimationFrame(() => requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(`[data-page="ops"] > [data-col="${col}"] [data-testid="join-pane"] textarea`)?.focus()))
  }
  const actingKey = beside ? kept?.item?.key : lit === sel ? item?.key : undefined
  const note = noteOf(actingKey)
  useOpsKeys({
    work: walked, sessions, sel: acting, pick: choose, showDetails: () => { reveal(); if (beside) setBesideTab('details'); else set({ pane: 'details' }) },
    note: actingKey && note !== null ? { key: actingKey, text: note } : null, setNote: (n) => { if (n) putNote(n.key, n); else if (actingKey) putNote(actingKey, null) },
    unfill, leave, write, pane: () => document.querySelector(`[data-page="ops"] > [data-col="${beside ? 'beside' : 'open'}"]`),
    modal: newTask || !!menu, keysOpen, toggleKeys: () => setKeysOpen((v) => !v), newTask: () => setNewTask(true), menu: onMenu, history: history.rows,
  })
  // A number at the top leads to its list, also while a column fills the page: the lists come back first.
  // Each press opens the list whole again, also after "Show fewer".
  const [presses, setPresses] = useState<Readonly<Record<string, number>>>({})
  const jump = (id: string) => { setPresses((p) => ({ ...p, [id]: (p[id] ?? 0) + 1 })); grid.current?.restore(); requestAnimationFrame(() => requestAnimationFrame(() => document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' }))) }

  const ofGroup = (g: (typeof work.groups)[number]) => <PanelGroupView key={g.id} g={g} sel={lit} onPick={pick} actions={<Reviewed r={tasksOf(g)[0].row} groups={work.groups} />} />
  const ofRow = (r: OpsRow) => <WorkRow key={r.id} r={r} all={rows} now={now} current={lit === r.id} onPick={pick} />
  const later = (
    <>
          <div id="ops-talk" className="shrink-0 scroll-mt-2">
            <Panel help="simple.ops.conversations" icon={<MessagesSquare size={14} />} bodyClassName="p-1.5" title={counted('Conversations', resting.length)}>
              <Rows empty={ready ? 'No conversation is open.' : 'Reading the board…'} short>
                {resting.map((x) => (
                  <RowButton key={x.session_id} current={lit === x.session_id} onPick={() => pick(x.session_id)} kind="conversation" state={<State stand="open" word="At rest" />} title={x.title || x.label || short(x.session_id)}
                    sub={[x.profile ?? x.model, `${x.turns} ${x.turns === 1 ? 'turn' : 'turns'}`, ago(x.last_active_ms, now)].filter(Boolean).join(' · ')} />
                ))}
              </Rows>
            </Panel>
          </div>
          <div id="ops-done" className="shrink-0 scroll-mt-2">
            <Panel help="simple.ops.done" icon={<CircleCheck size={14} />} bodyClassName="p-1.5" title={counted('Finished', lines.today + lines.older)}
              actions={<button type="button" onClick={() => setWhose(mine ? 'all' : 'mine')} aria-pressed={mine} className="text-[11.5px] text-live hover:underline" title="leave out what an agent at the command line or Theseus itself started; what waits for you always shows">{mine ? 'Show everyone’s' : 'Only mine'}</button>}>
              <div className="simple-eyebrow px-3 pb-1 pt-1" data-list="today">Today <span className="num">{lines.today}</span>{over.length + review.length > 0 && <span className="op-hint">n next to review, v reviewed</span>}</div>
              {today.groups.map(ofGroup)}
              <Rows key={`today:${presses['ops-done'] ?? 0}`} all={!!presses['ops-done']} empty={today.groups.length ? '' : 'Nothing has finished today that you have not reviewed.'} short>{today.rows.map(ofRow)}</Rows>
              {lines.older > 0 && <div className="simple-eyebrow px-3 pb-1 pt-3" data-list="older">Before today, to review <span className="num">{lines.older}</span></div>}
              {older.groups.map(ofGroup)}
              {older.rows.length > 0 && <Rows empty="" short>{older.rows.map(ofRow)}</Rows>}
            </Panel>
          </div>
    </>
  )

  return (
    <Page fill title="Ops" sub="What Theseus is doing right now, what waits for you, and what comes next." level={asked ? 'open' : 'lists'}
      stats={<>
        <Stat n={lines.needs} label={lines.needs === 1 ? 'needs you' : 'need you'} tone={lines.needs > 0 ? 'wait' : undefined} onClick={() => jump('ops-needs')} title="what waits for an answer or a decision of yours, a line each" />
        <Stat n={lines.flight} label="in flight" tone={lines.flight > 0 ? 'live' : undefined} onClick={() => jump('ops-flight')} title="what works now, a line each; a panel is one" />
        <Stat n={lines.planned} label="planned" onClick={() => jump('ops-planned')} title="tasks not yet started, scheduled work, and paused work" />
        <Stat n={lines.today} label="done today" onClick={() => jump('ops-done')} title="what ended since midnight, less what you marked reviewed; a panel is one line" />
        <Stat n={usd(spend.usd, 2)} label="spent today" tone="money" title="what today's model calls cost, from the ledger" />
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
      <Columns page="ops" level={asked ? 'open' : 'lists'} handle={grid} onFull={(id) => { if (id) setAt(id === 'beside' ? 'beside' : 'open') }}>
        <Col id="lists" name="What waits, works and comes next" grip={arr !== 'tall'}><div className="sf-scroll sf-stack">
          <div id="ops-needs" className="shrink-0 scroll-mt-2">
            <Panel help="simple.ops.needs" icon={<Inbox size={14} />} bodyClassName="p-1.5" title={counted('Needs you', lines.needs, lines.needs > 0)}>
              <Rows empty={ready ? 'Nothing waits for you.' : 'Reading the board…'}>
                {queue.map((i) => <ItemRow key={i.key} i={i} kind={kindOfRow(rowFor(rows, i.sessionId ?? ''), rows)} now={now} current={lit === i.key} onPick={pick} />)}
                {waiting.map((r) => { const w = waitingFacts(r, now); return <RowButton key={r.id} current={lit === r.id} onPick={() => pick(r.id)} kind={kindOfRow(r, rows)} state={<State stand="needs" />} title={w.title} sub={`${w.why} · ${w.age}`} /> })}
              </Rows>
            </Panel>
          </div>
          <div id="ops-flight" className="shrink-0 scroll-mt-2">
            <Panel help="simple.ops.flight" icon={<Loader size={14} />} bodyClassName="p-1.5" title={counted('In flight', lines.flight)}>
              <Rows empty={ready ? 'Nothing is running.' : 'Reading the board…'}>
                {live.map((g) => <PanelGroupView key={g.id} g={g} sel={lit} onPick={pick} />)}
                <Family rows={[...flight, ...work.loose]} all={rows} now={now} sel={lit} onPick={pick} />
              </Rows>
            </Panel>
          </div>
          <Planned key={`planned:${presses['ops-planned'] ?? 0}`} all={!!presses['ops-planned']} next={next} scheduled={cols.scheduled} paused={paused} rows={rows} now={now} sel={lit} onPick={pick} n={lines.planned} />
          {!apart && later}
        </div></Col>
        {apart && <Col id="later" name="Conversations and what finished" grip={arr === 'extra'}><div className="sf-scroll sf-stack">{later}</div></Col>}
        <Col id="open" name="What is open" grip={splits}>
          <Detail item={item} row={row} session={session} rows={rows} records={records} confirms={confirms} now={now} tab={splits ? 'talk' : paneAsked} onTab={splits ? undefined : (pane) => set({ pane })}
            note={noteOf(item?.key)} onNote={(n) => { if (item) putNote(item.key, n) }} onMenu={onMenu} onPick={pick} onBack={() => pick(null)} onHere={() => setAt('open')} marked={!!second && !beside} onKeep={arr === 'extra' && sel && sel !== besideId ? () => set({ beside: sel }) : undefined} />
        </Col>
        {splits && row && <Col id="details" name="Its details"><Panel help="simple.ops.details" title="Details" className="sf-fill" bodyClassName="sf-scroll" actions={<FullWidth id="details" />}><Details row={row} rows={rows} records={records} confirms={confirms} now={now} onMenu={onMenu} onPick={pick} onTalk={write} beside /></Panel></Col>}
        {second && <Col id="beside" name="Kept beside it">
          <Detail {...second} rows={rows} records={records} confirms={confirms} now={now} tab={besideTab} onTab={setBesideTab} note={noteOf(second.item?.key)} onNote={(n) => { if (second.item) putNote(second.item.key, n) }} onMenu={onMenu} onPick={pick} onClose={() => { setAt('open'); set({ beside: null }) }} onHere={() => setAt('beside')} marked={beside} />
        </Col>}
      </Columns>
      {keysOpen && <KeysHelp onClose={() => setKeysOpen(false)} />}
      {newTask && <NewTask home={row?.kind === 'conversation' ? row.sessionId ?? '' : ''} onClose={() => setNewTask(false)} onStarted={(id) => { setNewTask(false); pick(id) }} />}
      {menu?.kind === 'model' && menuSession && <ModelMenu session={menuSession} onClose={() => setMenu(null)} />}
      {menu?.kind === 'mode' && menuSession && <ModeMenu session={menuSession} onClose={() => setMenu(null)} />}
      <Toast />
    </Page>
  )
}

/** The button that marks finished work reviewed: the daemon's one clear, the same on every surface. */
function Reviewed({ r, groups }: { r: OpsRow; groups: Parameters<typeof reviewOf>[1] }) {
  const { act, on, busy } = useOpsAct()
  const c = reviewOf(r, groups)
  return c && <ActBtn verb="reviewed" on={on} tone="ok" busy={busy === `${r.id}:reviewed`} onClick={() => act('reviewed', `${r.id}:reviewed`, c.method, c.params)} title="v: it leaves every list, here, in the terminal and on Discord">Reviewed</ActBtn>
}

/** Rows grouped under what started them: two or more tasks of one conversation or task stand under its name (issue 156). */
function Family({ rows, all, now, sel, onPick }: { rows: readonly OpsRow[]; all: readonly OpsRow[]; now: number; sel: string | null; onPick: (id: string) => void }) {
  const row = (r: OpsRow) => <WorkRow key={r.id} r={r} all={rows} now={now} current={sel === r.id} onPick={onPick} />
  const parentOf = (r: OpsRow) => (r.kind === 'task' && r.parent ? rowFor(all, r.parent) : undefined)
  const kids = new Map<string, OpsRow[]>()
  for (const r of rows) { const p = parentOf(r); if (p) kids.set(p.id, [...(kids.get(p.id) ?? []), r]) }
  const listed = new Set(rows.map((r) => r.id))
  const under = (r: OpsRow) => { const p = parentOf(r); return p && (listed.has(p.id) || kids.get(p.id)!.length > 1) ? p : undefined }
  const told = new Set<string>()
  const draw = (r: OpsRow): ReactNode => {
    if (told.has(r.id)) return null
    told.add(r.id)
    const mine = kids.get(r.id)
    return mine ? <div key={r.id}>{row(r)}<div className="ml-4 border-l border-line pl-1" data-testid="family">{mine.map(draw)}</div></div> : row(r)
  }
  return (
    <>
      {rows.map((r) => {
        const p = under(r)
        if (!p) return draw(r)
        if (listed.has(p.id) || told.has(`under:${p.id}`)) return null
        told.add(`under:${p.id}`)
        return (
          <div key={`under:${p.id}`}>
            <button type="button" onClick={() => onPick(p.id)} className="simple-eyebrow block w-full truncate px-3 pb-1 pt-2 text-left hover:underline" title="what started them">{fullName(p)}</button>
            <div className="ml-4 border-l border-line pl-1" data-testid="family">{kids.get(p.id)!.map(draw)}</div>
          </div>
        )
      })}
    </>
  )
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

/** What is planned and has not started: the steps that come next, what is on the clock, and what is held. */
function Planned({ all, next, scheduled, paused, rows, now, sel, onPick, n }: { /** opened from its number: every line of it is drawn */ all: boolean; next: readonly OpsRow[]; scheduled: readonly OpsRow[]; paused: readonly OpsRow[]; rows: readonly OpsRow[]; now: number; sel: string | null; onPick: (id: string) => void; n: number }) {
  const [open, setOpen] = useState(all)
  const steps = open ? next : next.slice(0, SHORT)
  const after = (r: OpsRow): string => {
    const who = (r.carrier && rowFor(rows, r.carrier)) || (r.parent && rowFor(rows, r.parent)) || undefined
    const what = r.plan ? 'a plan' : 'a task'
    const line = who ? `${what} ${who.bucket === 'working' ? 'after' : 'under'} ${who.title}` : `${what} no one has taken yet`
    return [line, lifeWords(r, now)].filter(Boolean).join(' · ')
  }
  return (
    <div id="ops-planned" className="shrink-0 scroll-mt-2">
      <Panel help="simple.ops.planned" icon={<ListTodo size={14} />} bodyClassName="p-1.5"
        title={counted('Planned', n)}>
        {n === 0 && <div className="px-3 py-4 text-[12.5px] text-ink-faint">Nothing is planned beyond what is running.</div>}
        {next.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-2">Next tasks</div>}
        {steps.map((r) => <RowButton key={r.id} current={sel === r.id} onPick={() => onPick(r.id)} kind={kindOfRow(r, rows)} state={<State stand="open" />} title={r.title} sub={after(r)} />)}
        {next.length > SHORT && <button type="button" onClick={() => setOpen(!open)} className="w-full rounded-lg px-3 py-1.5 text-left text-[12px] text-live hover:underline">{open ? 'Show fewer' : `Show all ${next.length} tasks`}</button>}
        {scheduled.length > 0 && <div className="simple-eyebrow flex items-center gap-1.5 px-3 pb-1 pt-3"><CalendarClock size={11} aria-hidden /> On the clock</div>}
        {scheduled.map((r) => <WorkRow key={r.id} r={r} all={rows} now={now} current={sel === r.id} onPick={onPick} aged />)}
        {paused.length > 0 && <div className="simple-eyebrow px-3 pb-1 pt-3">Paused</div>}
        {paused.map((r) => <WorkRow key={r.id} r={r} all={rows} now={now} current={sel === r.id} onPick={onPick} aged />)}
      </Panel>
    </div>
  )
}

function RowButton({ current, onPick, kind, state, title, sub, badge }: { current: boolean; onPick: () => void; kind: Kind; /** how it stands, or what it asks: a circle and a word */ state: ReactNode; title: string; sub: string; badge?: ReactNode }) {
  return (
    <button type="button" onClick={onPick} aria-current={current ? 'true' : undefined} className="simple-row op-row" {...kindOf(kind)}>
      <KindTile kind={kind} />
      <span className="min-w-0 flex-1">
        <span className="simple-row-title op-title">{title}</span>
        <span className="simple-row-sub op-sub">{state}<span>{sub}</span></span>
      </span>
      {badge}
    </button>
  )
}

/** What an ask is, with its own mark: an approval, a question, a failure. */
const Asks = ({ i, word }: { i: QueueItem; word: string }) => { const Icon = ASK_ICON[i.kind]; return <span className="wk-st" style={{ color: `var(--color-${ITEM_LOOK[i.kind].tone})`, fontWeight: 550 }}><Icon size={13} aria-hidden /><span>{word}</span></span> }

/** A piece of work as one row: what it is, what it is doing now, and when it last changed. */
function WorkRow({ r, all, now, current, onPick, aged }: { r: OpsRow; /** every row: whether a task hangs under another */ all?: readonly OpsRow[]; now: number; current: boolean; onPick: (id: string) => void; /** say how old it is and when it last changed (the Planned box's rows) */ aged?: boolean }) {
  const f = cardFacts(r, now)
  const doing = f.told ? [f.told.outcome, f.told.left && `for you: ${f.told.left}`].filter(Boolean).join(' · ') : f.doing ?? f.waitsOn ?? f.outcome ?? f.progress
  const life = aged ? lifeWords(r, now) : undefined
  const by = r.started && othersRow(r) ? f.startedBy : undefined
  const sub = [doing, by, f.model && `◇ ${f.model}`, f.due ? `due ${f.due}` : life ? undefined : f.activity, life].filter(Boolean).join(' · ')
  return (
    <RowButton current={current} onPick={() => onPick(r.id)} kind={kindOfRow(r, all ?? NONE)} state={<State {...standOf(r)} />} title={f.title} sub={sub}
      badge={r.asks > 0 ? <span className="num mt-0.5 shrink-0 rounded-full bg-wait/15 px-1.5 text-[11px] font-medium text-wait" title={`${r.asks} ${r.asks === 1 ? 'ask waits' : 'asks wait'} on you`}>{r.asks}</span> : undefined} />
  )
}

/** Something that waits on the owner: what is asked, who asks, and for how long. */
function ItemRow({ i, kind, now, current, onPick }: { i: QueueItem; /** the kind of what asks */ kind: Kind; now: number; current: boolean; onPick: (key: string) => void }) {
  const f = itemFacts(i, now)
  const sub = i.kind === 'failure' ? `${f.age} · ${f.owner}` : `${f.owner} · waiting ${f.age}`
  return <RowButton current={current} onPick={() => onPick(i.key)} kind={kind} state={<Asks i={i} word={i.kind === 'failure' ? 'failed' : f.kind} />} title={f.title} sub={sub} />
}

/** The selected piece of work, whole: an ask with its answers, or a session to talk to and its details. */
function Detail({ item, row, session, rows, records, confirms, now, tab, onTab, note, onNote, onMenu, onPick, onBack, onKeep, onClose, onHere, marked }: {
  item?: QueueItem; row?: OpsRow; session?: SessionInfo; rows: readonly OpsRow[]; records: TaskListResult['records']; confirms: readonly ConfirmRequest[]; now: number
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
    <Panel help="simple.ops.session" className="sf-fill" title={<span className="op-head">{kind && <><b>{KINDS[kind].word}</b> </>}{title}</span>}
      icon={<>{onBack && <button type="button" className="sf-back" onClick={onBack} aria-label="Back to the lists"><ArrowLeft size={15} aria-hidden /></button>}{kind && <KindTile kind={kind} say={false} />}</>}
      actions={<>{tabs}{onKeep && <button type="button" className="sf-icon" onClick={onKeep} aria-label="Keep it beside the next one" title="Keep it beside the next one you open"><Columns2 size={14} aria-hidden /></button>}{onClose && <button type="button" className="sf-icon" onClick={onClose} aria-label="Close it" title="Close it"><X size={14} aria-hidden /></button>}<FullWidth id={onClose ? 'beside' : 'open'} /></>} bodyClassName="flex min-h-0 flex-col overflow-hidden">
      {!item && !row && !session && <Empty>Choose anything on the left to watch it and to guide it.</Empty>}
      {item && (
        <div className="shrink-0 border-b border-line p-3">
          <div className="simple-eyebrow mb-1">Needs you · {itemNames(item).owner}</div>
          <Answers i={item} whole note={note} onNote={onNote} past={null} />
        </div>
      )}
      {(item || row || session) && shown === 'talk' && sid && (
        <>
          {!item && mine.length > 0 && <div className="flex shrink-0 flex-col gap-2 border-b border-line p-3">{mine.map((c) => <ConfirmCard key={c.correlation_id} c={c} here />)}</div>}
          <div className="min-h-0 flex-1"><JoinPane key={sid} sessionId={sid} session={row?.session ?? session} onMenu={onMenu} /></div>
        </>
      )}
      {row && shown === 'details' && (
        <div className="min-h-0 flex-1 overflow-y-auto">
          <Details row={row} rows={rows} records={records} confirms={confirms} now={now} onMenu={onMenu} onPick={onPick} onTalk={() => onTab?.('talk')} />
        </div>
      )}
      {item && !sid && <div className="p-3 text-[12.5px] text-ink-faint">It belongs to no session: answering it is all there is to do.</div>}
    </Panel>
    </div>
  )
}

/** A row's facts, its controls and its record: the Operations page's own inspector. */
function Details({ row, rows, records, confirms, now, onMenu, onPick, onTalk, beside }: { row: OpsRow; /** its conversation stands beside this, so it is not drawn a second time */ beside?: boolean; rows: readonly OpsRow[]; records: TaskListResult['records']; confirms: readonly ConfirmRequest[]; now: number; onMenu: (kind: 'model' | 'mode', sid: string) => void; onPick: (id: string | null) => void; onTalk: () => void }) {
  return <Inspector sel={{ kind: 'row', row }} confirms={confirms} past={null} now={now} cx={{ records, rows, onMenu, onParent: (id) => onPick(id), onJoin: onTalk, joined: beside ? row.sessionId ?? null : null }} />
}

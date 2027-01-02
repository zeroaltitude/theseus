// The session deck: one session, down to its spans. The transcript streams live; the inspector shows each turn's
// flame chart, the context lineage, the spend, and the session's own ledger rows. Its charts follow the chart method
// (`lib/viz.ts`, theseus-hnof), each with its table view behind a chart and table toggle.
import { useDeferredValue, useEffect, useMemo, useRef, useState } from 'react'
import { Link, useParams, useNavigate, useSearchParams } from 'react-router'
import { useQueryClient } from '@tanstack/react-query'
import { AnimatePresence } from 'motion/react'
import { Tabs } from 'radix-ui'
import { ArrowDown, ArrowLeft, Brain, Coins, Copy, Gavel, GitBranch, Layers, OctagonX, Pause, Play, ScrollText, ShieldCheck, Timer, X } from 'lucide-react'
import type { CatalogList, CompilationInfo, ContextFileRef, ExecutionInfo, Health, LedgerEntry, SessionHistory, Span, Tightening } from '@protocol'
import { call, useRpc, usePush, useSessionWatch } from '@/lib/rpc'
import { providerCalls, turnRows, type ProviderCall, type TurnRow } from '@/lib/derive'
import { planningNow } from '@/lib/turns'
import { backTo, DAY_MS, NO_KINDS, useKindRows } from '@/lib/history'
import { deckReads, readsMore } from '@/lib/deckread'
import { turnsBefore } from '@/lib/sessionrows'
import { admitted, dropDraft, useDrafts } from '@/lib/drafts'
import { summarize } from '@/lib/summary'
import { noticesOf, scoresOf } from '@/lib/scores'
import { ago, cn, ms, pct, short, spentOf, stamp, tokens, us, usd, clock, windowWords } from '@/lib/format'
import { contextHref } from '@/lib/explorer'
import { cacheBy, pricing } from '@/lib/money'
import { ledgerKind, toneHex } from '@/lib/taxonomy'
import type { EChartsOption } from '@/lib/chart'
import { CATEGORICAL, MARK, TIP_FRAME, TONE_MARK, barRadius, baseAxis, niceScale, usdTick, valueAxis } from '@/lib/viz'
import { tip } from '@/lib/viztip'
import { useTableView } from '@/lib/chartview'
import { flatten, spanColor, timeByKind, type Flat } from '@/lib/spans'
import { useTick } from '@/lib/hooks'
import { judged, line, marksOf } from '@/lib/judgment'
import { useAsOf } from '@/lib/timemachine'
import { Echart } from '@/components/Echart'
import { Flame } from '@/components/Flame'
import { ChartTable, Legend, Swatch, TableToggle, TipArea, TipBody, TipTarget, type LegendItem } from '@/components/ChartPanel'
import { JsonView } from '@/components/JsonView'
import { Transcript } from '@/components/Transcript'
import { LabelledItems } from '@/components/ItemLabels'
import { liveOf, type LiveTurn } from '@/ops/live'
import { ConfirmCard, HELD_POST_TOOL } from '@/components/ConfirmCard'
import { CallInspector } from '@/components/CallInspector'
import { ModelInspector } from '@/components/ModelInspector'
import { SessionGraph } from '@/components/SessionGraph'
import { Composer } from '@/components/Composer'
import { Told } from '@/plan/Acts'
import { Toast } from '@/ops/Toast'
import { FilingOf } from '@/components/Filing'
import { TaskHeader } from '@/components/TaskHeader'
import { useWorkBoard } from '@/lib/workwatch'
import { named } from '@/lib/panel'
import { panelTabs, taskContext, viewOfTask } from '@/lib/taskpage'
import { RetireButton, SessionLinks, StateBadge } from '@/components/SessionLife'
import { ContextGrowth, TokenMix } from '@/components/instruments'
import { TOKEN_LEGEND, contextTable, tokenMixTable } from '@/components/instrumentTables'
import { MembershipsPanel, PendingNote } from '@/components/Memberships'
import { Col, Columns, FullWidth } from '@/simple/frame/Columns'
import { useFrame } from '@/simple/frame/useFrame'
import { SessionSide, useAround } from '@/simple/session/Side'
import { tabsOf, type TabId } from '@/simple/session/tabs'
import { KindWord } from '@/components/KindTile'
import type { Kind } from '@/lib/kinds'
import { PLACE } from '@/lib/places'
import { usePlaceName } from '@/ops/usePlaces'
import { AttentionPill, Btn, Empty, Field, LiveDot, Meter, Panel, Pill } from '@/components/ui'

type Rows = LedgerEntry[] | undefined

// `/session/new` is a draft deck (theseus-emqx): no session until the first message, which opens it and goes on in
// its own deck, so the cockpit's "New session" leaves no empty session behind.
export default function SessionDeckRoute() {
  const { id = '' } = useParams()
  return id === 'new' ? <DraftDeck /> : <SessionDeck id={id} />
}

function DraftDeck() {
  const nav = useNavigate()
  const [params] = useSearchParams()
  const label = params.get('label') ?? undefined
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="panel flex items-center gap-3 px-4 py-3">
        <button onClick={() => nav('/fleet')} className="rounded-md p-1 text-ink-faint hover:bg-white/5 hover:text-ink"><ArrowLeft size={16} /></button>
        <div>
          <h1 className="text-[17px] font-semibold text-ink">A new talk{label ? ` · ${label}` : ''}</h1>
          <div className="text-[11.5px] text-ink-faint">Nothing is opened yet: your first message starts it, and its page takes over.</div>
        </div>
      </div>
      <Panel help="deck.draft" title="draft" className="min-h-0 flex-1" bodyClassName="flex min-h-0 flex-col justify-end">
        <Composer sessionId="" busy={false} draft={{ label, onOpened: (sid) => nav(`/session/${sid}`, { replace: true }) }} />
      </Panel>
    </div>
  )
}

/** On a phone, which column is in sight. */
type Step = 'talk' | 'side' | 'about'

function SessionDeck({ id }: { id: string }) {
  const nav = useNavigate()
  const qc = useQueryClient()
  useSessionWatch(id)
  const [deckParams, setDeckParams] = useSearchParams()
  const reads = deckReads(deckParams, useAsOf((x) => x.t) !== null)
  // The pushes below read it again at each change; the poll is for a change that was not pushed.
  const { data: hist, isLoading } = useRpc<SessionHistory>('session.history', { session_id: id, n: reads }, 10_000, { placeholderData: (was: SessionHistory | undefined) => (was?.session.session_id === id ? was : undefined) })
  const more = readsMore(reads, hist?.nodes.length ?? 0)
  const partial = (hist?.nodes.length ?? 0) >= reads
  const { data: el } = useRpc<{ executions: ExecutionInfo[] }>('execution.list', undefined, 3000)
  const { data: comps } = useRpc<{ compilations: CompilationInfo[] }>('compilation.list', { session_id: id, n: 50 }, 10_000)
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  // The time machine's moment (null while live): the transcript is the nodes written by then, and the spans, calls, and
  // ledger rows beside it stop there too. Each is filtered once per moment, so a scrub redraws only what changed.
  const asOf = useDeferredValue(useAsOf((x) => x.t))
  // The session's newest rows, followed; for a moment of the past, back to the day before it.
  const own = useKindRows(NO_KINDS, asOf === null ? 0 : backTo(asOf) + DAY_MS, 1000, id)
  const ledgerRows = own.whole || own.rows.length ? own.rows : undefined
  const rows = useMemo(() => (asOf === null ? ledgerRows : ledgerRows?.filter((r) => r.at_unix_ms <= asOf)), [ledgerRows, asOf])
  const nodes = useMemo(() => (asOf === null ? hist?.nodes : hist?.nodes.filter((n) => n.at_unix_ms <= asOf)), [hist, asOf])

  const older = turnsBefore(useMemo(() => turnRows(ledgerRows), [ledgerRows]), hist?.session.turns ?? 0, own.whole)
  const turns = useMemo(() => turnRows(rows).map((t, i) => ({ ...t, n: older + i + 1 })), [rows, older])
  const turnMap = useMemo(() => new Map(turns.map((t) => [t.turn_id, t])), [turns])
  // `?turn=` (from the Ship's bench, theseus-hnof): the transcript opens at that turn, outlined once.
  const turnLink = deckParams.get('turn')
  const turnShown = useRef<string | null>(null)
  useEffect(() => {
    if (!turnLink || !hist || turnShown.current === turnLink) return
    const t = window.setTimeout(() => {
      const el = document.querySelector<HTMLElement>(`[data-turn="${CSS.escape(turnLink)}"]`)
      if (!el) return
      turnShown.current = turnLink
      el.scrollIntoView({ block: 'start' })
      el.dataset.linked = '1'
    }, 250)
    return () => window.clearTimeout(t)
  }, [turnLink, hist])
  const traces = useMemo(() => {
    const m = new Map<string, Span>()
    for (const r of rows ?? []) if (r.kind === 'turn.trace' && r.turn_id) m.set(r.turn_id, r.data as Span)
    return m
  }, [rows])
  const calls = useMemo(() => providerCalls(rows), [rows])
  const events = usePush((s) => s.events)
  const liveNow: LiveTurn | null = useMemo(() => liveOf(events, id), [events, id])
  const live = asOf === null ? liveNow : null
  // What was sent from here and is not written yet; a draft goes once its user node is in the history.
  const allDrafts = useDrafts((x) => x.drafts)
  const drafts = useMemo(() => allDrafts.filter((d) => d.session === id), [allDrafts, id])
  useEffect(() => {
    for (const d of admitted(drafts, hist?.nodes ?? [])) dropDraft(d.id)
  }, [drafts, hist])

  // A written node or an ended turn means the transcript changed: read it again now, not at the next poll.
  const lastEvent = events[events.length - 1]
  useEffect(() => {
    if (!lastEvent) return
    if (['node.written', 'turn.ended', 'tool.ended', 'confirm.requested', 'confirm.resolved'].includes(lastEvent.method)) {
      qc.invalidateQueries({ queryKey: ['session.history'] })
    }
  }, [lastEvent, qc])

  // The calls waiting for the operator (the held posts are the boundaries', not this deck's), and the tools that ask first now.
  const asks = useMemo(() => (hist?.pending_confirms ?? []).filter((c) => c.tool !== HELD_POST_TOOL), [hist])
  const asking = useMemo(() => new Set(asks.map((c) => c.correlation_id)), [asks])
  const tightened = useMemo(() => new Map<string, Tightening>((health?.tightenings ?? []).map((t) => [t.tool, t])), [health])
  // Each notified call's score (M5 step 24): its push as it lands, its judgment's row once written.
  const scores = useMemo(() => scoresOf(rows, events), [rows, events])
  // Jev's live notices after open calls (step 24's notices): its push as it lands, its row once written.
  const noticed = useMemo(() => noticesOf(rows, events), [rows, events])

  const s = hist?.session
  // A task's page (theseus-jm46q): its work view from the board, and the conversation it returns to.
  const board = useWorkBoard().board
  const taskView = viewOfTask(board.views, id)
  // A panel role's page shows every role's tab (issue 148).
  const tabs = taskView ? panelTabs(board.views, taskView) : []
  const task = s ? taskContext(s, taskView) : null
  const { data: parentHist } = useRpc<SessionHistory>('session.history', { session_id: task?.parent ?? '', n: 1 }, 30_000, { enabled: !!task })
  const under = usePlaceName(parentHist?.session)
  const exec = el?.executions.find((e) => e.execution_id === s?.execution_id) ?? el?.executions.find((e) => e.session_id === id)

  // The columns (GitHub issue 158): what is around it, the conversation, how it ran, and on a wide screen what it holds
  // beside that, so two of the five tabs are open at once and never the same one twice.
  const near = useAround(id)
  const around = near?.empty ? null : near
  const arr = useFrame((f) => f.arr)
  const [step, setStep] = useState<Step>('talk')
  const two = arr === 'extra' || (arr === 'wide' && !around)
  const [tab1, tab2] = tabsOf(deckParams.get('tab'), deckParams.get('tab2'))

  if (!s || !hist || !nodes) return <Panel help={false} title="Its page" bodyClassName="h-64"><Empty>{isLoading ? 'Reading…' : `Nothing is kept under ${short(id)}`}</Empty></Panel>

  const inspected = { turns, traces, comps: comps?.compilations ?? [], rows, calls, session: s, nodes, whole: own.whole, past: asOf !== null }
  return (
    <div data-step={step} className="flex h-full min-h-0 flex-col gap-[var(--gap)]">
      {task && <TaskHeader s={s} task={task} view={taskView} place={under} parentTitle={parentHist?.session.title || parentHist?.session.label || undefined} lastTurn={turns[turns.length - 1]?.turn_id} tabs={tabs} />}
      <Header s={s} exec={exec} kind={s.kind === 'task' ? near?.kind ?? 'run' : 'conversation'} onBack={() => nav('/fleet')} />
      {asOf !== null && <div className="num px-1 text-[11.5px] text-wait">as of {clock(asOf)}: the transcript and the rows beside it stop here; the header and the box are as of now</div>}
      <div role="tablist" aria-label="What to show of it" className={cn('sf-steps', around && 'has-side')}>
        {([['talk', 'Talk'], ...(around ? [['side', around.panel ? 'Panel' : 'Tasks']] : []), ['about', 'Facts']] as Array<[Step, string]>).map(([k, w]) => <button key={k} type="button" role="tab" aria-selected={step === k || (k === 'about' && step === 'talk' && arr === 'compact')} data-step={k} className="simple-tab" onClick={() => setStep(k)}>{w}</button>)}
      </div>
      <Columns page="session" level={around || step !== 'side' ? step : 'talk'} className={around ? 'has-side' : undefined}>
        {around && <Col id="side" name="What is around it" grip={arr === 'wide' || arr === 'extra'}><SessionSide id={id} around={around} talk={s.kind === 'conversation'} /></Col>}
        <Col id="talk" name="The conversation" grip={arr === 'wide' || arr === 'extra' || arr === 'compact'}>
          <Panel help="deck.transcript" title={<>transcript · {partial && asOf === null ? 'the newest ' : ''}{nodes.length}{asOf !== null && nodes.length !== hist.nodes.length ? ` of ${hist.nodes.length}` : ''} nodes</>} icon={<ScrollText size={13} />} className="sf-fill sf-talk"
            bodyClassName="min-h-0"
            actions={<>{live && <span className="flex items-center gap-1.5 text-[11px] text-live"><LiveDot size={5} /> {live.text ? 'streaming' : live.thinking ? 'thinking' : 'turn running'}</span>}<FullWidth id="talk" /></>}>
            <div className="flex h-full min-h-0 flex-col">
              <div className="relative min-h-0 flex-1">
                <Follow deps={[nodes.length, live?.text, drafts.length]}>
                  {more && <div className="pb-2 text-center"><button type="button" className="text-[11.5px] text-live hover:underline" onClick={() => setDeckParams((q) => { q.set('n', String(more)); return q }, { replace: true })}>Show earlier messages</button></div>}
                  <Transcript partial={partial} nodes={nodes} cites={hist.cites} planning={planningNow(hist.planning, asOf)} turns={turnMap} live={live} asking={asking} tightened={tightened} scores={scores} noticed={noticed} drafts={asOf === null ? drafts : undefined} />
                  {!nodes.length && !live && !drafts.length && <Empty>{asOf !== null && partial ? `What was said by then is older than the newest ${reads} messages, which is as far as this page reads.` : s.turns > 0 ? `Its ${s.turns} turn${s.turns === 1 ? '' : 's'} ran before Theseus kept what was said (conversation content is stored from M3 on). Only their numbers survive: timings, tokens, and any error are in its ledger rows.` : 'Nothing was said here yet.'}</Empty>}
                </Follow>
              </div>
              {asOf === null && asks.length > 0 && (
                <div className="max-h-[45%] shrink-0 overflow-auto border-t border-wait/30 bg-wait/[0.03] p-2.5">
                  <div className="panel-title mb-2 flex items-center gap-1.5 text-wait"><ShieldCheck size={12} /> waiting for you · {asks.length}</div>
                  <AnimatePresence initial={false}>{asks.map((c) => <ConfirmCard key={c.correlation_id} c={c} here />)}</AnimatePresence>
                </div>
              )}
              {asOf === null && <Told session={id} since={nodes.findLast((n) => n.kind === 'user_message')?.at_unix_ms ?? nodes[0]?.at_unix_ms ?? Infinity} />}
              {asOf === null && <Composer sessionId={id} session={hist?.session} task={task} busy={!!live || exec?.state === 'running' || exec?.state === 'queued'} />}
            </div>
          </Panel>
        </Col>
        <Col id="about" name="How it ran" grip={two}><Inspector param="tab" tab={tab1} not={two ? tab2 : undefined} {...inspected} /></Col>
        {two && <Col id="more" name="What it holds"><Inspector param="tab2" tab={tab2} not={tab1} {...inspected} /></Col>}
      </Columns>
      <CallInspector sessionId={id} />
      <ModelInspector sessionId={id} />
      <Toast />
    </div>
  )
}

/** A scroller that opens at the newest content and follows it while you are near the bottom; scroll up to read,
 *  and a button brings you back. */
function Follow({ children, deps }: { children: React.ReactNode; deps: unknown[] }) {
  const el = useRef<HTMLDivElement>(null)
  const [away, setAway] = useState(false)
  const near = useRef(true)
  const onScroll = () => {
    const e = el.current
    if (!e) return
    near.current = e.scrollHeight - e.scrollTop - e.clientHeight < 260
    setAway(!near.current)
  }
  useEffect(() => {
    const e = el.current
    if (e && near.current) e.scrollTop = e.scrollHeight
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps)
  return (
    <>
      <div ref={el} onScroll={onScroll} className="h-full overflow-auto">{children}</div>
      {away && (
        <button onClick={() => { const e = el.current; if (e) { e.scrollTo({ top: e.scrollHeight, behavior: 'smooth' }); near.current = true; setAway(false) } }}
          className="absolute bottom-3 right-4 flex items-center gap-1 rounded-full bg-live/15 px-3 py-1.5 text-[11.5px] font-medium text-live shadow-lg ring-1 ring-live/40 backdrop-blur">
          <ArrowDown size={13} /> latest
        </button>
      )}
    </>
  )
}

function Header({ s, exec, kind, onBack }: { kind: Kind; s: SessionHistory['session']; exec?: ExecutionInfo; onBack: () => void }) {
  const now = useTick(5000)
  const [busy, setBusy] = useState<string | null>(null)
  const act = async (label: string, method: string, params: unknown, ask?: string) => {
    if (!window.confirm(ask ?? `${label} ${short(s.session_id)}?`)) return
    setBusy(label)
    try { await call(method, params) } catch (e: any) { window.alert(e?.message ?? String(e)) } finally { setBusy(null) }
  }
  const b = exec?.budget
  const u = s.usage
  const place = usePlaceName(s)
  const name = named({ title: place || s.title || s.label || 'untitled' })
  return (
    <div className="panel sf-shead relative z-20 flex flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
      <button onClick={onBack} className="rounded-md p-1 text-ink-faint hover:bg-white/5 hover:text-ink"><ArrowLeft size={16} /></button>
      <div className="min-w-0">
        <div className="flex items-center gap-2 max-sm:flex-wrap [&>.kind-word]:whitespace-nowrap">
          <KindWord kind={kind} word={place ? PLACE : kind === 'conversation' ? 'Talk' : kind === 'run' ? 'Task' : undefined} />
          <h1 className="truncate text-[17px] font-semibold text-ink">{name.lead}</h1>
          {name.panel && <span className="kind-word">in the panel {name.panel}</span>}
          <AttentionPill a={s.attention} state={s.execution_state} />
          <StateBadge state={s.state} retired={s.retired} />
        </div>
        {!place && s.title_was?.length ? <div className="truncate text-[11px] text-ink-faint" title={s.title_was.join(' · ')}>was: {s.title_was.join(' · ')}</div> : null}
        <SessionLinks by={s.superseded_by} replaces={s.supersedes} />
        {s.kind === 'conversation' && <FilingOf sessionId={s.session_id} className="mt-1.5" label="New work from here goes to" />}
        <LabelledItems session={s.session_id} />
        <div className="num mt-0.5 flex flex-wrap gap-x-3 text-[11px] text-ink-faint">
          <button onClick={() => navigator.clipboard?.writeText(s.session_id)} className="inline-flex items-center gap-1 hover:text-ink"><Copy size={10} />{s.session_id}</button>
          {s.label && <span>{s.label}</span>}
          <span>{s.profile ?? 'default'} · {s.model ?? '—'}</span>
          <span>opened {stamp(s.created_at_unix_ms)}</span>
          <span>active {ago(s.last_active_ms, now)}</span>
          {s.kind !== 'task' && s.parent_session_id && <span>from {short(s.parent_session_id)}</span>}
        </div>
      </div>
      <div className="flex gap-6">
        <Stat label="turns" value={String(s.turns)} />
        <Stat label="tool calls" value={String(s.tool_calls ?? 0)} />
        <Stat label="tokens in" value={tokens(u.input_tokens + u.cache_read_input_tokens + u.cache_creation_input_tokens)} />
        <Stat label="cache read" value={tokens(u.cache_read_input_tokens)} tone="think" />
        <Stat label="out" value={tokens(u.output_tokens)} />
        {/* A conversation's last 24 hours and its limit's window, in place of its lifetime total (issue 75). */}
        {b?.recent
          ? <>
              <Stat label="24 h" value={usd(b.recent.day_usd)} tone="money" />
              <Stat label={windowWords(b.recent.window_hours)} value={usd(b.recent.window_usd)} tone="money" />
            </>
          : <Stat label="cost" value={usd(s.cost_usd)} tone="money" />}
      </div>
      {b && (
        <div className="w-56">
          <div className="mb-1 flex justify-between text-[11px]">
            <span className="text-ink-faint">{b.recent ? `budget · ${windowWords(b.recent.window_hours)}` : 'budget'}</span>
            <span className="num text-ink">{spentOf(b.recent ? b.recent.window_usd : b.spent_usd, b.limit_usd, ' / ')}</span>
          </div>
          {b.limit_usd > 0 && <Meter value={(b.recent ? b.recent.window_usd : b.spent_usd) + b.reserved_usd} max={b.limit_usd} tone={b.available_usd > b.limit_usd * 0.2 ? 'ok' : b.available_usd > 0 ? 'wait' : 'fault'} />}
          <div className="num mt-1 text-[10px] text-ink-faint">reserved {usd(b.reserved_usd)} · held {usd(b.held_unknown_usd)}{b.limit_usd > 0 && <> · {usd(b.available_usd)} left</>}</div>
        </div>
      )}
      <div className="ml-auto flex items-center gap-2">
        {/* A place only gets quiet; one put away before can still be brought back. */}
        {s.kind === 'conversation' && (!place || s.state === 'retired') && <RetireButton sessionId={s.session_id} state={s.state} retired={s.retired} />}
        <PendingNote sessionId={s.session_id} />
        {exec && ['running', 'queued'].includes(exec.state) &&
          <Btn tone="wait" title="Halt the running turn; nothing else ends" onClick={() => act('Stop', 'execution.stop', { execution_id: exec.execution_id })} busy={busy === 'Stop'}><Pause size={13} /> Stop</Btn>}
        {exec && ['running', 'queued', 'waiting'].includes(exec.state) &&
          <Btn tone="fault" title="End this execution" onClick={() => act('Cancel', 'execution.cancel', { execution_id: exec.execution_id })} busy={busy === 'Cancel'}><OctagonX size={13} /> Cancel</Btn>}
      </div>
    </div>
  )
}

function Stat({ label, value, tone }: { label: string; value: string; tone?: keyof typeof toneHex }) {
  return (
    <div>
      <div className="text-[10px] font-semibold uppercase tracking-wider text-ink-faint">{label}</div>
      <div className="num text-[15px] font-semibold" style={{ color: tone ? toneHex[tone] : undefined }}>{value}</div>
    </div>
  )
}

const TABS = [
  { v: 'timeline', label: 'Timeline', icon: Timer },
  { v: 'context', label: 'Context', icon: Brain },
  { v: 'spend', label: 'Spend', icon: Coins },
  { v: 'graph', label: 'Graph', icon: GitBranch },
  { v: 'ledger', label: 'Ledger', icon: ScrollText },
] as const

/** The session's numbers, as tabs. Where two stand side by side each has its own query, and a tab open in one is not
 *  offered in the other. */
function Inspector({ param, tab, not, turns, traces, comps, rows, calls, session, nodes, whole, past }: {
  param: 'tab' | 'tab2'; tab: TabId; not?: TabId
  turns: TurnRow[]; traces: Map<string, Span>; comps: CompilationInfo[]; rows: Rows; calls: ProviderCall[]; session: SessionHistory['session']; nodes: SessionHistory['nodes']
  /** The rows are every one of the session's; and a moment of the past is shown. */
  whole: boolean; past: boolean
}) {
  const [, setParams] = useSearchParams()
  return (
    <Tabs.Root value={tab} onValueChange={(v) => setParams((p) => { p.set(param, v); return p }, { replace: true })} className="panel sf-fill flex min-h-0 flex-col">
      <Tabs.List className="flex items-center gap-1 overflow-x-auto border-b border-line px-2 pt-1.5 [scrollbar-width:none]">
        {TABS.filter((t) => t.v !== not).map((t) => (
          <Tabs.Trigger key={t.v} value={t.v}
            className="flex items-center gap-1.5 rounded-t-md px-3 py-1.5 text-[12px] font-medium text-ink-faint transition-colors hover:text-ink data-[state=active]:bg-live/10 data-[state=active]:text-live">
            <t.icon size={13} /> {t.label}
          </Tabs.Trigger>
        ))}
        <span className="ml-auto pb-1"><FullWidth id={param === 'tab' ? 'about' : 'more'} /></span>
      </Tabs.List>
      <Tabs.Content value="timeline" className="min-h-0 flex-1"><TimelineTab turns={turns} traces={traces} rows={rows} /></Tabs.Content>
      <Tabs.Content value="context" className="min-h-0 flex-1 overflow-auto"><ContextTab comps={comps} rows={rows} session={session} /></Tabs.Content>
      <Tabs.Content value="spend" className="min-h-0 flex-1 overflow-auto"><SpendTab turns={turns} calls={calls} spent={whole || past ? undefined : session.cost_usd} whole={whole} /></Tabs.Content>
      <Tabs.Content value="graph" className="min-h-0 flex-1"><SessionGraph nodes={nodes} turns={turns} /></Tabs.Content>
      <Tabs.Content value="ledger" className="min-h-0 flex-1"><LedgerTab rows={rows} /></Tabs.Content>
    </Tabs.Root>
  )
}

interface PickedSpan { name: string; kind: string; start: number; end: number; attrs: unknown }

/** Replay a turn on its own clock: a cursor in µs that you scrub, or play at 1×, 4×, or 16×. */
function useReplay(trace: Span | null | undefined) {
  const end = trace?.end_us ?? 0
  const [t, setT] = useState<number | null>(null)
  const [playing, setPlaying] = useState(false)
  const [speed, setSpeed] = useState<1 | 4 | 16>(4)
  useEffect(() => {
    if (!playing) return
    let raf = 0
    let last = performance.now()
    const step = (now: number) => {
      const dt = (now - last) * 1000 * speed
      last = now
      setT((cur) => {
        const next = (cur ?? 0) + dt
        if (next >= end) { setPlaying(false); return end }
        return next
      })
      raf = requestAnimationFrame(step)
    }
    raf = requestAnimationFrame(step)
    return () => cancelAnimationFrame(raf)
  }, [playing, speed, end])
  return {
    t, end, playing, speed, setSpeed,
    play: () => { if (t == null || t >= end) setT(0); setPlaying(true) },
    pause: () => setPlaying(false),
    seek: (v: number) => { setPlaying(false); setT(v) },
    stop: () => { setPlaying(false); setT(null) },
  }
}

function ReplayBar({ replay }: { replay: ReturnType<typeof useReplay> }) {
  if (!replay.end) return null
  return (
    <div className="flex items-center gap-2 border-b border-line px-3 py-1.5">
      <button onClick={replay.playing ? replay.pause : replay.play} title={replay.playing ? 'pause' : 'replay this turn'}
        className="grid h-6 w-6 place-items-center rounded-md bg-live/10 text-live ring-1 ring-live/30 hover:bg-live/20">
        {replay.playing ? <Pause size={12} /> : <Play size={12} />}
      </button>
      <input type="range" min={0} max={replay.end} step={Math.max(1, Math.round(replay.end / 1000))} value={replay.t ?? 0}
        onChange={(e) => replay.seek(Number(e.target.value))} className="h-1 flex-1 cursor-pointer accent-[#22d3ee]" />
      <span className="num w-28 text-right text-[11px] text-ink-dim">{replay.t != null ? `${ms(replay.t / 1000)} / ${ms(replay.end / 1000)}` : `replay · ${ms(replay.end / 1000)}`}</span>
      {([1, 4, 16] as const).map((s) => (
        <button key={s} onClick={() => replay.setSpeed(s)} className={cn('num rounded px-1.5 py-0.5 text-[10px]', replay.speed === s ? 'bg-live/15 text-live' : 'text-ink-faint hover:text-ink')}>{s}×</button>
      ))}
      {replay.t != null && <button onClick={replay.stop} className="text-[10.5px] text-ink-faint hover:text-ink">done</button>}
    </div>
  )
}

/** What was happening at instant t of a turn: the spans open then (outermost first), and the marks already past. */
function AtInstant({ trace, t }: { trace: Span | null | undefined; t: number }) {
  const flat = useMemo(() => (trace ? flatten(trace) : []), [trace])
  const open = flat.filter((f) => f.kind !== 'mark' && f.start <= t && t < f.end).sort((a, b) => a.depth - b.depth)
  const marks = flat.filter((f) => f.kind === 'mark' && f.start <= t)
  const done = flat.filter((f) => f.kind !== 'mark' && f.end <= t && f.depth >= 2).length
  return (
    <div className="flex flex-col gap-1">
      <div className="panel-title">at {ms(t / 1000)}</div>
      {open.length === 0 && <div className="text-[12px] text-ink-faint">between spans</div>}
      {open.map((f, i) => (
        <div key={`${f.name}-${f.start}`} className="num flex items-baseline gap-2 text-[12px]" style={{ paddingLeft: i * 12 }}>
          <span className="text-ink">{f.name}</span><span className="text-ink-faint">{f.kind}</span>
          <span className="ml-auto text-live">{ms((t - f.start) / 1000)} in</span>
          <span className="text-ink-faint">of {ms((f.end - f.start) / 1000)}</span>
        </div>
      ))}
      <div className="num mt-1 text-[11px] text-ink-faint">
        {done} spans finished{marks.length ? ` · ${marks.map((m) => `${m.name} at ${ms(m.start / 1000)}`).join(' · ')}` : ''}
      </div>
    </div>
  )
}

function TimelineTab({ turns, traces, rows }: { turns: TurnRow[]; traces: Map<string, Span>; rows: Rows }) {
  const { id: sid = '' } = useParams()
  const withTrace = turns.filter((t) => traces.has(t.turn_id))
  const [pick, setPick] = useState<string | null>(null)
  const [span, setSpan] = useState<PickedSpan | null>(null)
  const turnId = pick ?? withTrace[withTrace.length - 1]?.turn_id ?? null
  const trace = turnId ? traces.get(turnId) : null
  const replay = useReplay(trace)
  const flat = useMemo(() => (trace ? flatten(trace) : []), [trace])
  // Where the time went, by kind of span: the leaf-ish spans only (a `tools` span holds calls that ran together, so its
  // calls count, not it), as the Observatory's trace summary said.
  const byKind = useMemo(() => timeByKind(flat), [flat])
  const [tableOn] = useTableView('flame')
  if (!withTrace.length) return <Empty>no turn traces in its rows</Empty>
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div data-slides="" className="flex gap-1 overflow-x-auto border-b border-line px-2 py-1.5">
        {withTrace.map((t) => (
          <button key={t.turn_id} onClick={() => { setPick(t.turn_id); setSpan(null); replay.stop() }} title={t.failed ? 'this turn failed' : undefined}
            className={cn('num shrink-0 rounded-md px-2 py-1 text-left text-[10.5px] ring-1 ring-inset transition-colors',
              t.turn_id === turnId ? 'bg-live/10 text-live ring-live/30' : 'text-ink-faint ring-line hover:text-ink')}>
            <div>turn {t.n} · {clock(t.start)}</div>
            <div className="flex items-center gap-1">
              {t.failed && <><X size={10} style={{ color: TONE_MARK.fault }} aria-hidden /><span className="text-ink">failed</span> ·</>}
              {ms(t.elapsed_ms)} · {usd(t.cost)}
            </div>
          </button>
        ))}
      </div>
      <ReplayBar replay={replay} />
      {turnId && <div className="flex items-center gap-2 border-b border-line px-3 py-1"><Link to={`/session/${sid}/turn/${turnId}`} className="rounded px-2 py-0.5 text-[11.5px] text-live ring-1 ring-inset ring-live/30 hover:bg-live/10">Inspect this turn</Link><span className="text-[11px] text-ink-faint">every loop's request and thinking, each tool call, the flame graph whole</span></div>}
      <Judgments trace={trace} rows={rows} />
      {trace && (
        <div className="flex items-start gap-3 border-b border-line px-3 py-1.5">
          <TimeBar trace={trace} byKind={byKind} />
          <TableToggle id="flame" />
        </div>
      )}
      <div className="min-h-0 flex-1 p-2">
        {tableOn
          ? <div className="h-full overflow-auto"><ChartTable {...spansTable(flat)} /></div>
          : <Flame trace={trace} onPick={setSpan} cursor={replay.t} />}
      </div>
      <div className={cn('shrink-0 overflow-auto border-t border-line p-2', replay.t != null || span ? 'h-44' : 'h-9')}>
        {replay.t != null ? <AtInstant trace={trace} t={replay.t} /> : span ? (
          <>
            <div className="mb-1 flex items-baseline gap-2 text-[12px]">
              <span className="font-semibold text-ink">{span.name}</span><span className="text-ink-faint">{span.kind}</span>
              <span className="num ml-auto text-live">{ms((span.end - span.start) / 1000)}</span>
            </div>
            <JsonView value={span.attrs ?? {}} maxHeight="120px" />
          </>
        ) : <p className="text-center text-[12px] leading-5 text-ink-faint">Press a span for its attributes</p>}
      </div>
    </div>
  )
}

/** Where the turn's time went, as one bar of its kinds' shares (each kind in the flame's colour, a 2 px gap between them)
 *  over their names and times, which are the key and the direct labels at once; a kind's time on hover and focus. */
function TimeBar({ trace, byKind }: { trace: Span; byKind: [string, number][] }) {
  const total = (trace.end_us ?? trace.start_us) - trace.start_us
  const sum = byKind.reduce((a, [, u]) => a + u, 0)
  return (
    <TipArea className="min-w-0 flex-1" >
      <div className="num flex items-baseline gap-1.5 text-[11px] text-ink-faint" title="where the turn's time went, by kind of span">
        <span className="font-semibold text-ink">{ms(total / 1000)}</span> the turn · its spans by kind:
      </div>
      {sum > 0 && (
        <div className="mt-1 flex h-2.5 w-full gap-[2px]" role="group" aria-label="where the turn's time went, by kind of span">
          {byKind.map(([k, u], i) => (
            <TipTarget key={k} label={`${k}: ${ms(u / 1000)}`} className="viz-mark h-full min-w-[2px]"
              style={{ flex: `${(u / sum) * 1000} 1 0`, background: spanColor(k), borderRadius: i === byKind.length - 1 ? '0 3px 3px 0' : 0 }}
              tip={<TipBody rows={[{ value: ms(u / 1000), label: `${k} spans`, color: spanColor(k), mark: 'rect' }]} foot={`${pct(u / sum, 1)} of the spans' time`} />} />
          ))}
        </div>
      )}
      <div className="num mt-1 flex flex-wrap gap-x-3 gap-y-0.5 text-[11px] text-ink-dim">
        {byKind.map(([k, u]) => <span key={k} className="flex items-center gap-1"><Swatch color={spanColor(k)} />{k} <span className="text-ink">{ms(u / 1000)}</span></span>)}
      </div>
    </TipArea>
  )
}

/** Every span of the turn, as the flame chart's table view: indented by depth, its kind, where it starts and ends on the
 *  turn's clock, and how long it took. */
function spansTable(flat: Flat[]) {
  type R = Flat & { i: number }
  return {
    caption: 'every span of the turn, in order, indented by depth', rows: flat.map((f, i) => ({ ...f, i })), rowKey: (r: R) => String(r.i),
    columns: [
      { key: 'name', label: 'span', cell: (r: R) => <span style={{ paddingLeft: r.depth * 12 }}>{r.name}</span>, title: (r: R) => r.name },
      { key: 'kind', label: 'kind', cell: (r: R) => r.kind },
      { key: 'from', label: 'from', num: true, cell: (r: R) => us(r.start) },
      { key: 'to', label: 'to', num: true, cell: (r: R) => us(r.end) },
      { key: 'took', label: 'took', num: true, cell: (r: R) => (r.kind === 'mark' ? 'an instant' : us(r.end - r.start)) },
    ],
  }
}

/** Each judgment the turn dispatched, beside the loop it judged (M5 23b): its mark in the trace, and what its row says
 *  once the judge's frame has landed. */
function Judgments({ trace, rows }: { trace: Span | null | undefined; rows: Rows }) {
  const nav = useNavigate()
  const marks = useMemo(() => marksOf(trace), [trace])
  const byId = useMemo(() => {
    const m = new Map<string, LedgerEntry>()
    for (const r of rows ?? []) if (r.kind === 'judge.call') m.set(String((r.data as Record<string, unknown>)?.id ?? ''), r)
    return m
  }, [rows])
  if (!marks.length) return null
  return (
    <div className="num flex flex-wrap gap-x-4 gap-y-0.5 border-b border-line px-3 py-1 text-[11px]">
      {marks.map((m) => {
        const r = byId.get(m.judgment)
        const j = r ? judged(r) : null
        return (
          <button key={m.judgment} onClick={() => nav(`/judgment?id=${m.judgment}`)} title={`${m.pack} at ${m.point} · ${m.judgment}`}
            className={cn('text-left hover:text-live', !j ? 'text-ink-faint' : j.disagrees ? 'text-wait' : j.outcome === 'answered' ? 'text-ink' : 'text-ink-faint')}>
            <Gavel size={11} className="mr-1 inline" />
            {m.loop !== null ? `loop ${m.loop + 1} · ` : ''}{j ? line(j) : `Jev (${m.mode}): ${m.pack} judging…`}
          </button>
        )
      })}
    </div>
  )
}

/** The compilation whose manifest is open lives in the address, under `?comp=` (theseus-gi8o2): the model-call
 *  drawer's "its manifest, in the Context tab" link names one, and it is a place worth sending someone to, so it
 *  survives a reload and can be pasted. The row scrolls itself into view when the address names it, because a long
 *  lineage puts it well below the fold. */
function ContextTab({ comps, rows, session }: { comps: CompilationInfo[]; rows: Rows; session: SessionHistory['session'] }) {
  const [params, setParams] = useSearchParams()
  const open = params.get('comp')
  const setOpen = (id: string | null) =>
    setParams((p) => { if (id) p.set('comp', id); else p.delete('comp'); return p }, { replace: true })
  const asked = useRef<HTMLDivElement | null>(null)
  useEffect(() => { asked.current?.scrollIntoView({ block: 'center', behavior: 'smooth' }) }, [open])
  const [contextTableOn] = useTableView('deckcontext')
  return (
    <div className="flex flex-col gap-3 p-3">
      <div className="-mb-2 flex items-center"><div className="panel-title">prompt size at each compile</div><span className="ml-auto"><TableToggle id="deckcontext" /></span></div>
      <div className="h-48">{contextTableOn ? <div className="h-full overflow-auto"><ChartTable {...contextTable(rows, () => 'this one')} /></div> : <ContextGrowth rows={rows} sessions={[session]} />}</div>
      <Link to={contextHref(session.session_id)} className="brass-button self-start" title="the context explorer: the request's parts with token counts, and why each note was recalled">what its turns see, part by part</Link>
      <MembershipsPanel sessionId={session.session_id} />
      <CompileLog rows={rows} />
      <ContextFiles files={((comps.find((c) => c.current)?.manifest as { context_files?: ContextFileRef[] } | undefined)?.context_files) ?? []} />
      <div className="panel-title flex items-center gap-1.5"><GitBranch size={12} /> compilation lineage</div>
      {comps.map((c) => (
        <div key={c.compilation_id} ref={open === c.compilation_id ? asked : undefined}
          className={cn('rounded-lg ring-1 ring-inset', open === c.compilation_id ? 'bg-live/5 ring-live/50' : c.current ? 'bg-think/5 ring-think/30' : 'ring-line')}>
          <button onClick={() => setOpen(open === c.compilation_id ? null : c.compilation_id)} className="w-full px-3 py-2 text-left">
            <div className="flex items-center gap-2 text-[12px]">
              <span className="num text-think">{short(c.compilation_id)}</span>
              {c.current && <Pill tone="think">current</Pill>}
              <span className="text-ink-dim">{c.trigger}</span>
              <span className="num ml-auto text-[11px] text-ink-faint">{stamp(c.created_at_ms)}</span>
            </div>
            <div className="num mt-0.5 text-[11px] text-ink-faint">
              {c.strategy} · includes {c.includes} · as of {c.as_of}{c.derived_from ? ` · from ${short(c.derived_from)}` : ''} · {String((c.manifest as Record<string, unknown>).model ?? '')}
              {' · '}<span className={(c.manifest as Record<string, unknown>).strip_thinking ? 'text-wait' : ''}>thinking {(c.manifest as Record<string, unknown>).strip_thinking ? 'stripped' : 'kept'}</span>
            </div>
          </button>
          {open === c.compilation_id && <div className="px-3 pb-3"><JsonView value={c.manifest} maxHeight="280px" /></div>}
        </div>
      ))}
      {!comps.length && <Empty>no compilations</Empty>}
    </div>
  )
}

/** Each loop's compile decision, as the ledger recorded it: append or recompile, the prefix and the tail it joined, the
 *  prompt's size, and the tool calls it repaired (a call with no recorded result got a synthetic error result). */
function CompileLog({ rows }: { rows: Rows }) {
  const list = useMemo(() => (rows ?? []).filter((r) => r.kind === 'context.compiled').slice(-12).reverse(), [rows])
  if (!list.length) return null
  return (
    <div>
      <div className="panel-title mb-1 flex items-center gap-1.5"><Layers size={12} /> context compiles · the last {list.length}</div>
      <div className="overflow-x-auto"><table className="w-full whitespace-nowrap text-[11.5px]">
        <thead className="text-[10px] uppercase tracking-wider text-ink-faint">
          <tr><th className="py-1 text-left">when</th><th className="px-1 text-left">loop</th><th className="px-1 text-left">decision</th><th className="px-1 text-right">prefix + tail</th><th className="px-1 text-right">msgs</th><th className="px-1 text-right">~tokens</th><th className="px-1 text-right">repairs</th><th className="pl-1 text-left">digest</th></tr>
        </thead>
        <tbody>
          {list.map((r) => {
            const d = (r.data ?? {}) as Record<string, any>
            const rep: unknown[] = Array.isArray(d.repairs) ? d.repairs : []
            return (
              <tr key={r.position} className="border-t border-line/50" title={`compilation ${String(d.compilation_id ?? '')}\nturn ${r.turn_id ?? ''}\nnodes scanned ${String(d.nodes_scanned ?? '')}\ntools offered ${String(d.tools ?? '')}`}>
                <td className="num py-1 text-ink-faint">{clock(r.at_unix_ms)}</td>
                <td className="num px-1 text-ink-faint">{String(d.loop ?? '')}</td>
                <td className={cn('px-1', d.decision === 'recompile' ? 'text-think' : 'text-ink-dim')}>{String(d.decision ?? '')}{d.trigger ? <span className="text-ink-faint"> ({String(d.trigger)}, {String(d.strategy ?? '')})</span> : null}</td>
                <td className="num px-1 text-right text-ink-dim">{String(d.prefix_nodes ?? 0)} + {String(d.tail_nodes ?? 0)}</td>
                <td className="num px-1 text-right text-ink-dim">{String(d.messages ?? '')}</td>
                <td className="num px-1 text-right text-ink">{tokens(Number(d.est_tokens ?? 0))}</td>
                <td className={cn('num px-1 text-right', rep.length ? 'text-wait' : 'text-ink-faint')} title={rep.length ? `tool_use ids with no recorded result got a synthetic error result: ${rep.join(', ')}` : ''}>{rep.length}</td>
                <td className="num pl-1 text-ink-faint">{String(d.digest ?? '').slice(0, 10)}</td>
              </tr>
            )
          })}
        </tbody>
      </table></div>
    </div>
  )
}

/** The files the current compilation's system block carries, in order; an edit changes the digest and recompiles the next turn. */
function ContextFiles({ files }: { files: ContextFileRef[] }) {
  if (!files.length) return null
  return (
    <div title="the files the current compilation's system block carries, in order; an edit changes the digest and recompiles the next turn">
      <div className="panel-title mb-1 flex items-center gap-1.5"><ScrollText size={12} /> context files · the system block</div>
      <table className="w-full text-[11.5px]">
        <thead className="text-[10px] uppercase tracking-wider text-ink-faint"><tr><th className="py-1 text-left">file</th><th className="px-1 text-left">level</th><th className="px-1 text-left">digest</th><th className="pl-1 text-right">bytes</th></tr></thead>
        <tbody>
          {files.map((f, i) => (
            <tr key={`${i}:${f.path}`} className="border-t border-line/50">
              <td className="num break-all py-1 text-ink">{f.path}</td>
              <td className="px-1 text-ink-faint">{f.persona ? `persona ${f.persona}` : 'system'}</td>
              <td className={cn('num px-1', f.missing ? 'text-wait' : 'text-ink-faint')}>{f.missing ? `missing: ${f.missing}` : f.digest}</td>
              <td className={cn('num pl-1 text-right', f.cut ? 'text-wait' : 'text-ink-faint')}>{f.missing ? '' : `${f.bytes.toLocaleString()}${f.cut ? ' (cut)' : ''}`}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** What the session cost: `spent` is its own sum, where the calls here are only its newest (`whole` is false). */
function SpendTab({ turns, calls, spent, whole }: { turns: TurnRow[]; calls: ProviderCall[]; spent?: number; whole: boolean }) {
  // What caching did for this session, at the catalog's prices (net of what its writes cost over plain input).
  const { data: cat } = useRpc<CatalogList>('catalog.list', undefined, 60_000)
  const cache = useMemo(() => cacheBy(calls, () => 'session', pricing(cat))[0], [calls, cat])
  const total = calls.reduce((a, c) => a + c.cost, 0)
  const [costTable] = useTableView('turncost')
  const [mixTable] = useTableView('deckmix')
  return (
    <div className="flex flex-col gap-3 p-3">
      {!whole && <div className="text-[11.5px] text-ink-faint">of the newest {calls.length} model calls and {turns.length} turns{spent === undefined ? '' : '; the spend is all of it'}</div>}
      <div className="grid grid-cols-3 gap-4">
        <Field label={whole ? 'model calls' : 'newest model calls'} mono>{calls.length}</Field>
        <Field label={spent === undefined ? 'spend in rows' : 'spend'} mono>{usd(spent ?? total)}</Field>
        <Field label="avg per call" mono>{usd(calls.length ? total / calls.length : 0)}</Field>
        {cache && <>
          <Field label="read from cache" mono>{pct(cache.read / cache.input, 1)} of {tokens(cache.input)} in</Field>
          <Field label="written to cache" mono>{tokens(cache.written)}</Field>
          <Field label="saved by caching" mono>{cache.saved < 0 ? `−${usd(-cache.saved)}` : usd(cache.saved)}</Field>
        </>}
      </div>
      <div className="flex items-center gap-3">
        <div className="panel-title">cost per turn</div>
        {turns.some((t) => t.failed) && <Legend items={TURN_COST_LEGEND} />}
        <span className="ml-auto"><TableToggle id="turncost" /></span>
      </div>
      <div className="h-48">
        {!turns.length ? <Empty>no turns</Empty> : costTable ? <div className="h-full overflow-auto"><ChartTable {...turnCostTable(turns)} /></div> : <TurnCost turns={turns} />}
      </div>
      <div className="flex items-center gap-3">
        <div className="panel-title">token mix per model call</div>
        <span className="ml-auto"><TableToggle id="deckmix" /></span>
      </div>
      {!mixTable && <Legend items={TOKEN_LEGEND} />}
      <div className="h-56">{mixTable ? <div className="h-full overflow-auto"><ChartTable {...tokenMixTable(calls, () => 'this one')} /></div> : <TokenMix calls={calls} />}</div>
    </div>
  )
}

const TURN_COST_LEGEND: LegendItem[] = [
  { key: 'turn', label: 'a turn', color: CATEGORICAL.dark[0], mark: 'rect' },
  { key: 'failed', label: 'a turn that failed', color: TONE_MARK.fault, mark: 'rect' },
]

/** Each turn's cost, a column each in the accent; a failed turn's in the fault tone's step, said in the legend and the
 *  tip. Dollar ticks that never print alike (the old axis read "$0.000" five times). */
function TurnCost({ turns }: { turns: TurnRow[] }) {
  const option = useMemo<EChartsOption>(() => {
    const sc = niceScale(Math.max(0, ...turns.map((t) => t.cost ?? 0)))
    const vaxis = valueAxis(), axis = baseAxis()
    return {
      grid: { left: 12, right: 12, top: 12, bottom: 22, containLabel: true },
      tooltip: {
        ...TIP_FRAME, trigger: 'axis', axisPointer: { type: 'shadow', shadowStyle: { color: 'rgba(176,141,87,0.08)' } },
        formatter: (ps: any) => {
          const i = (Array.isArray(ps) ? ps[0] : ps)?.dataIndex
          const t = turns[i]
          if (!t) return ''
          return tip(`turn ${t.n} · ${stamp(t.start)}`, [
            { value: usd(t.cost), label: t.failed ? 'its cost; the turn failed' : 'its cost', color: t.failed ? TONE_MARK.fault : CATEGORICAL.dark[0], mark: 'rect' },
            { value: ms(t.elapsed_ms), label: 'it took', strong: false },
            { value: `${t.loops ?? '?'} · ${t.tool_calls ?? 0}`, label: 'loops · tool calls', strong: false },
          ], t.model)
        },
      },
      xAxis: { type: 'category', data: turns.map((t) => `t${t.n}`), ...axis },
      yAxis: { ...vaxis, min: 0, max: sc.max, interval: sc.interval, axisLabel: { ...vaxis.axisLabel, formatter: usdTick(sc.interval) } },
      series: [{
        type: 'bar', barMaxWidth: MARK.bar,
        data: turns.map((t) => ({ value: t.cost ?? 0, itemStyle: { color: t.failed ? TONE_MARK.fault : CATEGORICAL.dark[0], borderRadius: barRadius(false) } })),
      }],
    }
  }, [turns])
  return <Echart option={option} />
}

function turnCostTable(turns: TurnRow[]) {
  type R = TurnRow
  return {
    caption: 'each turn and its cost', rows: turns, rowKey: (r: R) => r.turn_id,
    columns: [
      { key: 'turn', label: 'turn', num: true, cell: (r: R) => r.n },
      { key: 'at', label: 'started', cell: (r: R) => stamp(r.start) },
      { key: 'took', label: 'took', num: true, cell: (r: R) => ms(r.elapsed_ms) },
      { key: 'cost', label: 'cost', num: true, cell: (r: R) => usd(r.cost) },
      { key: 'how', label: 'ended', cell: (r: R) => (r.failed ? 'failed' : r.stop ?? 'ended') },
    ],
  }
}

function LedgerTab({ rows }: { rows: Rows }) {
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<number | null>(null)
  const list = useMemo(() => {
    const all = [...(rows ?? [])].reverse()
    const needle = q.toLowerCase()
    return (q ? all.filter((r) => r.kind.includes(needle) || summarize(r).toLowerCase().includes(needle)) : all).slice(0, 500)
  }, [rows, q])
  return (
    <div className="flex h-full min-h-0 flex-col">
      <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="filter by kind or text…"
        className="m-2 rounded-md bg-white/5 px-2.5 py-1.5 text-[12px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />
      <div className="min-h-0 flex-1 overflow-auto">
        {list.map((r) => (
          <div key={r.position} className="border-b border-line/50">
            <button onClick={() => setOpen(open === r.position ? null : r.position)} className="flex w-full items-baseline gap-2 px-3 py-1 text-left text-[11.5px] hover:bg-white/[0.03]">
              <span className="num w-10 shrink-0 text-right text-ink-faint">{r.position}</span>
              <span className="num shrink-0 text-ink-faint">{clock(r.at_unix_ms)}</span>
              <span className="num w-40 shrink-0 truncate" style={{ color: toneHex[ledgerKind(r.kind).tone] }}>{r.kind}</span>
              <span className="min-w-0 truncate text-ink-dim">{summarize(r)}</span>
            </button>
            {open === r.position && <div className="px-3 pb-2"><JsonView value={r.data} maxHeight="260px" /></div>}
          </div>
        ))}
        {!list.length && <Empty>no rows</Empty>}
      </div>
    </div>
  )
}

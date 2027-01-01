// What a press on the chart opens (344). Her own card stands at the left, as does a boat's facts; what was said, a turn
// and a plank open in the panel at the right. Every number here is the daemon's own count, never of what is drawn.
import { useMemo, useState } from 'react'
import { Link, type SetURLSearchParams } from 'react-router'
import { Telescope } from 'lucide-react'
import type { Health, LedgerSpendResult, SessionHistoryResult, ShipDeckResult } from '@protocol'
import { Drawer } from '@/components/CallInspector'
import { Transcript } from '@/components/Transcript'
import { HeldTalk } from '@/ops/HeldTalk'
import { ago, cn, clock, short, stamp } from '@/lib/format'
import { contextHref } from '@/lib/explorer'
import { useRpc } from '@/lib/rpc'
import { THESEUS } from './benches.ts'
import { pennantOf } from './engine'
import type { ShipModel, Vessel } from './model'
import { benchLine, count, stateWord, usdShort } from './words'

/** How much of the first ship is still in this build, in whole percent (vite.config.ts); nothing where git could not say. */
declare const __FIRST_SHIP__: number | null

const TONE = { live: 'text-live', wait: 'text-wait', fault: 'text-fault', ok: 'text-ok', idle: 'text-ink-dim' } as const
/** "Jan 1 06:35". */
const when = (at: number) => stamp(at).slice(0, -3)

const Row = ({ name, children, tone }: { name?: string; children: React.ReactNode; tone?: string }) => (
  <><dt className="text-ink-faint">{name}</dt><dd className={cn('min-w-0', tone ?? 'text-ink')}>{children}</dd></>
)

const sum = (r: LedgerSpendResult | undefined, part: string, of: 'usd' | 'turns') => (r?.groups ?? []).filter((g) => g.part === part).reduce((n, g) => n + g[of], 0)

export interface CardProps {
  v: Vessel
  model: ShipModel
  deck: ShipDeckResult
  today?: LedgerSpendResult
  /** How many planks are new this week, drawn or not. */
  fresh?: number
  /** The time machine's moment, when it is not now. */
  then?: number
  set: SetURLSearchParams
  onClose: () => void
  ref?: React.Ref<HTMLElement>
}

export function VesselCard(p: CardProps) {
  const { v, model, onClose, ref } = p
  const st = stateWord(v)
  const her = v.id === THESEUS
  const lit = model.formations.filter((f) => f.port?.lit).map((f) => f.label)
  return (
    <aside ref={ref} data-ship-ui className="ship-card-slot brass-card pointer-events-auto absolute left-4 top-[138px] w-[310px]">
      <header className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <div className="ship-engraved text-[10px]">{her ? 'the ship · one stream for all places' : `task ${v.taskShort ?? ''}`}</div>
          <h2 className="truncate font-display text-[16px] font-semibold text-ivory" title={v.title}>{v.title}</h2>
          <div className={cn('num text-[11.5px]', her && lit.length ? 'text-live' : TONE[st.tone])}>{her && lit.length ? `talking in ${lit.join(', ')}` : st.word} <span className="text-ink-faint">· {her ? `${count(p.deck.out, 'boat')} out` : st.sea}</span></div>
        </div>
        <button type="button" onClick={onClose} title="Let the selection go (Esc)" className="rounded px-1 text-ink-faint hover:text-ink">×</button>
      </header>
      {her ? <Hers {...p} /> : <Boats {...p} />}
    </aside>
  )
}

function Hers({ v, model, deck, today, fresh, then }: CardProps) {
  const now = then ?? model.now
  const { data: all } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', limit: 200, ...(then ? { until_ms: then } : {}) }, 300_000)
  const turns = deck.turns.filter((t) => t.place !== undefined)
  const by = new Map<string, number>()
  for (const t of turns) by.set(t.place!, (by.get(t.place!) ?? 0) + 1)
  const last = turns.at(-1)
  const before = sum(all, 'place', 'turns') - turns.length
  const asks = model.vessels.filter((x) => x.out && x.rig === 'lantern').length
  const on = deck.sessions.find((s) => s.session_id === last?.session_id)
  return (
    <>
      <dl className="num mt-2 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[11.5px]">
        <Row name="on deck">the newest {count(turns.length, 'turn')}{last && ` · last ${ago(last.at_ms, now)}`}</Row>
        {[...by].sort((a, b) => b[1] - a[1]).map(([key, n]) => (
          <Row key={key} tone="text-ink-dim"><i className="ship-pennant" style={{ background: pennantOf(model, key) }} />{deck.places[key] ?? key} <span className="text-ink-faint">· {n}</span></Row>
        ))}
        {before > 0 && !all?.building && <Row name="in her wake" tone="text-ink-dim">{count(before, 'turn')} before these</Row>}
        {today && !today.building && <Row name="today">{usdShort(sum(today, 'place', 'usd'))} talking · {usdShort(sum(today, 'work', 'usd'))} on boats · {usdShort(sum(today, 'upkeep', 'usd'))} upkeep</Row>}
        {(on?.profile ?? last?.model) && <Row name="model">{[on?.profile, last?.model?.replace(/^claude-/, '')].filter(Boolean).join(' · ')}</Row>}
        <Row name="boats">{deck.out} out{asks > 0 && <span className="text-wait"> · {asks} {asks === 1 ? 'asks' : 'ask'} you</span>} · {deck.back_day} back today</Row>
        {model.planks[0] && <Row name="planks" tone="text-money">{fresh !== undefined && `${fresh} new this week · `}<span className="text-ink-faint">the last {when(model.planks[0].at)}</span></Row>}
        {__FIRST_SHIP__ !== null && <Row tone="text-ink-faint"><span title="Of the lines of the first daemon, of 25 September 2026, those that no change has taken out since, as git counts lines">{__FIRST_SHIP__}% of the first ship is still aboard</span></Row>}
      </dl>
      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {last && <Link to={contextHref(last.session_id, last.turn_id)} className="brass-button" title="What Theseus put in front of the model in his last turn"><Telescope size={12} /> Her context</Link>}
        <Link to="/ledger" className="brass-button">Ledger rows</Link>
      </div>
      <p className="mt-2 text-[10.5px] leading-snug text-ink-faint">Click a bench for its turn, an oar for its call, a port for the talk there, a plank for the change. Double-click to fly in to {v.title}.</p>
    </>
  )
}

function Boats({ v, set }: CardProps) {
  return (
    <>
      <dl className="num mt-2 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-[11.5px]">
        {v.project && <Row name="for">{v.project}</Row>}
        <Row name="turns">{v.turns} · last {ago(v.lastActive)}</Row>
        <Row name="calls">{count(v.toolCalls, 'tool call')}</Row>
        <Row name="money">{usdShort(v.cost)}{v.limit ? ` of ${usdShort(v.limit)}` : ''}{v.reserved ? ` · ${usdShort(v.reserved)} held for calls` : ''}</Row>
        {(v.profile || v.model) && <Row name="model">{[v.profile, v.model].filter(Boolean).join(' · ')}</Row>}
        {!!v.pendingConfirms && <Row name="waiting" tone="text-wait">{count(v.pendingConfirms, 'approval')} for you</Row>}
      </dl>
      <div className="mt-2.5 flex flex-wrap gap-1.5">
        <button type="button" className="brass-button" onClick={() => set((p) => { for (const k of ['b', 'plank']) p.delete(k); p.set('open', v.id); return p }, { replace: true })}>What was said</button>
        <Link to={`/session/${v.id}`} className="brass-button">Its page</Link>
        <Link to={contextHref(v.id)} className="brass-button"><Telescope size={12} /> Its context</Link>
      </div>
    </>
  )
}

/** The panel at the right: a talk (`open`), a turn (`b`), or a plank (`plank`). */
export function ShipPanel({ params, set, model, deck, h }: { params: URLSearchParams; set: SetURLSearchParams; model: ShipModel; deck: ShipDeckResult; h?: Health }) {
  const close = () => set((p) => { for (const k of ['open', 'b', 'n', 'plank']) p.delete(k); return p }, { replace: true })
  const head = (kind: string, name: string) => <div className="min-w-0"><div className="ship-engraved text-[10px]">{kind}</div><h2 className="truncate font-display text-[15px] font-semibold text-ivory">{name}</h2></div>
  const plank = model.planks.find((x) => String(x.id) === params.get('plank'))
  const id = params.get('b')
  const row = deck.turns.find((t) => t.turn_id === id)
  // A turn that runs has no row yet, so its talk opens, and stays when the turn ends: he may be writing in it.
  const [runs, hold] = useState<{ id: string; session: string }>()
  const session = id && !row ? model.benches.find((b) => b.turnId === id)?.session : undefined
  if (id && session && runs?.id !== id) hold({ id, session })
  const held = runs && runs.id === id ? runs.session : session
  const turn = held ? undefined : row
  const talk = plank?.session ?? held ?? params.get('open')
  if (plank) return (
    <Drawer onClose={close} head={head('a plank · a change to himself', plank.title)}>
      <dl className="num grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 border-b border-line px-4 py-3 text-[12px]">
        <Row name="aboard since">{when(plank.at)}</Row>
        {plank.commit && <Row name="commit" tone="text-ink-dim">{plank.commit.slice(0, 12)}</Row>}
        {plank.review && <Row name="review" tone="text-ink-dim">{plank.review}</Row>}
        {!plank.session && <Row tone="text-ink-faint">The ledger names no work of his for it.</Row>}
      </dl>
      {plank.session && <div className="ship-talk"><HeldTalk key={plank.session} sid={plank.session} /></div>}
    </Drawer>
  )
  if (turn) return <TurnPanel turn={turn} h={h} head={head(turn.place === undefined ? 'a turn' : `a turn in ${deck.places[turn.place] ?? turn.place}`, when(turn.at_ms - turn.ms))} onClose={close} />
  if (!talk) return null
  const v = model.vessels[model.byId.get(talk) ?? -1]
  const name = model.formations.find((f) => f.port?.session === talk)?.label ?? model.names?.get(talk) ?? v?.title ?? model.sails.find((x) => x.id === talk)?.title ?? short(talk)
  return (
    <Drawer onClose={close} head={head(v?.kind === 'task' || model.sails.some((x) => x.id === talk) ? 'task' : 'place', name)}>
      <div className="ship-talk"><HeldTalk key={talk} sid={talk} /></div>
    </Drawer>
  )
}

function TurnPanel({ turn: t, h, head, onClose }: { turn: ShipDeckResult['turns'][number]; h?: Health; head: React.ReactNode; onClose: () => void }) {
  // The same read as its lights' (useShipData.ts).
  const { data } = useRpc<SessionHistoryResult>('session.history', { session_id: t.session_id, n: 200, before: t.position + 1 }, 0)
  const nodes = useMemo(() => (data?.nodes ?? []).filter((n) => n.turn_id === t.turn_id), [data, t.turn_id])
  const rows = useMemo(() => new Map(), [])
  const tightened = useMemo(() => new Map((h?.tightenings ?? []).map((x) => [x.tool, x])), [h])
  return (
    <Drawer onClose={onClose} head={head}>
      <div className="num flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-4 py-2 text-[11.5px] text-ink-dim">
        <span>{benchLine({ models: t.loops, calls: t.calls, failed: 0, cost: t.usd })}{t.model ? ` · ${t.model.replace(/^claude-/, '')}` : ''} · ended {clock(t.at_ms)}</span>
        {t.failed && <span className="text-fault">it failed</span>}
        <Link className="text-live" to={`/session/${t.session_id}?turn=${encodeURIComponent(t.turn_id)}`}>Its page</Link>
        <Link className="text-live" to={contextHref(t.session_id, t.turn_id)}>Its context</Link>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-3 py-2">
        {nodes.length ? <Transcript nodes={nodes} turns={rows} tightened={tightened} deck={t.session_id} partial /> : <p className="p-3 text-[12px] text-ink-faint">{data ? 'Nothing of it is among the nodes read.' : 'Reading…'}</p>}
      </div>
    </Drawer>
  )
}

/** Upkeep, as the crew on the console: what each of them did, by the daemon's own counts. */
export function Crew({ h, model }: { h?: Health; model: ShipModel | null }) {
  const sync = h?.imported?.sync
  const plank = model?.planks[0]
  const line = (who: string, what: string | undefined, live?: boolean) => what && <div key={who}><i className={cn('mr-1.5 inline-block h-1.5 w-1.5 rounded-full', live ? 'bg-live' : 'bg-ink-faint')} />{who} · <span className="text-ink">{what}</span></div>
  return (
    <div className="ship-crew num self-stretch border-l border-line pl-3.5 text-[10.5px] leading-[1.6] text-ink-dim" title="Upkeep: what he does to stay himself">
      <div className="ship-engraved text-[10px]">The crew · upkeep</div>
      {line('the lookout', h?.judge && (h.judge.paused ? 'rests: its day’s limit' : `${h.judge.calls_today.toLocaleString('en-US')} judged today`), !!h?.judge?.in_flight)}
      {line('the hold', h?.memory && `${h.memory.nodes.toLocaleString('en-US')} memories`)}
      {line('cargo', h && (sync ? (sync.error ? 'the last import failed' : `${(sync.sessions_new + sync.sessions_appended).toLocaleString('en-US')} taken in ${when(sync.at_ms)}`) : 'nothing to take in'))}
      {line('the shipwright', plank && `new plank ${when(plank.at)}`)}
    </div>
  )
}

/** On a phone the chart is small, so what it shows is told below it, a line each, and a press opens the same panel. */
export function ShipList({ model, set }: { model: ShipModel; set: SetURLSearchParams }) {
  const go = (k: string, v: string) => set((p) => { for (const x of ['open', 'b', 'plank']) p.delete(x); p.set(k, v); return p }, { replace: true })
  const row = (key: string, name: string, word: string, tone: string, open: () => void) => (
    <button key={key} type="button" className="ship-list-row" onClick={open}><b>{name}</b><span className={tone}>{word}</span></button>
  )
  const boats = (out: boolean) => model.vessels.filter((v) => v.kind === 'task' && !!v.out === out)
    .map((v) => { const st = stateWord(v); return row(v.id, v.title, `${st.word} · ${usdShort(v.cost)}`, TONE[st.tone], () => go('open', v.id)) })
  const [all, showAll] = useState(false)
  const sails = all ? model.sails.map((x) => row(x.id, x.title, x.tone === 'ok' ? when(x.at) : `${x.word} · ${when(x.at)}`, TONE[x.tone], () => go('open', x.id)))
    : model.sails.length ? [<button key="more" type="button" className="ship-list-row" onClick={() => showAll(true)}><b className="text-live">and {model.sails.length} more</b></button>] : []
  const groups: [string, React.ReactNode[]][] = [
    ['Boats out', boats(true)],
    ['Ports', model.formations.flatMap((f) => (f.port ? [row(f.key, f.label, f.port.lit ? 'talking' : ago(f.port.at, model.now), f.port.lit ? 'text-live' : 'text-ink-faint', () => go('open', f.port!.session))] : []))],
    ['Back, with their reports', [...boats(false), ...sails]],
    ['New planks', model.planks.slice(0, 5).map((p) => row(String(p.id), p.title, when(p.at), 'text-money', () => go('plank', String(p.id))))],
  ]
  return (
    <div data-ship-ui className="ship-list">
      {groups.map(([name, rows]) => rows.length > 0 && <section key={name}><h2 className="ship-engraved text-[11px]">{name}</h2>{rows}</section>)}
    </div>
  )
}

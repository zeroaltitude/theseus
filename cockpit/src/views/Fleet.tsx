// The fleet (343): one ship, the boats that are out, the ones that came back, and the ports, then one line each for what was
// before; beside them who launched whom. The daemon says all of it in one read (`fleet.list`), the past too. A press opens
// the row in the right panel, where the tree was. The executions, one a session, stand behind "inner records".
import { Fragment, useMemo, useState, useSyncExternalStore } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { ReactFlow, Background, Controls, Handle, Position, type Edge, type Node, type NodeProps } from '@xyflow/react'
import '@xyflow/react/dist/style.css'
import { Group, Panel as RPanel, Separator } from 'react-resizable-panels'
import { ArrowDownUp, ArrowLeft, Layers, Network, Plus, Sailboat, Search, Wrench, X } from 'lucide-react'
import type { ConfirmRequest, ExecutionInfo, FleetListResult, FleetRow, PlaceSaid, SessionInfo, SessionListResult, TaskListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { useSettled, useTick } from '@/lib/hooks'
import { useAsOf } from '@/lib/timemachine'
import { useWorld } from '@/lib/world'
import { ago, cn, pct, short, stamp, tokens, usd } from '@/lib/format'
import { toneHex } from '@/lib/taxonomy'
import { useMode } from '@/lib/mode'
import { CATEGORICAL } from '@/lib/viz'
import { toTheCent } from '@/lib/river'
import { lineWords } from '@/lib/places'
import { plainTitle } from '@/lib/panel'
import { counted, decksOf, headWords, openedOf, SHOW_WORD, SHOWS, STANDS, treeOf, withWaits, type Key, type Leaf, type Show, type Sort, type Stand } from '@/lib/fleet'
import { Empty, LiveDot, Meter, Panel, Pill, Segmented } from '@/components/ui'
import { ExecutionTable } from '@/components/ExecutionTable'
import { FIT, useFullGraph, type Fitter } from '@/components/FullGraph'
import { HeldTalk } from '@/ops/HeldTalk'
import { waitingIds } from '@/ops/waits'
import { usePlaces } from '@/ops/usePlaces'

const NONE: never[] = []
/** The list; on a phone the tree in its place, which has no panel of its own there; and the executions. */
const VIEWS = ['fleet', 'tree', 'inner records'] as const
/** Under this the list fills the page, and what is opened takes its place. */
const phone = window.matchMedia('(max-width: 899px)')
const usePhone = () => useSyncExternalStore((f) => { phone.addEventListener('change', f); return () => phone.removeEventListener('change', f) }, () => phone.matches)

const State = ({ state }: { state: Stand }) => <Pill tone={STANDS[state][1]}>{STANDS[state][0]}</Pill>

export default function Fleet() {
  const tick = useTick(5000)
  const t = useSettled(useAsOf((s) => s.t))
  const now = t ?? tick
  const narrow = usePhone()
  // Everything chosen is in the address: ?show=, ?q=, ?view=, and ?open=, a row's key or a helper's session.
  const [params, setParams] = useSearchParams()
  const put = (key: string, v: string | null, replace = true) => setParams((p) => { if (v) p.set(key, v); else p.delete(key); return p }, { replace })
  const q = params.get('q') ?? ''
  const show = SHOWS.find((s) => s === params.get('show')) ?? null
  const view = VIEWS.find((v) => v === params.get('view')) ?? 'fleet'
  const open = params.get('open')
  // A row pressed again opens what is newest there now.
  const [press, setPress] = useState(0)
  const pick = (id: string | null) => { setPress((n) => n + 1); put('open', id, !narrow) }
  const nav = useNavigate()
  const newTalk = () => { const label = window.prompt('What to call the new talk (or leave it empty):', ''); if (label !== null) nav(`/session/new${label.trim() && `?label=${encodeURIComponent(label.trim())}`}`) }
  const [sort, setSort] = useState<Sort>({ k: 'at_ms', desc: true })
  const fg = useFullGraph('Who launched whom')

  const older = show === 'older' || !!q.trim()
  const { data, error } = useRpc<FleetListResult>('fleet.list', { ...(t ? { at_ms: t } : {}), ...(older ? { older } : {}) }, 0, { placeholderData: (was) => was })
  const said = usePlaces().data?.places ?? NONE
  // What waits for him is the one count of every page; of a moment that is past nothing waits.
  const { data: cl } = useRpc<{ confirms: ConfirmRequest[] }>('confirm.list', undefined, 0)
  const { data: tl } = useRpc<TaskListResult>('task.list', { needs: true, bare: true }, 0)
  const waiting = useMemo(() => (t ? NONE : waitingIds(tl?.needs, cl?.confirms ?? NONE)), [t, tl, cl])
  const rows = useMemo(() => withWaits(data?.rows ?? NONE, waiting, tl?.needs), [data, waiting, tl])
  const n = counted(rows, data?.older ?? 0)
  const flags = rows.filter((r) => r.deck === 'port').map((r) => r.key).sort()
  const decks = useMemo(() => decksOf(rows, { show, q, sort }), [rows, show, q, sort])
  const drawn = useMemo(() => decks.flatMap((d) => d.rows), [decks])
  const tree = useMemo(() => treeOf([...rows.filter((r) => r.deck === 'ship' && !drawn.includes(r)), ...drawn]), [rows, drawn])
  const [places, work, upkeep] = toTheCent(['place', 'work', 'upkeep'].map((p) => data?.parts[p] ?? 0), Object.values(data?.parts ?? {}).reduce((a, x) => a + (x ?? 0), 0))

  const list = (
    <Panel help="fleet.list" title={view === 'inner records' ? 'Inner records' : 'The fleet'} icon={<Layers size={13} />} className="h-full" bodyClassName="@container min-h-0 overflow-auto"
      actions={<Segmented value={view} options={narrow ? VIEWS : VIEWS.filter((v) => v !== 'tree')} onChange={(v) => put('view', v === 'fleet' ? null : v)} />}>
      {view === 'inner records' ? <InnerRecords now={now} onOpen={pick} /> : narrow && view === 'tree' ? <Tree leaves={tree} onOpen={pick} onInit={fg.onInit} />
        : decks.length > 0 ? <Table {...{ decks, flags, now, sort, setSort, open, pick }} said={t ? NONE : said} more={() => put('show', 'back')} />
        : <Empty>{error ? `It could not be read: ${error.message}` : !data || data.building ? 'Reading…' : rows.length ? 'nothing matches' : 'nothing has sailed yet'}</Empty>}
    </Panel>
  )
  const side = open ? <Opened key={`${open} ${press}`} {...openedOf(rows, open)} now={now} onPick={pick} narrow={narrow} />
    : (
      <Panel help="fleet.graph" title="Who launched whom" icon={<Network size={13} />} actions={fg.button} className={fg.full ? fg.panel.className : 'h-full'} dialog={fg.panel.dialog} bodyClassName="min-h-0">
        <Tree leaves={tree} onOpen={pick} onInit={fg.onInit} />
      </Panel>
    )

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      {!(narrow && open) && <div className="flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-1.5 rounded-md bg-white/5 px-2.5 py-1.5 ring-1 ring-line focus-within:ring-live/40">
          <Search size={13} className="text-ink-faint" />
          <input value={q} onChange={(e) => put('q', e.target.value)} placeholder="search boats and ports…" className="w-56 bg-transparent text-[12.5px] text-ink outline-none placeholder:text-ink-faint" />
        </div>
        <button onClick={() => put('show', null)} className={cn('rounded-md px-2 py-1 text-[11.5px] ring-1 ring-inset', !show ? 'bg-live/10 text-live ring-live/30' : 'text-ink-faint ring-line')}>all</button>
        {SHOWS.filter((s) => n[s] > 0 || s === show).map((s) => (
          <button key={s} title={s === 'asks' ? `${n.asks} of the ${waiting.length} that wait for you; the others are work with no boat yet` : undefined} aria-pressed={show === s} onClick={() => put('show', show === s ? null : s)} className={cn('rounded-md', show === s && 'ring-1 ring-live/50')}>
            <Pill tone={TONE[s]}>{SHOW_WORD[s]} <span className="num font-semibold">{n[s]}</span></Pill>
          </button>
        ))}
        {t && <Pill tone="wait">as of {stamp(t)}</Pill>}
        {!t && <button onClick={newTalk} title="A talk of its own: your first message starts it" className="flex items-center gap-1 text-[11.5px] text-ink-faint hover:text-live"><Plus size={12} /> New talk</button>}
        {data && !data.building && <span className="num ml-auto text-[11px] text-ink-faint">places {usd(places)} · work {usd(work)} · {data.parts.upkeep === undefined ? 'upkeep is still being counted' : `upkeep ${usd(upkeep)}`}</span>}
      </div>}
      {narrow ? <div className="min-h-0 flex-1">{open ? side : list}</div> : (
        <Group orientation="horizontal" className="min-h-0 flex-1">
          <RPanel defaultSize="62" minSize={380} className="min-h-0">{list}</RPanel>
          <Separator className="mx-1.5 w-1 rounded-full bg-transparent transition-colors hover:bg-live/30" />
          <RPanel defaultSize="38" minSize={320} className="min-h-0">{side}</RPanel>
        </Group>
      )}
    </div>
  )
}
const TONE: Record<Show, 'live' | 'wait' | 'ok' | 'idle'> = { out: 'live', asks: 'wait', back: 'ok', port: 'idle', older: 'idle' }

// ---------------------------------------------------------------- the list

/** Shown where the list has the room for it: it answers to its own width, not the window's. */
const WIDE = 'hidden @3xl:table-cell', ROOM = 'hidden @lg:table-cell'
const COLUMNS: [Key | null, string, string][] = [
  ['state', 'state', 'text-left'], ['name', 'ship, boat or port', 'text-left'], ['turns', 'turns', `text-right ${ROOM}`], ['tools', 'tools', `text-right ${WIDE}`], ['tokens_in', 'tokens in', `text-right ${WIDE}`],
  ['tokens_out', 'tokens out', `text-right ${WIDE}`], ['cache', 'cache', `text-right ${WIDE}`], ['usd', 'cost', 'text-right'], [null, 'budget', `w-24 text-left ${WIDE}`], ['at_ms', 'active', `text-right ${ROOM}`],
]

function Table({ decks, flags, said, now, sort, setSort, open, pick, more }: { decks: ReturnType<typeof decksOf>; /** every port, for its pennant's colour */ flags: string[]; said: readonly PlaceSaid[]; now: number; sort: Sort; setSort: (f: (s: Sort) => Sort) => void; open: string | null; pick: (key: string) => void; more: () => void }) {
  const mode = useMode((s) => s.mode)
  return (
    <table className="w-full whitespace-nowrap text-[12px]">
      <thead className="sticky top-0 z-10 bg-hull/95 text-[10px] uppercase tracking-wider text-ink-faint backdrop-blur">
        <tr>{COLUMNS.map(([k, word, where]) => (
          <th key={word} aria-sort={k && sort.k === k ? (sort.desc ? 'descending' : 'ascending') : undefined} className={cn('px-2 py-1.5 font-semibold', where)}>
            {k ? <button className={cn('inline-flex items-center gap-1 uppercase tracking-wider hover:text-ink', sort.k === k && 'text-live')} onClick={() => setSort((s) => ({ k, desc: s.k === k ? !s.desc : true }))}>{word}{sort.k === k && <ArrowDownUp size={10} />}</button> : word}
          </th>
        ))}</tr>
      </thead>
      <tbody>{decks.map((d) => {
        const [head, sub] = headWords(d)
        const rest = d.n - d.rows.length
        return (
          <Fragment key={d.deck}>
            <tr className="border-t border-line/60 bg-white/[0.02]"><td colSpan={10} className="whitespace-normal px-2 py-1.5">
              <span className="ship-engraved text-[10.5px]">{head}</span>
              <span className="num text-[11px] text-ink-faint"> · {sub}{d.deck !== 'ship' && d.deck !== 'before' && `, ${usd(d.usd)}`}</span>
              {rest > 0 && <button onClick={more} className="num text-[11px] text-live hover:underline">&nbsp;· {rest} more</button>}
            </td></tr>
            {d.rows.map((r) => {
              const place = r.deck === 'port' && !r.waits ? said.find((p) => `place:${p.place}` === r.key) : undefined
              const opens = r.deck !== 'before'
              return (
                <tr key={r.key} aria-current={open === r.key ? 'true' : undefined} onClick={opens ? () => pick(r.key) : undefined}
                  className={cn('border-t border-line/60 aria-[current]:bg-live/10', opens && 'cursor-pointer hover:bg-live/[0.04]', r.deck === 'before' && 'opacity-60')}>
                  <td className="px-2 py-1.5"><State state={r.state} /></td>
                  <td className="w-full max-w-0 px-2 py-1.5">
                    <div className="flex items-center text-ink" title={r.name}>
                      {r.deck === 'port' && <i className="mr-1.5 h-2 w-2 shrink-0" style={{ clipPath: 'polygon(0 0, 100% 50%, 0 100%)', background: CATEGORICAL[mode][flags.indexOf(r.key) % CATEGORICAL[mode].length] }} />}
                      {opens ? <button className="truncate hover:text-live">{r.name}</button> : <span className="truncate">{r.name}</span>}
                    </div>
                    <div className="num truncate text-[10.5px] text-ink-faint" title={place ? undefined : r.line}>{r.at_ms > 0 && <span className="@lg:hidden">{ago(r.at_ms, now)} · </span>}{place ? lineWords(place) : r.line}</div>
                  </td>
                  <td className={cn('num px-2 py-1.5 text-right text-ink', ROOM)}>{r.turns.toLocaleString('en-US')}</td>
                  <td className={cn('num px-2 py-1.5 text-right text-tool', WIDE)}>{r.tools.toLocaleString('en-US')}</td>
                  <td className={cn('num px-2 py-1.5 text-right text-ink-dim', WIDE)}>{tokens(r.tokens_in)}</td>
                  <td className={cn('num px-2 py-1.5 text-right text-ink-dim', WIDE)}>{tokens(r.tokens_out)}</td>
                  <td className={cn('num px-2 py-1.5 text-right text-think', WIDE)}>{r.tokens_in ? pct(r.cached / r.tokens_in) : '—'}</td>
                  <td className="num px-2 py-1.5 text-right text-money">{usd(r.usd)}</td>
                  <td className={cn('px-2 py-1.5', WIDE)}><Left of={r} /></td>
                  <td className={cn('num px-2 py-1.5 text-right text-ink-faint', ROOM)}>{r.at_ms ? ago(r.at_ms, now) : '—'}</td>
                </tr>
              )
            })}
          </Fragment>
        )
      })}</tbody>
    </table>
  )
}

/** What is left of a budget, as a bar and a figure. */
function Left({ of: { limit_usd: limit, left_usd: left } }: { of: Pick<FleetRow, 'limit_usd' | 'left_usd'> }) {
  if (!limit || left === undefined) return <span className="text-ink-faint">—</span>
  return <><Meter value={limit - left} max={limit} tone={left > limit * 0.2 ? 'ok' : left > 0 ? 'wait' : 'fault'} /><div className="num mt-0.5 text-[10px] text-ink-faint">{usd(left)} left</div></>
}

/** Every execution, as the kernel keeps them: read only while it is open. */
function InnerRecords({ now, onOpen }: { now: number; onOpen: (sid: string) => void }) {
  const world = useWorld()
  const { data: sl } = useRpc<SessionListResult>('session.list', undefined, 0)
  const { data: el } = useRpc<{ executions: ExecutionInfo[] }>('execution.list', undefined, 0)
  const names = useMemo(() => new Map((world?.sessions ?? sl?.sessions ?? NONE).map((s: SessionInfo) => [s.session_id, plainTitle(s.title || s.label || '')])), [world, sl])
  return <ExecutionTable executions={world?.executions ?? el?.executions ?? NONE} title={(sid) => names.get(sid) || short(sid)} now={now} past={!!world} onOpen={onOpen} />
}

// ---------------------------------------------------------------- what is open

/** A boat, a hand of one, or a port: how it stands, who is aboard, and what was said there, to go on with. */
function Opened({ sid, row, hand, now, onPick, narrow }: ReturnType<typeof openedOf> & { now: number; onPick: (id: string | null) => void; narrow: boolean }) {
  const at = hand ?? row
  return (
    <Panel help="fleet.open" className="h-full" title={<span className="normal-case">{at?.name ?? 'What was said'}</span>} icon={narrow ? <button aria-label="Back to the fleet" onClick={() => onPick(null)}><ArrowLeft size={15} /></button> : <Sailboat size={13} />} bodyClassName="flex min-h-0 flex-col overflow-hidden"
      actions={!narrow && <button aria-label="Close" title="Close: who launched whom" onClick={() => onPick(null)} className="rounded p-1 text-ink-faint hover:text-ink"><X size={14} /></button>}>
      {at && row && <div className="flex flex-col gap-1.5 border-b border-line px-3 py-2 text-[12px]">
        <div className="flex flex-wrap items-center gap-2"><State state={at.state} /><span className="num text-ink-faint">{at.turns} turns · {at.tools} tools · <span className="text-money">{usd(at.usd)}</span>{!hand && row.at_ms > 0 && ` · ${ago(row.at_ms, now)}`}</span></div>
        {hand ? <button className="text-left text-live hover:underline" onClick={() => onPick(row.key)}>{hand.check ? 'a check' : 'a helper'} of {row.name}</button> : <p className="text-ink-dim">{row.line}</p>}
        {!hand && !!row.hands?.length && <div className="flex flex-wrap gap-1.5">{row.hands.map((h) => <button key={h.session} onClick={() => onPick(h.session)} className="max-w-full truncate" title={`${h.name}: ${STANDS[h.state][0]}`}><Pill tone={STANDS[h.state][1]} className="max-w-full"><span className="truncate">{h.name}</span> {usd(h.usd)}</Pill></button>)}</div>}
      </div>}
      <HeldTalk sid={sid} />
    </Panel>
  )
}

// ---------------------------------------------------------------- who launched whom

type LeafNode = Node<{ l: Leaf }>

function LeafCard({ data: { l } }: NodeProps<LeafNode>) {
  const [word, tone] = STANDS[l.state]
  return (
    <div className="w-[205px] rounded-xl bg-hull/95 px-3 py-2 shadow-xl ring-1 backdrop-blur" style={{ boxShadow: `0 0 0 1px ${toneHex[tone]}55, 0 0 24px -8px ${toneHex[tone]}88` }}>
      {l.under && <Handle type="target" position={Position.Left} className="!h-2 !w-2 !border-0 !bg-line-strong" />}
      <div className="flex items-center gap-1.5">
        <LiveDot tone={tone} pulse={tone === 'live'} size={6} />
        <span className="truncate text-[12px] font-medium text-ink" title={l.name}>{l.name}</span>
      </div>
      <div className="num mt-0.5 flex items-center gap-1.5 whitespace-nowrap text-[10.5px] text-ink-faint">
        <span style={{ color: `var(--color-${tone})` }}>{word}</span>
        <span className="ml-auto inline-flex items-center gap-1">{tokens(l.turns)}t · {tokens(l.tools)}<Wrench size={9} /></span><span className="text-money">{usd(l.usd)}</span>
      </div>
      {!!l.limit_usd && l.left_usd !== undefined && <Meter className="mt-1.5" value={l.limit_usd - l.left_usd} max={l.limit_usd} tone={tone === 'fault' ? 'fault' : 'ok'} />}
      <Handle type="source" position={Position.Right} className="!h-2 !w-2 !border-0 !bg-line-strong" />
    </div>
  )
}
const nodeTypes = { leaf: LeafCard }

function Tree({ leaves, onOpen, onInit }: { leaves: Leaf[]; onOpen: (id: string) => void; onInit: (rf: Fitter) => void }) {
  const mode = useMode((s) => s.mode)
  const nodes = useMemo<LeafNode[]>(() => leaves.map((l) => ({ id: l.id, type: 'leaf', position: { x: l.x, y: l.y }, data: { l } })), [leaves])
  // A rope flows while the boat works.
  const edges = useMemo<Edge[]>(() => leaves.filter((l) => l.under).map((l) => ({ id: l.id, source: l.under!, target: l.id, animated: l.state === 'working', style: { stroke: toneHex.tool, strokeWidth: 1.5 } })), [leaves])
  if (!leaves.length) return <Empty>nothing out</Empty>
  return (
    <ReactFlow nodes={nodes} edges={edges} nodeTypes={nodeTypes} fitView fitViewOptions={FIT} onInit={onInit} minZoom={0.1} maxZoom={1.6}
      proOptions={{ hideAttribution: true }} colorMode={mode} nodesDraggable={false} onNodeClick={(_, n) => onOpen(n.id)}>
      <Background color="rgba(176,141,87,0.12)" gap={22} size={1} />
      <Controls showInteractive={false} className="!bg-hull !shadow-none [&>button]:!border-line [&>button]:!bg-hull [&>button]:!fill-ink-dim" />
    </ReactFlow>
  )
}

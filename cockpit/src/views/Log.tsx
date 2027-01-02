// The Log (352), "The Ship's Log" in the brass frame: everything he heard, said and did, every place in one line of time. It
// opens at now, at the foot, as a chat does. What a talk is and what is drawn of a day is `lib/log.ts`'s; each number is
// counted from what is shown, and the dollars of a day are the Money river's.
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { Anchor, ArrowUp, ChevronRight, HeartPulse, X } from 'lucide-react'
import type { ConfirmRequest, ConfirmResolved, Health, LedgerSpendResult, PlaceListResult } from '@protocol'
import { Page, Stat } from '@/simple/kit'
import { ConfirmCard } from '@/components/ConfirmCard'
import { Panel } from '@/components/ui'
import { usd } from '@/lib/format'
import { useTick } from '@/lib/hooks'
import { closedHow, daysOf, hoursOf, many, midnightOf, type Ask, type Hour, moreWords, took, wentOn, type Block, type Day, type Line, type Rail, type Show, type Talk } from '@/lib/log'
import { pennants } from '@/lib/pennants'
import { client, useRpc } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { upkeepLine } from '@/lib/upkeep'
import { useAtWork, useParts, useWaiting } from '@/lib/useAtWork'
import { useLog } from '@/lib/useLog'
import { hm } from '@/ops/calendar'
import { BENCHES_N } from '@/ship/benches'
import { LogTalk } from './LogTalk'
import './log.css'

/** The questions that were closed while the page was open: the daemon lists one no more once it is. */
function useClosed(asks: readonly Ask[]): readonly Ask[] {
  const [done, set] = useState<readonly Ask[]>([])
  // The list may be read again before the answer is told.
  const [seen] = useState(() => new Map<string, Ask>())
  useEffect(() => { for (const a of asks) seen.set(a.id, a) }, [asks, seen])
  useEffect(() => client.onNotify((method, p) => {
    const c = p as ConfirmResolved
    const a = method === 'confirm.resolved' && seen.get(c.correlation_id)
    if (a) set((was) => [...was.filter((x) => x.id !== a.id), { ...a, closed: { how: closedHow(c), at: Date.now() } }])
  }), [seen])
  return done
}

const WORDS = {
  simple: { task: 'task', out: 'started', on: 'went on', ok: 'done', off: 'stopped' },
  brass: { task: 'boat', out: 'out', on: 'sails on', ok: 'back', off: 'called back' },
} as const
type Words = (typeof WORDS)[keyof typeof WORDS]
const MINUTE = 60_000
const dayName = (at: number) => new Date(at).toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long' })

/** The thin lines at the left: his own, with the place's pennant at a talk, and one for each task that is out beside it. */
function Gutter({ rails, colour }: { rails: readonly Rail[]; colour?: string }) {
  return (
    <span className="lg-gut" aria-hidden>
      <i className="lg-keel" />
      {colour && <><i className="lg-flag" style={{ background: colour }} /><i className="lg-knot" style={{ borderColor: colour }} /></>}
      {rails.map((r) => <i key={`${r.col}${r.how}`} className="lg-lane" data-how={r.how} data-tone={r.tone} style={{ left: 38 + r.col * 10 }} />)}
    </span>
  )
}

const answerOf = (t: Talk) => t.answer ?? (t.runs ? 'He is at it.' : t.cut ? 'A restart came before he answered.' : t.failed ? 'It failed before he answered.' : !t.said && t.turns[0].from === undefined ? 'Its words are not on record.' : 'He said nothing to it.')

const TalkRow = memo(function TalkRow({ t, rails, colour, open, press }: { t: Talk; rails: readonly Rail[]; colour: string; /** what it needs when it is open */ open?: Omit<Parameters<typeof LogTalk>[0], 'talk' | 'colour'>; press: (t: Talk | null) => void }) {
  const row = (
    <button type="button" id={open ? 'log-open' : undefined} data-at={t.at} className="lg-row" aria-expanded={!!open} data-quiet={(t.key === 'place:cli' || t.key === 'place:mcp') && t.who !== 'You' || undefined} onClick={() => press(open ? null : t)}>
      {!open && <Gutter rails={rails} colour={colour} />}
      <span className="lg-at">{hm(t.at)}</span>
      <span className="lg-place" style={{ color: `color-mix(in srgb, ${colour} 48%, var(--color-ink))` }}>{t.name}</span>
      <span className="lg-words">
        <span className="lg-said">{t.woke ? <b className="lg-self">{t.woke}</b> : <b>{t.who ?? 'Someone'}</b>} {t.said}{t.more > 0 && <i> · and {many(t.more, 'more message')}</i>}</span>
        {!open && <span className="lg-ans" data-tone={t.runs ? 'live' : t.failed && !t.answer ? 'fault' : undefined}><b>Theseus</b> {answerOf(t)}</span>}
      </span>
      <span className="lg-meta">{t.on > 0 && <span className="lg-on">{wentOn(t.on)}</span>}{t.cut && <span className="lg-on" data-tone="wait">a restart came between</span>}{t.failed && <span className="lg-on" data-tone="fault">{t.answer ? 'then it failed' : 'it failed'}</span>}<span>{many(t.calls, 'call')}{!t.runs && ` · ${took(t.ms)}`}</span><b>{usd(t.usd, 2)}</b></span>
      <ChevronRight size={14} className="lg-chev" />
    </button>
  )
  return open ? <div className="lg-open"><Gutter rails={rails} colour={colour} />{row}<LogTalk talk={t} colour={colour} {...open} /></div> : row
})

const SIGN = { out: '↗', on: '→', ok: '↙', off: '–', fault: '✕', wait: '?' } as const

function LineOf({ l, w, pick, answer }: { l: Line; w: Words; pick: (task: string) => void; answer?: () => void }) {
  const text = l.closed ? `asked you: ${l.text} ${l.closed.how} ${hm(l.closed.at)}.` : l.tone === 'wait' ? `asks you: ${l.text}` : l.tone === 'fault' || l.tone === 'off' ? l.text || 'failed' : l.tone === 'ok' ? `${w.ok}. ${l.text ?? ''}` : w[l.tone]
  return (
    <span className="lg-boat" data-tone={l.tone}>
      <i aria-hidden>{SIGN[l.tone]}</i>
      {l.session ? <button type="button" className="lg-name" title={`Only “${l.name}”`} onClick={() => pick(l.session!)}>{l.name}</button> : <b className="lg-name">{l.name}</b>}
      <span title={l.text}>{text}</span>
      {answer && <button type="button" className="lg-answer" onClick={answer}>Answer</button>}
      {l.ms !== undefined && <em>{took(l.ms)} · {usd(l.usd, 2)}</em>}
    </span>
  )
}

function WorkRow({ b, rails, w, pick, whole, ask, open, answer }: { /** the question it is, its card open or not */ ask?: ConfirmRequest; open?: boolean; answer: (id: string | null) => void; b: Block; rails: readonly Rail[]; w: Words; pick: (task: string) => void; /** nothing is only counted */ whole: boolean }) {
  const lines = whole ? [...b.lines, ...b.more].sort((x, y) => x.at - y.at) : b.lines
  const n = b.lines.length + b.more.length
  return (
    <div className="lg-row lg-work" data-at={b.at}>
      <Gutter rails={rails} />
      <span className="lg-at">{hm(b.at)}</span>
      <span className="lg-place">{w.task[0].toUpperCase() + w.task.slice(1)}{n > 1 && 's'}</span>
      <span className="lg-words">
        {lines.map((l) => <LineOf key={`${l.session}${l.tone}${l.at}`} l={l} w={w} pick={pick} answer={ask && ask.may_answer !== false ? () => answer(open ? null : ask.correlation_id) : undefined} />)}
        {ask && open && <span className="lg-card"><ConfirmCard c={ask} here /></span>}
        {!whole && b.more.length > 0 && (
          <details className="lg-more">
            <summary><i aria-hidden>+</i>{moreWords(b.more, w)}</summary>
            {b.more.map((l) => <LineOf key={`${l.session}${l.tone}${l.at}`} l={l} w={w} pick={pick} />)}
          </details>
        )}
      </span>
    </div>
  )
}

/** A day's name, what was in it, its dollars and his upkeep, which are the river's sums of that day. */
function DayHead({ d, w, now, then }: { d: Day; w: Words; now: number; then?: number }) {
  const today = d.at === midnightOf(now) && !then
  const end = new Date(d.at).setDate(new Date(d.at).getDate() + 1) - 1
  const { data } = useRpc<LedgerSpendResult>('ledger.spend', { by: 'part', since_ms: d.at, ...(today ? {} : { until_ms: Math.min(end, then ?? end) }), limit: 200 }, today ? 15_000 : 0, { enabled: !d.from, ...(today ? {} : { staleTime: Infinity }) })
  const { data: health } = useRpc<Health>('health', undefined, 5000, { enabled: today })
  const sum = (part?: string) => (data?.groups ?? []).filter((g) => !part || g.part === part).reduce((a, g) => a + g.usd, 0)
  // While the past of his upkeep is still counted, its sum is absent and the day's would be too small.
  const ready = !d.from && data && !data.building && data.beside_usd != null
  const judged = data?.groups.find((g) => g.key === 'upkeep:judging')?.flows?.reduce((a, f) => a + f.turns, 0)
  const upkeep = ready ? [judged && `${judged.toLocaleString('en-US')} judged`, today && health && upkeepLine(health, now).words, usd(sum('upkeep'), 2)] : []
  const held = [d.gone ? 'only what went on after it' : d.from && `after ${hm(d.from)}`, many(d.talks, 'talk'), many(d.tasks, w.task), ready && usd(sum(), 2), d.before > 0 && `${many(d.before, 'turn')} of improving himself, before 1 January`]
  return (
    <div className="lg-day">
      <b>{dayName(d.at)}</b><span>{held.filter(Boolean).join(' · ')}</span>
      {upkeep.length > 0 && <span className="lg-up"><HeartPulse size={12} aria-hidden /> Upkeep: {upkeep.filter(Boolean).join(' · ')}</span>}
    </div>
  )
}

const Chip = ({ on, colour, n, press, children }: { on: boolean; colour?: string; n?: number; press: () => void; children: ReactNode }) => (
  <button type="button" className="lg-chip" aria-pressed={on} onClick={press}>{colour && <i className="lg-pen" style={{ background: colour }} />}<b>{children}</b>{n !== undefined && <span>{n}</span>}</button>
)

/** The day by the hour: a mark in its place's colour for each talk, and the grey under them for the tasks. A press goes there. */
function Hours({ hours, colour, go }: { hours: readonly Hour[]; colour: (key: string) => string; go: (at: number) => void }) {
  return (
    <div className="lg-hours" role="group" aria-label="The last 24 hours">
      {hours.map((h, i) => {
        const [hour, held] = [new Date(h.at).getHours(), `${many(h.talks.length, 'talk')}, ${h.work} of his tasks’ comings and goings`]
        return (
          <button key={h.at} type="button" disabled={!h.talks.length && !h.work} data-now={i === hours.length - 1 || undefined} title={`${hm(h.at)}: ${held}`} aria-label={`${hm(h.at)}: ${held}`} onClick={() => go(h.at)}>
            {h.talks.slice(-3).map((k, j) => <i key={j} style={{ background: colour(k.slice(6)) }} />)}<em style={{ height: Math.min(h.work, 3) * 3 }} />
            {hour % 3 === 0 && <small aria-hidden>{String(hour).padStart(2, '0')}</small>}
          </button>
        )
      })}
    </div>
  )
}

/** The foot stays in view while he is at it, and what is read above moves nothing he looks at. */
function useFoot(mark: string, go: string | null) {
  const box = useRef<HTMLDivElement>(null)
  const was = useRef({ near: true, height: 0, mark: '', went: '' })
  useLayoutEffect(() => {
    const [el, w] = [box.current, was.current]
    if (!el) return
    const to = go && w.went !== go ? el.querySelector(go) : null
    if (to) { to.scrollIntoView({ block: 'start' }); w.went = go!; w.near = false }
    else if (w.near) el.scrollTop = el.scrollHeight
    else if (w.mark !== mark) el.scrollTop += el.scrollHeight - w.height
    w.height = el.scrollHeight
    w.mark = mark
  })
  const leave = useCallback(() => { was.current.near = false }, [])
  const seek = useCallback(() => { was.current.went = '' }, [])
  // What he sent comes at the foot.
  const foot = useCallback(() => { was.current.near = true; if (box.current) box.current.scrollTop = box.current.scrollHeight }, [])
  return { box, leave, foot, seek, onScroll: () => { const el = box.current; if (el) was.current.near = el.scrollHeight - el.scrollTop - el.clientHeight < 40 } }
}

function Body({ brass, then }: { brass: boolean; then?: number }) {
  const w = brass ? WORDS.brass : WORDS.simple
  const [params, setParams] = useSearchParams()
  const put = useMemo(() => (p: Record<string, string | null>) => setParams((was) => { for (const [k, v] of Object.entries(p)) if (v) was.set(k, v); else was.delete(k); return was }, { replace: true }), [setParams])
  const tick = useTick(MINUTE)
  const now = then ?? tick
  const nav = useNavigate()
  const at = Number(params.get('at')) || undefined
  const log = useLog(then, at)
  const { confirms, needs, ids } = useWaiting()
  const { data: pl } = useRpc<PlaceListResult>('place.list', undefined, 0)
  const colour = useMemo(() => pennants((pl?.places ?? []).map((p) => p.place)), [pl])
  const show = useMemo<Show>(() => ({ only: params.get('show'), place: params.get('place'), task: params.get('task'), said: params.get('said') === '1' }), [params])
  const waiting = useMemo(() => confirms.map((c) => ({ id: c.correlation_id, session: c.session_id, at: c.requested_at_ms, what: needs?.[c.correlation_id]?.what ?? c.plain?.what ?? 'a question', who: c.plain?.who })), [confirms, needs])
  const closed = useClosed(waiting)
  const read = useMemo(() => {
    if (!log.read) return
    const late = (x?: number) => x !== undefined && then !== undefined && x > then
    // At the time machine's moment what came back later is still out, and nobody knows what was asked.
    const boats = log.read.boats.map((b) => (late(b.end_ms) ? { ...b, end_ms: undefined, line: undefined, state: 'out' as const } : b))
    const asks = then ? [] : [...waiting, ...closed.filter((a) => !waiting.some((x) => x.id === a.id))]
    return { since: log.since, turns: log.read.turns, boats, asks }
  }, [log.read, log.since, waiting, closed, then])
  const all = useMemo(() => (read ? daysOf(read, {}, now) : []), [read, now])
  const days = useMemo(() => (read ? daysOf(read, show, now) : []), [read, show, now])
  const next = useMemo(() => log.day && daysOf({ since: log.day.since, turns: log.day.read.turns, boats: log.day.read.boats, asks: [] }, {}, log.day.since).find((d) => d.at === midnightOf(log.day!.since)), [log.day])
  const talks = all.flatMap((d) => d.rows.flatMap((r) => (r.k === 'talk' ? [r.talk] : [])))
  const names = new Map(all.flatMap((d) => d.rows.flatMap((r) => (r.k === 'work' ? [...r.block.lines, ...r.block.more] : []))).map((l) => [l.session, l.name]))
  const places = [...new Map(talks.map((t) => [t.key, t.name]))].map(([key, name]) => ({ key, name, n: talks.filter((t) => t.key === key).length })).sort((a, b) => b.n - a.n)
  const asked = params.get('turn')
  const open = asked ? talks.find((t) => t.turns.some((x) => x.turn.turn_id === asked))?.id : undefined
  const pick = useMemo(() => (task: string) => put({ task }), [put])
  const near = at && !asked ? days.flatMap((d) => d.rows).map((r) => (r.k === 'work' ? r.block.at : r.at)).find((x) => x >= at) : undefined
  // A link goes where it points, once; a press on a talk leaves the page where it is.
  const [link, follow] = useState(!!asked)
  const { box, leave, foot, seek, onScroll } = useFoot(String(log.since), link ? '#log-open' : near ? `[data-at="${near}"]` : null)
  // What he opens stays where it is.
  const openTalk = talks.find((t) => t.id === open)
  const benches = (log.read?.turns ?? []).filter((t) => t.key.startsWith('place:') && !t.runs && !t.cut).sort((x, y) => x.turn.position - y.turn.position).slice(-BENCHES_N)
  const opened = openTalk && {
    past: !!then, later: talks.filter((t) => t.key === openTalk.key && t.at > openTalk.at), onSent: foot,
    bench: then ? undefined : benches.findLast((b) => openTalk.turns.some((t) => t.turn.turn_id === b.turn.turn_id))?.turn.turn_id,
  }
  const press = useMemo(() => (t: Talk | null) => { leave(); put({ turn: t?.id ?? null, at: t ? String(t.at) : null }) }, [leave, put])
  const today = useParts(midnightOf(now))
  const answer = useMemo(() => (ask: string | null) => { leave(); put({ ask }) }, [leave, put])
  const atWork = useAtWork()
  const working = atWork.filter((a) => a.key.startsWith('work:')).length
  const talking = atWork.filter((a) => a.key.startsWith('place:')).map((a) => a.name.replace(/^The /, 'the '))
  const out = (days.at(-1)?.rows.at(-1)?.rails ?? []).filter((r) => r.how === 'on' || r.how === 'out').map((r): Rail => ({ ...r, how: 'on' }))
  const day = all.find((d) => d.at === midnightOf(now))
  const only = (k: string | null) => () => put({ show: k, place: null, task: null, said: null })
  const plain = !show.only && !show.place && !show.task && !show.said

  const filters = (
    <div className="lg-filters" role="group" aria-label="What is shown">
      <div><h4>Show</h4><Chip on={plain} press={only(null)}>Everything</Chip><Chip on={show.only === 'talk'} n={talks.length} press={only('talk')}>Talk</Chip><Chip on={show.only === 'work'} n={names.size} press={only('work')}>Work</Chip><Chip on={show.only === 'upkeep'} press={only('upkeep')}>Upkeep</Chip></div>
      {show.task && <div><h4>One {w.task}</h4><button type="button" className="lg-chip" aria-pressed onClick={() => put({ task: null })}><b>{names.get(show.task) ?? 'This one'}</b><X size={12} aria-label="Show everything again" /></button></div>}
      {places.length > 0 && <div><h4>One place</h4>{places.map((p) => <Chip key={p.key} on={show.place === p.key} colour={colour(p.key.slice(6))} n={p.n} press={() => put({ place: show.place === p.key ? null : p.key, show: null, task: null })}>{p.name}</Chip>)}</div>}
      <div><h4>Less</h4><Chip on={!!show.said} press={() => put({ said: show.said ? null : '1', show: null, task: null })}>Only what was said to him</Chip></div>
    </div>
  )
  const body = (
    <div className="lg" data-brass={brass || undefined}>
      {filters}
      <Panel help="log.page" actions={brass ? undefined : <Hours hours={hoursOf(all, now)} colour={colour} go={(hour) => { seek(); follow(false); put({ at: String(hour), turn: null }) }} />} className="lg-main" bodyClassName="lg-fill" title={<span className="flex items-center gap-2"><Anchor size={14} aria-hidden /> {then ? `The 24 hours before ${hm(then)}` : log.since > now - 25 * 60 * MINUTE ? 'The last 24 hours' : `Since ${dayName(log.since)}`}</span>}>
        <div ref={box} className="lg-scroll" onScroll={onScroll}>
          {!read && <p className="lg-note">{log.error ? `The log could not be read: ${log.error}` : 'Reading…'}</p>}
          {log.day && <button type="button" className="lg-older" onClick={() => { leave(); log.more() }}><ArrowUp size={13} aria-hidden /> Read on: {midnightOf(log.day.since) === midnightOf(log.since) ? 'the rest of ' : ''}{dayName(log.day.since)}{next && next.talks + next.tasks > 0 && `, ${many(next.talks, 'talk')} and ${many(next.tasks, w.task)}`}</button>}
          {days.map((d) => (
            <section key={d.at}>
              <DayHead d={d} w={w} now={now} then={then} />
              {d.rows.map((r) => r.k === 'talk'
                ? <TalkRow key={r.talk.id} t={r.talk} rails={r.rails} colour={colour(r.talk.key.slice(6))} open={r.talk.id === open ? opened : undefined} press={press} />
                : <WorkRow key={`w${r.at}${r.block.lines[0]?.session}`} b={r.block} rails={r.rails} w={w} pick={pick} ask={confirms.find((c) => r.block.lines.some((l) => l.ask === c.correlation_id))} open={r.block.lines.some((l) => l.ask && l.ask === params.get('ask'))} answer={answer} whole={show.only === 'work' || !!show.task} />)}
            </section>
          ))}
          {read && !then && (
            <div className="lg-row lg-work lg-now">
              <Gutter rails={out} />
              <span className="lg-at">now</span><span className="lg-place">{talking.length ? 'He talks' : working ? 'He works' : 'At rest'}</span>
              <span className="lg-words"><span className="lg-said">{talking.length ? `He is talking in ${talking.join(' and ')}` : 'Nobody is talking with him'}; {working ? many(working, w.task) : `no ${w.task}`} at work.{!then && ' Open a talk to answer in its place.'}</span></span>
            </div>
          )}
        </div>
      </Panel>
    </div>
  )
  const money = !today.ready ? '—' : usd(today.total, 2)
  const stats = [[day?.talks ?? 0, then ? 'talks' : 'talks today'], [day?.tasks ?? 0, `${w.task}s`]] as const
  if (brass) return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex flex-wrap items-baseline gap-x-4">
        <h1 className="ship-title !text-[26px]">The Ship’s Log</h1>
        <span className="num text-[12px] text-ink-dim">{stats.map(([n, l]) => <span key={l}><b className="text-ink">{n}</b> {l} · </span>)}{then ? 'that day' : <><b className="text-live">{working}</b> at work · <b className="text-money">{money}</b> today</>}</span>
      </div>
      {body}
    </div>
  )
  return (
    <Page fill title="Log" sub="Everything Theseus heard, said and did, in one line of time." stats={<>{stats.map(([n, l]) => <Stat key={l} n={n} label={l} />)}<Stat n={working} label="at work" tone="live" />{ids.length > 0 && <Stat n={ids.length} label={ids.length === 1 ? 'asks you' : 'ask you'} tone="wait" onClick={() => void nav('/')} title="Answer on Ops" />}<Stat n={money} label="today" tone="money" /></>}>
      {body}
    </Page>
  )
}

export default function Log({ brass = false }: { brass?: boolean }) {
  const t = useAsOf((s) => s.t)
  // To the minute, so that a drag asks a few times and no more.
  const then = brass && t !== null ? Math.ceil(t / MINUTE) * MINUTE : undefined
  return <Body key={then ?? 0} brass={brass} then={then} />
}

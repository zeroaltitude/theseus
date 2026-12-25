// Today, and the six days after it (GitHub issues 157 and 167): his calendar beside his tasks, each task with what Theseus
// does about it, in the daemon's words (`project.today`). An event is a line of its own look: it is his calendar's, it is
// moved and written there, and it opens here with its place and its links. A task is the line it is everywhere, and opens
// beside this list. Nothing of the calendar is kept: not in the address, not in this browser.
import { Fragment, useState, type ReactNode } from 'react'
import { BellRing, CalendarDays, ChevronRight, CircleAlert, ExternalLink, Lock, MapPin, Video } from 'lucide-react'
import type { CalendarWindow, DayEvent, DayItem, TodayResult } from '@protocol'
import { cn } from '@/lib/format'
import { eventFacts, hatch, stateOf } from '@/ops/calendar'
import { Said } from '@/plan/Acts'
import type { Book } from './model'
import { TaskLine } from './Inbox'
import { Shell } from './Lists'
import { aheadOf, countOf, freeWords, isPast, nowAt, slotsOf, startWords, unreadOf, type Slot } from './day'
import { Empty } from './parts'

export function Today({ data, error, book, now, sel, onPick, onBack, onWaiting }: { data: TodayResult | undefined; error?: string; book: Book; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void; /** the list of what waits for him */ onWaiting: () => void }) {
  const frame = { today: true, onBack, icon: <CalendarDays size={14} />, title: 'Today', n: countOf(data, now) }
  if (!data) return <Shell {...frame}><Empty icon={CalendarDays}>{error ?? 'Reading…'}</Empty></Shell>
  const [today] = data.days
  const line = { book, now, sel, onPick, calendars: data.calendars }
  const unread = unreadOf(data)
  const slots = today ? slotsOf(today) : []
  const mark = nowAt(slots, now)
  return (
    <Shell {...frame} extra={today && <span className="wk-date-now">{today.words}</span>}>
      <Said except={[sel]} className="wk-said" />
      <States of={unread} />
      {!slots.length && <p className="wk-quiet !px-[18px] !pt-4">{unread.length ? 'Nothing is known to be on today.' : 'Nothing is on today.'}</p>}
      <div className="wk-lines wk-day" data-day={today?.day}>
        {slots.map((s, i) => <Fragment key={s.key}>{mark === i && <Now />}<Line s={s} past={isPast(s, now)} {...line} /></Fragment>)}
        {slots.length > 0 && mark === slots.length && <Now />}
      </div>
      {data.asks.length > 0 && <button type="button" className="wk-asks" onClick={onWaiting}><CircleAlert size={14} aria-hidden /><span><b className="num">{data.asks.length}</b> {data.asks.length === 1 ? 'other task asks' : 'other tasks ask'} you something</span><ChevronRight size={14} aria-hidden /></button>}
      <Part name="Late" list={data.late} {...line} />
      <Part name="Theseus is on it" list={data.working} {...line} />
      {aheadOf(data).map((a) => (
        <Fragment key={a.day?.day ?? a.free[0].day}>
          {a.day && <><h2 className="wk-when">{a.day.words}</h2><div className="wk-lines wk-day" data-day={a.day.day}>{slotsOf(a.day).map((s) => <Line key={s.key} s={s} {...line} />)}</div></>}
          {a.free.length > 0 && <p className="wk-quiet !px-[18px]">{freeWords(a.free, unread.length > 0)}</p>}
        </Fragment>
      ))}
      <States of={data.calendars.filter((c) => c.status === 'busy_only')} />
    </Shell>
  )
}

/** How a calendar stands that is not read whole, and what mends it. */
const States = ({ of }: { of: readonly CalendarWindow[] }) => of.map((c) => { const s = stateOf(c); return <p key={c.id} className="wk-quiet wk-unread" role="status"><b>{c.label}</b>: {s.words}. {s.fix}</p> })

/** What is left of today, for the last column of a very wide screen. */
export function TodayLeft({ data, now, onOpen }: { data: TodayResult; now: number; onOpen: () => void }) {
  const left = data.days[0] ? slotsOf(data.days[0]).filter((s) => !isPast(s, now)) : []
  const unread = unreadOf(data).length
  return (
    <>
      <h3 className="simple-eyebrow">Today <span className="num">{countOf(data, now)}</span></h3>
      {left.length + data.late.length ? <div className="wk-lines">{left.slice(0, 8).map((s) => (
        <button key={s.key} type="button" className="simple-row wk-date" onClick={onOpen}><time>{s.kind === 'event' ? (s.event.event.all_day ? 'all day' : s.event.at.split('\u2013')[0]) : s.item.at}</time><span className="min-w-0 flex-1"><span className="simple-row-title block">{s.kind === 'event' ? s.event.event.title || 'Busy' : s.item.title}</span><span className="simple-row-sub block">{s.kind === 'event' ? data.calendars[s.event.calendar]?.label : `${startWords(s.item)}${s.item.starts ? s.item.does : capital(s.item.does)}`}</span></span></button>
      ))}{data.late.length > 0 && <button type="button" className="simple-row wk-date" onClick={onOpen}><time data-late="">late</time><span className="simple-row-title block">{data.late.length === 1 ? data.late[0].title : `${data.late.length} tasks`}</span></button>}</div> : <p className="wk-quiet">{unread ? 'Nothing is known to be on' : 'Nothing is on'} for the rest of today.</p>}
      {unread > 0 && <button type="button" className="simple-row wk-date wk-part-read" onClick={onOpen}><CircleAlert size={14} aria-hidden /><span className="min-w-0 flex-1">{unread === 1 ? 'A calendar' : `${unread} calendars`} could not be read</span></button>}
    </>
  )
}

const Now = () => <div className="wk-now" role="separator" aria-label="now" />

interface LineOf { book: Book; now: number; sel: string | null; onPick: (id: string) => void; calendars: readonly CalendarWindow[] }

function Part({ name, list, ...p }: LineOf & { name: string; list: readonly DayItem[] }) {
  if (!list.length) return null
  return <><h2 className="wk-when">{name} <span className="num">{list.length}</span></h2><div className="wk-lines">{list.map((item) => <Task key={item.id} item={item} {...p} />)}</div></>
}

function Line({ s, past, ...p }: LineOf & { s: Slot; past?: boolean }) {
  return s.kind === 'event'
    ? <Event e={s.event} cal={p.calendars[s.event.calendar]} past={past} />
    : <At at={`${s.item.starts ? 'from ' : ''}${s.item.at ?? ''}${s.item.due ? `, due ${s.item.due}` : ''}`} past={past}><Task item={s.item} {...p} /></At>
}

const capital = (s: string) => s && s[0].toUpperCase() + s.slice(1)

/** A thing beside its time. */
const At = ({ at, past, children }: { at: string; past?: boolean; children: ReactNode }) => <div className="wk-slot" data-past={past ? '' : undefined}><time className="num">{at}</time>{children}</div>

function Task({ item, book, now, sel, onPick }: LineOf & { item: DayItem }) {
  const e = book.byRecord.get(item.id)
  const said = capital(item.does)
  const does = `${said}${item.late_days ? `${item.does ? ', ' : ''}${item.late_days === 1 ? 'a day' : `${item.late_days} days`} late` : ''}`
  if (e) return <TaskLine e={e} says={does} now={now} current={sel === e.id} onPick={onPick} />
  // A reminder of his own is no task, and has no page.
  return <div className="wk-task"><p className="simple-row wk-line wk-still"><BellRing size={15} aria-hidden className="wk-bell" /><span className="min-w-0 flex-1"><span className="simple-row-title block">{item.title}</span><span className="simple-row-sub block">{does}</span></span></p></div>
}

/** An event: its calendar's own colour at its side, its name, and, when it is opened, all that his calendar says of it. */
function Event({ e, cal, past }: { e: DayEvent; cal: CalendarWindow | undefined; past?: boolean }) {
  const [open, setOpen] = useState(false)
  if (!cal) return null
  const f = eventFacts(e.event, cal, false)
  return (
    <At at={e.at} past={past}>
      <div className="wk-event" style={{ '--cal': cal.color } as React.CSSProperties} data-open={open ? '' : undefined}>
        <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
          <i aria-hidden style={{ background: e.event.busy ? hatch(cal.color, cal.sensitive, true) : cal.color }} />
          <span className="min-w-0 flex-1"><span className="simple-row-title block">{f.block}</span>
            <span className="simple-row-sub block">{cal.label}{cal.sensitive && <Lock size={11} role="img" aria-label=", a calendar marked sensitive" className="wk-lock" />}{f.location && ` · ${f.location}`}{e.clash && <span className="text-wait"> · at the same time as another</span>}</span></span>
        </button>
        {f.call && <a className={cn('pl-btn', 'wk-join')} href={f.call} target="_blank" rel="noreferrer"><Video size={13} aria-hidden /> Join</a>}
        {open && (
          <div className="wk-event-more">
            <dl>{f.facts.filter(([k]) => !['place', 'call', 'calendar'].includes(k)).map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}{f.location && <div><dt><MapPin size={12} aria-hidden /> place</dt><dd>{f.location}</dd></div>}</dl>
            {e.event.html_link && <a className="pl-link" href={e.event.html_link} target="_blank" rel="noreferrer"><ExternalLink size={12} aria-hidden /> Change it in Google Calendar</a>}
          </div>
        )}
      </div>
    </At>
  )
}

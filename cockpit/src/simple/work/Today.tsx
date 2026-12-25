// Today, and the six days after it (GitHub issues 157 and 167): his calendar beside his tasks, each task with what Theseus
// does about it, in the daemon's words (`project.today`). An event is a line of its own look: it is his calendar's, it is
// moved and written there, and it opens here with its place and its links. A task is the line it is everywhere, and opens
// beside this list. Nothing of the calendar is kept: not in the address, not in this browser.
import { Fragment, useState, type ReactNode } from 'react'
import { BellRing, CalendarDays, ExternalLink, MapPin, Video } from 'lucide-react'
import type { CalendarWindow, DayEvent, DayItem, TodayResult } from '@protocol'
import { cn } from '@/lib/format'
import { calName, eventFacts, hatch, stateOf } from '@/ops/calendar'
import { Said } from '@/plan/Acts'
import type { Book } from './model'
import { TaskLine } from './Inbox'
import { Shell } from './Lists'
import { aheadOf, countOf, freeWords, isPast, nowAt, slotsOf, type Slot } from './day'
import { Empty } from './parts'

export function Today({ data, error, book, now, sel, onPick, onBack }: { data: TodayResult | undefined; error?: string; book: Book; now: number; sel: string | null; onPick: (id: string) => void; onBack: () => void }) {
  const frame = { today: true, onBack, icon: <CalendarDays size={14} />, title: 'Today', n: countOf(data, now) }
  if (!data) return <Shell {...frame}><Empty icon={CalendarDays}>{error ?? 'Reading…'}</Empty></Shell>
  const [today] = data.days
  const line = { book, now, sel, onPick, calendars: data.calendars }
  const unread = data.calendars.filter((c) => c.status !== 'ok' && c.status !== 'off')
  const slots = today ? slotsOf(today) : []
  const mark = nowAt(slots, now)
  return (
    <Shell {...frame} extra={today && <span className="wk-date-now">{today.words}</span>}>
      <Said except={[sel]} className="wk-said" />
      {!slots.length && <p className="wk-quiet !px-[18px] !pt-4">Nothing is on today.</p>}
      <div className="wk-lines wk-day" data-day={today?.day}>
        {slots.map((s, i) => <Fragment key={s.key}>{mark === i && <Now />}<Line s={s} past={isPast(s, now)} {...line} /></Fragment>)}
        {slots.length > 0 && mark === slots.length && <Now />}
      </div>
      <Part name="Needs you" list={data.asks} {...line} />
      <Part name="Late" list={data.late} {...line} />
      <Part name="Theseus is on it" list={data.working} {...line} />
      {aheadOf(data).map((a) => (
        <Fragment key={a.day?.day ?? a.free[0].day}>
          {a.day && <><h2 className="wk-when">{a.day.words}</h2><div className="wk-lines wk-day" data-day={a.day.day}>{slotsOf(a.day).map((s) => <Line key={s.key} s={s} {...line} />)}</div></>}
          {a.free.length > 0 && <p className="wk-quiet !px-[18px]">{freeWords(a.free)}</p>}
        </Fragment>
      ))}
      {unread.map((c) => { const s = stateOf(c); return <p key={c.id} className="wk-quiet !px-[18px] !pt-3" role="status"><b>{calName(c)}</b>: {s.words}. {s.fix}</p> })}
    </Shell>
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
    : <At at={`${s.item.starts ? 'from ' : ''}${s.item.at ?? ''}`} past={past}><Task item={s.item} {...p} /></At>
}

/** A thing beside its time. */
const At = ({ at, past, children }: { at: string; past?: boolean; children: ReactNode }) => <div className="wk-slot" data-past={past ? '' : undefined}><time className="num">{at}</time>{children}</div>

function Task({ item, book, now, sel, onPick }: LineOf & { item: DayItem }) {
  const e = book.byRecord.get(item.id)
  const does = `${item.does}${item.late_days ? `${item.does ? ', ' : ''}${item.late_days === 1 ? 'a day' : `${item.late_days} days`} late` : ''}`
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
            <span className="simple-row-sub block">{calName(cal)}{f.location && ` · ${f.location}`}{e.clash && <span className="text-wait"> · at the same time as another</span>}</span></span>
        </button>
        {f.call && <a className={cn('pl-btn', 'wk-join')} href={f.call} target="_blank" rel="noreferrer"><Video size={13} aria-hidden /> Join</a>}
        {open && (
          <div className="wk-event-more">
            <dl>{f.facts.filter(([k]) => k !== 'place' && k !== 'call').map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}{f.location && <div><dt><MapPin size={12} aria-hidden /> place</dt><dd>{f.location}</dd></div>}</dl>
            {e.event.html_link && <a className="pl-link" href={e.event.html_link} target="_blank" rel="noreferrer"><ExternalLink size={12} aria-hidden /> Change it in Google Calendar</a>}
          </div>
        )}
      </div>
    </At>
  )
}

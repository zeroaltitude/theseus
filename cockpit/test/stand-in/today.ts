// The stand-in's `project.today` (GitHub issues 157 and 167): an invented calendar beside the made-up world's tasks, put
// together as the daemon does (`theseus_core::project::today`, tested there), so that the pages have something true to show.
import type { CalendarEvent, CalendarWindow, Day, DayItem, TaskRecord, TodayResult } from '../../src/protocol.gen/index.ts'
import { placeOf } from '../../src/lib/plans.ts'
import type { Made } from './data.ts'

const pad = (n: number) => String(n).padStart(2, '0')
const hm = (ms: number) => { const d = new Date(ms); return `${pad(d.getHours())}:${pad(d.getMinutes())}` }
const words = (ms: number) => new Date(ms).toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' }).replace(',', '')

/** Two invented calendars, their events on days from today. */
export function calendarsOf(now: number): CalendarWindow[] {
  const at = (day: number, h: number, m = 0) => { const d = new Date(now); return new Date(d.getFullYear(), d.getMonth(), d.getDate() + day, h, m).getTime() }
  const ev = (key: string, title: string, from: number, to: number, more: Partial<CalendarEvent> = {}): CalendarEvent => ({ key, title, start_ms: from, end_ms: to, all_day: false, attendees: 0, organizer_self: true, html_link: `https://calendar.example/${key}`, busy: false, ...more })
  return [
    { id: 'home', label: 'Home', color: '#3f7fbf', sensitive: false, status: 'ok', detail: '', events: [
      ev('high', 'Spring tide', at(0, 0), at(1, 0), { all_day: true }),
      ev('harbour', 'Harbour committee', at(0, 9), at(0, 9, 45), { attendees: 6, location: 'The net loft, upstairs', call: 'https://meet.example/harbour' }),
      ev('glazier', 'The glazier comes to measure', at(0, 9, 30), at(0, 10), { location: 'Lamp room' }),
      ev('choir', 'Choir', at(0, 19, 30), at(0, 21)),
      ev('ferry', 'Ferry to the mainland', at(2, 7, 40), at(2, 9, 10), { location: 'Pier 2' }),
      ev('supper', 'Supper with the neighbours', at(5, 18), at(5, 21)),
    ] },
    { id: 'ward', label: 'The ward', color: '#9a6fb0', sensitive: true, status: 'busy_only', detail: '', events: [ev('busy1', '', at(0, 13), at(0, 14), { title: undefined, busy: true })] },
    { id: 'boat', label: 'Boat club', color: '#c08a2e', sensitive: false, status: 'unreachable', detail: '', events: [] },
  ]
}

/** What is on for `days` days, of the world `w` at `now`. */
export function todayOf(w: Made, now: number, days: number): TodayResult {
  const start = new Date(new Date(now).setHours(0, 0, 0, 0)).getTime()
  const span = Array.from({ length: days }, (_, i) => { const d = new Date(start); const from = new Date(d.getFullYear(), d.getMonth(), d.getDate() + i).getTime(); return { from, to: new Date(d.getFullYear(), d.getMonth(), d.getDate() + i + 1).getTime() } })
  const by = new Map(w.records.map((r) => [r.id, r]))
  const rank = new Map(w.next.map((id, i) => [id, i]))
  const open = w.records.filter((r) => !r.session && !['done', 'failed', 'abandoned'].includes(r.state) && (r.kind === 'milestone' ? !['done', 'abandoned'].includes(by.get(r.parent ?? '')?.state ?? 'done') : !!w.stages[r.id])).sort((a, b) => (rank.get(a.id) ?? 1e9) - (rank.get(b.id) ?? 1e9))
  const item = (r: TaskRecord, at?: number): DayItem => {
    const s = w.stages[r.id]
    const its = r.owner === 'theseus'
    const does = !s ? '' : s.stage === 'blocked' || s.stage === 'failed' ? s.line : s.stage === 'in_progress' ? (s.run ? 'Theseus is on it' : s.line) : s.stage === 'ready' ? 'Theseus starts on it' : s.stage === 'scheduled' && at ? (its ? 'Theseus starts on it' : 'Theseus reminds you') : s.stage === 'paused' ? 'paused' : 'yours'
    return { id: r.id, title: r.title, kind: r.kind === 'milestone' ? 'milestone' : 'task', starts: false, place: placeOf(r.parent, by), stage: s, does, ...(at != null ? { at_ms: at, at: hm(at) } : {}) }
  }
  const out: TodayResult = { days: [], late: [], working: [], asks: [], calendars: calendarsOf(now).map((c) => ({ ...c, events: [] })) }
  const events = calendarsOf(now).flatMap((c, calendar) => c.events.map((event) => ({ calendar, event })))
  out.days = span.map((s): Day => {
    const on = events.filter(({ event: e }) => e.start_ms < s.to && e.end_ms > s.from).sort((a, b) => Number(b.event.all_day) - Number(a.event.all_day) || a.event.start_ms - b.event.start_ms)
    const clash = (a: CalendarEvent, b: CalendarEvent) => a !== b && !a.all_day && !b.all_day && !a.busy && !b.busy && a.start_ms < b.end_ms && b.start_ms < a.end_ms
    const items = open.filter((r) => r.due_at_ms != null && r.due_at_ms >= s.from && r.due_at_ms < s.to).map((r) => item(r, r.due_at_ms!)).sort((a, b) => a.at_ms! - b.at_ms!)
    if (s === span[0]) items.push({ id: 'wak_bread', title: 'Take the bread out', kind: 'reminder', at_ms: s.from + 17.5 * 3_600_000, at: '17:30', starts: false, does: 'Theseus reminds you' })
    const d = new Date(s.from)
    return { day: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`, words: words(s.from), from_ms: s.from, to_ms: s.to, items: items.sort((a, b) => a.at_ms! - b.at_ms!), events: on.map((x) => ({ ...x, at: x.event.all_day ? 'all day' : `${hm(x.event.start_ms)}–${hm(x.event.end_ms)}`, clash: on.some((y) => clash(x.event, y.event)) })) }
  })
  const end = span[span.length - 1].to
  for (const r of open) {
    const s = w.stages[r.id]
    if (r.due_at_ms != null && r.due_at_ms < start) out.late.push({ ...item(r), at_ms: r.due_at_ms, late_days: Math.floor((start - r.due_at_ms) / 86_400_000) + 1 })
    else if (r.due_at_ms != null && r.due_at_ms < end) continue
    else if (s?.asks) out.asks.push(item(r))
    else if (s && ['in_progress', 'ready'].includes(s.stage)) out.working.push(item(r))
  }
  return out
}

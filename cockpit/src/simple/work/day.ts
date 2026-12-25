// What is on, as the Work page draws it (GitHub issues 157 and 167): `project.today`'s answer, each day as one list by the
// clock, and what the number beside Today counts. The daemon decides what is on which day and what Theseus does about it;
// this only puts events and tasks into one list. Pure: test/simple-day.test.ts.
import type { CalendarWindow, Day, DayEvent, DayItem, TodayResult } from '../../protocol.gen/index.ts'

export type Slot = { kind: 'event'; key: string; at: number; event: DayEvent } | { kind: 'item'; key: string; at: number; item: DayItem }

/** A day's events and tasks by the clock, the all-day events first; of two at one time the event is first. */
export function slotsOf(d: Day): Slot[] {
  const slots: Slot[] = [
    ...d.events.map((event): Slot => ({ kind: 'event', key: `e:${event.calendar}:${event.event.key}`, at: event.event.all_day ? -Infinity : event.event.start_ms, event })),
    ...d.items.map((item): Slot => ({ kind: 'item', key: `${item.id}:${item.starts ? 'starts' : 'due'}`, at: item.at_ms ?? Infinity, item })),
  ]
  return slots.sort((a, b) => (a.at === b.at ? 0 : a.at - b.at))
}

/** What the time beside a thing is, where that is its start and not when it is due: `Starts then, due 17:00: `. */
export const startWords = (i: Pick<DayItem, 'starts' | 'due'>): string => (i.starts ? `Starts then${i.due ? `, due ${i.due}` : ''}: ` : '')

/** Where now stands in today's list: before the first thing whose time is still to come; none where all of it is, or the
 *  day has none. */
export function nowAt(slots: readonly Slot[], now: number): number | null {
  const i = slots.findIndex((s) => s.at > now)
  const past = i < 0 ? slots.length : i
  // The all-day events are neither before nor after.
  return slots.slice(0, past).some((s) => s.at > -Infinity) ? past : null
}

/** Whether a thing of today is behind him: an event that has ended, a reminder that has gone off. A task stays until it is
 *  done. */
export const isPast = (s: Slot, now: number): boolean => (s.kind === 'event' ? !s.event.event.all_day && Math.max(s.event.event.end_ms, s.event.event.start_ms + 1) <= now : s.item.kind === 'reminder' && s.at <= now)

/** What the number beside Today counts: what is on today and still ahead, and what is late. */
export const countOf = (t: TodayResult | undefined, now: number): number => (t?.days[0] ? slotsOf(t.days[0]).filter((s) => !isPast(s, now)).length + t.late.length : 0)

/** The days after today: those with something on them, each with the free ones right after it, which are one line. */
export interface Ahead { day?: Day; free: Day[] }
export function aheadOf(t: TodayResult): Ahead[] {
  const out: Ahead[] = []
  for (const d of t.days.slice(1)) {
    if (d.events.length || d.items.length) out.push({ day: d, free: [] })
    else if (out.length) out[out.length - 1].free.push(d)
    else out.push({ free: [d] })
  }
  return out
}

/** The calendars that could not be read: what is on in them is not known, and no day is called free. The daemon's rule
 *  (`TodayResult::unread`): one that is off is his own choice, and one that tells only when he is busy was read. */
export const unreadOf = (t: Pick<TodayResult, 'calendars'>): CalendarWindow[] => t.calendars.filter((c) => !['ok', 'busy_only', 'off'].includes(c.status))

/** `Nothing on Sun 27 Dec and Mon 28 Dec.`; `known`: not every calendar could be read. */
export const freeWords = (free: readonly Pick<Day, 'words'>[], known = false): string => {
  const names = free.map((d) => d.words)
  return `Nothing${known ? ' known' : ''} on ${names.length > 1 ? `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}` : names[0]}.`
}

const itemsOn = (days: readonly Day[]) => days.flatMap((d) => slotsOf(d).flatMap((s) => (s.kind === 'item' ? [s.item] : [])))
/** The tasks a list of the day holds, in the order it draws them: what `j` and `k` walk. */
export const tasksIn = (t: TodayResult): string[] => [...new Set([...itemsOn(t.days.slice(0, 1)), ...t.late, ...t.working, ...itemsOn(t.days.slice(1))].filter((i) => i.kind !== 'reminder').map((i) => i.id))]

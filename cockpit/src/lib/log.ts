// The Log (352): one line of time made of `log.read`'s turns and tasks. A talk is a turn that something opened and the turns
// that went on from it in the same session. The tasks between two talks are one block of a few lines. Pure: test/log.test.ts.
import type { ConfirmResolved, LogBoat, LogResult, LogTurn, PlaceInfo, SessionInfo } from '@protocol'

const DAY_MS = 86_400_000
const startOf = (t: LogTurn) => t.turn.at_ms - t.turn.ms
export const midnightOf = (at: number) => new Date(at).setHours(0, 0, 0, 0)

export interface Talk {
  /** Its first turn's id: what the address calls it. */
  id: string
  key: string; name: string; session: string
  at: number
  turns: LogTurn[]
  woke?: string; who?: string; said?: string
  /** The last thing he said in it; none yet while he is at it. */
  answer?: string
  /** How many times he went on by himself. */
  on: number
  /** How many more messages reached him in it. */
  more: number
  calls: number; ms: number; usd: number
  /** Its last turn goes on, or failed; a restart cut one of them off. */
  runs: boolean; failed: boolean; cut: boolean
}

/** It began, worked, came back, was stopped, failed, or asks. */
export type Tone = 'out' | 'on' | 'ok' | 'off' | 'fault' | 'wait'
const ENDED: Partial<Record<LogBoat['state'], 'ok' | 'off'>> = { reported: 'ok', stopped: 'off' }
const ended = (b: LogBoat) => ENDED[b.state] ?? 'fault'
export interface Closed { how: string; at: number }
export interface Line { at: number; tone: Tone; name: string; session?: string; text?: string; ms?: number; usd?: number; /** the question it is, and how and when it was closed */ ask?: string; closed?: Closed }
export interface Block { at: number; lines: Line[]; /** those that are only counted until he asks for them */ more: Line[] }
export type Rail = { col: number; how: 'on' | 'out' | 'back' | 'dot'; tone: 'live' | 'ok' | 'off' | 'fault' | 'wait' }
export type Row = ({ k: 'talk'; talk: Talk } | { k: 'work'; block: Block }) & { at: number; rails: Rail[] }
export interface Day {
  at: number
  /** What was read of it begins then, when that is not its midnight. */
  from?: number
  /** It lies wholly before what was read: here is a talk that went on from it, and no more. */
  gone: boolean
  rows: Row[]
  talks: number; tasks: number
  /** The turns of the self-improvement that is gone, which are one line. */
  before: number
}
/** A question that waits for him, in the session it was asked in. */
export interface Ask { id: string; session: string; at: number; what: string; who?: string; closed?: Closed }

/** Only what: talk, work or upkeep; one place; one task; and only what somebody said to him. */
export interface Show { only?: string | null; place?: string | null; task?: string | null; said?: boolean }

/** The talks, in the order they began. A turn that goes on belongs to the talk of the turn before it in its session, but for a
 *  late result: that one answers the talk in which its call was made, whatever was asked since. */
export function talksOf(turns: readonly LogTurn[]): Talk[] {
  const said = new Map<string, { at: number; talk: Talk }[]>()
  const out: Talk[] = []
  for (const t of [...turns].sort((a, b) => startOf(a) - startOf(b) || a.turn.position - b.turn.position)) {
    if (!t.key.startsWith('place:')) continue
    const its = said.get(t.turn.session_id) ?? []
    let talk = (t.since_ms ? its.findLast((x) => x.at <= t.since_ms!) : its.at(-1))?.talk
    if (!t.on || !talk) {
      talk = { id: t.turn.turn_id, key: t.key, name: t.name, session: t.turn.session_id, at: startOf(t), turns: [], woke: t.on ? 'He went on' : t.woke, who: t.who, said: t.said, on: 0, more: 0, calls: 0, ms: 0, usd: 0, runs: false, failed: false, cut: false }
      out.push(talk)
    } else talk.on++
    said.set(talk.session, [...its, { at: startOf(t), talk }])
    talk.turns.push(t)
    talk.more += t.more ?? 0
    talk.calls += t.turn.calls
    talk.ms += t.turn.ms
    talk.usd += t.turn.usd
    talk.runs = !!t.runs
    talk.failed = !!t.turn.failed
    talk.cut ||= !!t.cut
    talk.answer = t.answer ?? talk.answer
  }
  return out
}

/** What a task did in the day that begins at `day`: that it began, how it ended, or only that it worked. */
function linesOf(b: LogBoat, day: number, until: number): Line[] {
  const within = (at: number | undefined): at is number => at !== undefined && at >= day && at < until
  const its = { name: b.name, session: b.session_id }
  const out: Line[] = []
  if (within(b.start_ms)) out.push({ ...its, at: b.start_ms, tone: 'out' })
  if (within(b.end_ms)) out.push({ ...its, at: b.end_ms, tone: ended(b), text: b.line, ms: b.end_ms - b.start_ms, usd: b.usd })
  const worked = b.turns.filter(within)
  if (!out.length && worked.length) out.push({ ...its, at: Math.max(...worked), tone: 'on' })
  return out
}

const NAMED = 2
const must = (l: Line) => l.tone === 'fault' || l.tone === 'wait'

/** The lines between two talks: what failed or asks is named, and two of the rest, those that came back first. */
export function blockOf(lines: readonly Line[]): Block {
  // One that began and came back in the same stretch is one line.
  const back = new Set(lines.filter((l) => l.ms !== undefined).map((l) => l.session))
  const all = lines.filter((l) => l.tone !== 'out' || !back.has(l.session))
  const rest = all.filter((l) => !must(l)).sort((a, b) => Number(b.tone === 'ok') - Number(a.tone === 'ok') || a.at - b.at)
  const more = new Set(rest.slice(Math.max(0, NAMED - (all.length - rest.length))))
  return { at: all[0].at, lines: all.filter((l) => !more.has(l)), more: all.filter((l) => more.has(l)) }
}

const RAILS = 5
/** Each task's rail: the first of five that is free when it begins. A sixth at once has none. */
export function railsOf(boats: readonly LogBoat[]): Map<string, number> {
  const free: number[] = Array(RAILS).fill(-Infinity)
  const out = new Map<string, number>()
  for (const b of [...boats].sort((x, y) => x.start_ms - y.start_ms)) {
    const col = free.findIndex((until) => until <= b.start_ms)
    if (col < 0) continue
    free[col] = b.end_ms ?? Infinity
    out.set(b.session_id, col)
  }
  return out
}

export interface Read { since: number; turns: readonly LogTurn[]; boats: readonly LogBoat[]; asks: readonly Ask[] }

/** The days that were read, each with its rows, the oldest first. Every turn is in one talk, or in one task's line. */
export function daysOf({ since, turns, boats, asks }: Read, show: Show = {}, now = Date.now()): Day[] {
  const talks = talksOf(turns)
  const before = turns.filter((t) => t.key === 'work:self-before')
  const named = new Map<string, string>([...talks.map((t) => [t.session, t.name] as const), ...boats.map((b) => [b.session_id, b.name] as const)])
  const asked: Line[] = asks.map((a) => ({ at: a.at, tone: 'wait', name: named.get(a.session) ?? a.who ?? 'A task', session: a.session, text: a.what, ask: a.id, closed: a.closed }))
  const waits = new Map(asks.filter((a) => !a.closed).map((a) => [a.session, a.at]))
  const cols = railsOf(boats)
  const starts = new Set([...talks.map((t) => t.at), ...asked.map((l) => l.at), ...before.map((t) => t.turn.at_ms), ...boats.flatMap((b) => [b.start_ms, b.end_ms ?? 0, ...b.turns]).filter((at) => at >= since), now].map(midnightOf))
  const withTalk = !show.only || show.only === 'talk'
  const withWork = (!show.only || show.only === 'work') && !show.said && !show.place
  const out: Day[] = [...starts].sort((a, b) => a - b).map((at) => {
    const until = new Date(at).setDate(new Date(at).getDate() + 1)
    const within = (x: number) => x >= at && x < until
    const its = talks.filter((t) => within(t.at))
    const work = boats.flatMap((b) => linesOf(b, Math.max(at, since), until))
    const talk = withTalk && !show.task ? its.filter((t) => (!show.place || t.key === show.place) && (!show.said || (!t.woke && !!t.said) || t.more > 0)) : []
    const lines = withWork ? [...work, ...asked.filter((l) => within(l.at))].filter((l) => !show.task || l.session === show.task) : []
    const marks = [...talk.map((t) => ({ at: t.at, talk: t, line: undefined })), ...lines.map((l) => ({ at: l.at, talk: undefined, line: l }))].sort((a, b) => a.at - b.at || Number(!a.talk) - Number(!b.talk))
    const rows: Row[] = []
    let open: Line[] = []
    const shut = () => { if (open.length) rows.push({ k: 'work', at: open[0].at, block: blockOf(open), rails: [] }); open = [] }
    for (const m of marks) {
      // A question stands by itself: it is answered where it stands.
      if (m.line && m.line.tone !== 'wait') { open.push(m.line); continue }
      shut()
      if (m.talk) rows.push({ k: 'talk', at: m.at, talk: m.talk, rails: [] })
      else if (m.line) rows.push({ k: 'work', at: m.at, block: blockOf([m.line]), rails: [] })
    }
    shut()
    return { at, from: at < since ? since : undefined, gone: until <= since, rows, talks: its.length, tasks: new Set(work.filter((l) => l.tone !== 'on').map((l) => l.session)).size, before: before.filter((t) => within(t.turn.at_ms)).length }
  })
  if (withWork && !show.only) lay(out.flatMap((d) => d.rows), since, boats, cols, waits)
  return out.filter((d) => d.rows.length || d.talks || d.tasks || d.before || d.at === midnightOf(now))
}

/** Each row's rails: what is out beside it, begins in it, or comes back. */
function lay(rows: Row[], since: number, boats: readonly LogBoat[], cols: ReadonlyMap<string, number>, waits: ReadonlyMap<string, number>): void {
  rows.forEach((r, i) => {
    const from = i ? r.at : since
    const to = rows[i + 1]?.at ?? Infinity
    for (const b of boats) {
      const col = cols.get(b.session_id)
      if (col === undefined || b.start_ms >= to || (b.end_ms ?? Infinity) < from) continue
      const begins = b.start_ms >= from
      const ends = b.end_ms !== undefined && b.end_ms < to
      const asks = waits.get(b.session_id)
      const tone = ends ? ended(b) : asks !== undefined && asks < to ? 'wait' : 'live'
      r.rails.push({ col, how: begins && ends ? 'dot' : begins ? 'out' : ends ? 'back' : 'on', tone })
    }
  })
}

/** What is newer laid over what was read: a turn that went on is replaced by its end, a task by how it stands now. */
export function joined(was: LogResult, next: LogResult): LogResult {
  const has = new Set(next.turns.map((t) => t.turn.turn_id))
  const old = new Map(was.boats.map((b) => [b.session_id, b]))
  const boats = new Map(old)
  for (const b of next.boats) boats.set(b.session_id, { ...b, line: b.line ?? old.get(b.session_id)?.line, turns: [...new Set([...(old.get(b.session_id)?.turns ?? []), ...b.turns])] })
  return { turns: [...was.turns.filter((t) => !t.runs && !has.has(t.turn.turn_id)), ...next.turns], boats: [...boats.values()], last: next.last, older: was.older }
}

export const lastDay = (now: number) => now - DAY_MS

/** `12 s`, `26 min`, `1 h 44 min`: whole units, as the page says them. */
export function took(ms: number): string {
  const s = Math.round(ms / 1000)
  if (s < 60) return `${s} s`
  const m = Math.round(s / 60)
  return m < 60 ? `${m} min` : m % 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m / 60} h`
}
export const many = (n: number, one: string): string => `${n.toLocaleString('en-US')} ${one}${n === 1 ? '' : 's'}`
export const wentOn = (n: number): string => `went on ${n === 1 ? 'once' : `${n} times`}`
const SAID = ['ok', 'off', 'out', 'on'] as const
/** `and 3 more, all done`, or what each of them did. */
export function moreWords(more: readonly Line[], word: Record<(typeof SAID)[number], string>): string {
  const n = (t: Tone) => more.filter((l) => l.tone === t).length
  const parts = SAID.filter(n)
  return `and ${more.length} more, ${parts.length === 1 ? (more.length === 1 ? '' : 'all ') + word[parts[0]] : parts.map((p) => `${n(p)} ${word[p]}`).join(', ')}`
}

export interface Hour { at: number; /** the places of its talks, by key */ talks: string[]; /** how many tasks began or ended in it */ work: number }
/** The last 24 hours by the clock, the present one last: what of it is on the page. */
export function hoursOf(days: readonly Day[], now: number): Hour[] {
  const last = new Date(now).setMinutes(0, 0, 0)
  const out: Hour[] = Array.from({ length: 24 }, (_, i) => ({ at: last - (23 - i) * 3_600_000, talks: [], work: 0 }))
  const of = (at: number) => out[Math.floor((at - out[0].at) / 3_600_000)]
  for (const r of days.flatMap((d) => d.rows)) {
    if (r.k === 'talk') of(r.at)?.talks.push(r.talk.key)
    else for (const l of [...r.block.lines, ...r.block.more]) { const h = of(l.at); if (h) h.work++ }
  }
  return out
}

/** Why nothing can be written in a talk; nothing where it can. `bound`: the daemon still binds its place. */
export function shutWhy(t: Talk, s: SessionInfo | undefined, bound: boolean, past: boolean): string | undefined {
  if (past) return 'This is the past: return to now to write here.'
  if (t.key === 'place:before') return 'Nobody wrote down where this was said, so nothing can be answered there.'
  if (t.key === 'place:mcp' || s?.started?.others || (t.key === 'place:cli' && !!t.who && t.who !== 'You')) return 'A program began this talk: there is nobody here to write to.'
  if (t.key.startsWith('place:discord:') && !bound) return 'This place is bound no more, so an answer would reach nobody.'
  return undefined
}

/** Who reads what he writes in a place, as far as it is known; `others`: somebody else may, and his words are posted there
 *  (the daemon posts them only when the box that says so sends them, `OTHERS_TOLD`). */
export function readBy(p: PlaceInfo | undefined): { others: boolean; words: string } {
  if (p?.class === 'shared') return { others: true, words: 'others there see your words and his answer' }
  if (p?.others?.length) return { others: true, words: `${p.others.join(', ')} can see your words and his answer` }
  // Of a channel he bound private, who can view it is read from Discord; until it is, nobody knows.
  if (!p?.place.startsWith('discord:channel:') || p.others) return { others: false, words: 'only you two read it' }
  return { others: true, words: `your words are posted there: ${p.trusted_guild ? 'you trust its whole server, so who can see it is not read' : p.unchecked ? 'who can see it could not be read' : 'who can see it is not read yet'}` }
}

/** `turn.submit`'s `via` of a box that showed him that others read it (protocol's `OTHERS_TOLD`). */
export const OTHERS_TOLD = 'others-told'

/** Who reads what he writes into a conversation: of the place that runs on it now. Nobody else, where none does: a task, or
 *  a conversation its place moved on from. */
export function readersOf(s: SessionInfo | undefined, places: readonly PlaceInfo[] = []): { others: boolean; words: string; place?: PlaceInfo } {
  const place = s?.place ? places.find((p) => p.place === s.place) : undefined
  return place ? { ...readBy(place), place } : { others: false, words: '' }
}

/** How a question was closed, in the words of its line. */
export function closedHow(c: ConfirmResolved): string {
  if (c.option) return 'Answered'
  return c.expired ? 'It expired' : c.withdrawn ? 'Withdrawn' : c.superseded ? 'A newer message came instead' : c.cancelled || c.stopped ? 'Stopped' : 'Closed'
}

/** Where his words come to stand, when newer talks began in the place. */
export function wordsGo(t: Talk, later: readonly Talk[]): string | undefined {
  const n = later.filter((x) => x.session === t.session).length
  if (n) return `${n === 1 ? 'One talk' : `${n} talks`} came after this one. Your words go below ${n === 1 ? 'it' : 'them'}.`
  return later.length ? 'A newer conversation began here since. Your words go on in this one.' : undefined
}

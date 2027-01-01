// The stand-in's `project.act` (GitHub issue 157): enough of the daemon's rule to press the page's buttons on the made-up
// world and see what they do. The real one is `theseus_core::project::acts`, and is tested there.
import type { AtWork, Pill, PlanAct, PlanActParams, PlanActResult, Stage, StageOffer, TaskInfo, TaskRecord, TaskStage } from '../../src/protocol.gen/index.ts'
import type { Made } from './data.ts'
import { refuse } from './server.ts'
import { changeSaid, DROP, placeOf } from '../../src/lib/plans.ts'

const ENDED = new Set(['done', 'failed', 'abandoned'])

const PILLS: Readonly<Record<Stage, Pill>> = { in_progress: 'working', ready: 'not_started', blocked: 'stuck', scheduled: 'waits_for', paused: 'paused', with_you: 'not_started', done: 'done', failed: 'stuck', wont_do: 'wont_do' }
const pilled = (stage: Stage, line: string, asks?: boolean): { pill: Pill; beside: string } => ({
  pill: line === 'Not started' ? 'not_started' : line.startsWith('Blocked by') ? 'waits_for' : asks && stage !== 'failed' ? 'waiting_for_you' : PILLS[stage],
  beside: line.replace(/^(In progress|Ready|Blocked|Paused|Failed|Done|Not started|Won.t do)[:,]?( by)? ?/, ''),
})
/** What works in the made-up world: its runs in flight, one of them in each phase, a conversation that tests, and what it lands. */
export function atWorkOf(w: Pick<Made, 'tasks'>, now: number): AtWork[] {
  const way: Pill[] = ['coding', 'in_review', 'live', 'working']
  const runs = w.tasks.filter((t) => t.shelf === 'in_flight').map((t, i): AtWork => ({ id: t.task_id, session: t.task_id, pill: way[i % way.length] }))
  return [...runs, { id: 'ses_talk1', session: 'ses_talk1', pill: 'testing' }, { id: 'act_land1', session: 'ses_talk1', pill: 'landing', title: 'The tide table reads a day that has two high tides', since_ms: now - 12 * 60_000 }]
}

/** How each task of the made-up world stands: a part of the daemon's rule (`theseus_core::project::stage`, tested there), in
 *  its words, so that the pages have something true to show. */
export function stagesOf(records: readonly TaskRecord[], tasks: readonly TaskInfo[], now: number, says: Readonly<Record<string, Pick<TaskStage, 'line'> & Partial<TaskStage>>> = {}): Record<string, TaskStage> {
  const by = new Map(records.map((r) => [r.id, r]))
  const out: Record<string, TaskStage> = {}
  const day = (ms: number) => new Date(ms).toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' }).replace(',', '')
  const say = (stage: Stage, line: string, offers: StageOffer[], more: Partial<TaskStage> = {}): TaskStage => ({ stage, ...pilled(stage, line, more.asks), line, offers, ...more })
  const rest: StageOffer[] = ['start', 'mine', 'done', 'pause', 'drop']
  for (const r of records) {
    if (r.session || r.kind || r.origin.self_started) continue
    // Until an act of his has changed it.
    if (says[r.id] && r.version === 1) { out[r.id] = say('blocked', says[r.id].line, rest, says[r.id]); continue }
    const runs = records.filter((x) => x.session && x.parent === r.id).map((x) => tasks.find((t) => t.task_id === x.session)).filter((t): t is TaskInfo => !!t)
    const live = runs.find((t) => !['complete', 'failed', 'cancelled'].includes(t.state))
    const dep = r.deps.map((d) => by.get(d)).find((d) => d && d.state !== 'done')
    const left = !r.parent && r.origin.by_model
    const when = r.due_at_ms != null ? `${day(r.due_at_ms)}, ${new Date(r.due_at_ms).toTimeString().slice(0, 5)}` : undefined
    const talk = r.origin.session === 'ses_talk1' ? 'The tide table' : r.origin.session === 'ses_talk2' ? 'Which lens for the lamp room' : 'Winter reading'
    out[r.id] = r.state === 'done' ? say('done', 'Done', []) : r.state === 'abandoned' ? say('wont_do', DROP.name, [])
      : r.state === 'failed' ? say('failed', 'Failed: the museum’s site did not answer, twice', ['start', 'mine', 'drop'], { asks: true, run: runs.at(-1)?.task_id })
      : ['waiting_human', 'proposed', 'blocked'].includes(r.state) ? say('blocked', r.state === 'blocked' ? 'Blocked: it is marked so, and nobody works on it' : 'Blocked: a change to it waits for your yes', rest, { asks: true })
      : r.state === 'suspended' ? say('paused', `Paused since ${day(r.updated_at_ms)}`, ['resume', 'done', 'drop'])
      : live ? live.state === 'waiting' ? say('blocked', 'Blocked: it asks you something', ['pause'], { asks: true, run: live.task_id }) : say('in_progress', 'In progress', ['pause'], { run: live.task_id })
      : dep ? dep.state === 'abandoned' ? say('blocked', `Blocked: “${dep.title}” ${DROP.past}. Go on without it?`, rest, { asks: true, without: dep.id }) : say('blocked', `Blocked by “${dep.title}”`, rest)
      : r.owner === 'theseus' ? say('ready', 'Ready, it starts as soon as a place is free', ['pause'])
      : r.owner !== 'agent' ? when && r.due_at_ms! > now ? say('scheduled', when, rest) : say('with_you', when ? `Yours since ${day(r.due_at_ms!)}` : 'Yours', ['done', 'start', 'look', 'remind', 'pause', 'drop'])
      : when && r.due_at_ms! > now ? say('scheduled', when, rest)
      : left && now - r.updated_at_ms < 86_400_000 ? say('in_progress', `In progress, on the list of “${talk}”`, rest)
      : r.origin.by_model ? say('blocked', 'Not started', ['start', 'look', 'mine', 'remind', 'done', 'pause', 'drop'])
      : say('with_you', 'Yours to do, or Theseus\'s?', ['start', 'look', 'mine', 'remind', 'done', 'pause', 'drop'], { unsaid: true })
  }
  return out
}

const dated = (s: string) => new Date(s.length > 10 ? s.replace(' ', 'T') : `${s}T09:00:00`).getTime()
const briefOf = (r: TaskRecord) => `Carry this task of the owner's to its end. In the task graph it is ${r.id}.

# ${r.title}
${r.objective && r.objective !== r.title ? `\nWhat it is for: ${r.objective}\n` : ''}
It was written down ${r.origin.by_model ? 'by a conversation of yours, not by the owner' : 'by the owner'}. Look first at how things stand now: what was agreed then may not hold any more, and is no approval today. What spends, sends, publishes or deletes needs the owner's yes in the way it always does; where it is not given, leave that part.`

export function planned(w: Made, now: number): (p: Record<string, unknown>) => PlanActResult {
  let n = 0
  /** What an act said is done about a task: how it stands is worked out again after each act. */
  const helps = new Map<string, string>()
  const undos = new Map<string, { records: TaskRecord[]; order: Record<string, string[]> }>()
  const get = (id: string): TaskRecord => { const r = w.records.find((x) => x.id === id || x.id.endsWith(id)); if (!r) throw Object.assign(new Error('none'), { words: 1 }); return r }
  const q = (l: readonly TaskRecord[]) => (l.length === 1 ? `“${l[0].title}”` : `${l.length} tasks`)
  const said = (l: readonly TaskRecord[], what: string) => changeSaid({ lines: [{ what, titles: l.map((r) => r.title), ids: l.map((r) => r.id) }] })
  const below = (id: string): TaskRecord[] => w.records.filter((r) => r.parent === id).flatMap((r) => [r, ...below(r.id)])
  const place = (to: string) => (to === 'inbox' ? 'tsk_inbox' : to)
  const words = (to: string) => { const p = placeOf(to, new Map(w.records.map((r) => [r.id, r]))); return p.words === 'Inbox' ? 'in the Inbox' : `in “${p.words}”` }
  const change = (r: TaskRecord, to: Partial<TaskRecord>) => { Object.assign(r, to, { version: r.version + 1, updated_at_ms: now }); return r }
  const run = (a: PlanAct, look: boolean): PlanActResult => {
    switch (a.do) {
      case 'done': case 'drop': { const l = a.ids.map(get); for (const r of l) change(r, { state: a.do === 'done' ? 'done' : 'abandoned' }); return { said: said(l, a.do === 'done' ? 'done' : DROP.past), changed: l } }
      case 'reopen': { const l = a.ids.map(get); for (const r of l) change(r, { state: 'accepted' }); return { said: said(l, 'open again'), changed: l } }
      case 'mine': { const l = a.ids.map(get); for (const r of l) change(r, { owner: 'owner', state: 'accepted', parent: r.parent ?? 'tsk_inbox' }); return { said: said(l, 'yours to do now'), changed: l } }
      case 'give': {
        const l = a.ids.map(get)
        const g = a.to === 'pnl_reef' ? { to: a.to, name: 'Reef survey', panel: true, at_ms: now } : { to: a.to, name: 'Find a lens for the harbour light', at_ms: now }
        const who = g.panel ? `the panel “${g.name}”` : `“${g.name}”`
        for (const r of l) { change(r, { owner: 'owner', state: 'accepted', parent: r.parent ?? 'tsk_inbox' }); w.more[r.id] = { ...w.more[r.id], given: g } as typeof w.more[string] }
        return { said: said(l, `with ${who} now`), changed: l }
      }
      case 'start': {
        const l = a.ids.map(get)
        if (look) return { said: '', changed: l, brief: briefOf(l[0]) }
        for (const r of l) change(r, { owner: 'theseus', state: 'accepted', parent: r.parent ?? 'tsk_inbox' })
        return { said: said(l, "Theseus's to do now"), changed: l }
      }
      case 'pause': { const l = a.ids.map(get); for (const r of l) change(r, { state: 'suspended' }); return { said: said(l, 'paused'), changed: l } }
      case 'resume': { const l = a.ids.map(get); for (const r of l) change(r, { state: 'accepted' }); return { said: said(l, 'not paused any more'), changed: l } }
      case 'order': {
        // Beside another, in what that one is in; what stood above them both is written down with it, as it was drawn.
        const r = get(a.id), to = get((a.before ?? a.after)!)
        const by = new Map(w.records.map((x) => [x.id, x]))
        const of = (x: TaskRecord): string => { let y: TaskRecord | undefined = x; for (let i = 0; y && y.kind !== 'project' && i < 64; i++) y = y.parent ? by.get(y.parent) : undefined; return y?.id ?? 'tsk_inbox' }
        const at = of(to)
        const list = w.next.filter((id) => id !== r.id && of(get(id)) === at)
        list.splice(list.indexOf(to.id) + (a.after ? 1 : 0), 0, r.id)
        for (const l of Object.values(w.order)) if (l.includes(r.id)) l.splice(l.indexOf(r.id), 1)
        w.order[at] = list
        change(r, { parent: to.parent ?? 'tsk_inbox' })
        return { said: `“${r.title}” is ${a.before ? 'before' : 'after'} “${to.title}” now.`, changed: [r] }
      }
      case 'take': {
        const p = get(a.id)
        const takes = a.budget_usd ? { budget_micros: a.budget_usd * 1e6, spent_micros: 0, held_micros: 0, at_once: a.at_once ?? 1, running: 0, line: `Theseus takes the next task by itself, ${a.at_once ?? 1} at a time: $0.00 of $${a.budget_usd.toFixed(2)} spent` } : undefined
        w.takes[p.id] = takes
        change(p, {})
        return { said: takes ? `“${p.title}” is worked on by Theseus by itself now, ${a.at_once === 1 ? '1 task' : `${a.at_once} tasks`} at a time, for up to $${a.budget_usd!.toFixed(2)} in all.` : `“${p.title}” is one from which Theseus takes no more tasks by itself; what it has begun goes on, within its own budget.`, changed: [p] }
      }
      case 'move': { const l = a.ids.map(get); for (const r of l) change(r, { parent: place(a.to) }); return { said: l.length === 1 ? `${q(l)} is ${words(place(a.to))} now.` : `${q(l)} are ${words(place(a.to))} now: ${l.map((r) => `“${r.title}”`).join(', ')}.`, changed: l } }
      case 'edit': {
        const r = get(a.id)
        const was = r.title
        const { due, waits_for, priority, start, notes, links, help, remind, ...rest } = a.patch
        const m = { ...w.more[r.id] }
        if (priority != null) { if (priority === 'none') delete m.priority; else m.priority = priority as 'first' }
        if (start != null) { if (start === 'none') delete m.start_at_ms; else m.start_at_ms = dated(start) }
        if (notes != null) { if (notes) m.notes = notes; else delete m.notes }
        if (links != null) m.links = links
        if (help != null) {
          m.help = { by: 'owner', look: help === 'look', ...(help === 'remind' ? { remind: remind && remind !== 'due' ? { at: dated(remind) } : 'due' } : {}) }
          const line = help === 'look' ? 'Theseus looks into it' : help === 'keep' ? 'Kept: nothing is said of it' : 'Theseus reminds you'
          w.stages[r.id] = { ...w.stages[r.id], helps: line }
          helps.set(r.id, line)
        }
        w.more[r.id] = m
        change(r, { ...rest, ...(waits_for ? { deps: waits_for } : {}), ...(due != null ? { due_at_ms: due === 'none' ? undefined : dated(due) } : {}) })
        return { said: was === r.title ? `“${was}” is changed.` : `“${was}” is called “${r.title}” now.`, changed: [r] }
      }
      case 'add': case 'new': {
        const id = `tsk_made${++n}`
        const r: TaskRecord = { id, version: 1, title: a.title, objective: a.objective ?? a.title, acceptance: a.acceptance ?? [], state: 'accepted', deps: [], owner: (a.do === 'add' && a.owner) || 'agent', origin: { session: 'ses_talk1', principal: 'operator' }, evidence: [], created_at_ms: now, updated_at_ms: now, ...(a.do === 'new' ? { kind: 'project' as const } : { parent: place(a.to), ...(a.milestone ? { kind: 'milestone' as const } : {}) }), ...(a.due ? { due_at_ms: dated(a.due) } : {}) } as TaskRecord
        w.records.push(r)
        return { said: a.do === 'new' ? `The project “${r.title}” is made.` : `“${r.title}” is ${words(r.parent!).replace(/^in /, 'added to ')}.`, changed: [r] }
      }
      case 'answer': {
        const c = w.changes.find((x) => x.id === a.id), ask = c?.asks?.find((x) => x.task === a.task)
        if (!c || !ask || ask.answered) return refuse()
        ask.answered = ask.choices[a.choice ?? 0].label
        c.acts++
        return { said: `“${ask.title}”: ${ask.answered}.`, changed: [change(get(a.task), {})], told: c }
      }
      case 'habit': {
        const h = w.habits.find((x) => x.kind === a.kind)
        if (!h) return refuse()
        h.set = a.how !== 'ask'
        h.assumed = a.how === 'ask' ? undefined : { how: a.how as 'keep', ...(a.slot ? { slot: a.slot as 'weekend' } : {}) }
        return { said: a.how === 'ask' ? `You are asked again about ${h.kind}.` : `From now on, for ${h.kind}: ${a.how}.`, changed: [] }
      }
      case 'seen': { for (const c of w.changes) if (a.changes[c.id] === c.acts) c.seen = true; return { said: 'Seen.', changed: [] } }
      case 'close': {
        const p = get(a.id)
        const open = below(p.id).filter((r) => !r.session && !ENDED.has(r.state))
        const name = (l: TaskRecord[]) => l.map((r) => ({ id: r.id, title: r.title }))
        const tasks = open.filter((r) => r.kind == null), stones = open.filter((r) => r.kind === 'milestone')
        const ends = { title: p.title, tasks: name(tasks), milestones: name(stones), review: !!p.review, reminders: stones.filter((r) => r.due_at_ms != null).length, seen: String(open.length) }
        if (look) return { said: '', changed: [], ends }
        for (const r of tasks) change(r, a.open === 'inbox' ? { parent: tasks.some((x) => x.id === r.parent) ? r.parent : 'tsk_inbox' } : { state: 'abandoned' })
        for (const r of stones) change(r, { state: 'abandoned' })
        change(p, { state: a.how === 'done' ? 'done' : 'abandoned' })
        return { said: `The project “${p.title}” is closed as ${a.how === 'done' ? 'done' : DROP.state}.${tasks.length ? ` Its ${tasks.length} open tasks ${a.open === 'inbox' ? 'are in the Inbox now' : DROP.past}.` : ''}`, changed: [p, ...open], ends }
      }
      case 'undo': {
        const told = w.changes.find((c) => `${c.id}:${c.acts}` === a.id)
        if (told) { told.undone = true; return { said: `Undone. As before: ${told.lines.flatMap((l) => l.titles).map((t) => `“${t}”`).join(', ')}.`, changed: told.lines.flatMap((l) => l.ids).map(get) } }
        const u = undos.get(a.id)
        if (!u) return { said: 'There is no such act to undo.', changed: [] }
        const back = u.records.filter((r) => JSON.stringify(r) !== JSON.stringify(w.records.find((x) => x.id === r.id)))
        w.records.splice(0, w.records.length, ...u.records)
        for (const k of Object.keys(w.order)) delete w.order[k]
        Object.assign(w.order, u.order)
        return { said: `Undone. As before: ${back.map((r) => `“${r.title}”`).join(', ')}.`, changed: back }
      }
    }
  }
  return (p) => {
    const { act, look, versions } = p as unknown as PlanActParams
    // One that has changed since it was looked at refuses the act, whichever of them it is.
    if (Object.entries(versions ?? {}).some(([id, v]) => w.records.find((x) => x.id === id)?.version !== v)) refuse()
    const before = { records: structuredClone(w.records), order: structuredClone(w.order) }
    const r = run(act, !!look)
    if (look) return r
    if (!['undo', 'seen'].includes(act.do)) { r.undo = `und_${++n}`; undos.set(r.undo, before) }
    w.again()
    for (const [id, m] of Object.entries(w.more)) if (m?.given && w.stages[id] && !['done', 'wont_do', 'paused'].includes(w.stages[id].stage)) w.stages[id] = { ...w.stages[id], stage: 'in_progress', pill: 'working', beside: `with ${m.given.panel ? 'the panel ' : ''}“${m.given.name}”`, line: `In progress, with ${m.given.panel ? 'the panel ' : ''}“${m.given.name}”`, asks: false, unsaid: false, offers: ['mine', 'start', 'done', 'drop'] }
    for (const [id, line] of helps) if (w.stages[id]) w.stages[id] = { ...w.stages[id], helps: line }
    return r
  }
}

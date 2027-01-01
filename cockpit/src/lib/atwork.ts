// What goes on now, and what each turn was for, in words (348). Who belongs where is the daemon's one rule (`fleet.now`);
// here are only its words. Pure: `npm test`.

/** `1 place, 3 tasks` of keys as the daemon gives them (`place:…`, `work:…`), each once; nothing for none. */
export function partWords(keys: Iterable<string | undefined>, order: readonly ('place' | 'work')[] = ['place', 'work'], between = ', '): string {
  const all = [...new Set(keys)]
  return order.flatMap((p) => {
    const n = all.filter((k) => k?.startsWith(`${p}:`)).length
    return n ? [`${n} ${p === 'work' ? 'task' : 'place'}${n === 1 ? '' : 's'}`] : []
  }).join(between)
}

/** A row of the ledger, a turn or a question: whatever names its session, and may name its turn. */
export interface Named { session_id?: string | null; turn_id?: string | null }

/** How many turns are named each by itself; one further back goes by its session. */
const TURNS = 400

/** What to ask the names of: every session once, and the newest turns (`rows` has the newest last). */
export function asked(rows: readonly Named[]): [string, string | null][] {
  const turns = new Map<string, string>(), sessions = new Set<string>()
  for (let i = rows.length - 1; i >= 0; i--) {
    const { session_id: s, turn_id: t } = rows[i]
    if (!s) continue
    sessions.add(s)
    if (t && turns.size < TURNS) turns.set(t, s)
  }
  return [...[...sessions].sort().map((s): [string, null] => [s, null]), ...[...turns].sort().map(([t, s]): [string, string] => [s, t])]
}

const at = (session: string, turn?: string | null) => `${session} ${turn ?? ''}`

/** The answer by session and turn: a turn that was not asked for goes by its session. */
export function answered(of: readonly [string, string | null][], names: readonly [string, string][]): (session?: string | null, turn?: string | null) => [key: string, name: string] | undefined {
  const by = new Map(of.map(([s, t], i) => [at(s, t), names[i]]))
  return (s, t) => (s ? by.get(at(s, t)) ?? by.get(at(s)) : undefined)
}

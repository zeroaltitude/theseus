// A session's own ledger rows, for its deck (theseus-kuzw): its newest thousand, in a copy of its own that is followed and
// not asked for again (`useKindRows`), and older ones when a moment of the past is shown. What is said of the whole
// session is the daemon's sum (its record's turns and cost); what these rows alone know is said of them.
//
// Pure, so `node --test` runs it (test/sessionrows.test.ts).

/** How many of a session's turns came before those held, by its own count of turns that ended: turn 636 is 636, however
 *  few are here. A turn that runs is not in that count. */
export const turnsBefore = (held: readonly { end?: number }[], turns: number, whole: boolean): number =>
  (whole ? 0 : Math.max(0, turns - held.filter((t) => t.end !== undefined).length))

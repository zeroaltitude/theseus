// Where he and Theseus talk, in the page's own words (build 338). Pure: `npm test` runs it (test/places.test.ts). The
// daemon says which places there are and what was said last in each (`place.list`).
import type { PlaceSaid, SessionInfo } from '../protocol.gen/index.ts'

/** What an open one is called, over its name. */
export const PLACE = 'Active place'

/** A place's last line, with who said it. */
export const lineWords = (p: PlaceSaid): string => `${p.yours ? 'You' : 'Theseus'}: ${p.line.replace(/\*\*|`/g, '')}`

/** The place `s` is the stream of, by the name the list gives it: none for a task, for what only agents talk in, and for
 *  an earlier talk of his on the web or the terminal. */
export const placeName = (s: SessionInfo | undefined, places: readonly PlaceSaid[] = []): string | undefined =>
  s?.kind !== 'conversation' || s.started?.others ? undefined : places.find((p) => p.session === s.session_id)?.name ?? /^discord (.+)/.exec(s.label ?? '')?.[1]

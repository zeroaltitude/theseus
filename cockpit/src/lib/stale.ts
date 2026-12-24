// A page older than the daemon's build (bundle 260). The cockpit is embedded in the daemon's binary, and an open tab
// keeps the JavaScript it loaded: after an install it reconnects to the new daemon and goes on drawing with the old
// code, so a feature the install brought (the speed in a turn's header, issue 133) never shows until the page is
// reloaded by hand. Health names the daemon's build (its version and commit, theseus-9o5n); the first build a page
// hears is the one that served it, and a later one that differs means the daemon now serves a newer cockpit.
//
// Pure, so `node --test` runs it (test/stale.test.ts).
import type { Build } from '@protocol'
import type { Composing } from './composing.ts'

/** A build as one word, or null when health named none (a daemon before builds were named). */
export function buildKey(b: Build | null | undefined): string | null {
  return b ? `${b.version}${b.commit ? `@${b.commit}` : ''}` : null
}

/** The build the page first heard, and whether the one heard now differs from it. The first known build is kept; a
 *  build never named says nothing either way. */
export function pageBuild(first: string | null, now: Build | null | undefined): { first: string | null; stale: boolean } {
  const key = buildKey(now)
  if (first === null) return { first: key, stale: false }
  return { first, stale: key !== null && key !== first }
}

/** The page's own record: one per page load, so a view that mounts again (the bar does when the time machine is set)
 *  keeps the build that served the page. */
let served: string | null = null

/** Hear the daemon's build now: whether the page is older than it. */
export function hearBuild(now: Build | null | undefined): boolean {
  const seen = pageBuild(served, now)
  served = seen.first
  return seen.stale
}

/** What stands open on the page and a page that loads itself anew would take from him: a choice, a sheet, an Undo. */
const OPEN = '[role="dialog"], dialog[open], [role="menu"], [role="listbox"], .pl-sheet, .wk-tick:checked, .pl-said button, .wk-said button'
export const standsOpen = (root: Pick<ParentNode, 'querySelector'>): boolean => !!root.querySelector(OPEN)

/** A field he can change, as far as this asks of it. */
export interface Field { value: string; type?: string; checked?: boolean }
const holds = (f: Field): string => (f.type === 'checkbox' || f.type === 'radio' ? String(!!f.checked) : f.value)
/** The fields he has changed on this page, each against what it held when he came to it. It asks no form what it keeps:
 *  words that were sent leave their field as it was, a saved text that he empties is a change, and one whose field is
 *  drawn no more (a picker he closed) counts with what it held last. Another page of the site begins anew. */
export class Fields {
  private was = new Map<Field, string>()
  private changed = new Set<Field>()
  /** He came to a field. */
  met(f: Field) { if (!this.was.has(f)) this.was.set(f, holds(f)) }
  /** He changed it: one that nobody saw him come to held something else. */
  put(f: Field) { this.changed.add(f) }
  clear() { this.was.clear(); this.changed.clear() }
  any(): boolean { return [...this.changed].some((f) => holds(f) !== this.was.get(f)) }
}
/** The same of what only the page's memory holds, whichever conversation it is for and whether its box is drawn or not:
 *  words and files not sent, a message held for a turn's end, a file being read, a message that has not arrived or was
 *  refused, a model picked for the next message. */
export function holdsUnsent(m: { book: Readonly<Record<string, Composing>>; reads: number; drafts: number; picked: Readonly<Record<string, unknown>> }): boolean {
  const kept = (c: Composing) => !!c.text.trim() || c.files.length > 0 || (c.cs.kind !== 'idle' && c.cs.kind !== 'running')
  return m.reads > 0 || m.drafts > 0 || Object.keys(m.picked).length > 0 || Object.values(m.book).some(kept)
}
/** How long nobody must have touched the page before it does. */
export const STILL_MS = 3000
/** What a page that is older does now: nothing while he uses it, load anew once for a build, else say so and leave it to him. */
export function staleStep(s: { stale: boolean; loses: boolean; stillMs: number; build: string | null; tried: string | null }): 'none' | 'wait' | 'load' | 'say' {
  if (!s.stale || !s.build) return 'none'
  // It loaded itself for this build already, and is told that it is older all the same: once more would be for ever.
  if (s.loses || s.tried === s.build) return 'say'
  return s.stillMs < STILL_MS ? 'wait' : 'load'
}

/** The words on the bar's button. */
export const STALE_WORDS = 'new build: reload'
export const STALE_TITLE =
  'Theseus is running a newer build than the one that served this page, so the page is drawing with its old code. Reload to get the new cockpit.'

// What is being written to a session and not sent yet (GitHub issue 158): its words, its files, and a message held for
// the turn's end. It belongs to the session and not to the box it is typed in, so it is still there when the box moves:
// to another column, to the other tab, or away and back. In this page's memory only: never in the address or storage.
// `keep`, `resume` and `turned` are pure: test/composing.test.ts.
import { create } from 'zustand'
import type { Attachment } from '@protocol'
import { composerStep, type ComposerEffect, type ComposerState } from '../ops/composer.ts'

export interface Composing { text: string; files: Attachment[]; cs: ComposerState; /** what he last sent could not be posted in its channel */ unseen?: boolean }
export const BLANK: Composing = { text: '', files: [], cs: { kind: 'idle' } }

/** How many files are being read into a message now: they are in no book yet. */
export const reading = { files: 0 }

/** What a page keeps in a memory of its own though no box shows it (an answer half written, with another item open): each
 *  says whether it holds words of his now. */
const kept = new Set<() => boolean>()
export const keepsWords = (has: () => boolean): (() => void) => { kept.add(has); return () => { kept.delete(has) } }
export const wordsKept = (): boolean => [...kept].some((has) => has())

type Book = Readonly<Record<string, Composing>>

/** The book with `sid`'s entry changed; one with nothing in it is not kept. */
export function keep(book: Book, sid: string, change: Partial<Composing>): Book {
  const next = { ...(book[sid] ?? BLANK), ...change }
  const { [sid]: _was, ...rest } = book
  return !next.text && !next.files.length && !next.unseen && next.cs.kind === 'idle' ? rest : { ...rest, [sid]: next }
}

/** A box opened again on what was left. A message held for a turn that ended while no box was open is not sent behind
 *  anyone's back: its words come back into the box, before any typed since. */
export function resume(was: Composing, running: boolean): Composing {
  if (running || was.cs.kind === 'idle') return was
  if (was.cs.kind === 'running') return { ...was, cs: { kind: 'idle' } }
  return { ...was, cs: { kind: 'idle' }, text: [was.cs.text, was.text].filter(Boolean).join('\n') }
}

/** The session's turn began or ended. A message held for the end is given out once: two boxes of one session (two asks of
 *  it open side by side) both see the turn end, and the second finds nothing left to send. */
export function turned(book: Book, sid: string, running: boolean): { book: Book; effect: ComposerEffect } {
  const { state, effect } = composerStep((book[sid] ?? BLANK).cs, { kind: running ? 'turn_started' : 'turn_ended' })
  return { book: keep(book, sid, { cs: state }), effect }
}

export const useComposing = create<{ book: Book; turn: (sid: string, running: boolean) => ComposerEffect; put: (sid: string, change: Partial<Composing> | ((was: Composing) => Partial<Composing>)) => void }>((set, get) => ({
  book: {},
  turn: (sid, running) => { const t = turned(get().book, sid, running); set({ book: t.book }); return t.effect },
  put: (sid, change) => set((s) => ({ book: keep(s.book, sid, typeof change === 'function' ? change(s.book[sid] ?? BLANK) : change) })),
}))

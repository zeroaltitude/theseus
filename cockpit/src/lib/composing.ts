// What is being written to a session and not sent yet (GitHub issue 158): its words, its files, and a message held for
// the turn's end. It belongs to the session and not to the box it is typed in, so it is still there when the box moves:
// to another column, to the other tab, or away and back. In this page's memory only: never in the address or storage.
// `keep` and `resume` are pure: test/composing.test.ts.
import { create } from 'zustand'
import type { Attachment } from '@protocol'
import type { ComposerState } from '@/ops/composer'

export interface Composing { text: string; files: Attachment[]; cs: ComposerState }
export const BLANK: Composing = { text: '', files: [], cs: { kind: 'idle' } }

type Book = Readonly<Record<string, Composing>>

/** The book with `sid`'s entry changed; one with nothing in it is not kept. */
export function keep(book: Book, sid: string, change: Partial<Composing>): Book {
  const next = { ...(book[sid] ?? BLANK), ...change }
  const { [sid]: _was, ...rest } = book
  return !next.text && !next.files.length && next.cs.kind === 'idle' ? rest : { ...rest, [sid]: next }
}

/** A box opened again on what was left. A message held for a turn that ended while no box was open is not sent behind
 *  anyone's back: its words come back into the box, before any typed since. */
export function resume(was: Composing, running: boolean): Composing {
  if (running || was.cs.kind === 'idle') return was
  if (was.cs.kind === 'running') return { ...was, cs: { kind: 'idle' } }
  return { ...was, cs: { kind: 'idle' }, text: [was.cs.text, was.text].filter(Boolean).join('\n') }
}

export const useComposing = create<{ book: Book; put: (sid: string, change: Partial<Composing> | ((was: Composing) => Partial<Composing>)) => void }>((set) => ({
  book: {},
  put: (sid, change) => set((s) => ({ book: keep(s.book, sid, typeof change === 'function' ? change(s.book[sid] ?? BLANK) : change) })),
}))

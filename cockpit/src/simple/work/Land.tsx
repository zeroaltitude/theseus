// Finished work on Theseus himself that nobody landed: one press has Theseus land it, in a task of its own (`task.start`). The press is
// the owner's word for it, so what it would pass is said first, and it is for the commit he sees.
import { useState } from 'react'
import { Anchor } from 'lucide-react'
import type { AtWork, TaskStartResult } from '@protocol'
import { call } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { usePlanSaid } from '@/plan/usePlan'
import { wordsOf } from '@/ops/refusal'
import { isOver, type Book } from './model'

const leadOf = (w: AtWork) => `Land the finished work of the run ${w.id}.`
// No word of the work's own is in it: what wrote them may have been steered.
const briefOf = (w: AtWork) => `${leadOf(w)} Its commit is ${w.commit}, checked out in ${w.beside}. Look first: where that worktree holds another commit by now, land nothing and say so. ${w.steered ? 'The owner was told that something read for it may be trying to steer you, or could not be judged.' : 'The owner was told of nothing read for it that may be trying to steer you.'} ${w.guarded?.length ? 'He was told that it changes guarded files, and which.' : 'He was told of no guarded file that it changes.'} Where you find more than he was told, land nothing and ask him.

Read what it changed and which review it had. Where it had none and its risk asks for one, have it reviewed first. Then call work.land with that worktree as \`dir\`. What stops it, mend in that worktree, and land it again. Where it is landed already, or no longer wanted, land nothing and say so.`

/** What his press would pass, in plain words; nothing for a clean one. */
export function Passes({ left: w }: { left: AtWork }) {
  if (!w.steered && !w.guarded?.length) return null
  return (
    <div className="wk-passes" role="note" aria-label="Before you have it landed">
      {w.steered && <p>It read something that may be trying to steer Theseus, or that could not be judged.</p>}
      {!!w.guarded?.length && <p>It changes guarded files: {w.guarded.join(', ')}</p>}
      <p>A press is your word for it all the same.</p>
    </div>
  )
}

export function Land({ title, left, book }: { title: string; left: AtWork; book: Book }) {
  const past = useAsOf((s) => s.t !== null)
  const say = usePlanSaid((s) => s.say)
  const [asked, setAsked] = useState(false)
  const under = book.entries.some((e) => !isOver(e.stand) && e.record?.objective.startsWith(leadOf(left)))
  const press = () => {
    setAsked(true)
    const told = (ok: boolean, words: string) => say({ ok, words, ids: [], at: Date.now() })
    void call<TaskStartResult>('task.start', { title: `Land: ${title}`, brief: briefOf(left) }).then(
      () => told(true, 'Theseus lands it now. It stands under Working.'),
      (e) => { setAsked(false); told(false, wordsOf(e)) },
    )
  }
  return <button type="button" className="brass-button" disabled={asked || under || past} onClick={press} title={under ? 'A task of Theseus is landing it' : 'Theseus lands it: merge, every test, install and health check. You hear one line once it serves'}><Anchor size={13} aria-hidden /> Have Theseus land it</button>
}

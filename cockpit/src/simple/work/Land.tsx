// Finished work on Theseus himself that nobody landed: one press has Theseus land it, in a task of its own (`task.start`). The press is
// the owner's word for it.
import { useState } from 'react'
import { Anchor } from 'lucide-react'
import type { TaskStartResult } from '@protocol'
import { call } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { usePlanSaid } from '@/plan/usePlan'
import { wordsOf } from '@/ops/refusal'

const briefOf = (title: string, id: string, tree: string) => `Land the finished work of the task \u201c${title}\u201d (${id}): its commit is checked out in ${tree}.

Read what it changed and which review it had. Where it had none and its risk asks for one, have it reviewed first. Then call work.land with that worktree as \`dir\`. What stops it, mend in that worktree, and land it again. Where it is landed already, or no longer wanted, land nothing and say so.`

export function Land({ title, id, tree }: { title: string; /** the run's session */ id: string; tree: string }) {
  const past = useAsOf((s) => s.t !== null)
  const say = usePlanSaid((s) => s.say)
  const [asked, setAsked] = useState(false)
  const press = () => {
    setAsked(true)
    const told = (ok: boolean, words: string) => say({ ok, words, ids: [], at: Date.now() })
    void call<TaskStartResult>('task.start', { title: `Land: ${title}`, brief: briefOf(title, id, tree) }).then(
      () => told(true, 'Theseus lands it now. It stands under Working.'),
      (e) => { setAsked(false); told(false, wordsOf(e)) },
    )
  }
  return <button type="button" className="brass-button" disabled={asked || past} onClick={press} title="Theseus lands it: merge, every test, install and health check. You hear one line once it serves"><Anchor size={13} aria-hidden /> Have Theseus land it</button>
}

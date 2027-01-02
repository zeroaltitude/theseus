// Continue a session from the cockpit: one turn per send. The reply streams into the transcript above, through
// the session's watch; this only submits. Enter sends, Shift+Enter is a new line. A send while a turn runs queues
// behind it, as the Observatory's did (theseus-vm3n.6): the turn is never refused, and the daemon admits it in order.
// Each send shows in the transcript as a draft until the session writes it (`lib/drafts.ts`).
import { useState } from 'react'
import { SendHorizontal } from 'lucide-react'
import type { ProfileList, ProviderErrorData, SessionInfo, TurnResult } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { addDraft, dropDraft, failDraft } from '@/lib/drafts'
import { cn } from '@/lib/format'
import { PromptPicker } from '@/components/PromptPicker'
import { RouteFooter } from '@/components/RouteFooter'
import { Readers, useReaders } from '@/components/Readers'
import { OTHERS_TOLD } from '@/lib/log'
import { composerPlan, taskIsOver, type TaskContext } from '@/lib/taskpage'

/** A draft deck's composer (theseus-emqx): no session yet; the first send opens it (`session.open`, with the draft's
 *  label), hands its id to `onOpened`, and goes on as any send. */
export interface DraftOf { label?: string; onOpened: (sessionId: string) => void }

/** `task` on a task's page (theseus-jm46q): a running task is joined, an ended one sends to the mainline instead. */
export function Composer({ sessionId, busy, session, draft: drafting, task }: { sessionId: string; busy: boolean; session?: SessionInfo; draft?: DraftOf; task?: TaskContext | null }) {
  const { data: pl } = useRpc<ProfileList>('profile.list', undefined, 30_000)
  const readers = useReaders(task ? undefined : session)
  const [text, setText] = useState('')
  const [profile, setProfile] = useState<string>('')
  const [error, setError] = useState<string | null>(null)
  // The last turn this composer sent, for its route footer (theseus-q31l).
  const [last, setLast] = useState<TurnResult | null>(null)
  // Sends in flight: each resolves when its turn ends, so a second send while the first runs is a queued turn.
  const [pending, setPending] = useState(0)
  const send = () => {
    const input = text.trim()
    if (!input) return
    if (drafting) {
      // The first message opens the session, then goes as any send does, in its own deck.
      setError(null)
      call<{ session_id: string }>('session.open', { kind: 'conversation', label: drafting.label })
        .then((s) => { submit(s.session_id, input); drafting.onOpened(s.session_id) })
        .catch((e: any) => setError(e?.message ?? String(e)))
      setText('')
      return
    }
    const plan = composerPlan(sessionId, task ?? null, input)
    submit(plan.sessionId, plan.input)
    setText('')
  }
  const submit = (sessionId: string, input: string) => {
    setPending((n) => n + 1)
    setError(null)
    const draft = addDraft(sessionId, input)
    // The call resolves when the turn ends; the transcript follows it live meanwhile.
    call<TurnResult>('turn.submit', { session_id: sessionId, input, profile: profile || undefined, via: readers.others ? OTHERS_TOLD : undefined })
      .then((r) => { dropDraft(draft); setLast(r); if (r.words_unseen) setError('others there did not see your words') })
      .catch((e: any) => {
        // A message that raced the task's end goes to the mainline, behind the shared line: never lost.
        if (task && !task.ended && sessionId === task.taskSession && taskIsOver(e ?? {})) {
          dropDraft(draft)
          const plan = composerPlan(sessionId, { ...task, ended: true }, input)
          submit(plan.sessionId, plan.input)
          return
        }
        const data = e?.data as ProviderErrorData | undefined
        // Never admitted (no turn): the draft says why, where it was.
        if (!data?.turn_id) { failDraft(draft, e?.message ?? String(e)); return }
        // A turn the provider failed says its class, and whether it may be tried again; the transcript shows the
        // turn's failure from its row.
        dropDraft(draft)
        setError(`${data.class ? `turn failed · class ${data.class}${data.class === 'stopping' ? ' · not sent as the daemon stopped: its next start retries it' : data.transient ? ' · transient' : ' · permanent'}${data.usage_unknown ? ' · usage unknown (reservation held)' : ''}: ` : ''}${e?.message ?? String(e)}`)
      })
      .finally(() => setPending((n) => n - 1))
  }
  return (
    <div className="border-t border-line bg-hull/80 p-2.5"><div className="sf-composer">
      {last && last.session_id === sessionId && <RouteFooter key={last.turn_id} sessionId={sessionId} result={last} profiles={pl} />}
      {error && <div className="mb-1.5 rounded-md bg-fault/10 px-2.5 py-1 text-[12px] text-fault ring-1 ring-fault/30">{error}</div>}
      <Readers of={readers} />
      <div className="flex items-end gap-2">
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send() } }}
          rows={Math.min(6, Math.max(1, text.split('\n').length))}
          placeholder={task ? composerPlan(sessionId, task, '').placeholder ?? undefined : drafting ? 'Your first message opens the talk… (Enter to send, Shift+Enter for a new line)' : busy ? 'a turn is running… (a message you send now reaches it at its next step)' : 'Say something here… (Enter to send, Shift+Enter for a new line)'}
          className="min-h-9 flex-1 resize-none rounded-lg bg-white/[0.04] px-3 py-2 text-[13px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40"
        />
        <select value={profile} onChange={(e) => setProfile(e.target.value)} title="profile for this turn"
          className="h-9 rounded-lg bg-white/[0.04] px-2 text-[12px] text-ink-dim outline-none ring-1 ring-line">
          <option value="">{pl ? `${pl.live} (live)` : 'live'}</option>
          {(pl?.profiles ?? []).filter((p) => !p.live).map((p) => <option key={p.name} value={p.name}>{p.name} · {p.model}</option>)}
        </select>
        {!drafting && <PromptPicker sessionId={sessionId} profile={profile} onError={setError} />}
        <button onClick={send} disabled={!text.trim()} title={busy || pending > 0 ? 'Send (reaches the running turn at its next step)' : 'Send'}
          className={cn('grid h-9 w-9 place-items-center rounded-lg ring-1 transition-colors',
            text.trim() ? 'bg-live/15 text-live ring-live/40 hover:bg-live/25' : 'text-ink-faint ring-line')}>
          <SendHorizontal size={16} />
        </button>
      </div>
    </div></div>
  )
}

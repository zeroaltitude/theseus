// The box that is written in, for any talk: the Join pane's, the inspector's and the Log's (358). Its states are
// `composer.ts`'s: ⏎ while a turn runs steers it, ⌘⏎ holds the message until `turn.ended`, esc drops it, ⇧⇥ cycles the mode.
// What is typed belongs to the session it was given, whatever happens around it.
// A file goes with a message (theseus-qgsv): the paperclip, a drop on the box or a paste chooses it, the browser
// reads its bytes and `ops/attach.ts` builds the `Attachment` `theseus ask --attach` builds; a file over the cap
// is refused here, in the chat's own words, and no call is made.
import { useEffect, useRef, useState } from 'react'
import { Paperclip, SendHorizontal, X } from 'lucide-react'
import type { Attachment, SessionInfo, SessionMode, SessionModeResult, TurnSubmitResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { BLANK, reading, resume, useComposing } from '@/lib/composing'
import { addDraft, dropDraft, failDraft } from '@/lib/drafts'
import { cn } from '@/lib/format'
import { bytes } from '@/lib/figures'
import { composerHint, composerStep, submitOf, type ComposerState } from './composer'
import { attachRefusal, readAttachment, withoutSent } from './attach'
import { MODES, modeAsk } from './menus'
import { useOpsAct } from './act'
import { useOpsUi } from './ui'

export function Composer({ sid, session, running, focus = false, to, told = false, onSent }: {
  sid?: string; session?: SessionInfo; /** a turn of it goes on */ running: boolean; focus?: boolean
  /** The place the words go to, by name, where the button says it. */
  to?: string; /** the line over the box says that others there read his words: only then are they posted there */ told?: boolean
  /** he pressed send, and this is what shows it until it is taken in */ onSent?: (draft: number) => void
}) {
  const { act, post, on } = useOpsAct()
  const { data: mode } = useRpc<SessionModeResult>('session.mode', { session_id: sid }, 0, { enabled: !!sid })
  // What is typed belongs to the session (`lib/composing.ts`): it outlives this box.
  const { text, files, cs, unseen } = useComposing((s) => (sid ? s.book[sid] : undefined) ?? BLANK)
  const put = useComposing((s) => s.put)
  const setCs = (next: ComposerState) => { if (sid) put(sid, { cs: next }) }
  const setText = (next: string) => { if (sid) put(sid, { text: next }) }
  const setFiles = (change: (was: Attachment[]) => Attachment[]) => { if (sid) put(sid, (w) => ({ files: change(w.files) })) }
  const [error, setError] = useState<string | null>(null)
  const turnProfile = useOpsUi((s) => (sid ? s.turnProfile[sid] : undefined))
  const setTurnProfile = useOpsUi((s) => s.setTurnProfile)
  const pick = useRef<HTMLInputElement | null>(null)

  // The browser reads the bytes; the one builder makes the attachment, cap and all.
  const take = async (chosen: FileList | File[] | null | undefined) => {
    const list = Array.from(chosen ?? [])
    if (list.length === 0) return
    const read: Attachment[] = []
    reading.files += list.length
    try {
      for (const file of list) read.push(await readAttachment(file))
      setError(attachRefusal(read))
      setFiles((was) => [...was, ...read])
    } finally { reading.files -= list.length }
  }

  /** Whether it went: what is refused here leaves his words in the box. */
  const send = (input: string, steer: boolean, pressed: boolean): boolean => {
    setError(null)
    if (sid && unseen) put(sid, { unseen: undefined })
    const refused = attachRefusal(files)
    if (refused) { setError(refused); return false }
    const draft = sid ? addDraft(sid, input) : null
    if (draft != null && pressed) onSent?.(draft)
    const sent = files
    const { params, clearOnOk } = submitOf({ sid, input, turnProfile, steer, attachments: sent, told })
    post('join', 'turn.submit', params)
      .then((r) => { if (sid && (r as TurnSubmitResult | null)?.words_unseen) put(sid, { unseen: true }) })
      .then(() => { setFiles((was) => withoutSent(was, sent)); if (draft != null) dropDraft(draft); if (clearOnOk && sid) setTurnProfile(sid, null) })
      .catch((e: any) => { if (draft != null) failDraft(draft, e?.message ?? String(e)); else setError(e?.message ?? String(e)) })
    return true
  }
  const step = (e: Parameters<typeof composerStep>[1]) => {
    const r = composerStep(cs, e)
    if (r.effect && !send(r.effect.send, r.effect.steer, true)) return
    setCs(r.state)
    if ((e.kind === 'enter' || e.kind === 'mod_enter') && (r.effect || r.state.kind === 'queued')) setText('')
  }
  // A turn that starts or ends moves the composer; a held message goes when the turn ends.
  const was = useRef(running)
  useEffect(() => {
    if (was.current === running) return
    was.current = running
    const effect = sid ? useComposing.getState().turn(sid, running) : null
    if (effect && !send(effect.send, effect.steer, false)) setText([effect.send, text].filter(Boolean).join('\n'))
  }, [running]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { if (cs.kind === 'idle' && running) setCs({ kind: 'running' }) }, [running, cs.kind]) // eslint-disable-line react-hooks/exhaustive-deps
  // Opened again on what was left: what the session is doing now is known once it is read.
  const resumed = useRef(false)
  useEffect(() => {
    if (resumed.current || !sid || !session) return
    resumed.current = true
    put(sid, (w) => resume(w, running))
  }, [sid, session, running, put])

  const cycle = () => {
    if (!sid || !mode) return
    const next = MODES[(MODES.findIndex((m) => m.id === mode.mode) + 1) % MODES.length].id as SessionMode
    void act('mode_set', `${sid}:mode`, 'session.mode', { session_id: sid, mode: next }, modeAsk(next))
  }
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Tab' && e.shiftKey) { e.preventDefault(); cycle(); return }
    if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); step({ kind: (e.metaKey || e.ctrlKey) ? 'mod_enter' : 'enter', text }) }
    if (e.key === 'Escape') { e.stopPropagation(); step({ kind: 'escape' }) }
  }
  return (
    <>
      {error && <div className="mx-2 mb-1 rounded-md bg-fault/10 px-2.5 py-1 text-[12px] text-fault ring-1 ring-fault/30">{error}</div>}
      {unseen && <div className="mx-2 mb-1 rounded-md bg-wait/10 px-2.5 py-1 text-[12px] text-wait ring-1 ring-wait/30">others there did not see your words</div>}
      {cs.kind === 'queued' && <div className="mx-2 mb-1 rounded-md bg-wait/10 px-2.5 py-1 text-[12px] text-wait ring-1 ring-wait/30">queued: {cs.text.slice(0, 80)}</div>}
      <div className="border-t border-line bg-hull/80 p-2">
        {files.length > 0 && (
          <div className="mb-1.5 flex flex-wrap items-center gap-1.5" data-testid="composer-files">
            {files.map((f, i) => (
              <span key={`${f.name}:${i}`} className={cn('flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] ring-1', f.not_read ? 'text-fault ring-fault/40' : 'text-ink ring-line-strong')}>
                <Paperclip size={11} />{f.name}<span className="text-ink-faint">{f.not_read ?? bytes(f.size)}</span>
                <button onClick={() => setFiles((was) => was.filter((_, j) => j !== i))} aria-label={`Remove ${f.name}`} className="text-ink-faint hover:text-ink"><X size={11} /></button>
              </span>
            ))}
          </div>
        )}
        <div className="flex items-end gap-2">
          <input ref={pick} type="file" multiple className="hidden" aria-label="Attach files" onChange={(e) => { void take(e.target.files); e.target.value = '' }} />
          <button onClick={() => pick.current?.click()} disabled={!on('join')} aria-label="Attach a file" title="attach a file: the model sees it with this message"
            className="grid h-9 w-9 place-items-center rounded-lg text-ink-faint ring-1 ring-line hover:text-ink"><Paperclip size={16} /></button>
          <textarea autoFocus={focus} value={text} onChange={(e) => setText(e.target.value)} onKeyDown={onKey} rows={Math.min(5, Math.max(1, text.split('\n').length))} aria-label="Message"
            onDragOver={(e) => { if (on('join') && e.dataTransfer.types.includes('Files')) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy' } }}
            onDrop={(e) => { if (!on('join') || !e.dataTransfer.types.includes('Files')) return; e.preventDefault(); e.stopPropagation(); void take(e.dataTransfer.files) }}
            onPaste={(e) => { const f = Array.from(e.clipboardData.files); if (on('join') && f.length > 0) { e.preventDefault(); void take(f) } }}
            disabled={!on('join')} placeholder={to ? `Say something in ${to}…` : sid ? 'Say something to it…' : 'Select a place or a task'}
            className="min-h-9 flex-1 resize-none rounded-lg bg-white/[0.04] px-3 py-2 text-[13px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />
          <button onClick={() => step({ kind: 'enter', text })} disabled={!text.trim() || !on('join')} aria-label={to ? undefined : 'Send'}
            className={cn('flex h-9 min-w-9 items-center justify-center gap-1.5 rounded-lg ring-1', to && 'px-3 text-[12.5px] font-semibold', text.trim() ? 'bg-live/15 text-live ring-live/40' : 'text-ink-faint ring-line')}>{to && `Send to ${to}`}<SendHorizontal size={to ? 13 : 16} /></button>
        </div>
        <div className="mt-1 flex items-center gap-2 text-[10.5px] text-ink-faint" data-testid="composer-hint">
          <span>{composerHint(cs)}</span>
          {turnProfile && <span className="num text-model" title="the profile for this turn only">◇ {turnProfile} · {running ? 'the next turn' : 'this turn'}</span>}
        </div>
      </div>
    </>
  )
}

// The Join pane (theseus-jid7t.6): join any session or task and talk to it from the Operations page. It reuses
// the deck's transcript and the deck's drafts, and the composer is a state (`composer.ts`): ⏎ while a turn runs steers
// it (`turn.submit` reaches the running turn at its next step: `turn.steered`, marked in the transcript), ⌘⏎ holds the
// message until `turn.ended`, esc drops it, ⇧⇥ cycles the mode. With `compact` it is the inspector's composer: the last turns and the box.
// A file goes with a message (theseus-qgsv): the paperclip, a drop on the box or a paste chooses it, the browser
// reads its bytes and `ops/attach.ts` builds the `Attachment` `theseus ask --attach` builds; a file over the cap
// is refused here, in the chat's own words, and no call is made.
import { useEffect, useMemo, useRef, useState } from 'react'
import { Link } from 'react-router'
import { useQueryClient } from '@tanstack/react-query'
import { Paperclip, SendHorizontal, X } from 'lucide-react'
import type { Attachment, Health, SessionHistoryResult, SessionInfo, SessionMode, SessionModeResult } from '@protocol'
import { useRpc, usePush } from '@/lib/rpc'
import { turnRows, useLedger } from '@/lib/derive'
import { useHistoryRows } from '@/lib/history'
import { deckRows, wholeHistory } from '@/lib/sessionrows'
import { BLANK, reading, resume, useComposing } from '@/lib/composing'
import { addDraft, admitted, dropDraft, failDraft, useDrafts } from '@/lib/drafts'
import { cn, ago } from '@/lib/format'
import { bytes } from '@/lib/figures'
import { Transcript } from '@/components/Transcript'
import { Empty } from '@/components/ui'
import { Told } from '@/plan/Acts'
import { composerHint, composerStep, submitOf, type ComposerState } from './composer'
import { attachRefusal, readAttachment, withoutSent } from './attach'
import { liveOf } from './live'
import { transcriptTail } from './sections'
import { MODES, modeAsk } from './menus'
import { useOpsAct } from './act'
import { useOpsUi } from './ui'
import { FilingOf } from '@/components/Filing'
import { StickyChip } from './ModelMenu'
import { useWatchedSession } from './watch'
import { usePlaceName } from './usePlaces'

export function JoinPane({ sessionId, compact = false, session, focus = false, onMenu }: { sessionId?: string; compact?: boolean; session?: SessionInfo; focus?: boolean; onMenu?: (m: 'model' | 'mode', sid: string) => void }) {
  const qc = useQueryClient()
  const { act, post, on } = useOpsAct()
  const sid = sessionId
  useWatchedSession(sid)
  const place = usePlaceName(session)
  const { data: hist } = useRpc<SessionHistoryResult>('session.history', { session_id: sid, n: compact ? 12 : 60 }, 0, { enabled: !!sid })
  const { data: mode } = useRpc<SessionModeResult>('session.mode', { session_id: sid }, 0, { enabled: !!sid })
  const { data: health } = useRpc<Health>('health', undefined, 5000)
  const tightened = useMemo(() => new Map((health?.tightenings ?? []).map((t) => [t.tool, t])), [health])
  const events = usePush((s) => s.events)
  const last = events[events.length - 1]
  useEffect(() => {
    if (last && ['node.written', 'turn.ended', 'turn.steered', 'tool.ended'].includes(last.method)) void qc.invalidateQueries({ queryKey: ['session.history'] })
  }, [last, qc])
  const live = useMemo(() => (sid ? liveOf(events, sid) : null), [events, sid])
  const running = !!live || session?.execution_state === 'running'
  // What is typed belongs to the session (`lib/composing.ts`): it outlives this box.
  const { text, files, cs } = useComposing((s) => (sid ? s.book[sid] : undefined) ?? BLANK)
  const put = useComposing((s) => s.put)
  const setCs = (next: ComposerState) => { if (sid) put(sid, { cs: next }) }
  const setText = (next: string) => { if (sid) put(sid, { text: next }) }
  const setFiles = (change: (was: Attachment[]) => Attachment[]) => { if (sid) put(sid, (w) => ({ files: change(w.files) })) }
  const [error, setError] = useState<string | null>(null)
  const turnProfile = useOpsUi((s) => (sid ? s.turnProfile[sid] : undefined))
  const setTurnProfile = useOpsUi((s) => s.setTurnProfile)
  const all = useDrafts((x) => x.drafts)
  const drafts = useMemo(() => all.filter((d) => d.session === sid), [all, sid])
  useEffect(() => { for (const d of admitted(drafts, hist?.nodes ?? [])) dropDraft(d.id) }, [drafts, hist])
  // The turns' headers (time, loops, cost, the speed of issue 133) come from the session's ledger rows: the page's one
  // copy once it is read to the end, and until then a tail read of the session's newest rows, as the deck reads them
  // (theseus-kuzw). Without the tail, a ledger of 400,000 rows left every recent turn's header empty for the whole walk
  // (bundle 260).
  const history = useHistoryRows()
  const whole = wholeHistory(history)
  const { data: sessionTail } = useLedger(1000, 4000, undefined, sid, !whole && !!sid)
  const turns = useMemo(() => new Map(turnRows(sid ? deckRows(history, sid, sessionTail?.rows) : []).map((t) => [t.turn_id, t])), [history, sid, sessionTail])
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

  const send = (input: string, steer = false) => {
    setError(null)
    const refused = attachRefusal(files)
    if (refused) { setError(refused); return }
    const draft = sid ? addDraft(sid, input) : null
    const sent = files
    const { params, clearOnOk } = submitOf({ sid, input, turnProfile, steer, attachments: sent })
    post('join', 'turn.submit', params)
      .then(() => { setFiles((was) => withoutSent(was, sent)); if (draft != null) dropDraft(draft); if (clearOnOk && sid) setTurnProfile(sid, null) })
      .catch((e: any) => { if (draft != null) failDraft(draft, e?.message ?? String(e)); else setError(e?.message ?? String(e)) })
  }
  const step = (e: Parameters<typeof composerStep>[1]) => {
    const r = composerStep(cs, e)
    setCs(r.state)
    if (r.effect) send(r.effect.send, r.effect.steer)
    if ((e.kind === 'enter' || e.kind === 'mod_enter') && (r.effect || r.state.kind === 'queued')) setText('')
  }
  // A turn that starts or ends moves the composer; a held message goes when the turn ends.
  const was = useRef(running)
  useEffect(() => {
    if (was.current === running) return
    was.current = running
    const effect = sid ? useComposing.getState().turn(sid, running) : null
    if (effect) send(effect.send, effect.steer)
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
  const nodes = hist?.nodes ?? []
  const tail = transcriptTail(nodes, 4)
  return (
    <div className={cn('flex min-h-0 flex-col', compact ? 'rounded-md ring-1 ring-line' : 'h-full')} data-testid="join-pane">
      {!compact && (
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b border-line px-3 py-1.5 text-[12px]">
          <span className="panel-title">join</span>
          {!place && <span className="truncate text-ink">{session?.title || sid}</span>}
          {sid && <StickyChip sessionId={sid} />}
          {mode && <span className="num rounded bg-white/5 px-1.5 text-[11px] text-ink-dim" title="⇧⇥ in the box cycles it">{mode.mode}</span>}
          {sid && onMenu && <button onClick={() => onMenu('model', sid)} disabled={!on('model_menu')} title="m: the model menu (outside the box)" className="rounded px-1.5 text-[11px] text-model ring-1 ring-line hover:text-ink">◇ model</button>}
          {sid && onMenu && <button onClick={() => onMenu('mode', sid)} disabled={!on('mode_menu')} title="M: the mode menu (outside the box)" className="rounded px-1.5 text-[11px] text-ink-dim ring-1 ring-line hover:text-ink">mode</button>}
          {sid && <Link to={`/session/${sid}`} className="ml-auto text-[11px] text-live hover:underline">open the deck</Link>}
          {sid && session?.kind === 'conversation' && <FilingOf sessionId={sid} className="basis-full pb-0.5" label="New work from here goes to" />}
        </div>
      )}
      {/* The transcript gets `deck` because this page draws no model or tool drawer (theseus-gi8o2): without it an
          inspect press here only wrote `?msg=`/`?call=` into the Operations address, which nothing on it reads. */}
      <div className={cn('min-h-0 overflow-auto', compact ? 'max-h-52 p-2' : 'flex-1 p-3')}>
        {compact
          ? (tail.length === 0 ? <div className="text-[12px] text-ink-faint">No messages yet.</div>
            : <ol className="space-y-1.5 text-[12px]">{tail.map((m) => <li key={m.id}><span className="text-ink-faint">{m.who === 'you' ? 'You' : 'Theseus'} · {ago(m.at)}</span><div className="line-clamp-3 whitespace-pre-wrap text-ink">{m.text}</div></li>)}</ol>)
          : !sid ? <Empty>Select a session or a task.</Empty>
            : <Transcript partial={(compact ? 12 : 60) <= nodes.length} nodes={nodes} planning={hist?.planning} turns={turns} live={live} drafts={drafts} tightened={tightened} deck={sid} />}
        {compact && live?.text && <div className="mt-1 whitespace-pre-wrap text-[12px] text-live">{live.text.slice(-300)}</div>}
      </div>
      {!compact && sid && <Told session={sid} since={nodes.findLast((n) => n.kind === 'user_message')?.at_unix_ms ?? Infinity} />}
      {error && <div className="mx-2 mb-1 rounded-md bg-fault/10 px-2.5 py-1 text-[12px] text-fault ring-1 ring-fault/30">{error}</div>}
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
            disabled={!on('join')} placeholder={sid ? 'Say something to it…' : 'Select a session or a task'}
            className="min-h-9 flex-1 resize-none rounded-lg bg-white/[0.04] px-3 py-2 text-[13px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />
          <button onClick={() => step({ kind: 'enter', text })} disabled={!text.trim() || !on('join')} aria-label="Send"
            className={cn('grid h-9 w-9 place-items-center rounded-lg ring-1', text.trim() ? 'bg-live/15 text-live ring-live/40' : 'text-ink-faint ring-line')}><SendHorizontal size={16} /></button>
        </div>
        <div className="mt-1 flex items-center gap-2 text-[10.5px] text-ink-faint" data-testid="composer-hint">
          <span>{composerHint(cs)}</span>
          {turnProfile && <span className="num text-model" title="the profile for this turn only">◇ {turnProfile} · {running ? 'the next turn' : 'this turn'}</span>}
        </div>
      </div>
    </div>
  )
}

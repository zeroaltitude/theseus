// A conversation's project, seen and changed in place (GitHub issue 157): "Project: X", Attach to…, Detach. One press
// does it, with no dialog, and the answer stands under it in Theseus's own words. The same control is on a session's
// page, in Ops's details and on Work; it fits any width.
import { useId, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { ChevronDown, FolderMinus, FolderPlus } from 'lucide-react'
import type { AttachedProject, Filed, LogResult, ProjectAttachmentsResult, ProjectAttachResult, ProjectListResult } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { useAsOf } from '@/lib/timemachine'
import { cn } from '@/lib/format'
import { choicesOf, fileCall, FUTURE_ONLY, projectWords, TALK_ONLY } from '@/lib/filed'
import type { Talk } from '@/lib/log'
import { wordsOf } from '@/ops/refusal'

const ALL = { all: true }

/** The control for one session, read by its id; nothing until it is read. */
export function FilingOf({ sessionId, className, label }: { sessionId: string; className?: string; label?: string }) {
  const { data, error } = useRpc<ProjectAttachmentsResult>('project.attachments', { session: sessionId }, 0)
  const a = data?.conversations[0]
  if (a) return <Filing key={a.session} a={a} className={className} label={label} />
  return error ? <p className={cn('text-[12px] text-ink-faint', className)}>Its project could not be read: {wordsOf(error)}</p> : null
}

/** What he chose for a talk since the Log read it, by its first turn. */
const chosen = new Map<string, AttachedProject | undefined>()

/** The project one talk belongs to (367): chosen here it wins over its conversation's, which stays as it is. */
export function Belongs({ talk, className }: { talk: Talk; className?: string }) {
  const [, again] = useState(0)
  const project = chosen.has(talk.id) ? chosen.get(talk.id) : talk.turns[0].project
  // It was changed elsewhere since it was read: what it is now, so that he can choose again.
  const seen = async () => {
    const { turn_id, at_ms } = talk.turns[0].turn
    const now = (await call<LogResult>('log.read', { since_ms: at_ms, until_ms: at_ms + 60_000 })).turns.find((t) => t.turn.turn_id === turn_id)
    if (now) { chosen.set(talk.id, now.project); again((n) => n + 1) }
  }
  const a: Filed = { session: talk.session, title: talk.said ?? talk.name, place: talk.name, shared: false, project, last_active_ms: talk.at }
  return <Filing a={a} className={className} label="Belongs to" turns={talk.turns.map((t) => t.turn.turn_id)} onFiled={(p) => { chosen.set(talk.id, p); again((n) => n + 1) }} onRefused={() => void seen()} />
}

export function Filing({ a, className, label, turns, onFiled, onRefused }: { a: Filed; className?: string; /** what the line says in place of “Project” */ label?: string; /** one talk of it alone */ turns?: string[]; onFiled?: (p: AttachedProject | undefined) => void; onRefused?: () => void }) {
  const qc = useQueryClient()
  const past = useAsOf((x) => x.t !== null)
  const { data, error } = useRpc<ProjectListResult>('project.list', ALL, 0)
  const [asked, setOpen] = useState(false)
  // The past is only looked at: a list opened before going there closes, and nothing is sent from it.
  const open = asked && !past
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState<{ ok: boolean; words: string } | null>(null)
  const list = useId()
  const choices = choicesOf(data?.projects ?? [], a)
  const { name, note } = projectWords(a.project)
  const press = async (project: string | null) => {
    if (past) return
    setBusy(true)
    try {
      const r = await call<ProjectAttachResult>('project.attach', fileCall(a, project, turns))
      const now = data?.projects.find((p) => p.id === project)
      onFiled?.(now && { id: now.id, title: now.title, closed: false })
      setSaid({ ok: true, words: r.said })
    } catch (e) {
      setSaid({ ok: false, words: wordsOf(e) })
      onRefused?.()
    } finally {
      setOpen(false)
      setBusy(false)
      void qc.invalidateQueries({ queryKey: ['project.attachments'] })
    }
  }
  const btn = 'flex items-center gap-1 rounded-md px-2 py-1 text-[12px] font-medium text-ink ring-1 ring-line-strong hover:bg-white/[0.06] disabled:opacity-50'
  return (
    <div role="group" aria-label={`The project of ${a.title}`} className={cn('min-w-0 text-[12.5px]', className)} data-testid="filing">
      <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1.5">
        <span className="min-w-0 break-words text-ink-dim">{label ?? 'Project'}: <b className="font-semibold text-ink">{label && !a.project ? 'no project' : name}</b>{note && <span className="text-ink-faint"> ({note})</span>}</span>
        {!past && (
          <span className="flex flex-wrap gap-1.5">
            {!a.shared && <button type="button" className={btn} disabled={busy} aria-expanded={open} aria-controls={list} onClick={() => { setOpen(!open); setSaid(null) }}><FolderPlus size={12} aria-hidden /> {turns ? 'Choose…' : 'Attach to…'}<ChevronDown size={12} aria-hidden /></button>}
            {a.project && <button type="button" className={btn} disabled={busy} onClick={() => void press(null)}><FolderMinus size={12} aria-hidden /> {turns ? 'No project' : 'Detach'}</button>}
          </span>
        )}
      </div>
      {a.shared && !a.project && <p className="mt-1 text-[12px] text-ink-faint">Others can read it, so it belongs to no project.</p>}
      {open && (
        <div id={list} role="group" aria-label="Attach to" className="mt-1.5 rounded-lg p-1 ring-1 ring-line-strong" onKeyDown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); setOpen(false) } }}>
          <div className="max-h-56 overflow-auto">
            {choices.map((p) => <button key={p.id} type="button" disabled={busy} onClick={() => void press(p.id)} className="block w-full rounded-md px-2 py-1.5 text-left text-[13px] text-ink hover:bg-white/[0.06] disabled:opacity-50">{p.title}</button>)}
            {!choices.length && <p className="px-2 py-1.5 text-ink-faint">{error ? `The projects could not be read: ${wordsOf(error)}` : !data ? 'Reading…' : a.project ? 'No other project is open.' : 'No project is open.'}</p>}
          </div>
          <p className="px-2 pb-1 pt-1.5 text-[11.5px] text-ink-faint">{turns ? TALK_ONLY : FUTURE_ONLY}</p>
        </div>
      )}
      {said && <p role="status" className={cn('mt-1.5 text-[12.5px] leading-snug', said.ok ? 'text-ink-dim' : 'text-wait')}>{said.words}</p>}
    </div>
  )
}

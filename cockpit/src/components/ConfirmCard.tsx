// One waiting question, answered where it is read: the Actions view lists every session's, and a session's deck lists
// its own above the composer (as the Observatory's transcript did, theseus-vm3n.6). A tool call asks to be approved
// or declined, with a note the model sees on a decline; a session at its spend
// limit asks whether its spend may go back to $0. A held post (M4 19c) is the boundaries' to answer, not this card's.
import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router'
import { motion } from 'motion/react'
import { useQueryClient } from '@tanstack/react-query'
import { ArrowUpRight, CircleCheck, OctagonX, ShieldCheck, Zap } from 'lucide-react'
import type { ConfigWholeResult, ConfirmListResult, ConfirmPreview, ConfirmRequest } from '@protocol'
import { call, usePaused, useRpc } from '@/lib/rpc'
import { useTick } from '@/lib/hooks'
import { decisionWords, diffLines, mailLines, previewFor } from '@/lib/toolwords'
import { ago, cn, ms, short, usd } from '@/lib/format'
import { changeQuestion } from '@/lib/taskgraph'
import { answerParams, buttonsOf, cardAt, cardPending, goesThrough, hasWholeText, isKeep, keepNeedsCode, keepParams, needsCode, PRESS_ALONE, PRESS_SOON, PRESS_THERE, pressAlone, proofLine } from '@/lib/answers'
import { deadlineOf, floorWords, waitedLabel } from '@/lib/heldquestion'
import { JsonView } from './JsonView'
import { Btn, Pill } from './ui'

/** The question of a reply the outbox held (M4 19c): theseus-protocol's `HELD_POST_TOOL`. */
export const HELD_POST_TOOL = 'label.release'

/** A protocol call that acts, with its own busy key, confirmed first when it says so, and the page's reads read again.
 *  It answers true once the daemon has done it. */
export function useAct() {
  const qc = useQueryClient()
  const [busy, setBusy] = useState<string | null>(null)
  const run = async (key: string, method: string, params: unknown, ask?: string): Promise<boolean> => {
    if (ask && !window.confirm(ask)) return false
    setBusy(key)
    try { await call(method, params); await qc.invalidateQueries(); return true } catch (e: any) { window.alert(e?.message ?? String(e)); return false } finally { setBusy(null) }
  }
  return { busy, run }
}

/** The draft a send is bound to: its fields, a recipient never mailed before highlighted, and the digest in small text. */
function MailDraft({ text, here }: { text: string; here?: boolean }) {
  return (
    <div className={cn("overflow-auto rounded-md bg-black/30 p-2.5 text-[12px] text-ink-dim ring-1 ring-line", here ? "max-h-28" : "max-h-60")}>
      {mailLines(text).map((l, i) => l.kind === 'digest'
        ? <div key={i} className="num mt-1.5 text-[10px] text-ink-faint">{l.parts[0].text}</div>
        : (
          <div key={i} className={cn(l.kind === 'body' && 'whitespace-pre-wrap pl-3 font-mono text-[11.5px]')}>
            {l.label && <span className="text-ink-faint">{l.label}: </span>}
            {l.parts.map((q, j) => (
              <span key={j}>{j > 0 && ', '}<span className={cn(q.fresh && 'rounded bg-fault/20 px-1 text-fault')}>{q.text}</span>{q.fresh && <span className="ml-1 text-[10px] text-fault">new</span>}</span>
            ))}
          </div>
        ))}
    </div>
  )
}

/** What an approval would do, as the Observatory showed it: an edit as a diff, a write as its text, a command as typed. */
function Preview({ tool, input, here, daemon }: { tool: string; input: unknown; here?: boolean; /** the daemon's own preview, made when the call was planned (theseus-z6au): it wins */ daemon?: ConfirmPreview }) {
  const p = previewFor(daemon, tool, input)
  if (!p) return input !== undefined && input !== null ? <JsonView value={input} maxHeight="180px" /> : null
  if (p.kind === 'mail') return <MailDraft text={p.text} here={here} />
  return (
    <div>
      {p.caption && <div className="num mb-1 text-[11px] text-ink-faint">{p.caption}</div>}
      <pre className={cn("overflow-auto whitespace-pre-wrap rounded-md bg-black/30 p-2.5 font-mono text-[11.5px] text-ink-dim ring-1 ring-line", here ? "max-h-28" : "max-h-60")}>
        {p.kind === 'diff'
          ? diffLines(p.text).map((l, i) => (
            <span key={i} className={cn(l.kind === 'add' && 'text-ok', l.kind === 'del' && 'text-fault', l.kind === 'hunk' && 'text-live', l.kind === 'meta' && 'text-ink-faint')}>{l.line}{'\n'}</span>
          ))
          : p.text}
      </pre>
    </div>
  )
}

/** The whole text, before and after, of a change to a prompt file or a setting too long for its card, read from the
 *  daemon on the owner's press (`config.whole`): every line, with any character that cannot be seen written out. */
function WholeText({ question }: { question: string }) {
  const [words, setWords] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const read = async () => {
    setBusy(true)
    try { setWords((await call<ConfigWholeResult>('config.whole', { question })).words) } catch (e: any) { setWords(e?.message ?? String(e)) } finally { setBusy(false) }
  }
  return (
    <div className="mt-2">
      <Btn tone="ok" busy={busy} onClick={read} title="Every line of the text before and after: read it before you answer">Read the whole text</Btn>
      {words !== null && <pre className="mt-1.5 max-h-96 overflow-auto whitespace-pre-wrap rounded-md bg-black/30 p-2.5 font-mono text-[11.5px] text-ink-dim ring-1 ring-line">{words}</pre>}
    </div>
  )
}

/** How long a question still holds, in words; none for a budget question, which holds until it is answered. */
const lowerFirst = (t: string) => t.charAt(0).toLowerCase() + t.slice(1)

/** Dollars to the first figure that is not zero: a task's $0.00001 limit reads "$0.00001", never "$0.0000". */
const dollars = (n: number) => usd(n, n > 0 && n < 0.0001 ? Math.min(8, Math.ceil(-Math.log10(n) - 1e-9)) : undefined)

const holds = (left: number) => (left >= 3_600_000 ? `${Math.round(left / 3_600_000)} h` : left >= 60_000 ? `${Math.round(left / 60_000)} min` : `${Math.round(left / 1000)} s`)

export function ConfirmCard({ c, past, here }: { c: ConfirmRequest; past?: number; /** inside its own session's deck: no link to it */ here?: boolean }) {
  const nav = useNavigate()
  const tick = useTick(1000)
  const now = past ?? tick
  const { busy, run } = useAct()
  const [note, setNote] = useState('')
  // The code from the owner's authenticator app (issue 22): held in this card's memory alone, sent to the daemon with
  // the answer, and forgotten once it is sent.
  const [code, setCode] = useState('')
  // The value of a secret to keep (issue 26): typed into a password field of this card, sent to the daemon in one
  // request, and cleared at once. Never shown, never in a URL, never kept.
  const [value, setValue] = useState('')
  // A call's question is held, not expiring: it says how long it has waited, never a deadline (theseus-lrc3m).
  const deadline = deadlineOf(c)
  const waited = waitedLabel(c, now)
  const left = deadline ? deadline - now : null
  const span = deadline && c.requested_at_ms ? deadline - c.requested_at_ms : 0
  const budget = c.budget
  const keep = isKeep(c)
  // A keep card takes a value, not a yes: only its decline is a button.
  const buttons = buttonsOf(c).filter((b) => !keep || b.tone === 'fault')
  const answer = async (option: string) => {
    const ok = await run(option, 'work.answer', answerParams(c, option, note, code))
    setCode('')
    return ok
  }
  const keepIt = async () => {
    const v = value
    setValue('')
    const ok = await run('keep', 'vault.keep.answer', keepParams(c, v, code))
    setCode('')
    return ok
  }
  const proof = proofLine(c)
  // One that counts only on Discord leads with the way to that very message: "look for its card" sent him two days back.
  const { data: listed } = useRpc<ConfirmListResult>('confirm.list', undefined, 0, { enabled: past === undefined && pressAlone(c) })
  const there = past === undefined && pressAlone(c) ? cardAt(listed?.cards, c.correlation_id) : undefined
  // Discord has the card a moment after the question is asked, and nothing is pushed for that: the list is read again until it
  // is there, and now and then after, since a card may move.
  const looks = useQueryClient()
  const alone = past === undefined && pressAlone(c)
  // Paused, no read runs on a timer: this one neither.
  const paused = usePaused((s) => s.paused)
  useEffect(() => {
    if (!alone || paused) return
    const t = setInterval(() => void looks.invalidateQueries({ queryKey: ['confirm.list'] }), there ? 30_000 : 3_000)
    return () => clearInterval(t)
  }, [alone, paused, there, looks])
  // The card leads with its decision (theseus-hnof.5): what pressing the first button does, in the daemon's own words.
  // It was the fourth line, after the tool, the policy's sentence and the path.
  // A settings question: the daemon's own words, whole, in place of the call's raw arguments.
  const detail = c.plain?.detail || ''
  const d = budget || c.change || detail ? null : decisionWords(c.tool, c.input, c.reason)
  const verb = budget ? (budget.go_on_usd != null ? 'Go on' : 'Reset to $0 and continue') : c.change ? 'Accept' : c.options?.some((o) => o.id.startsWith('choice:')) ? 'Choose' : 'Approve'
  const what = budget?.go_on_usd != null
    ? `it may spend up to ${dollars(budget.go_on_usd)}`
    : budget
    ? `spent ${dollars(budget.spent_usd)} of its ${dollars(budget.limit_usd)} limit; the waiting call needs ${dollars(budget.needed_usd)} more`
    : detail ? c.plain!.what : c.change ? lowerFirst(changeQuestion(c.change).split('? ')[0]) : d!.what
  return (
    <motion.div layout initial={{ opacity: 0, y: -8, scale: 0.98 }} animate={{ opacity: 1, y: 0, scale: 1 }} exit={{ opacity: 0, x: 40 }}
      className="ask-card mb-3 overflow-hidden rounded-xl bg-wait/[0.05] ring-1 ring-wait/30">
      {span > 0 && left !== null && <div className="h-0.5 bg-wait/20"><div className="h-full bg-wait transition-[width] duration-1000" style={{ width: `${Math.max(0, Math.min(100, (left / span) * 100))}%` }} /></div>}
      <div className="ask-in flex items-start gap-3 p-3">
        <Zap size={16} className="mt-1 shrink-0 text-wait" />
        <div className="ask-col min-w-0 flex-1">
          <div className="flex items-start gap-3">
            <div className="min-w-0 flex-1 text-[15px] font-semibold leading-snug text-ink" title={c.reason}>
              <span className="text-wait">{verb}:</span>{' '}<span className={cn(d && 'num text-[14px]')}>{what}</span>
            </div>
            {left !== null && deadline ? <span className="num shrink-0 pt-0.5 text-[11.5px] text-ink-dim">{left > 0 ? `${ms(left)} left` : 'expired'}</span>
              : waited ? <span className="num shrink-0 pt-0.5 text-[11.5px] text-ink-dim" title="held, not cancelled: it waits until you answer">{waited}</span> : null}
          </div>
          {there && <a href={there} target="_blank" rel="noreferrer" className="brass-button mt-2 w-fit" title="Opens the message of this very card in your direct messages with Theseus">Open its card on Discord <ArrowUpRight size={13} aria-hidden /></a>}
          <div className="mt-1 flex flex-wrap items-center gap-2">
            <span className="num text-[12px] font-semibold text-tool">{budget ? 'budget' : detail ? 'settings' : c.tool}</span>
            {budget && <span className="text-[12px] text-ink-dim">this session reached its spend limit</span>}
            {c.floor && <Pill tone="fault" title="the call touches Theseus's own state or secrets; it always asks">floor</Pill>}
            {c.task && <Pill tone="tool">task</Pill>}
            {!here && <button onClick={() => nav(`/session/${c.session_id}`)} className="num text-[11px] text-ink-faint hover:text-live">{short(c.session_id)}</button>}
            <span className="num text-[11px] text-ink-faint">asked {ago(c.requested_at_ms, now)}</span>
          </div>
          {/* All there is to read scrolls in one block of its own, so that the answers under it are always in sight. */}
          <div className="ask-words mt-2" tabIndex={0} role="region" aria-label="What it asks">
          {c.change && <div className="mt-1.5 text-[12.5px] font-semibold text-wait">{changeQuestion(c.change)}</div>}
          {!budget && !detail && <div className="mt-2"><Preview tool={c.tool} input={c.input} here={here} daemon={c.preview} /></div>}
          <div className="mt-2 whitespace-pre-wrap break-words text-[12px] text-ink-dim">{detail || (d && d.why !== c.reason ? <><span className="text-ink-faint">why it asks: </span>{d.why}</> : c.reason)}</div>
          {floorWords(c) && <div className="mt-1 text-[12px] text-ink-dim">{floorWords(c)}</div>}
          {hasWholeText(c) && <WholeText question={c.correlation_id} />}
          {c.resource && <div className="num mt-0.5 text-[11.5px] text-ink-faint">{c.resource}</div>}
          {budget && (
            <div className="mt-1 text-[12px]">
              <div className="num text-money">spent {dollars(budget.spent_usd)} of {dollars(budget.limit_usd)}; needs {dollars(budget.needed_usd)} more · lifetime {dollars(budget.lifetime_usd)}</div>
              {budget.go_on_usd == null && <div className="mt-0.5 text-[11.5px] text-ink-faint">
                Approve resets its spend to $0, and the waiting call goes on (it reserves {usd(budget.needed_usd)}). The session&rsquo;s lifetime cost,
                {' '}{usd(budget.lifetime_usd)}, keeps counting. Decline, or send a new message, and it keeps waiting.
              </div>}
            </div>
          )}
          {past !== undefined && <div className="mt-2 text-[11px] text-ink-faint">asked by {c.by}; the log shows how it was answered after this moment</div>}
          </div>
          {proof && <div className="mt-2 flex items-center gap-1.5 text-[12px] font-semibold text-wait"><ShieldCheck size={13} />{proof}{goesThrough(c) && '; Approve goes through'}</div>}
          {past === undefined && <div className="mt-2.5 flex flex-wrap items-center gap-2">
            {buttons.map((b) => (
              <Btn key={b.id} tone={b.tone} busy={busy === b.id} title={b.title} onClick={() => answer(b.id)}>
                {b.tone === 'fault' ? <OctagonX size={13} /> : <CircleCheck size={13} />} {b.label}
              </Btn>
            ))}
            {buttons.length === 0 && <span className="text-[11.5px] text-wait">this connection may not answer it: answer from the CLI (theseus answer {short(c.correlation_id)}), or a private place</span>}
            {pressAlone(c) && <span className="text-[11.5px] text-wait">{there ? PRESS_THERE : cardPending(listed, c.correlation_id) ? PRESS_SOON : PRESS_ALONE}</span>}
            {keep && <input type="password" value={value} onChange={(e) => setValue(e.target.value)} placeholder="the secret's value (it goes to the daemon alone)" autoComplete="new-password" spellCheck={false} aria-label="the secret's value"
              className="num w-72 rounded-md bg-white/5 px-2.5 py-1.5 text-[12px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />}
            {keep && <Btn tone="ok" busy={busy === 'keep'} title="Keep it in the vault: the daemon writes it with its own account and reads it back" onClick={keepIt}><CircleCheck size={13} /> Keep it</Btn>}
            {(keep ? keepNeedsCode(c) : needsCode(c)) && <input value={code} onChange={(e) => setCode(e.target.value)} placeholder="code from your authenticator app" inputMode="numeric" autoComplete="off" maxLength={7} aria-label="second proof code"
              className="num w-48 rounded-md bg-white/5 px-2.5 py-1.5 text-[12px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />}
            {buttons.some((b) => b.takesNote) && <input value={note} onChange={(e) => setNote(e.target.value)} placeholder="note (optional; the model sees it on a decline)"
              className="min-w-40 flex-1 rounded-md bg-white/5 px-2.5 py-1.5 text-[12px] text-ink outline-none ring-1 ring-line placeholder:text-ink-faint focus:ring-live/40" />}
            <span className="text-[11px] text-ink-faint">by {c.by}</span>
          </div>}
          {past === undefined && !budget && (
            <div className="num mt-1.5 text-[10.5px] text-ink-faint">{left !== null && deadline ? `expires in ${holds(Math.max(0, left))} · ` : ''}bound to exactly these arguments · {c.correlation_id}</div>
          )}
        </div>
      </div>
    </motion.div>
  )
}

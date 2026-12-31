// A question's answers as the cockpit draws them (theseus-ds5os): the buttons come from the question's own `options`
// (the daemon words them once, `answer_options`), and none is drawn for a connection the place rule would refuse
// (`may_answer`). Every answer goes through `work.answer`. Pure: no DOM.
import type { AnswerOption, ConfirmListResult, ConfirmRequest } from '@protocol'

export type Tone = 'ok' | 'wait' | 'fault'

export type AnswerButton = { id: string; label: string; tone: Tone; takesNote: boolean; title: string }

/** What a daemon that sends no options (an older one) means: the answers its kind has always had. */
export function legacyOptions(c: ConfirmRequest): AnswerOption[] {
  const yes = c.budget ? ['reset', 'Reset to $0'] : c.change ? ['accept', 'Accept'] : c.tool === 'extend.ack' ? ['ack', 'Acknowledge'] : ['approve', 'Approve']
  const out: AnswerOption[] = [{ id: yes[0], label: yes[1], style: 'primary', takes_note: false, effect: '' }]
  out.push({ id: 'decline', label: 'Decline', style: 'plain', takes_note: !c.budget, effect: '' })
  return out
}

/** The tone of a button: a decline is a fault's, and the rest approve. */
export function toneOf(o: AnswerOption): Tone {
  if (o.id === 'decline' || o.id === 'stop') return 'fault'
  return o.style === 'danger' ? 'fault' : 'ok'
}

/** Whether this connection may answer it. A question heard on the push says nothing, and reads yes: the daemon refuses
 *  an answer that does not count, and says where to answer instead. */
export const mayAnswer = (c: ConfirmRequest): boolean => c.may_answer !== false

/** Whether a yes counts only as the owner's own press on its card in his Discord DM: a change that touches something guarded. The
 *  daemon's rule is `work::ask::press_alone`, by which it refuses every other yes. A no counts here too. */
export const pressAlone = (c: Pick<ConfirmRequest, 'tool' | 'input'>): boolean => {
  const said = (c.input as { protected?: unknown } | null)?.protected
  return (c.tool === 'self.contribute.ack' || c.tool === 'self.publish.ack') && typeof said === 'string' && said.trim() !== ''
}

/** What such a card says in place of its Approve. */
export const PRESS_ALONE = 'Approve it on its card in your Discord DM with Theseus: a yes counts nowhere else. A no counts here too.'
/** The same beside the button that opens that card. */
export const PRESS_THERE = 'A yes counts on that card alone. A no counts here too.'

/** The same while Discord has not confirmed that card: there is nothing to open yet, and nobody is sent to look for it. */
export const PRESS_SOON = 'Discord has not confirmed its card yet; the button that opens it comes here when it has. A yes counts on that card alone. A no counts here too.'

/** Whether the daemon's list, as this connection has it, holds the question for it to answer and knows no card of it: only then is
 *  that said. A question of a history says nothing of who may answer it. */
export const cardPending = (listed: Pick<ConfirmListResult, 'confirms' | 'cards'> | undefined, id: string): boolean =>
  !!listed?.confirms.some((c) => c.correlation_id === id && c.may_answer === true) && !cardAt(listed.cards, id)

/** The address of a question's card on Discord, as `confirm.list` gives it: only one that names a message there is made a link. */
export const cardAt = (cards: Readonly<Record<string, string | undefined>> | undefined, id: string): string | undefined => {
  const at = cards?.[id]
  return at && /^https:\/\/discord\.com\/channels\/(@me|\d+)\/\d+\/\d+$/.test(at) ? at : undefined
}

/** The buttons: the question's options in order; none when this connection may not answer, and no yes where the daemon would
 *  refuse it. */
export function buttonsOf(c: ConfirmRequest): AnswerButton[] {
  if (!mayAnswer(c)) return []
  const options = c.options && c.options.length > 0 ? c.options : legacyOptions(c)
  return options.filter((o) => !pressAlone(c) || o.id === 'decline').map((o) => ({ id: o.id, label: o.label, tone: toneOf(o), takesNote: o.takes_note, title: o.effect }))
}

/** The `work.answer` params of pressing `option`, with the note only where the option takes one, and the code from the
 *  owner's authenticator app (issue 22) only on an approving answer to a question that needs the second proof: the
 *  daemon checks it and it goes nowhere else. A decline never carries one. */
export function answerParams(c: ConfirmRequest, option: string, note: string, code = ''): Record<string, unknown> {
  const takes = buttonsOf(c).find((b) => b.id === option)?.takesNote
  const out: Record<string, unknown> = { question_id: c.correlation_id, option, note: (takes && note.trim()) || undefined }
  if (c.needs_proof && option !== 'decline' && code.trim()) out.code = code.trim()
  return out
}

/** The card's line about the second proof, in the daemon's own words for this place: "second proof: needed, enter the
 *  code" or "second proof: given here 3 hours ago, good for 21 hours more". None for a question that asks for none. */
export function proofLine(c: ConfirmRequest): string | null {
  if (!c.needs_proof) return null
  if (pressAlone(c)) return 'second proof: the form on its Discord card asks for the code'
  return c.proof?.line ?? 'second proof: needed, enter the code from your authenticator app'
}

/** Whether the card shows the code field: the question needs the proof and no earlier one from this place covers it. */
export const needsCode = (c: ConfirmRequest): boolean => Boolean(c.needs_proof) && c.proof?.code_needed !== false && !pressAlone(c)

/** Whether an open window of this place covers the question, so Approve goes through with no code (issue 22). */
export const goesThrough = (c: ConfirmRequest): boolean => Boolean(c.needs_proof) && c.proof?.code_needed === false

/** A change to Theseus's own settings or files (`config.ack`) is a card the daemon built to be read as it is: its lines
 *  keep their breaks. */
export const isSettingsChange = (c: ConfirmRequest): boolean => c.tool === 'config.ack'

/** Whether the card has a whole text to read before the yes (`config.whole`): a prompt file's change, or a setting too
 *  long for the card. The daemon says so in the question's own arguments. */
export const hasWholeText = (c: ConfirmRequest): boolean =>
  isSettingsChange(c) && (c.input as { whole?: unknown } | null)?.whole === true

/** A secret to keep (`vault.keep`, issue 26): a settings card whose arguments carry the target, which takes the secret's
 *  value in a field of its own (`vault.keep.answer`) and not a yes: a yes carries no value, and the daemon refuses it. */
export const isKeep = (c: ConfirmRequest): boolean =>
  isSettingsChange(c) && typeof (c.input as { keep?: unknown } | null)?.keep === 'object' && (c.input as { keep?: unknown }).keep !== null

/** Whether the keep card asks for a code with the value: a replace always does, a new item when no window covers it. */
export const keepNeedsCode = (c: ConfirmRequest): boolean => Boolean(c.needs_fresh_proof) || needsCode(c)

/** The `vault.keep.answer` params: the question, the value the owner typed into the card's own field, and the code
 *  when one is needed. The value goes to the daemon in this one request and nowhere else. */
export function keepParams(c: ConfirmRequest, value: string, code = ''): Record<string, unknown> {
  const out: Record<string, unknown> = { question_id: c.correlation_id, value }
  if (keepNeedsCode(c) && code.trim()) out.code = code.trim()
  return out
}

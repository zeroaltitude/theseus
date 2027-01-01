// A long card, which asks for the second proof: made up, for the page that shows it.
import type { ConfirmListResult } from '../../src/protocol.gen/index.ts'

const LINE = 'The harbour light turns at dusk, and the log says who turned it, when, and what the weather was that night.'
/** `lines` lines of words, on the conversation `session`. */
export function longAsk(session: string, now: number, lines = 160): ConfirmListResult {
  const detail = ['Yes changes what Theseus is told of the harbour light.', ...Array.from({ length: lines }, (_, i) => `${i + 1}. ${LINE}`)].join('\n')
  return {
    confirms: [{
      correlation_id: 'act_harbourlight', session_id: session, execution_id: session.replace('ses_', 'exe_'), tool: 'config.ack', input: { question: detail },
      reason: 'It changes a file that every turn reads.', by: 'theseus', requested_at_ms: now - 2 * 86_400_000, expires_at_ms: 0, floor: false, needs_proof: true, may_answer: true,
      options: [{ id: 'approve', label: 'Approve', style: 'primary', takes_note: false, effect: 'the file is changed' }, { id: 'decline', label: 'Decline', style: 'plain', takes_note: true, effect: 'nothing is changed' }],
      plain: { who: 'Theseus', what: 'change its instructions: Turn the harbour light at dusk', why: '', held: '', risk: '', yes: '', no: '', detail },
    }],
  }
}

/** Three asks of one conversation, each with a long text and its own answers. */
export function manyAsks(session: string, now: number): ConfirmListResult {
  const [one] = longAsk(session, now, 60).confirms
  return { confirms: [1, 2, 3].map((n) => ({ ...one, correlation_id: `act_light${n}`, input: { question: one.plain!.detail }, needs_proof: false })) }
}

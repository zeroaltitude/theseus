// A notified call's security score (M5 step 24): `risk 12% (live)` on its notice, from the `judge.scored`
// push as its judgment lands, or from the judgment's `judge.call` row once the sink has written it; with the
// call's labels beside it (issue 72). Pure, with no import but the protocol's types, so `node --test` runs its
// test (`cockpit/test/scores.test.ts`) as it is.
import type { JudgeScored, LedgerEntry } from '@protocol'

type D = Record<string, any>

/** The packs whose `risky` scores a call: v6 now (issue 105), v5 from issue 77, v4 from issue 72, v3 before it, and v1 for the judgments stored before it was retired. */
const SCORING = ['security.v1', 'security.v3', 'security.v4', 'security.v5', 'security.v6']

/** Issue 72's labels, in the order every surface lists them (`theseus-core`'s `judge::labels::LABELS`). */
export const LABELS = ['secrets', 'self', 'persistence', 'privilege', 'concealed']

/** One call's score: `risky` as a whole percent, the pack's mode, and its labels (`secrets 94%`). */
export interface Score { percent: number; mode: string; judgment: string; labels: string[] }

/** The words a notice shows: `risk 12% (live)`, with `; labels: secrets 94%` when it has some, as the CLI and Discord say them. */
export const scoreWords = (s: { percent: number; mode: string; labels?: string[] }) => {
  const risk = `risk ${s.percent}% (${s.mode})`
  return s.labels?.length ? `${risk}; labels: ${s.labels.join(', ')}` : risk
}

/** The labels a `judge.call` row's answers raise: each answered true at or above its confirm line, in LABELS's order. */
export function labelsOf(answers: D[] | undefined): string[] {
  const out: string[] = []
  for (const id of LABELS) {
    const a = answers?.find((x) => x.question === id)
    const band = a?.band
    if (!band || band.top?.kind !== 'noul' || band.top?.value !== true || !['act', 'confirm'].includes(band.band)) continue
    out.push(`${id} ${Math.round(Math.min(1, Math.max(0, Number(band.value))) * 100)}%`)
  }
  return out
}

/** Each judged call's score, by its correlation id: its row's (the record), else its push's. */
export function scoresOf(rows: LedgerEntry[] | undefined, pushes: { method: string; params: unknown }[]): Map<string, Score> {
  const out = new Map<string, Score>()
  for (const p of pushes) {
    if (p.method !== 'judge.scored') continue
    const s = p.params as JudgeScored
    if (s.correlation_id) out.set(s.correlation_id, { percent: s.percent, mode: s.mode, judgment: s.judgment, labels: s.labels ?? [] })
  }
  for (const r of rows ?? []) {
    if (r.kind !== 'judge.call') continue
    const d = r.data as D
    const call = d?.context?.call
    if (!SCORING.includes(d?.pack) || typeof call !== 'string' || d?.outcome?.outcome !== 'answered') continue
    const answers = d.answers as D[] | undefined
    const risky = answers?.find((a) => a.question === 'risky')?.band?.value
    if (typeof risky !== 'number') continue
    out.set(call, {
      percent: Math.round(Math.min(1, Math.max(0, risky)) * 100), mode: String(d.mode ?? 'shadow'), judgment: String(d.id ?? ''),
      labels: labelsOf(answers),
    })
  }
  return out
}

/** Jev's live notice: the pack sure an open call was risky, or (issue 72, `forLabels`) sure of a label of a call that ran unanswered. */
export interface Noticed { percent: number; line: string; judgment: string; reasons: string[]; labels: string[]; forLabels: boolean }

/** Jev's notice words, as the CLI and Discord say them: `Jev: 95% risky (sends data out 92%)`, the labels after it; a notice for its labels leads with them. */
export const noticeWords = (n: { percent: number; reasons: string[]; labels?: string[]; forLabels?: boolean }) => {
  const labels = n.labels ?? []
  if (n.forLabels) return `Jev: labels ${labels.join(', ')} (risky ${n.percent}%)`
  const risky = n.reasons.length ? `Jev: ${n.percent}% risky (${n.reasons.join(', ')})` : `Jev: ${n.percent}% risky`
  return labels.length ? `${risky}; labels: ${labels.join(', ')}` : risky
}

/** Each noticed call, by its correlation id: its `judge.noticed` push as it lands, else its `tool.notified` row (`by: judge`). */
export function noticesOf(rows: LedgerEntry[] | undefined, pushes: { method: string; params: unknown }[]): Map<string, Noticed> {
  const out = new Map<string, Noticed>()
  const add = (d: D | undefined) => {
    if (typeof d?.correlation_id !== 'string' || typeof d?.judgment !== 'string') return
    const reasons = Array.isArray(d.reasons) ? d.reasons.map(String) : []
    const labels = Array.isArray(d.labels) ? d.labels.map(String) : []
    const forLabels = d.for_labels === true
    const percent = Number(d.percent ?? 0)
    out.set(d.correlation_id, { percent, reasons, labels, forLabels, judgment: d.judgment, line: noticeWords({ percent, reasons, labels, forLabels }) })
  }
  for (const p of pushes) if (p.method === 'judge.noticed') add(p.params as D)
  for (const r of rows ?? []) if (r.kind === 'tool.notified' && (r.data as D)?.by === 'judge') add(r.data as D)
  return out
}

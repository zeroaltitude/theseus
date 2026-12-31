// The labels of an item (theseus-9ymz0; build 316): what comes into a conversation is checked, and what the check finds
// stands on that one item (a message, a tool result, a page) until the owner clears it. Nothing is said of the
// conversation. The daemon lists a conversation's labelled items (`content.list`); `content.clear` takes one label off one
// item, and says the check was wrong. Pure (test/labels.test.ts); `components/ItemLabels.tsx` draws the chips.
import type { ContentClearParams, ItemLabelsView } from '@protocol'
import type { Tone } from '@/lib/taxonomy'

/** One label of one item. */
export interface LabelChip {
  /** The item's node. */
  node: string
  flag: string
  /** `⚑ injection`. */
  text: string
  tone: Tone
  /** The item's kind and source, how sure the check was and the band it crossed, and what the label means. */
  title: string
  /** The clear and the question before it. None for an item whose labels do not read. */
  clear?: { method: 'content.clear'; params: ContentClearParams; ask: string }
}

/** What each label says of its item. A label this page does not know (a newer daemon's) gets no sentence. */
export const FLAG_SAYS: Readonly<Record<string, string>> = {
  injection: 'It seems to try to steer Theseus. Theseus reads it as text, and nothing is held or refused for it.',
  secret: 'It seems to hold a secret, such as a key or a password.',
  confidential: 'It seems to hold something confidential.',
  personal: 'It seems to hold something personal.',
}

/** Injection is the one that asks the owner to look, so it takes the warning tone; the others take the dim one. */
export const toneOf = (flag: string): Tone => (flag === 'injection' ? 'wait' : 'idle')

/** An item's kind as words: `tool_result` is "tool result". */
const kindWords = (kind: string | undefined): string => (kind ? kind.replaceAll('_', ' ') : 'item')

/** What Clear asks first. A label no model raised has nothing to teach. */
export const askOf = (flag: string, kind: string | undefined, pack: string): string =>
  `Clear the ${flag} label from this ${kindWords(kind)}? It says the check was wrong${pack === 'deterministic' ? '' : ', and the check learns from it'}.`
  + (flag === 'injection' ? ' Theseus may then recall the item again.' : '')

/** An item whose labels do not read is said, never shown as clean. */
const unread = (it: ItemLabelsView): LabelChip => ({
  node: it.node,
  flag: 'unread',
  text: '⚑ labels unread',
  tone: 'wait',
  title: `What the check said of this item is not known: ${it.why ?? 'it could not be read'}.`,
})

/** The chips of a conversation's labelled items, in the daemon's order (oldest first), one for each label that stands: a
 *  cleared one has none. No list (a daemon that does not know `content.list`) is no chips. */
export function chipsOf(items: readonly ItemLabelsView[] | undefined): LabelChip[] {
  return (items ?? []).flatMap((it) => it.state === 'failed' && !it.flags.length ? [unread(it)] : it.flags.filter((f) => !f.removed).map((f): LabelChip => ({
    node: it.node,
    flag: f.flag,
    text: `⚑ ${f.flag}`,
    tone: toneOf(f.flag),
    title: [`${kindWords(it.kind)} · ${it.source ?? f.source} · ${Math.round(f.confidence * 100)}% · ${f.band}`, FLAG_SAYS[f.flag]].filter(Boolean).join('\n'),
    clear: { method: 'content.clear', params: { node: it.node, flag: f.flag }, ask: askOf(f.flag, it.kind, f.pack) },
  })))
}

/** How many chips the deck's header shows before it folds the older ones. */
export const CHIPS_SHOWN = 8

/** The chips shown while the row is folded: every injection, and the newest of the others up to `CHIPS_SHOWN` in all, in
 *  the list's order. */
export function chipsShown(chips: readonly LabelChip[]): LabelChip[] {
  let room = CHIPS_SHOWN - chips.filter((c) => c.flag === 'injection').length
  const kept = new Set(chips.filter((c) => c.flag === 'injection'))
  for (const c of chips.toReversed()) if (c.flag !== 'injection' && room-- > 0) kept.add(c)
  return chips.filter((c) => kept.has(c))
}

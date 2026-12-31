// The labels of a conversation's items (build 316; `lib/labels.ts`), wherever the items are drawn: a chip beside each
// labelled item, in the transcript and in the turn inspector, and the deck's row of them all, where one is cleared.
import { createContext, useContext, useMemo, useState, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { X } from 'lucide-react'
import type { ContentCleared, ContentListResult } from '@protocol'
import { call, useRpc } from '@/lib/rpc'
import { chipsOf, chipsShown, type LabelChip } from '@/lib/labels'
import { useWorld } from '@/lib/world'
import { Pill } from './ui'

const NONE: LabelChip[] = []

/** One conversation's labels. A daemon that cannot list them has none, and the list of the conversation shown before is
 *  never lent to this one. */
function useLabels(sessionId: string | undefined): LabelChip[] {
  const { data } = useRpc<ContentListResult>('content.list', { session_id: sessionId }, 5000, { enabled: !!sessionId, placeholderData: undefined })
  return useMemo(() => (data ? chipsOf(data.items) : NONE), [data])
}

const Labels = createContext<readonly LabelChip[]>(NONE)

/** Reads a conversation's labels once for every item drawn under it. */
export function LabelsOf({ session, children }: { session: string | undefined; children: ReactNode }) {
  return <Labels.Provider value={useLabels(session)}>{children}</Labels.Provider>
}

/** The chips beside one item: the labels of its nodes (a call's card holds the call and its result). */
export function ItemLabels({ nodes }: { nodes: ReadonlyArray<string | null | undefined> }) {
  const chips = useContext(Labels).filter((c) => nodes.includes(c.node))
  return <>{chips.map((c) => <Pill key={`${c.node}:${c.flag}`} tone={c.tone} title={c.title}>{c.text}</Pill>)}</>
}

/** Brings an item of the transcript into view, outlined until another is asked for. */
function show(node: string) {
  const el = document.querySelector<HTMLElement>(`[data-item~="${CSS.escape(node)}"]`)
  if (!el) return
  for (const was of document.querySelectorAll<HTMLElement>('[data-item][data-linked]')) delete was.dataset.linked
  el.dataset.linked = '1'
  el.scrollIntoView({ block: 'center' })
}

/** The deck's row: each label of each item, which leads to its item and is cleared here. Clear is off while the time
 *  machine shows the past. */
export function LabelledItems({ session }: { session: string }) {
  const chips = useLabels(session)
  const past = !!useWorld()
  const queries = useQueryClient()
  const [all, setAll] = useState(false)
  const [busy, setBusy] = useState(false)
  if (!chips.length) return null
  const shown = all ? chips : chipsShown(chips)
  const clear = async (c: LabelChip) => {
    if (!c.clear) return
    if (!window.confirm(c.clear.ask)) return
    setBusy(true)
    try { await call<ContentCleared>(c.clear.method, c.clear.params) }
    catch (e) { window.alert(e instanceof Error ? e.message : String(e)) }
    finally { setBusy(false); void queries.invalidateQueries({ queryKey: ['content.list'] }) }
  }
  return (
    <div className="mt-1 flex flex-wrap items-center gap-1.5" data-testid="item-labels">
      {shown.map((c) => (
        <Pill key={`${c.node}:${c.flag}`} tone={c.tone} title={c.title}>
          <button type="button" onClick={() => show(c.node)} aria-label={`Show the item labelled ${c.flag}`} className="num hover:underline">{c.text}</button>
          {!past && c.clear && (
            <button type="button" onClick={() => void clear(c)} disabled={busy} title={`Clear the ${c.flag} label: the check was wrong`} aria-label={`Clear the ${c.flag} label`}
              className="ml-0.5 rounded p-0.5 hover:bg-white/10 disabled:opacity-50"><X size={10} /></button>
          )}
        </Pill>
      ))}
      {(all || shown.length < chips.length) && (
        <button type="button" onClick={() => setAll(!all)} aria-expanded={all} className="text-[11px] text-ink-faint hover:text-ink">{all ? 'show fewer' : `${chips.length - shown.length} more`}</button>
      )}
    </div>
  )
}

// A panel of tasks as one unit, and a finished task told without being opened (issue 156): parts that take the width they
// are given (a container query picks one column or two), so any column of any page can hold them. The rule is
// `lib/panel.ts`'s: a group that ended and asks for nothing is its heading; anything that waits for the owner is in sight.
import { useState, type ReactNode } from 'react'
import { ChevronDown, ChevronRight } from 'lucide-react'
import { KindTile } from '@/components/KindTile'
import { cn, usd } from '@/lib/format'
import { folds, named, standing } from '@/lib/panel'
import type { OpsRow, RowGroup } from './board'
import type { ToldFacts } from './facts'

/** The four answers: what was asked, what came of it, what is left for the owner, what it changed. */
export function Told({ t, by, asked = true }: { t: ToldFacts; by?: string; /** leave the question out where the title says it */ asked?: boolean }) {
  return (
    <div className="@container text-[12px] leading-snug" data-testid="told">
      <dl className="grid grid-cols-1 gap-x-3 gap-y-0.5 @xs:grid-cols-[auto_minmax(0,1fr)]">
        {asked && t.asked && <><dt className="text-ink-faint">asked</dt><dd className="min-w-0 break-words text-ink-dim">{t.asked}</dd></>}
        <dt className="text-ink-faint">outcome</dt><dd className="min-w-0 break-words font-medium text-ink">{t.outcome}</dd>
        {t.left && <><dt className="text-wait">for you</dt><dd className="min-w-0 break-words text-wait">{t.left}</dd></>}
        <dt className="text-ink-faint">changed</dt><dd className="min-w-0 break-words text-ink-dim">{t.changed}</dd>
        {by && <><dt className="text-ink-faint">who</dt><dd className="min-w-0 text-ink-faint">{by}</dd></>}
      </dl>
    </div>
  )
}

const GLYPH: Readonly<Record<RowGroup['state'], { glyph: string; tone: string }>> = {
  needs_you: { glyph: '●', tone: 'text-wait' }, working: { glyph: '◐', tone: 'text-live' }, waiting: { glyph: '◷', tone: 'text-ink-dim' }, ended: { glyph: '✓', tone: 'text-ok' },
}
const roleGlyph = (r: OpsRow): { glyph: string; tone: string } =>
  r.bucket === 'needs' ? GLYPH.needs_you : r.paused ? { glyph: '⏸', tone: 'text-ink-dim' } : r.bucket === 'working' ? GLYPH.working
    : r.state === 'failed' || r.state === 'cancelled' ? { glyph: '✗', tone: 'text-ink-faint' } : r.bucket === 'ended' ? GLYPH.ended : GLYPH.waiting

/** What a role's line says after its name: what it does now, else what came of it. */
const roleWords = (r: OpsRow): string =>
  r.bucket === 'needs' ? r.view?.question?.prompt ?? r.view?.attention.label ?? 'needs you' : r.card?.outcome ?? (r.bucket === 'ended' ? 'reported' : r.paused ? 'paused' : r.view?.doing?.label ?? r.view?.attention.label ?? r.state ?? '')

/** A panel: its heading (name, round, state, cost), then its roles in the order they run, each named first. A role's
 *  earlier rounds are behind its row, but one that waits for the owner is always in sight. */
export function PanelGroupView({ g, sel, onPick, actions }: { g: RowGroup; sel: string | null; onPick: (id: string) => void; /** acts on the group as one */ actions?: ReactNode }) {
  const may = folds(g)
  const holds = g.roles.some((r) => [r.newest, ...r.earlier].some((t) => t.row.id === sel))
  const [opened, setOpened] = useState<boolean | null>(null)
  const open = !may || (opened ?? holds)
  const [rounds, setRounds] = useState<ReadonlySet<string>>(new Set())
  const look = GLYPH[g.state]
  const line = (r: OpsRow, i: number, earlier?: boolean) => {
    const at = roleGlyph(r)
    return (
      <button key={`${r.id}${i}`} type="button" onClick={(e) => { e.stopPropagation(); onPick(r.id) }} aria-current={sel === r.id ? 'true' : undefined} data-row={r.id} title={r.id}
        className={cn('simple-row !gap-2 !py-1.5 focus-visible:outline focus-visible:outline-1 focus-visible:outline-live', earlier && 'pl-6 opacity-80')}>
        <KindTile kind="role" />
        <span className="min-w-0 flex-1">
          <span className="block break-words text-[12.5px] font-semibold text-ink">{named(r).lead} <span aria-hidden className={cn('ml-1 font-normal', at.tone)}>{at.glyph}</span></span>
          <span className="line-clamp-2 break-words text-[11.5px] text-ink-faint">{roleWords(r)}</span>
        </span>
      </button>
    )
  }
  return (
    <section aria-label={`panel ${g.title}`} data-testid="panel-group" data-panel={g.id} data-state={g.state} className={cn('@container my-1 rounded-lg ring-1', g.state === 'needs_you' ? 'bg-wait/[0.05] ring-wait/40' : 'bg-white/[0.02] ring-line')}>
      <header className="flex items-start gap-2 px-2.5 py-2">
        {may
          ? <button type="button" onClick={(e) => { e.stopPropagation(); setOpened(!open) }} aria-expanded={open} aria-label={open ? `fold the panel ${g.title}` : `open the panel ${g.title}`} className="mt-0.5 shrink-0 text-ink-dim hover:text-ink">{open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}</button>
          : <span aria-hidden className={cn('mt-0.5 shrink-0 text-[12px]', look.tone)}>{look.glyph}</span>}
        <KindTile kind="panel" />
        <div className="min-w-0 flex-1">
          <div className="break-words text-[13px] font-semibold text-ink">{g.title}</div>
          <div className={cn('break-words text-[11.5px]', g.state === 'needs_you' ? 'text-wait' : 'text-ink-faint')}>{standing(g)} · <span className="num text-money">{usd(g.spentUsd)}</span></div>
        </div>
        {actions}
      </header>
      {open && (
        <div className="px-1 pb-1">
          {g.roles.map((r) => {
            const all = rounds.has(r.role)
            const shown = all ? r.earlier : r.inSight
            return (
              <div key={r.role}>
                {line(r.newest.row, 0)}
                {shown.map((t, i) => line(t.row, i + 1, true))}
                {r.earlier.length > r.inSight.length && (
                  <button type="button" onClick={(e) => { e.stopPropagation(); setRounds((s) => { const n = new Set(s); if (!n.delete(r.role)) n.add(r.role); return n }) }} aria-expanded={all} className="ml-7 mb-1 text-[11px] text-live hover:underline">
                    {all ? 'hide the earlier rounds' : `${r.earlier.length} earlier ${r.earlier.length === 1 ? 'round' : 'rounds'}`}
                  </button>
                )}
              </div>
            )
          })}
        </div>
      )}
    </section>
  )
}

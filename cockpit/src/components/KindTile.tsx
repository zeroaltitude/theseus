// A kind of work, drawn (`lib/kinds.ts` is the table): its shape on a small tile in its own colour. `KindTile` leads a
// row; `KindWord` says the kind in words with its tile; `KindLegend` is the table for a page's "?".
import type { CSSProperties, ReactNode } from 'react'
import { Bell, Eye, Flag, FolderKanban, Layers, MessageCircle, Play, RefreshCw, Repeat, SquareCheck, SquareSplitHorizontal, SquareTerminal, UserRound, type LucideIcon } from 'lucide-react'
import { cn } from '@/lib/format'
import { KINDS, LEGEND, type Kind } from '@/lib/kinds'
import './kinds.css'

const ICONS: Readonly<Record<Kind, LucideIcon>> = {
  project: FolderKanban, milestone: Flag, task: SquareCheck, subtask: SquareSplitHorizontal, run: Play, panel: Layers, role: UserRound, conversation: MessageCircle,
  review: RefreshCw, routine: Repeat, job: SquareTerminal, reminder: Bell, watch: Eye,
}

/** What gives an element its kind's colour: `--kind`, by day and by night (`kinds.css`). */
export const kindOf = (k: Kind): { 'data-kind': Kind; style: CSSProperties } => ({ 'data-kind': k, style: { '--kd': KINDS[k].day, '--kn': KINDS[k].night } as CSSProperties })

export function KindTile({ kind, size = 'm', className, say = true, word = KINDS[kind].word }: { kind: Kind; /** what it is called in place of its kind */ word?: string; size?: 's' | 'm' | 'l'; className?: string; /** the word for a reader; off where the word stands beside it */ say?: boolean }) {
  const Icon = ICONS[kind]
  const look = kindOf(kind)
  return (
    <span {...look} className={cn('kind-tile', className)} data-size={size} title={word}>
      <Icon aria-hidden strokeWidth={size === 'l' ? 2 : 2.2} />
      {say && <span className="sr-only">{word}: </span>}
    </span>
  )
}

/** `Subtask`, with its tile, and what it belongs to. */
export function KindWord({ kind, children, className, word = KINDS[kind].word }: { kind: Kind; word?: string; children?: ReactNode; className?: string }) {
  return <span className={cn('kind-word', className)}><KindTile kind={kind} say={false} word={word} /><span><b>{word}</b>{children}</span></span>
}

export function KindLegend() {
  return (
    <dl className="kind-legend">
      {LEGEND.map((k) => <div key={k}><dt><KindTile kind={k} say={false} /> {KINDS[k].word}</dt><dd>{KINDS[k].means}</dd></div>)}
    </dl>
  )
}

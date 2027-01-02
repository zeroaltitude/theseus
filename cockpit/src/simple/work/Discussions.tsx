// What was said for a project (366), the newest first: each talk as the Log cuts it, with its place, its day, its first words
// and its cost. It opens in the Log.
import { useState } from 'react'
import { Link } from 'react-router'
import type { LogResult } from '@protocol'
import { monthDay, usd } from '@/lib/format'
import { talksOf } from '@/lib/log'
import { useRpc } from '@/lib/rpc'

export function Discussions({ project }: { project: string }) {
  const [open, setOpen] = useState(false)
  return (
    <details className="wk-accept" data-testid="project-discussions" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>Discussions</summary>
      {open && <List project={project} />}
    </details>
  )
}

function List({ project }: { project: string }) {
  const { data, error } = useRpc<LogResult>('log.read', { since_ms: 0, project }, 0)
  if (!data) return <p className="wk-quiet">{error ? 'They cannot be read just now.' : 'Reading…'}</p>
  const talks = talksOf(data.turns).reverse()
  return (
    <>
      <ul>
        {talks.map((t) => (
          <li key={t.id}>
            <Link className="hover:underline" to={`/log?turn=${encodeURIComponent(t.id)}&at=${t.at}`}>{t.said ?? t.woke ?? 'Nobody spoke'}</Link>
            <span className="wk-quiet !p-0"> · {t.name} · {monthDay(t.at)} · <span className="num">{usd(t.usd, 2)}</span></span>
          </li>
        ))}
      </ul>
      {data.older && <p className="wk-quiet">There are older ones, before {monthDay(data.older[1])}. The sum has them all.</p>}
    </>
  )
}

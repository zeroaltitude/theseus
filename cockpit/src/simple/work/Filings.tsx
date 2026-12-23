// The Work page's own way to a conversation's project (GitHub issue 157): his private conversations, the one used last
// first, each with the project its new work goes to; one opened shows the control. It needs no run to be there.
import { useState } from 'react'
import { ChevronRight } from 'lucide-react'
import type { ProjectAttachmentsResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { ago } from '@/lib/format'
import { projectWords } from '@/lib/filed'
import { Filing } from '@/components/Filing'
import { More } from './parts'

const EVERY = {}

export function Filings({ now }: { now: number }) {
  const { data, error } = useRpc<ProjectAttachmentsResult>('project.attachments', EVERY, 0)
  const [open, setOpen] = useState<string | null>(null)
  const list = data?.conversations ?? []
  return (
    <section aria-labelledby="wk-filings" className="wk-filings">
      <h2 id="wk-filings" className="simple-eyebrow">Conversations</h2>
      <p className="wk-quiet !px-0">Where each one’s new work goes.</p>
      {error ? <p className="wk-quiet !px-0">They could not be read: {error.message}</p> : !list.length && <p className="wk-quiet !px-0">{data ? 'No private conversation yet.' : 'Reading…'}</p>}
      <More list={list} first={5} what="more" draw={(a) => {
        const { name, note } = projectWords(a.project)
        const on = open === a.session
        return (
          <div key={a.session} className="wk-filing" data-open={on ? '' : undefined}>
            <button type="button" className="simple-row" aria-expanded={on} onClick={() => setOpen(on ? null : a.session)}>
              <ChevronRight size={13} aria-hidden className="wk-chev" />
              <span className="min-w-0 flex-1">
                <span className="wk-filing-t">{a.title}</span>
                <span className="wk-filing-s">{a.project ? <>in {name}{note && ` (${note})`}</> : 'in no project'}{a.place !== a.title && ` · ${a.place}`} · {ago(a.last_active_ms, now)}</span>
              </span>
            </button>
            {on && <Filing a={a} className="wk-filing-c" />}
          </div>
        )
      }} />
      {(data?.more ?? 0) > 0 && <p className="wk-quiet !px-0">{data!.more} older ones, in no project, are on their own pages.</p>}
    </section>
  )
}

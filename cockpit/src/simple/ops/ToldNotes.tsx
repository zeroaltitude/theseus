// Only the current connection and view hold these private words.
import { useEffect, useState } from 'react'
import { call, useConn } from '@/lib/rpc'

export function ToldNotes() {
  const epoch = useConn((s) => s.reconnects)
  return <PrivateNotes key={epoch} />
}

function PrivateNotes() {
  const [open, setOpen] = useState(false)
  const [reads, setReads] = useState(0)
  const [notes, setNotes] = useState<string[] | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    if (!open) return
    let live = true
    call<string[]>('told.list', {}).then((r) => { if (live) setNotes(r) }, () => { if (live) setFailed(true) })
    return () => { live = false }
  }, [open, reads])
  function clear() { setNotes(null); setFailed(false) }
  return <section aria-label="Private notes">
    <button type="button" className="brass-button" aria-expanded={open} onClick={() => { clear(); setOpen(!open) }}>{open ? 'Hide private notes' : 'Read private notes'}</button>
    {open && <div>
      <button type="button" className="brass-button" onClick={() => { clear(); setReads(reads + 1) }}>Refresh notes</button>
      {failed ? <p>Could not read your private notes.</p> : notes === null ? <p>Reading notes…</p> : notes.length === 0 ? <p>No recent notes.</p> :
        notes.map((text, i) => <pre className="whitespace-pre-wrap" key={i}>{text}</pre>)}
    </div>}
  </section>
}

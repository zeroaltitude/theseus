// What was said in one conversation, with the box to go on in and its model and mode: the same in the right panel of Work, of
// Fleet and of the Ship. **It stays with the conversation it was opened on**: a place's newest talk changes while he writes,
// and his words must not go to another one. That there is a newer one is said, and a press opens it.
import { useState } from 'react'
import type { SessionListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { JoinPane } from './JoinPane'
import { ModeMenu, ModelMenu } from './ModelMenu'

export function HeldTalk({ sid }: { /** what its place or its row opens now; another `key` is another thing */ sid?: string }) {
  const [held, hold] = useState(sid)
  if (!held && sid) hold(sid)
  const { data } = useRpc<SessionListResult>('session.list', { ids: [held] }, 0, { enabled: !!held })
  const session = data?.sessions.find((s) => s.session_id === held)
  const [menu, setMenu] = useState<'model' | 'mode' | null>(null)
  const Menu = menu === 'model' ? ModelMenu : ModeMenu
  return (
    <div className="op-talk flex min-h-0 flex-1 flex-col">
      {sid && held && sid !== held && <button type="button" data-testid="newer-talk" className="border-b border-line px-3 py-1.5 text-left text-[12px] text-live hover:underline" onClick={() => hold(sid)}>Another talk here is newer: open it</button>}
      <div className="min-h-0 flex-1"><JoinPane key={held} sessionId={held} session={session} onMenu={setMenu} /></div>
      {menu && session && <Menu session={session} onClose={() => setMenu(null)} />}
    </div>
  )
}

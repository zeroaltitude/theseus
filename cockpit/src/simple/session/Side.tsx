// What a session sits among, as the first column of its page (GitHub issue 158): the panel it is a role of, and the
// tasks it started, each with how it stands. A press opens that one's own page. It reads what the Work page reads
// (`task.list` and the board's views), so a state here is the state there.
import { useMemo } from 'react'
import { useNavigate } from 'react-router'
import type { TaskListResult } from '@protocol'
import { useRpc } from '@/lib/rpc'
import { useTick } from '@/lib/hooks'
import { useWorkBoard } from '@/lib/workwatch'
import { KindTile } from '@/components/KindTile'
import { Panel } from '@/components/ui'
import { bookOf, panelsOnce, type Entry } from '../work/model'
import type { Panel as PanelOf } from '../work/outline'
import { PanelRows } from '../work/Outline'
import { Line } from '../work/Lists'
import { More } from '../work/parts'
import '../work/work.css'

export interface Around { panel?: PanelOf; started: Entry[]; panels: PanelOf[] }

/** What stands around a session; null when nothing does, and its column is not drawn. */
export function useAround(id: string): Around | null {
  const { board } = useWorkBoard()
  const { data } = useRpc<TaskListResult>('task.list', {}, 0)
  return useMemo(() => {
    if (!data) return null
    const views = Object.values(board.views)
    const book = bookOf({ tasks: data.tasks, records: data.records, apart: data.apart, views })
    const panel = book.panelOf.get(id)
    const mine = book.entries.filter((e) => e.task?.parent_session_id === id)
    const panels = panelsOnce(mine, book).flatMap((e) => { const p = book.panelOf.get(e.id); return p && p !== panel ? [p] : [] })
    const started = mine.filter((e) => !book.panelOf.has(e.id))
    return panel || started.length || panels.length ? { panel, started, panels } : null
  }, [data, board.views, id])
}

export function SessionSide({ id, around }: { id: string; around: Around }) {
  const nav = useNavigate()
  const now = useTick(30_000)
  const open = (to: string) => nav(`/session/${to}`)
  const box = (p: PanelOf) => <PanelRows key={p.id} r={{ kind: 'panel', key: p.id, depth: 0, panel: p }} sel={id} beside={null} onPick={open} />
  const n = around.started.length + around.panels.length
  return (
    <Panel help="simple.session.around" title={around.panel ? 'Its panel' : 'Runs it started'} icon={<KindTile kind={around.panel ? 'panel' : 'run'} say={false} />} className="sf-hug" bodyClassName="sf-scroll p-2">
      {around.panel && box(around.panel)}
      {around.panel && n > 0 && <h3 className="simple-eyebrow px-2.5 pb-1 pt-4">Started from here</h3>}
      {around.panels.map(box)}
      <More list={around.started} first={30} what="more" draw={(e) => <Line key={e.id} e={e} now={now} current={false} onPick={open} />} />
    </Panel>
  )
}

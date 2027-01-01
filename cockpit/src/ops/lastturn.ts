// The newest turn that ended in a session: among the rows the page holds, else, for one quiet since, the daemon's answer.
import type { LedgerTailResult } from '@protocol'
import { call } from '../lib/rpc'
import { lastTurnOf } from './sections'

export const lastTurn = async (rows: Parameters<typeof lastTurnOf>[0], session: string): Promise<string | undefined> =>
  lastTurnOf(rows, session) ?? lastTurnOf((await call<LedgerTailResult>('ledger.tail', { n: 1, kinds: ['turn.ended', 'turn.failed'], session_id: session })).rows, session)

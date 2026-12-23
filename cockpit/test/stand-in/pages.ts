// The simple pages the pictures are taken of, by name.
export const PAGES: Record<string, string> = {
  work: '/work',
  'work-open': '/work?p=tsk_tide&sel=ses_revi02',
  'work-beside': '/work?p=tsk_tide&sel=tsk_frameit&beside=ses_paper',
  'work-finished': '/work?view=finished',
  'work-project': '/work?p=tsk_birds',
  session: '/session/ses_talk1',
  'session-role': '/session/ses_revi02',
  telemetry: '/telemetry',
  bench: '/bench',
  config: '/config',
  memories: '/memories?q=tides&open=cat_t1',
  'memories-topic': '/memories?v=topics&sel=cat_t1',
}

/** Ops, which joins `PAGES` with its own arrangements. */
export const OPS: Record<string, string> = { ops: '/', 'ops-open': '/?sel=ses_typeface' }

/** The pages' other tabs, the Ship's own views: they need a daemon's answers (`npm run look -- --daemon SOCKET`). */
export const TABS: Record<string, string> = Object.fromEntries([
  ...['now', 'spend', 'budgets', 'system', 'safety', 'judgment', 'ledger'].map((v) => [`telemetry-${v}`, `/telemetry?v=${v}`]),
  ...['runs', 'speed'].map((v) => [`bench-${v}`, `/bench?v=${v}`]),
  ...['personality', 'ontology', 'standing', 'policy', 'approvals', 'packs', 'controls', 'system'].map((v) => [`config-${v}`, `/config?v=${v}`]),
  ...['people', 'turn', 'context', 'books'].map((v) => [`memories-${v}`, `/memories?v=${v}`]),
])

/** What must be drawn before a page's picture is taken: its own columns, or else the page. */
export const readyOf = (id: string): string => (id === 'work' ? '.wk-project' : id.startsWith('work') ? '[data-col="main"] [data-id]' : id.startsWith('session') ? '[data-page="session"] [data-turn]' : id === 'telemetry' ? '.sf-bars' : id === 'bench' ? '.sf-stands' : id === 'config' ? '[data-page="settings"]' : id === 'ops' ? '.simple-row' : TABS[id] ? '.sf-hosted > *, .sf-cols' : '.sf-page [data-col]')

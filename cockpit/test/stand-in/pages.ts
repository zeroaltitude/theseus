// The simple pages the pictures are taken of, by name.
import type { Arrangement } from '../../src/simple/frame/arrange.ts'

export const PAGES: Record<string, string> = {
  ops: '/',
  'ops-open': '/?sel=ses_typeface',
  'ops-beside': '/?sel=ses_revi02&beside=ses_talk1',
  'ops-place': '/?sel=ses_talk1',
  log: '/log',
  work: '/work',
  'work-place': '/work?sel=place:discord:dm:1',
  'work-open': '/work?p=tsk_tide&sel=ses_revi02',
  'work-beside': '/work?p=tsk_tide&sel=tsk_frameit&beside=ses_paper',
  'work-finished': '/work?view=finished',
  'work-project': '/work?p=tsk_birds',
  'work-working': '/work?view=working',
  'work-inbox': '/work?view=inbox',
  'work-week': '/work?view=finished&week=1',
  session: '/session/ses_talk1',
  'session-role': '/session/ses_revi02',
  telemetry: '/telemetry',
  bench: '/bench',
  config: '/config',
  memories: '/memories?q=tides&open=cat_t1',
  'memories-topic': '/memories?v=topics&sel=cat_t1',
}

/** The pages' other tabs, the Ship's own views: they need a daemon's answers (`npm run look -- --daemon SOCKET`). */
export const TABS: Record<string, string> = Object.fromEntries([
  ...['now', 'spend', 'budgets', 'system', 'safety', 'judgment', 'ledger'].map((v) => [`telemetry-${v}`, `/telemetry?v=${v}`]),
  ...['runs', 'speed'].map((v) => [`bench-${v}`, `/bench?v=${v}`]),
  ...['personality', 'ontology', 'policy', 'approvals', 'packs', 'controls', 'system'].map((v) => [`config-${v}`, `/config?v=${v}`]),
  ...['people', 'turn', 'context', 'books'].map((v) => [`memories-${v}`, `/memories?v=${v}`]),
])

/** What must be drawn before a page's picture is taken: its own columns, or else the page. */
export const readyOf = (id: string): string => (id === 'log' ? '.lg-row' : id.endsWith('-place') ? '[data-testid="filing"]' : id === 'work' ? '.wk-project' : id.startsWith('work') ? '[data-col="main"] [data-id]' : id.startsWith('session') ? '[data-page="session"] [data-turn]' : id === 'telemetry' ? '.sf-bars' : id === 'bench' ? '.sf-stands' : id === 'config' ? '[data-page="settings"]' : id.startsWith('ops') ? '.simple-row, [data-turn]' : TABS[id] ? '.sf-hosted > *, .sf-cols' : '.sf-page [data-col]')

/** What must be in sight on a page, whatever its size, for a person to use it (on a phone, at the step its address opens). */
export function sightOf(id: string, arr: Arrangement): string[] {
  const phone = arr === 'phone'
  switch (id) {
    case 'work': return ['.wk-search input', ...(phone ? ['.wk-project'] : ['[data-col="main"] [data-id]']), ...(phone || arr === 'compact' ? [] : ['[data-col="item"] .wk-open-h'])]
    case 'work-finished': return ['[data-col="main"] .wk-card', ...(phone ? [] : ['.wk-search input'])]
    case 'work-open': case 'work-beside': return ['[data-col="item"] :is(.wk-doors a, .pl-acts .pl-btn)', ...(id === 'work-beside' && arr === 'extra' ? ['[data-col="beside"] .wk-doors a'] : []), ...(phone ? ['[data-col="item"] .sf-back'] : ['[data-col="main"] [data-id]'])]
    case 'work-working': return ['[data-col="main"] [data-pill="landing"]', '[data-col="main"] [data-pill="testing"]']
    case 'work-project': return ['.wk-title', '.wk-facts3']
    case 'session': case 'session-role': return ['[data-turn]', '.sf-composer textarea', '.sf-shead h1', ...(phone ? ['.sf-steps button'] : ['[data-col="about"] [role="tab"]']), ...(arr === 'wide' || arr === 'extra' || arr === 'tall' ? ['[data-col="side"] .wk-row'] : [])]
    case 'ops': return phone ? ['.sf-stats', '#ops-needs .simple-row'] : ['.sf-stats', '#ops-needs .simple-row', '[data-col="open"] textarea']
    case 'ops-open': return ['[data-col="open"] textarea', ...(arr === 'wide' || arr === 'extra' ? ['[data-col="details"] [data-testid="inspector-row"]'] : []), ...(phone ? ['[data-col="open"] .sf-back', '[data-col="open"] [role="tab"]'] : ['#ops-flight'])]
    case 'ops-beside': return arr === 'extra' ? ['[data-col="open"] .panel', '[data-col="beside"] textarea'] : ['[data-col="open"] .panel']
    case 'log': return ['.lg-row .lg-said', '.lg-chip']
    case 'telemetry': return phone ? ['.sf-figures'] : ['.sf-bars', '.sf-figures']
    case 'config': return phone ? ['[data-col="list"] .simple-row'] : ['[data-col="list"] .simple-row', '[data-col="told"] h2']
    case 'memories': return phone ? ['[data-col="open"] .panel', '[data-col="open"] .sf-back'] : ['[data-col="find"] input', '[data-col="found"] .simple-row', '[data-col="open"] .panel', ...(arr === 'extra' ? ['[data-col="from"] .panel'] : [])]
    case 'memories-topic': return phone ? ['[data-col="open"] .panel', '[data-col="open"] .sf-back'] : ['[data-col="list"] input', '[data-col="open"] .panel']
    case 'bench': return ['.sf-stands table']
    default: return []
  }
}

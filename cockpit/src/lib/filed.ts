// Which project a conversation files its work under (GitHub issue 157), in the page's own terms. Pure: `npm test` runs
// it (test/filed.test.ts). Theseus reads it (`project.attachments`), changes it (`project.attach`, the owner alone) and
// says what came of it; every change names the project it replaces, so one drawn from an old look is refused.
import type { AttachedProject, Filed, ProjectAttachParams, ProjectInfo } from '@protocol'

/** What a change made by someone who saw `a` says it replaces. */
export const seenOf = (a: Filed): string => a.project?.id ?? 'none'

/** The change: under `project`, or out of any. */
export const fileCall = (a: Filed, project: string | null, turns?: string[]): ProjectAttachParams => ({ session: a.session, project: project ?? 'none', was: seenOf(a), ...(turns ? { turns } : {}) })

/** The project's name as it is shown, and what became of it. */
export const projectWords = (p: AttachedProject | undefined): { name: string; note?: string } =>
  !p ? { name: 'none' } : !p.title ? { name: 'one that is gone' } : p.closed ? { name: p.title, note: 'closed' } : { name: p.title }

/** The projects a conversation can be put under: open, and not the one it is under. */
export const choicesOf = (projects: readonly ProjectInfo[], a: Filed): ProjectInfo[] =>
  projects.filter((p) => !['done', 'failed', 'abandoned'].includes(p.state) && p.id !== a.project?.id)

/** Said beside the control before anything is pressed: what a change does not touch. */
export const FUTURE_ONLY = 'Future work only. Tasks already started and weekly reviews stay as they are.'
/** The same beside one talk. */
export const TALK_ONLY = 'This talk alone, with all it cost. Its conversation stays where it is.'

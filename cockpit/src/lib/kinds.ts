// What kind of thing a piece of work is (the owner, 2026-12-22: "I can't tell exactly what I'm looking at in some
// cases"): one table, read by every page. A kind has a word, a shape, a colour and what it means. Kind and state never
// share a sign: a state keeps its circle, its word and its tone (amber waits, teal works, green is done, rose failed),
// and no kind's colour is near one of those. The shape differs too, for eyes the colour does not reach.
// `components/KindTile.tsx` draws them. Pure: test/kinds.test.ts.

export type Kind = 'project' | 'milestone' | 'task' | 'subtask' | 'run' | 'panel' | 'role' | 'conversation' | 'review' | 'routine' | 'job' | 'reminder' | 'watch'

export interface KindLook {
  word: string
  many: string
  /** In a sentence of its own, for the legend. */
  means: string
  /** The shape's name (lucide's), which the tile draws. */
  icon: string
  /** Its colour on a pale page and on a dark one. */
  day: string
  night: string
}

export const KINDS: Readonly<Record<Kind, KindLook>> = {
  project: { word: 'Project', many: 'Projects', means: 'A goal, with its dates and all the work towards it.', icon: 'folder-kanban', day: '#3a2cb4', night: '#9a8cff' },
  milestone: { word: 'Milestone', many: 'Milestones', means: 'A point on the way through a project, usually with a date.', icon: 'flag', day: '#6d3620', night: '#f0b39c' },
  task: { word: 'Task', many: 'Tasks', means: 'Something to be done, written down before or while it is done.', icon: 'square-check', day: '#195cd2', night: '#6aabf5' },
  subtask: { word: 'Subtask', many: 'Subtasks', means: 'A part of a task. It is indented under it, and a line ties the two.', icon: 'square-split', day: '#434b93', night: '#c2d6f7' },
  run: { word: 'Run', many: 'Runs', means: 'One go at a piece of work, by Theseus or an agent. It has a session, and a cost.', icon: 'play', day: '#434858', night: '#9ea4b5' },
  panel: { word: 'Panel', many: 'Panels', means: 'Several roles at work on one question, in turns, each reading what it should and no more.', icon: 'layers', day: '#7a35c9', night: '#d08cff' },
  role: { word: 'Role', many: 'Roles', means: 'One voice in a panel. Each of its rounds is a run.', icon: 'user-round', day: '#983f8c', night: '#f7aee6' },
  conversation: { word: 'Conversation', many: 'Conversations', means: 'Where you and Theseus talk, and where most work is asked for.', icon: 'message-circle', day: '#62504c', night: '#c4b8ae' },
  review: { word: 'Weekly review', many: 'Weekly reviews', means: 'A run that looks over a project once a week and says where it stands.', icon: 'refresh-cw', day: '#6f5c9c', night: '#adb0ee' },
  routine: { word: 'Routine', many: 'Routines', means: 'Work that comes back by itself, on a schedule.', icon: 'repeat', day: '#4b2f6b', night: '#b692c1' },
  job: { word: 'Job', many: 'Jobs', means: 'A command Theseus left running in the background.', icon: 'square-terminal', day: '#2c3038', night: '#cdd1da' },
  reminder: { word: 'Reminder', many: 'Reminders', means: 'Something Theseus says at a set time.', icon: 'bell', day: '#7a4a48', night: '#c49a90' },
  watch: { word: 'Watch', many: 'Watches', means: 'A check Theseus repeats until something it waits for is true.', icon: 'eye', day: '#2f4c70', night: '#92afc3' },
}

/** The kinds a legend tells, in the order they hold each other. */
export const LEGEND: readonly Kind[] = ['project', 'milestone', 'task', 'subtask', 'run', 'panel', 'role', 'conversation', 'review', 'routine']

// Made-up changes at many stages (`work.changes`), one that the record cannot place among them.
import type { ChangeRow, WorkChangesResult } from '../../src/protocol.gen/index.ts'

const MIN = 60_000

export function changesOf(now: number): WorkChangesResult {
  const row = (id: string, title: string, stage: ChangeRow['stage'], mins: number, more: Partial<ChangeRow> = {}): ChangeRow => ({ id, title, stage, since_ms: now - mins * MIN, ...more })
  return {
    running: '0123456789abcdef0123456789abcdef01234567',
    in_flight: [
      row('c1', 'The tide table reads a day that has two high tides', 'building', 4, { waits: 'build', waits_on: 'a build', session_id: 'ses_talk1' }),
      row('c2', 'A lamp that is out says so in words', 'in_review', 21, { waits: 'review', waits_on: 'Check the lamp from the harbour side', round: 2 }),
      row('c3', 'The harbour log keeps its place when the page is read again after a long and stormy night', 'fixing', 38, { round: 1 }),
      row('c4', 'Bells ring once for each ship', 'integrating', 55, { waits: 'build', waits_on: 'the bundle\u2019s tests', note: 'In a bundle with 2 other changes.' }),
      row('c5', 'Charts open at the last page read', 'merged', 95, { waits: 'install', waits_on: 'an install' }),
      row('c6', 'Shorter names on the buoys', 'not_known', 160, { note: 'Review 1 ended, and what it found is not on record.' }),
    ],
    finished: [
      row('c7', 'The foghorn is quiet on Sundays', 'live', 200),
      row('c8', 'A second flag for the signal mast', 'stopped', 600, { note: 'Its task was stopped.' }),
    ],
  }
}

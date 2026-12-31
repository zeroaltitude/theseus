# Each change, and the stage it is at

Status: built (2026-12-30). The owner asked for one place that says, for every change in flight or just finished, whether
it is being worked on, built, tested, reviewed, fixed, merged, installed or live. The Work and Ops pages show it
(`ChangeStages.tsx`), from one read: `work.changes` (`crates/theseus-core/src/changes/`).

**The rule: a stage comes from evidence, never from a model's claim.** A task's report that says "built and tested" moves
nothing. Where the record cannot say, the row says "not known" and why.

## What a change is, and whose

A change is a branch of a repository of Theseus's own: the `[self] repo`, or one that holds the running build's commit.
No new record ties a session to its branch, because two old ones already do together:

- `tool.job_started` rows keep each job's command, folder and session, and the action keeps when it ran;
- git's reflog of a branch keeps the second it was made and each commit on it.

A session's job that names a worktree (or makes a branch with `git worktree add -b`), runs a git command that writes, and
has an entry of that branch's reflog inside its own time, is that branch's work. Reading somebody's worktree ties
nothing. A check task (`task.create { check_of }`) is a review of the task it names, never the change's own work. The self
loop's branches (`self/…`) come from its own queues and rows, and a landing on the owner's word from its book.

## Where each stage is read

The first line that holds is the stage.

| Stage | Read from |
|---|---|
| live | the running build's own commit contains the branch's last commit (its history, by `git rev-list`); since the first `server.started` row whose build does |
| installing | an install under way (`InstallState`) of a commit that contains it |
| merging | the landing's book says main is being pushed; or the loop's joining queue, but for a merge that waits for main to move on, or for the owner's yes: those are ready |
| merged, not live | `origin/main`, as last fetched, contains it, and the running build does not; since the merge commit's time |
| integrating | a bundle holds it: another branch it was merged into, that is not on main. A bundle took in two other branches or more, or one and has no commit of its own |
| full test | a job on that bundle that runs every crate's tests (`gate.sh`, `--workspace`) has not ended |
| building, testing | a job of its sessions that has not ended, whose command (not its quoted words) builds or tests |
| in review | a check task of its work that has not ended; or the loop's reviewing queue |
| fixing, round n | work that began, or a commit made, after review n ended; or a review whose form said `fail` |
| working | a task tied to it has not ended |
| failed, stopped | its last task's execution failed, was cancelled or ran out of budget; or the landing's book says it stopped, and why; or the loop holds it and has no question open about it |
| ready | its tasks ended done, it has commits, and no review found against it |
| not known | none of the above, with the reason |

What it waits on: the owner, a build or a test run, a review, another task (the execution's wake, or an open dependency),
main to move on (a merge whose tests went red there), somebody to land it, or an install.

**It waits on the owner only by an entry of his "Needs you" list** (`changes/asked.rs`). `ask` is the id of that entry, as
`task.list { needs }` lists it; the row says "waits for your answer" and leads to the entry, which holds the buttons.
The change is not an entry itself, so nothing is counted twice, and a row never says that it waits for him when there is
nothing for him to answer.

A row is in flight until it is live, failed or stopped; those stay 24 hours. Only the last 7 days of jobs are read.

## What cannot be known, and is said

- **What a hand-run review found.** Only a panel's checks owe the verdict form; any other check answers in prose. The row
  says that a review ended and its verdict is not on record. A commit after it is evidence of a fix.
- **A review that was not started with `check_of`** is an ordinary task. It is not seen as a review.
- **Whether a conversation is finished with a branch.** A task ends; a conversation does not.
- **Whether main moved** since the last fetch: nothing is fetched for a page. Nor whether a landing's gate is running.
- **A change with no commit** once its tasks ended is not a change and has no row. Work in other repositories has none.

## Cost

Nothing runs at start. The first read walks 7 days of job rows on the blocking pool, and later ones go on from there;
what a commit contains is asked of git once (`git rev-list`, a quarter of a second here) and kept, since it never changes. The page asks every 20 seconds while it is looked at.

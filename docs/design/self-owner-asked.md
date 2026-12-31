# A change the owner asked for, built outside the loop

The self-improvement loop is how Theseus proposes changes of its own. A change the **owner** proposes should be workable
where he and Theseus agree: in the conversation, or in a task. Editing already was (a session cuts a worktree, edits, runs
tests, commits). What was locked to the loop was the end of the road: main's gate through the door, the frozen report, the
independent review and the owner's one publish card. `self.propose_change` refused every session whose principal is not
`"self"`.

## What it does

The session works in **its own worktree** of `[self] repo`, with the permissions it always had, and commits there. Then it
calls `self.propose_change { item, issue, why, commit, asked, what_changes, why_it_matters }`:

- `item` is a record in the task graph: the task itself, one of the owner's, or an item of the loop's backlog.
- `commit` is what it built, as a commit or branch `[self] repo` has.
- `asked` is the owner's own message that asks for it, quoted exactly (a conversation; a task's was proved at its start).
- `what_changes` and `why_it_matters` are the two plain lines his card and the report open with (`rsi/what_why.rs`): one or two
  sentences each, 240 characters at most, asked for with no path, id or name from the code. A check of the words' shape
  sends back the common ones (`a/b/c.rs`, `some_name`) and misses others: it is a help, not a guarantee. The reviewer says whether each is true of the diff,
  and the card shows its answer. They prove nothing and replace no warning. A change without them says so on its card.

The daemon opens a tree of the loop's own off a fresh `origin/main`, squashes the change onto it, and from there runs the
code a self build runs, unchanged: the commit, main's gate, the one fix, the frozen report, the green row. The join
reads that row as any other: a review by another model, then the owner's one card, which publishes and installs.

`review` on the same call says whether that review is worth its cost: `{decision: "no review", why}` leaves the reviewer out and
nothing else, and the card opens with it. It is where a change that was reviewed already is not paid for twice: `earlier` names that
review by its task and the commit it read, which are looked up; what the review said is not, and the card says so, and says when the
commit handed in is another one. A test the change removes or changes wants an answer under `tests`: a call without one is told
which, before a gate is spent. With no `review`, there is one.

**Why reuse the card.** It carries what makes a publish safe: the exact head, the merge gated against main, every protected
thing named whole, and a press only he can make. A second door would need all of it again.

**Why the change is brought in, not edited in the loop's tree.** The trees live under Theseus's state, which asks the owner for
each write. Lifting that for conversations would widen what a chat may write. A squash widens nothing, and no commit message of
the session's reaches the branch, so none can pass for a fixer's trailer.

## Who may (`rsi::owner_work`)

- **A conversation**: the settings' own wall (`config_change::wall`): a private place, the owner's principal, a turn that is
  no one else's. And `asked` must quote a message the record marks as the owner's.
- **A task**: only one with a grant (`owner_work.<session>`), written in the frame that opens it when the turn that
  starts it passes that same wall and an `objective` piece, or the pursuit's proved yes, is the owner's message. The task's
  place and turn are asked again at the call. It builds its own record, or a backlog item nobody has.
- **Refused**: a shared place, a guest's or a bot's turn, an MCP client, a routine's run, a check, a task of a task, and a
  quote of anything that is not the owner's message (a tool's result, a page, Theseus's own words).

The quote proves that he wrote the words, not that they ask for this change. That stays a judgement of the model's, as
the message's id in the report lets him see, and his press is what publishes.

## The loop beside it

- **Taken up** is evidence on the item, `owner-asked:<session>`. The loop's build queues leave such an item out: it is not
  started, ended, capped, failed or closed by the loop. An item the loop is building, or whose change waits for its review or
  his card, cannot be taken up.
- A rejection or a conflict with main leaves the item with the session that has it, and tells the owner, where the loop's own
  item goes back to `proposed`.
- `theseus self retry <item>` gives a taken backlog item back to the loop.
- The session's tree is closed at the end of every attempt, so it holds no build slot between them.
- The reviewer must not run on the model that built the change. A conversation may change model between the build and the
  review, so the row keeps the builder's model as it was at the build.

## What does not change

The gate, the keel guard, the floor, the review where there is one, the publish card and its wall; `[self] mode`, the kill switch and the
halt, which stop this path too; and the loop's backlog, budget and day line. The pipeline's hold on a red main stops the
loop's starts only: a proposal here runs its gate, whose reds are read against the base as a self build's are.

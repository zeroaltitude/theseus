# The self loop's one gate: the owner's press to publish and install (issues 111 and 112)

The owner's decision of 2026-12-12: remove every "the self loop is not allowed to" rule except its promotion, which
stays his approval to publish to main and go live. His earlier words stand beside it: the self loop builds
unsandboxed (issue 99), items are open problems with no list of prohibitions (issue 96), and a card must show enough
to judge.

## The one gate

The join already asked his yes before publishing to main on every join (issue 53),
and `[self] install = "auto"` then installs with no second card. So one press is main and live. That press is now the
only approval in front of a self change, and its card says everything (`rsi/join/contribute/ours.rs`; since issue 172 the
change goes by a branch and a pull request, and the card shows the one commit that is sent: `contributing.md`):

- **At its top, what a yes does**: "Yes publishes this change to main AND installs it" under `install = "auto"`; that a
  second card installs it on a root-owned layout under `"ask"`; that it is not installed otherwise.
- **Every protected thing the change touches, whole, in plain words** (`rsi/join/keel.rs`, `card_lines`): each class
  of paths by name (the sandbox, policy and approvals, the keel's own files and the gate, the self loop's door, the
  secrets and scrubber, the data rule, AWS, DEFCON, the judge packs, the sealed exam set), each finding of main's keel
  guard as a line (a budget, cap or ceiling raised, CI loosened, the guard's own files), each test the change removes
  or changes with the reviewer's answer for it (below), spend keys, config defaults, a store format bump, and each package. Never cut: the card carries
  them as a `post` preview, which the DM draws whole and sends as messages before the card when they do not fit
  (`theseus-discord/src/render/post.rs`, as the GitHub acts' cards do). The guard's findings are no longer cut at 20.

## A test removed or changed is answered for by name

Main's guard goes by place: it names each test the change removes, moves or changes, each file whose test code beside
them changed, and each fixture, golden or script they read (`test-removed`, `test-moved`, `test-changed`,
`test-helpers`, `test-input`), and stops nothing for them. Whether a test got weaker takes reading it, so the reviewer
answers for each by name on its form: why the check is no longer needed, or what checks it now. A name left without an
answer, two answers for one, or an answer that the test is weaker, is a no. The answers stand on the owner's card; the
pull request names the tests and says that the reviewer answered for each, and not his reasons, which may be private.

The answers are for the files as the reviewer read them. When main changed one of those files too, the two merge into
something nobody has read, so the change goes back to its builder with main in it, as after a conflict
(`join/keel.rs`, `fits`), and is handed in again.

With no review (`rsi/review_choice.rs`) the model that hands the change in answers for each, before its gate, and the card and the
pull request say that nobody else did. A test it left out is a review.

## The press is the keel's acknowledgement, for that head

A card that names protected things is answered yes only by the owner's own press in his DM (`contribute/card.rs`,
`judge_contribute`; a CLI or web answer is refused with `card::NOT_THE_PRESS`), **and since build 307 only with a fresh code
from his authenticator app**, typed into the card's form ([owner-proof.md](owner-proof.md)); no code from earlier covers it. A yes
from before that build has no code on record and is asked for again on a new card. Then the join runs main's gate on its merge with
`THESEUS_KEEL_PRESSED=<the commit he pressed for>` (`rsi/tree.rs`, `KeelRange::Pressed`), and main's keel guard
(`scripts/keel-guard.py`) takes the press as the acknowledgement of a finding when:

- HEAD is a merge whose first parent is the range's base and whose second parent is the pressed head; and
- the finding's file is at the head exactly as the pressed head had it (what he was shown is what is judged).

A press for another commit, a range that is not that merge, and a file the merge holds otherwise count for nothing,
and the guard says why. A branch that moves after the press is asked again on a new card, and so is a change that touches
other protected things by the time it is merged (`contribute/ours.rs`; `tests_publish::a_moved_head_voids_the_yes`).

**What stands as the acknowledgement, and why a session cannot make one.** The acknowledgement is the kernel's record
of the owner's yes to the question asked for that commit: a planned `self.contribute.ack` action bound by his
answer, which `rpc::confirms` accepts only from the Discord binding (in process: no socket client can name its surface
as Discord) for a press by his Discord user id in his DM (the place rule, `places::owner_in_private`). The daemon reads
that record in the join and is the only process that sets `THESEUS_KEEL_PRESSED`, on the gate it launches on the merge
it is about to push. A self session cannot answer the card: the `self` principal answers nothing, a job's process is an
agent (`peer_proc`), and a CLI or web answer is refused for this card whoever sends it. A session or a build that sets
the variable on a gate it runs itself judges nothing that is published: the join's verdict comes from the gate the
daemon runs. What this does not stop: a self build runs bare as the daemon's user (issue 99), so a build that
replaces the installed daemon, or reads the vault's service token, holds the owner's authority on this machine. That is
the trade of issue 99, not something a card can undo; L1 or the light mask is its remedy if he wants it back.

**Since build 307, two more things hold.** The place that pushes main (`owner_proof/door.rs`) runs main's guard over the merge once
more by itself, and compares every protected file with the commit he pressed for, also where the guard has no finding. And a few files
pass by his signature alone, whatever he pressed: who may sign, the guard, and the code of the proof
([handed-in.md](handed-in.md) lists them). A change of the loop's own to one of them gets no card; he is told that it needs his
signature at his computer.

## What was removed

| restriction | where | now |
|---|---|---|
| an item whose cause names a keel class filed `waiting_human`, never started | `rsi/backlog.rs` (`file`, `file_person`), `backlog/keel.rs` | filed `proposed` with the mark as a label; items held only by the mark are released at the next night (`release_keel_waits`, evidence `released:keel`) |
| a keel-marked item could not be set aside | `backlog/aside.rs` | it can, as any |
| the night's note: "waits for your word (keel)", an Action | `backlog/start.rs` | "in a keel class (its publish card will name what it touches)", FYI |
| a keel finding at a branch's own gate: `<tree>.keel` mark, `self_keel` card, every later call refused | `rsi/pr.rs` | the branch's gate judges no keel range (`KeelRange::Empty`, `THESEUS_KEEL_BASE=HEAD`); the mark, the card and the refusals are gone |
| a keel class at the join held the head with its own card, never retried | `join/joining.rs` (`keel_clear`) | read and named on the publish card (`protected`); the old holds of that kind are lifted (`join::seen`) |
| the pipeline left a tree with a `.keel` mark in place | `pipeline/queues.rs`, `pipeline.rs` | gone |
| the builder's, fixer's and base-red briefs: "the keel holds … for the owner's signed yes", "a keel file … say so" | `backlog/brief.rs`, `join/fix/turns.rs`, `backlog/base_red.rs` | "you may change anything … the owner's one card names every protected thing it touches" |

## What stays, and why (each is the owner's to overrule)

- **The tests gate, and independent review**: they judge whether the change works; neither says what may be changed.
- **The kill switch and pause, and the spend limits** (`[self]` budgets, the session limit, the burn line, the day's
  ceiling): money and stopping.
- **The sealed exam set**: held-out tests the loop must not read, or the exam measures nothing.
- **The public-repo scrub at publish**: nothing private leaves the machine. For the same reason the looks' wall
  (`look.theseus`, `look.work`, `look.vault`, the machine looks) still refuses a self session: they show the owner's
  private records, and a self session's text is what is published.
- **The watch's records** (`rsi/watch`): what a run reached is told or recorded, never prevented.
- **The floor's asks inside a build** (`rsi/own_tree.rs`, `failing_open` keeps `decision.floor`): an outward act, a
  secret, AWS or another place is not undone by declining the publish card. A minted tool that would need the network
  or a secret still waits for his word (`backlog/start.rs`, `mint_owner_card`): a minted tool goes live without a
  publish card.
- **The fixer's bounds** (`join/fix/bounds.rs`: size, one fix a point, the tree's history): they route a larger change
  to the builder's next attempt; they forbid nothing.
- **A merge that main's keel guard stops after all** (a finding the card did not name, or a file the merge changed
  from what was pressed) is held with its card, `merge_keel_card`, as before.
- Interactive (non-self) turns are unchanged.

## Builds that stop failing for reasons that are not theirs (issue 112)

`rsi/rerun.rs`: a gate (the branch's and the join's) red in its suite and nowhere else has its failed tests, at most
`MAX_RERUN` (10), run again alone (only those, `--test-threads 1`). All passing: green over a recorded flake, each test
named in the row (`numbers.reran`) and the report, and filed by the next night as an item to fix
(`backlog/flaky.rs`). Any failing alone: on to the base-red look as before (which asks the base only for tests the
change cannot reach). More than ten, or a build, clippy, keel or abort red: red. What changed: a test the change
reaches is run again alone too (before, it was red at once), a summary with `(N slow, N leaky)` and a `LEAK` line are
read rather than refused (before, either made the log unreadable, so most reds had no second look at all), and a
timeout or a signal is a named failure. At the join, a pass alone is green at once unless the merge changes an input
of the checks after the suite (`base_red::unreached_inputs`), when main's whole gate runs once more as before. The run
alone is the branch's own code in the merge's tree, and the join's signature amends from that tree's index, so a run
that leaves the tree other than main's gate judged it (its HEAD, a file made, changed or staged) holds the join: red,
with no rescue, no base-red look and no second gate (`joining.rs`, `tree_state`, `moved_since`).

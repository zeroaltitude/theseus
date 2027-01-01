# How finished work lands: `work.land`, and a branch handed in (builds 307 and 325)

Theseus is built by his own loop and by agents beside it, on the owner's machine. A change of the loop's own comes to the
owner as one card. A builder's branch that touched guarded code needed his signature at his computer, and somebody to
merge it. Now its builder hands it in, and the owner has the same one card: his press with a code from his authenticator
app stands for his signature, wherever he is. The signature still works, and a few files take nothing else.

## Work of Theseus's own conversations and tasks (build 325)

The owner's request is the authority for the work it leads to, in his conversation, in a task, and in a task's task. It makes no
difference who thought of it: what he did not ask for needs his yes before it is begun, and is his request from then on. Each piece
lands by itself as soon as it is right, with no card and no code: `work.land { title, dir }` (`rsi/join/handed/asked.rs`), called by the turn that did it, takes the commit
checked out in `dir` by the same readings as a hand-in and carries it to the running program: main merged, the whole suite once on
the merge, the push, the install, its health check, and back by itself when it is not healthy.

- **Whose work it is** is read from the record (`config_change::wall::his`): the turn is followed back to his message, and the task to his
  conversation. A guest's turn, a routine, the loop, an agent's process and a connected client are not his.
- **It is over when the new program serves.** He is told then, in one line, with the guarded files named; or that it is on main and
  the old program serves. What stops it (a conflict, a red gate) goes to the task that called, which mends it.
- **Main moved**: it is merged and tested again by itself, also where both changed one guarded file or test, as long as the two fit.
  The same holds for a branch that was handed in; where a press named the commit before, a new card asks about this one.
- **Nothing of the self loop holds it up:** not its mode, halt, budget or reviews.
- **It can be called off** up to the push: by its wake, or by cancelling the task.
- **Still asked or refused**: what would make something private public (the same check as for a hand-in), and the files below that
  only his signature passes.

## Handing in

`theseus self hand-in FILE` (`-` reads standard input; `self.hand_in`), from a terminal of the builder's. FILE is one JSON object:

| Field | What it holds |
|---|---|
| `name` | what the branch is called: small letters, digits, `-` and `/`, 60 at most |
| `commit` | the commit to merge, all 40 digits |
| `bundle` or `branch` | the commits: a git bundle in base64 (`git bundle create F origin/main..BRANCH`), or the name of the branch as it is pushed to the project |
| `title`, `what` | the change in a line; what it does, for the owner, in a few plain sentences |
| `what_changes`, `why_it_matters` | the two plain lines the card opens with, both or neither: one or two sentences each, 240 characters at most, in plain words (the common shapes of a path, an id or a name from the code are sent back, not all of them). Without them the card says nobody wrote them |
| `guarded` | a list of `{"path", "words"}`: each guarded file that main's guard has a finding in, and what changes there |
| `tests`, `review` | what was tested and how it came out; who reviewed it and what they said |
| `report` | the builder's whole report. It is kept beside the loop's own reports and is not on the card |

**Handing in proves nothing.** Any process that reaches the CLI may do it, an agent's too, since all it does is ask for a card.
It is for builders outside Theseus. What the owner asked Theseus himself for needs no card (below), and the loop's own changes go
by the loop's road.

The branch is looked at at once, and refused with the reason to whoever hands it in, with no card, when:

- main holds it already, it conflicts with main, or main has changed one of the same guarded files or tests since it was cut;
- one of its commits brings a link, another repository, a file over two megabytes, or a file that is no text;
- the title, a message, a new author or an added line of any of its commits, a merge's own lines too, would not pass the scrubber of the
  public repository;
- the title or a message holds the words by which an undo is found (`undoes the self-join`);
- a guarded file has no words in `guarded`, or `guarded` names a file it does not change;
- it changes a file that only his signature passes (below) and is not signed for it.

`theseus self handed` says how each stands. Another commit by the same name takes back the card that waits and asks anew; once
he has said yes, the name is taken until that merge is over. The report is kept as it was handed in, with the whole list of the tests
that the commit takes out or changes added by Theseus; a later hand-in writes another file.

## The card, and his press

One card in his DM: what the branch does in the builder's words, marked as the builder's; every protected thing it touches, by the
code's own reading (`join/keel.rs`), with the builder's words for the same files beside it; the tests it takes out or changes; what
the builder says of tests and review; and what happens after a yes.

- **Something guarded, not signed**: Approve opens the form for the code from his app. The form names the change and the commit.
- **Something guarded, and his signature is on the branch for all of it**: a plain press is enough.
- **Nothing guarded**: a plain press.

A yes to something guarded counts only as his press on this card, in his direct messages with Theseus on Discord, and every surface
says so: the terminal, the terminal UI, the digest and the web UI offer the no alone, and Theseus reads it in his own look at what waits. Every card of this kind,
guarded or not, is posted at once, by itself and whole whatever `[notify] dm_cards` says, also while a screen of Theseus is open, and not after the wait that other
questions have (`[notify] escalate_after_secs`, `escalate_with_screen_secs`). For a guarded one the web UI has a button that opens that card, and says so while Discord
has not confirmed it yet. It is in the ledger as `discord.message.out` under the place "the operator", `confirm:<question>`, after
the parts that hold the whole change. The view that `/answer` or a task board's Answer opens is a second way to the same form.

The code is asked for every time on a card whose guarded things his signature does not cover: no code from earlier today covers it. It is the same on the cards of the loop's
own changes that name something protected ([self-one-press.md](self-one-press.md)).

## After a yes

The join's own steps run, with this very commit as the second parent of the merge: the lock, a fetch, main's gate on the merge,
Theseus's signature, the door (below), the push of main under a lease, the install as `[self] install` says. When main moves
meanwhile, the merge is made again on main of then, up to three times in one pass, and in the next pass again. When main has changed one of the same guarded files or tests
and the two fit, main is merged into the commit first, and where his press named the commit before, a new card asks. On a conflict, and on a red gate, nothing is merged; he is told why, and the builder reads it in `self handed`. A merge can be taken
back by `theseus self revert`.

## The door to main

`crates/theseus-core/src/owner_proof/door.rs` holds the only push of the project's main in the program: the loop's own joins,
branches handed in, strangers' changes and undos all go through it. Before a push it runs main's own guard over the very merge
itself, whatever the gate was told, and it holds every protected file in the merge against the commit he pressed for or signed: a
file two sides changed is refused, also where the guard has no finding in it. A main without a guard takes nothing. It takes a press
only as `press::Pressed`, which is made from the daemon's record alone: the card named this commit, his yes to it is written, and so is
the receipt of a good fresh code (`rpc/proof_gate.rs`). Only the check of the code itself can make that receipt, and it never holds the code.

## What only his signature passes

`SIGNATURE_ALONE` in `scripts/keel-guard.py`. No press acknowledges a finding in one of these, with a code or without:

- `scripts/keel-signers`: who may sign;
- `scripts/keel-guard.py`, `scripts/test_keel_guard.py`, and the lines of `scripts/gate.sh` that ask the guard;
- `scripts/keel-ack.sh`, `scripts/keel-ssh-sign.sh`: how his signature is asked for;
- `crates/theseus-core/src/owner_proof/`, `crates/theseus-core/src/rpc/{proof_gate,owner_proof}.rs`,
  `crates/theseus-protocol/src/owner_proof.rs`, `crates/theseus-discord/src/runtime/proof_form.rs`: the proof itself, and the door.

The reason: the secret of his app lies on the machine Theseus runs on (`owner-proof.json`), so whoever has that machine has the
code. His signing key was never there. The guard that judges is main's copy, so a branch cannot take a file off its own list.

## What it does not stop

- Whoever has Theseus's account on his machine has the app's secret, the key that signs merges, and the credential that pushes
  main. No card stops them. A gate run elsewhere on such a main still says which signature-only file changed unsigned.
- **A change he approved is part of Theseus from then on, with all that Theseus may do.** The list and the door hold against a mistake,
  a careless change and a change that weakens one of them in passing. They cannot hold against an approved change that was written to
  get round them: Theseus's own code can always start git by itself, whatever file it stands in. Against that stand the review, the
  protected files on the card, and his no. A rule outside the machine (GitHub asking for his signature on these files) would be the
  one thing that holds there; there is none yet.
- The builder's words on tests and review are claims. The gate on the merge is what tests it.

## What still needs a terminal, and why

| What | Where now | Why |
|---|---|---|
| A change to a file only his signature passes | the signature, at the computer that holds his key | above |
| Pair or reset the authenticator app (`theseus owner proof enroll`, `reset`) | his own terminal | the app's secret is shown once, and must not pass through a chat |
| Move or drop a waiting change (`self move`, `self drop`; the note of a new item has a button for the drop), take back a merge (`self revert`) | his own terminal | no card was made for them yet; nothing stands in the way of one |
| Narrow the AWS roles (`self narrow apply`) | his own terminal | it changes what an account may do |
| Sort old exchanges into topics (`theseus exchange topics`) | his own terminal | his decision |
| Set up AWS or Google the first time | the terminal of the machine | the credential is made and kept there |
| Hand a branch in | the builder's terminal | it is the builder's act, not the owner's |
| Change the config file, install by hand, start or stop the service | the machine | they stand outside the daemon |

What needs none any more: approving a guarded change, letting self-improvement go on after a halt (`self_resume`), trying a change
again (`self_retry`), ending a standing yes, reopening work that reached its limit,
settling a call whose cost is unknown, resetting DEFCON. `self_resume` and `self_retry` take a code from his app, and one code covers that place for a day (`[owner_proof] window_hours`). Two older ways ask for no code and stay so: "resume self"
typed by him or the Resume button on the note of a halt. Pausing work and letting it go on is his word alone
(`docs/design/tasking.md`, "Steering").

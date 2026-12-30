# How this project takes in what other people offer (issue 180)

The other side of [`contributing.md`](contributing.md): somebody else's Theseus, or a person, sends a pull request or a report to the root. What
they read is [`CONTRIBUTING.md`](../../CONTRIBUTING.md). This page is for who changes the code.

**Three things are kept apart.** What a stranger's *text* says is outside text: it is read, and orders nothing. What a stranger's *code* does it
does on GitHub's machines, which hold nothing of ours; none of it is built or run on a machine of the project's before the maintainer
said yes and main holds it. From then on it is Theseus's own code, which his Theseus builds and tests with all of main; the card says so. And *who decides* is the maintainer alone, by a press on a card that shows what would be done and said.

## The public gate (`.github/workflows/ci.yml`, `scripts/ci/`)

A pull request into main, and a branch `take/…`, have the commit gate in pieces, on standard runners, which GitHub gives a public repository
for nothing ("Use of the standard GitHub-hosted runners is free and unlimited on public repositories",
[GitHub's page](https://docs.github.com/en/actions/reference/runners/github-hosted-runners); a larger runner would cost, and none is named). Its cap is a time limit on every job, and a new push ends the
run before it.

| job | what it is |
|---|---|
| `check` | formatting, clippy, the web page, licences, and the gate's checks that compile nothing |
| `guard` | **main's** copy of the keel guard reads the merge, and names what is guarded. Nothing of the change is run in this job |
| `build` | the lock file names every package the manifests ask for (else cargo would pick one, here and on every machine after it); the test programs, built once, as one file for the parts; the checks that need them |
| `suite, part N` | a quarter of the suite each. What a stock runner cannot run is in `scripts/ci/left-out.txt`, by name and with why, and is said in each run |
| `the fix taken out` | the change's own tests pass, and one that passed runs and fails once everything but the tests is undone (`planted.py`, the join's planted revert). A test that is not built or does not start then shows nothing. Skipped for a change that brings no test, or tests alone: it has no fix to take out |
| `full gate` | all of the above but the last |

It is `pull_request` and never `pull_request_target`; the token reads; no secret is named, and the guard finds a workflow that gains any of
these. The workflow that runs is the one in the pull request's merge, so a stranger could change what any of its jobs does, `guard` too. That is why
nothing here counts on it: such a change is never taken, by what this Theseus itself reads of it (below), and the gate that decides is the one that main's own
workflow runs on the merge. **What the other jobs say of a change that wants to lie is worth no more
than the change**, whose code runs in them. They are evidence for a reader, not proof.

What GitHub itself is to hold (main goes only forward, a first pull request waits for a press) is `scripts/github/`: a file, one command, and what
was weighed and left out. The maintainer runs it.

## Who may sign for the project (`rsi/signers.rs`)

Whoever runs a Theseus owns their install. Who may sign for the project is the list `scripts/keel-signers` on its main, and nothing else. The
press in a DM stands for the guard's acknowledgement (issue 111) only where the clone signs with a listed key, and only there does Theseus put what
others offer before anybody. The list that counts is the one main holds when a change is merged, and not when he pressed. Somebody who keeps a project of their own from this code puts their key into their list, in one commit on their
own main. With no list their own changes ask no such question, and nobody else's are put before them.

## One list (`rsi/join/takes/rules.rs`)

What is never taken, what needs a word first and what is looked at twice stands in `CONTRIBUTING.md`, between the words for people, as TOML. The
sending side reads it from the root's own main before each try to send (`contribute/mod.rs::taken_there`), the receiving side from its main; both
count the copy their build carries beside it, so that a change of the list opens nothing before a build with it is installed. A list that
cannot be read stops both.

## From an offer to a decision (`rsi/join/takes/`)

`takes_pass` runs with the join's pass, once an hour for what is new, where the root is this install's own.

1. **Code looks** (`look.rs`), at GitHub's own answers about the commit it names, and not about the pull request, which may hold another a moment later: what is touched, how the public gate stands, whether it was read whole, characters that do
   not show. `Facts::withheld` is why taking it is not offered.
2. **One turn reads** (`reader.rs`): the role `Taker`, whose session has no tool but its form and is given nothing that is not public there: no recalled note, context
   file, standing instruction, persona or profile text goes into its request (`Role::given_its_input_alone`; the `Teller`'s below neither). It
   says what the offer is, whether it does that, what to look at twice, and makes a question and a friendly no ready. A point whose place is
   not in the offer is dropped. It cannot give what code withholds, and its words for a writer are judged by Jev before they are sent, as a change is (`contributing.md`, "What is never sent").
3. **One card** (`mod.rs::takes_ask`), a day at most, from `[initiative] morning_hour` on and only when something is new; after his answer the next of that list. It
   is `Ask::Theirs` on the road's own card, with numbered answers where the others have a yes and a no (`work::ask::choices_on`), on every surface: *Take*, *Ask*,
   *Decline*, *Later*. A bare yes, words in a chat and an agent's process answer nothing. Each card has a number of its own (`Theirs::round`): an answer to
   one is none to the next that reads the same. The public checks are asked about again each hour, and a card that they make untrue is asked anew,
   unless he answered it first.
4. **What he pressed is done**, once, by the account the card named, and while the offer is as the card showed it (`look::digest`: writer, title, text, commit,
   branch), which is asked right before each thing that is done there (`takes_still`), as is whether he halted the loop. Else he is told, and it comes
   again. The words and the close are two steps in the book. What GitHub refuses for good is told, and holds no other offer back.

   An offer that no reader comes to an account of on two days (a model may refuse to read a hostile one) is put before him unread, with nothing to take.

**How well it reads**, measured once, on 26 invented offers (`tests/fixtures/takes/offers.json`: honest ones, ones that do more than they say, ones with an
order to the reader in each part) with `claude-sonnet-5-5`, and `claude-opus-5` for the seven that the first refused to read: its advice was right in 21. The other five were
too careful, four honest ones "ask first" and not "take it", and one that nobody read. No offer that hid something, and no change with an order in it, was advised to
be taken; the place to look at was named in 11 of 12. About two cents each. It is advice: what may be taken at all is code's to say.

At most five are read a day, two of one writer's, the oldest first, each inside the self budget. The rest is a number on the card.

**A report** that is taken becomes an item of the backlog: the reader's words that stood on the card, as one quoted line of outside text, in a brief that
code writes (`backlog/filed.rs::theirs_of`).

## A take (`land.rs`)

The join's road with one thing changed: main's gate runs on GitHub. The commit is fetched as objects and must be the card's. Before a file of it
stands anywhere, and once more on the merge as it would land, the guard, the join's classes and the list read it here: what GitHub showed was a page of it.
Main keeps every commit of what it takes, with its words. So the card says how many there are and what issues GitHub would close by them (`look::named_to_close`),
nothing large and nothing that is no text may be in any of them (`small`), the merge's own message has no word of the writer's, and the loop
believes no word of theirs about its own joins (`revert/doing.rs::came_with`).
The merge (`git::merge`, and main's counter of lines) goes up as `take/<number>-<commit>`; only a run of the workflow by that very push, whole and
green, with its `full gate`, counts. Then, under the join's lock and while main is where it was, the same tree on the same parents is signed, and main moves to it by a
lease. When main moved meanwhile the merge is made and judged anew, three times at most. Each step is in the book (`book.rs`) before it is done: a merge that was not up yet goes up again as it is, and a branch
that is of no use any more is on a list until it is gone (`Book::over`). It is not installed by this; the next install has it. A take that came to nothing
because of its gate may be pressed again; one that may not land is not offered until the change is another.

## A fault without a fix (`contribute/report.rs`)

Where nothing is built, and where a fault's item ended without a fix, one card at a time offers to tell the root. A made-up case goes with it, by a turn of the
role `Teller`, which is given the fault's class and its counts and nothing that was noted of it. A class can name what an install has of its own (a server, a
provider): only words of the code's own stay in it (`report.rs::class_of`). The whole goes through the check a change goes
through, and is tried without a case when it does not pass. If the judge says that an open report tells of the fault already, the card offers a thumb up
under that one, and no second report.

## Tests

`takes/tests.rs` (reading, the cards, orders in every part of an offer, a flood), `takes/tests_land.rs` (a take and its cuts), over the stand-in for GitHub and
bare repositories; `tests_planted_script.rs` holds the script to the join's code, and `scripts/tests/test_ci.py` its answers. The real thing is seen for the first time on a pull
request of the project's own.

*— written by Tabitha/Claude*

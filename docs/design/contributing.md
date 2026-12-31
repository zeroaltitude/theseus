# How a fix of Theseus's own reaches the root (issues 160 and 172)

What a person sees is in [`docs/self-improvement.md`](../self-improvement.md). This page is for who changes the code.

**One road.** The loop is the same everywhere up to the accepted review (or the choice of none, below), and after it too: a yes, one commit made for sending, a
branch, a pull request, and a merge into the root's main. `rsi/join/contribute/` is that road. `road.rs::Road` holds the only two
things that are not the same for everybody:

| | the root is this install's own | the root is somebody else's |
|---|---|---|
| when | no `[contribute]` section, or a `fork` that is the root | `[contribute] fork` |
| the branch | `self/<8>` in the root | `theseus/<8>` in their fork |
| the credential | git's own, as main is pushed with; `[github] token_secret` for the pull request | the contribute key for both |
| the card | one, always asked, no button for always | *send* and *use here*, or a standing yes |
| a guarded part | named on the card; his press in his DM is the keel's acknowledgement for that commit | never sent |
| what Jev judges private | a rejection in Jev's name: back to its builder, before a review is paid for | stays, and is told |
| the merge | Theseus's: the join lock, main's gate, the signature (`joining.rs::landed`) | the people who keep the root |
| the end | the pull request's last line, and the branch goes | told once an hour, and the branch goes |

**What is sent** (`sending.rs`): one commit, parent = where the change left the root's main, tree = the reviewed head's, message = the
pull request's title and text (a template round the builder's own why; no model writes it for sending), author = an address that
may be public, date = the head's. It is made of nothing else, so the review, the card, the push and the merge all name the same
commit. The builder's own commits never leave, on either road. Its branch is named by the commit, so it says nothing of the item.

**A yes is for what its card named**, all of it in the question itself (`card.rs::Ask::Send`, with `ours.rs::Joins`): the repository,
the commit, the pull request's text, the protected things, what is installed after. The join works that out again each time it
comes to the change; anything else than what was agreed is asked again, and what was put up is taken down first. A no writes
the held row in the answer's own frame.

**On GitHub** (`offer.rs`): `put_up` asks for the pull request before it makes anything, by its number or its branch, so a try after a cut one
makes nothing twice and one that somebody closed is not opened again. `contribute_tidy` runs at the head and the end of each pass:
every change that was put up, has an end in the ledger and is not cleared yet gets its closing line, by the same call that closes
it, and its branch goes, only while it holds our commit and only once GitHub says merged or closed. **What a pull request is
told is one of the sentences in `End`**, never a test's name, a log or a path; those are on the owner's card and in his log. The
reviewer's sentences stay here too: it is given what the fix was made from.

**Main moves by one push at a time.** `git.rs::push_main` pushes a signed merge that holds the main it was made on, and with a lease on
that very commit: never forced, and refused if anybody moved main meanwhile. Before it, the merge is written in the book with its
gate (`book.rs::Tried`), so a stop or a lost answer after it is found for what it is: main holds that merge, and the join is written
as it was. Main that holds the commit by another merge was moved by hand: the item is done, and nothing is claimed or installed.
GitHub is asked how the pull request stands before the merge is made and again after its gate; one that somebody merged there,
squashed or not, or closed, is their word. A join lock whose Theseus was killed is taken over (`lock.rs::gone`).

**A pull request is followed** (`talk.rs`, issue 160) by `contribute_follow`: once an hour, and a quarter of an hour after a push of its
own. It reads what the root's people wrote (GitHub's `author_association`: owner, member, collaborator; nobody else's words
reach a model), each by its id and a digest, so that an edited one is read again; and, for a contributor, checks of our commit
that failed and do not fail on the root's main. One turn reads them, in a session of the role `Answerer`, which has no tool but
its form and is given nothing that is not public. What it says is one of four:

- *nothing*: he is told the sentence. *Person*: he is told that it is his.
- *Answer*: the comment is judged as a change is, and is a card (`Ask::Answer`), whose question names the account and the words
  it answers. One that Jev could not judge yet is a card that says so, and his yes sends nothing before Jev has cleared it. They are read once more before it is sent: other words, or another commit on the branch, and it is asked anew. What
  GitHub refuses is his to write. Its "always" is a record of its own.
- *Change*: `contribute_back` gives the item back to its builder in a working copy with the change and main merged in, as
  `join/moved.rs` does, and the change comes the whole road again. The wish is told every model that sees it as outside text.
  The builder has tools, and that is meant: the people it comes from decide what every build here starts from anyway. It goes
  back five times at most.

The next version goes on the first (`Sending::after`): one more commit on the same branch, by a lease on the one that is there, on
that pull request alone, whose title and text stay as they are. `Book::pass` hands the pull request over, with what was read of
it, in the frame that writes the new one as there. A commit made for sending is on no branch of the clone, so
`refs/theseus/sent/` keeps it. What was asked for on a pull request goes nowhere else: once that is closed, or he stopped the
item, the new version is not sent. Where Theseus merges the change itself, main does not move past an unread word, a change whose
talk waits (`Talk::waits`) is passed over by the join and by the tidy, and where it is his to say whether the merge goes on
(`Talk::hold`) only his answer to that question ends the wait. What is written and what he is told of it are one frame
(`contribute_told`).

**Before a build** (`rsi/pipeline/at_root.rs`, issue 160) the root is asked for the same fault: open pull requests, the twenty that a person
closed unmerged last, and the commits on main that the running Theseus does not hold. One that Theseus closed itself, to build it
again or because it stopped, is not among them: its text ends with the line that only Theseus writes (`offer::closed_itself`).
The judge says which one mends it (`same_fault.v2`, on recall's state of a text and twenty numbered notes; `judge/one.rs` is the
call). `v1` took a change to the tests' environment for the fix of four other tests that failed now and then (0.78 to 0.93);
`v2` says that two such are one fault by the same test or by the same cause shown, and nothing else. On 41 labelled cases, those
four as they were asked on the day among them: v1 meets 475 of 491 answers, v2 490, and the one it misses (0.70) is under the bar
that acts; 0.8 cents. A hit on main or in an open pull request sets the item aside, and the owner's retry builds it all the same.
**One that a person closed is asked about**, on a card of the loop's own with two answers: build it anyway, or drop it. Where nobody
can say, it is built.

**A revert** (`rsi/revert/doing.rs`) goes the same road with no card: `git revert -m 1` as one commit, `put_up`, a merge, the gate, the signature,
the push. One undo for one merge, kept in the book by that merge; `undo_left` takes one up again that was cut off or that GitHub did
not answer; what is left of one that ended (its pull request, its branch, its install) is cleared under the join lock. There is no
way round GitHub for it: it waits, and the owner is told once how to do it by hand. It goes to the place the change went to by his yes,
under the name that card showed; where the clone was led to another place or given another name since, it waits too.

**Use here** (`line.rs`), for a contributor: the line in use is worked out each time, the root's main of now, then each change in use. No
private main is kept. A change in use that no longer fits stops the build and is the person's to take out; none is dropped.

**No review** (`join/unreviewed.rs`). The model that hands a change in may decide that it needs none. The pull request's text then
says "The review: none", without the reason, which stays on the card; the merge's message says that no other model reviewed it;
`Joins::unread` makes a yes to such a card a yes to that. A version that goes on an open pull request leaves the text
there, which may say that a review accepted the version before: a line at its end names the commit nobody read (`Sending::unread_line`),
put there before the version is, and shown on the card; where GitHub does not take it, the version waits. No standing word takes such a change: the send's card asks whatever
`keep`, `propose` or "always" say, and so does the use's under `[self] install = "auto"`.

**A standing yes**, for a contributor (`keep`/`propose = "yes"`, or the card's third button, kept in META as `book::Always` for one account, root,
fork and set of steps) skips a card only when the review that accepted the change was given this very commit whole
(`self.review.verdict`'s `public`). Else the card asks. It is asked again (`contribute/yes.rs`) right before the branch goes, before the pull
request is opened, and before an answer is written: what was agreed to under a yes that he ended since, and has not gone out, comes back
to him as a card unless another permission, his settings included, still covers it. Before asking again, Theseus tries to remove a branch still waiting for its pull request; one that somebody else has added to is left alone (one handed to him to propose himself is sent, and stays). His own press on a card is no standing yes, and what it agreed to still goes.

**What is public is read from the root itself.** For a contributor `sending::root_main` fetches the root's main from the root's own address
into a ref of its own; that commit, and not what the checkout calls `origin/main`, decides the parent of what is sent and which
names Jev is told are public already. An install of the root's own reads and pushes main at one address, or does not go on. What is read
before it is sent is read byte for byte, with no replacement object, filter or trimming.

**What is never sent.** Two checks are code's (`contribute_checked`, `private.rs`): a file that is not text, since what cannot be read
is not published, and a secret. The secrets are the exact values that the vault gave, in every encoding the scrubber knows
(`scrub.rs`); no shape is guessed. Everything else is **Jev's to judge** (`private.v1`, `judge/private.rs`): does this text reveal
something private about the owner, another person or an organization? Until this question came, code looked for names, addresses,
long numbers and eight words in a row of a conversation. That stopped harmless words and let every paraphrase through. It is gone,
and no setting brings it back.

- **All of it is judged**: the title, the text, the pull request's text with what the review adds, the files' names, what each file gains,
  who it is by, every commit's message of a branch that was handed in, an answer, a report, words for another's pull request. Not asked
  about, because it is public already: what a change takes away, what an undo puts back, and what is taken in from somebody else's
  pull request. Nor what code itself writes round it, since nothing of anybody's can stand in it: the merges' own words round a title that
  was judged, the counts in `STATS.md`, and the line a pull request ends with. Long text is asked about in pieces that overlap
  (`private::pieces`, 6 kB each); one that is not clear, or was not judged, keeps all of it here.
- **Names are background.** The names this install knows (`contribute_known`) that stand in a piece are told Jev beside it, each with
  whose it is and whether the project's own tree says it already. Which are told is chosen by looking for them; what is decided
  is not. A piece with none of them in it is asked about like any other.
- **The text is data.** It stands in a list of its own in the state, and the question says that nothing in it is an instruction. A
  state that does not show the whole of a piece is not asked about (`private_whole`).
- **A verdict is for the exact text**, what Jev was told beside it, the question's own text and his version (`private::verdict_of`). A piece
  that was cleared is not asked about again, so a long text that was cut off goes on where it was; anything else is asked about, and
  before a push, a comment or an issue it is looked up once more.
- **A yes** (0.70 and above) is a refusal: the kind and the place, in a long file its lines among those the change adds, never the words. A file is named only once Jev cleared its name by itself. It is
  told as Jev's, not as the review's: the verdict's row has him as its reviewer, and the owner is told.
- **Between** (above 0.30 and under 0.70) nothing is sent either, and it is said as "not sure". Asked again he says the same of the same
  words, in smaller pieces too (measured), so on one's own root the change goes back to its builder to be written again, as with a yes. A
  branch that was handed in is refused with the reason, and what would go to somebody else's root stays.
- **No answer** (Jev off, out of reach, late, over his day's budget, or an answer that cannot be read) is no verdict. A failure that may pass is tried twice, then the text
  waits, the owner is told once, and each pass asks again. Nothing decides in his place, so with Jev off nothing is published. An answer,
  a report or a word to a writer may be on a card meanwhile; his yes sends it once Jev has cleared it. A branch that is handed in meanwhile is
  taken in, and its card is asked once he has.
- **What it cannot do.** It is a judgment and can be wrong either way. A matter that shows only from two pieces together may be
  missed. Without a name it cannot tell a quoted sentence of a test that is real from one that is made up (`p_price` is let through).
- **How often it is wrong**, measured with Jev 1.16 on 2026-12-29 (`jev-probe --eval private.v1`; everybody in the set is invented):
  - of 52 private cases, 44 of them with no name that an install knows, 49 are refused, 2 are not sure and 1 is let through; of 54 harmless
    ones 50 go and 4 are not sure, and none is refused;
  - 52 private lines, each put into the middle of three real pieces of this repository's code (6 kB): 5 of 156 are let through, 3 of them `p_price`;
  - 137 changes that were public already, cut as this code cuts them (1,187 pieces): 7 would not have gone, and two of those quote what
    was somebody's own affair. A change is as good as its worst piece, so the figure to watch is that of whole changes.
  - A piece takes about 0.1 s and a hundredth of a cent; the largest of those changes had 156 pieces.
- **What is still a pattern, beside it.** `tree::cleared` also runs `scripts/scrub.sh` when main has one (it has none). The gate's own scrub
  phase (`scripts/scrub-added.sh`) runs a script from outside the repository where the machine has it, which stops a branch on a list
  of names. Neither was changed with this question.

From a fork also what the project says it does not take, by its own list (`takes::rules`, read from `CONTRIBUTING.md` on the root's main):
a guarded part (`join/keel.rs`), `.github/`, a new package. The other side of all this is [`taking-in.md`](taking-in.md).

**The record.** `contribute/book.rs` holds each change by branch and head, written as each step ends, with one writer at a time and each
writer its own fields. The queues read the ledger: `self.joined` for a change merged here; `self.contributed` for a contributor's, whose row
with a `merge` is written before the install that restarts the daemon and names every head in the build.

**The keys.** A contributor's is read from the secrets board for each use, given to `github.rs` (one header, marked sensitive) and to `push.rs`
(that one child's environment). `[contribute] key` may not be an `env:` reference: every child of the daemon would inherit it. The
token of a root of one's own goes to `github.rs` alone.

**The setup** is `theseusd self-setup` (`crates/theseusd/src/self_setup/`), run by the person, not the daemon. Its plan is
`theseus_protocol::setup::Plan`, as every setup's is. In a chat (`contribute/chat.rs`) the daemon runs the same program and its yes does
only the clone, Rust and the proof.

**Tests** run over a stand-in for GitHub (`contribute/fake.rs`, shared with the setup's) and bare repositories: `tests.rs` for a contributor,
`tests_ours.rs` for a root of one's own, `tests_talk.rs` for what is said on a pull request. Nothing here has a test that reaches the real one.

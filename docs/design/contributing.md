# How a fix of Theseus's own reaches the root (issues 160 and 172)

What a person sees is in [`docs/self-improvement.md`](../self-improvement.md). This page is for who changes the code.

**One road.** The loop is the same everywhere up to the accepted review, and after it too: a yes, one commit made for sending, a
branch, a pull request, and a merge into the root's main. `rsi/join/contribute/` is that road. `road.rs::Road` holds the only two
things that are not the same for everybody:

| | the root is this install's own | the root is somebody else's |
|---|---|---|
| when | no `[contribute]` section, or a `fork` that is the root | `[contribute] fork` |
| the branch | `self/<8>` in the root | `theseus/<8>` in their fork |
| the credential | git's own, as main is pushed with; `[github] token_secret` for the pull request | the contribute key for both |
| the card | one, always asked, no button for always | *send* and *use here*, or a standing yes |
| a guarded part | named on the card; his press in his DM is the keel's acknowledgement for that commit | never sent |
| what holds something private | a rejection: back to its builder, before a review is paid for | stays, and is told |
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

**A revert** (`rsi/revert/doing.rs`) goes the same road with no card: `git revert -m 1` as one commit, `put_up`, a merge, the gate, the signature,
the push. One undo for one merge, kept in the book by that merge; `undo_left` takes one up again that was cut off or that GitHub did
not answer; what is left of one that ended (its pull request, its branch, its install) is cleared under the join lock. There is no
way round GitHub for it: it waits, and the owner is told once how to do it by hand. It goes to the place the change went to by his yes,
under the name that card showed; where the clone was led to another place or given another name since, it waits too.

**Use here** (`line.rs`), for a contributor: the line in use is worked out each time, the root's main of now, then each change in use. No
private main is kept. A change in use that no longer fits stops the build and is the person's to take out; none is dropped.

**A standing yes**, for a contributor (`keep`/`propose = "yes"`, or the card's third button, kept in META as `book::Always` for one account, root,
fork and set of steps) skips a card only when the review that accepted the change was given this very commit whole
(`self.review.verdict`'s `public`). Else the card asks.

**What is public is read from the root itself.** For a contributor `sending::root_main` fetches the root's main from the root's own address
into a ref of its own; that commit, and not what the checkout calls `origin/main`, decides the parent of what is sent and what the
private check holds for public. An install of the root's own reads and pushes main at one address, or does not go on. What is read
before it is sent is read byte for byte, with no replacement object, filter or trimming.

**What is never sent** is decided in `contribute_checked` and `private.rs`: a file that is not text, a secret, the project's own scrub, the
person's own marks, and eight words in a row of what the fix was made from. What the root's tree holds already is public and no hit.
A hit is told by its kind and place, never by its words: the card, the row and the log are read in more places than the change.
From a fork also: a guarded part (`join/keel.rs`) and `.github/`.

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
`tests_ours.rs` for a root of one's own. Nothing here has a test that reaches the real one.

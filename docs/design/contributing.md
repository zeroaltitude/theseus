# Contributing: a self change where the root is somebody else's (issue 160)

What a person sees is in [`docs/self-improvement.md`](../self-improvement.md). This page is for who changes the code.

**One path.** The loop is the same everywhere up to the accepted review. There `rsi/join/joining.rs::join` asks one
question, `ContributeConfig::joins_the_root()`: with no `[contribute]` section, or a `fork` that is the root, the change joins the
root's main as it always did, and nothing below runs. Else `rsi/join/contribute/` takes it. The same question is asked again right
before main is pushed and at both of the revert's ways to main (`rsi/revert.rs`), and the clone the setup makes carries
`theseus.pushmain = never`, which `join/git.rs::push_main` obeys whatever called it.

**Two questions of a change**, each with a card of its own or a standing yes, settled apart (`contribute/mod.rs`):

- *send*: `sending.rs` makes **one commit for sending**: parent = where the change left the root's main, tree = the reviewed head's,
  message = the pull request's title and text (a template; no model writes it), author = the account's no-reply address, date = the
  head's. It is made of nothing but the change and the account, so the review, the card and the push all name the same commit. The
  builder's own commits never leave. `push.rs` pushes it by its full id from an empty repository that borrows the clone's objects, in
  a cleared environment, to a branch that must not be there; and reads it back.
- *use here*: `line.rs` works out the line in use each time: the root's main of now, then each change in use. No private main is
  kept. A change in use that no longer fits stops the build and is the person's to take out; none is dropped. It is gated as a branch is, and installed by the join's own install under `[self] install`.

**A standing yes** (`keep`/`propose = "yes"`, or the card's third button, kept in META as `book::Always` for one account, root, fork
and set of steps) skips a card only when the review that accepted the change was given this very commit whole
(`self.review.verdict`'s `public`). Else the card asks.

**What is public is read from the root itself.** `sending::root_main` fetches the root's main from the root's own address into a ref of
its own. That commit, and not what the checkout calls `origin/main`, decides the parent of what is sent and what the private check
holds for public. What is read before it is sent is read byte for byte, with no replacement object, filter or trimming.

**What is never sent** is decided in `contribute_checked` and `private.rs`, before any card: a guarded part (`join/keel.rs`), `.github/`,
a file that is not text, a secret, the project's own scrub, the person's own marks, and eight words in a row of what the fix was made
from. What the root's tree holds already is public and no hit. A hit is told by its kind and place, never by its words: the card, the row
and the log are read in more places than the change.

**The record.** `contribute/book.rs` holds each change by branch and head, written as each step ends, with one writer at a time and each
writer its own fields. What was agreed is kept whole (`agreed`: the account, the places, the steps, the commit, the text), and a try
after a cut one does exactly that or asks again. A build is `built` when it is made, `Handed` while its installer or the helper's card has it, and `used` when this Theseus has run it;
nothing else is built meanwhile, and one that nothing took is made again twice, then said. `self.contributed` rows say
what happened: the one with a `merge` is written before the install that restarts the daemon, names every head in the build, and is what
the install's check, its notice and a restart's adoption read beside `self.joined` (`join::BUILT`); `done` retires the change from the
queues. The automatic revert reads neither.

**The key** is read from the secrets board for each use, given to `github.rs` (one header, marked sensitive) and to `push.rs`
(that one child's environment). `[contribute] key` may not be an `env:` reference: every child of the daemon would inherit it.

**The setup** is `theseusd self-setup` (`crates/theseusd/src/self_setup/`), run by the person, not the daemon. Its plan is
`theseus_protocol::setup::Plan`, as every setup's is. In a chat (`contribute/chat.rs`) the daemon runs the same program and its yes does
only the clone, Rust and the proof.

**Tests** run over a stand-in for GitHub (`contribute/fake.rs`, shared with the setup's) and bare repositories. Nothing here has a test
that reaches the real one.

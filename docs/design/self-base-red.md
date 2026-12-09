# The self loop tells main's red from its branch's (issue 80)

> **Since issue 96 (2026-12-09)** the loop's builds, tests and gates run on the machine, not in L1, and the fixer's
> scope bounds are gone: [self-open-world.md](self-open-world.md). Where this page says L1, the self-build view, the
> fixer's `tests` or `guarded-path` bound, or a base red's scope, it is the record of what was.

The owner, 2026-12-06: self-improvement should recover from a red that main causes without a person.

On 2026-12-03 a self build's gate went red on a test main had gained that day: it ran its command in a directory the
self-build view does not hold, so it failed the same way on plain main. The fixer refused to edit a test, correctly,
and recorded `self.fix.none`; the build ended. On 2026-11-27 four builds ended the same way on 17 or 18 failures
that already existed on main (14 `rsi/join` tests that needed a newer git than the view's, 3 MCP sign-in tests that
read the WSL host's `/proc/version`, one rare flake). A red that main causes stopped every build until a person
repaired the test, because the loop had no way to tell "this branch broke it" from "main was already red".

The rule it follows is unchanged and right: **a fixer never edits a test it did not write, and never makes a failure go
away that it did not cause.** What is new is the telling, and what the loop does with the difference. The code is
`crates/theseus-core/src/rsi/base_red.rs`; its filing half is `rsi/backlog/base_red.rs`.

## Line 1: a red gate runs its failures on the unmodified base

When a gate is red **in its suite and in nothing else**, its log reads whole (`rerun::failed_in_suite`), and the
second look (`rerun::second_look`, a failed test the change cannot reach that passes alone) did not clear it,
`base_red::look` runs the failed tests that **the change cannot reach** (`reach::apart`) on the commit the branch was
cut from (a build: the merge base with `origin/main`; the join: the main the merge was made on): a detached tree of
that commit, beside the item's trees and never under them, sharing the item's build folder, run in the same L1 view by
the same code that runs a second look (`tree::rerun_tests_named`). That is not the gate's own test environment: the gate's suite runs
under `routine_test` (its own `HOME`, `TMPDIR`, `XDG_*`, git and socket settings) and the base run does not, so a
failure whose words carry the environment reads differently on the two and stays counted against the branch, and a
base can fail for a cause the gate never had (it is still a base red only when its words are the branch's). The tree is removed when the run ends, whatever
way it ends, and a tree an earlier call left is cleared first.

A failed test is a **base red** only when all of this holds; anything less leaves it counted against the branch:

- the base run's log reads whole (one summary, no timeout, signal or leak, every `FAIL` counted): a base that did not
  build proves nothing;
- the base run **ended as a failed suite ends** (nextest's exit 100, never a kill or a cut) and its log reads whole;
- the test fails there **in the same words**: its standard-error section holds exactly one `thread '...' panicked at`
  line, the block is whole (one `stdout ───` and one `stderr ───` marker, the message holding no line of the runner's own
  framing, a status word or the `note: run with` hint, and ended by that hint), and the place and the whole message are
  equal on both runs, with only the random name of a temporary directory (`/tmp/.tmp*`,
  `/tmp/theseus-test-*`), a loopback port, and a hash or id (eight or more characters with both digits and letters; a plain number of any length is kept)
  left out (`base_red::signature`). A plain number, a stable path or a word is kept, so two causes with different
  values are never the same. A test that fails on the base for one reason and on the branch for another is the
  branch's: its own cause does not hide behind main's. What a test prints is data, not a verdict: this is one
  comparison, never the proof alone;
- the change **cannot reach** the test. A failure the change can reach is never run on the base and never a base red
  (`reach::apart` is weaker than true reach, and a change to the code a test is built from could add a second cause
  under the same words). A gate whose failures are all reached makes no base run.

Each base red is a `self.base.red` row (`item`, `branch`, `base`, `binary`, `test`, `point` = `gate` or `join`), one a
test, and the build's `self.branch.built` row names them in `numbers.base_red`. The gate's tail says them first, so a
fixer reading the red does not take them for the branch's.

## Line 2: green over a known base red

A branch whose **every** failure is a base red is green: the verdict is `Green`, the report says "green over a known
base red" and names the tests. A branch with any other failure is red as before, with the base reds named beside
("the others count"). This is the same shape the human gate has for a known flake.

**At the join**, the final judge, one more thing is held. A gate that stopped at its suite never ran what follows
(`deny`, the gate's own-copy check), and no second gate is run (it would fail in the same place). So a merge that
changes an input of those checks (a `Cargo.toml`, `Cargo.lock`, `deny.toml`, `.cargo/`, `scripts/gate.sh`,
`base_red::unreached_inputs`) is **held all the same**, with the file named, until the base red is repaired. A merge
that changes none of them joins, and its `self.joined` row says "green over a known base red".

## Line 3: each base red is an item of its own

The nightly read (`backlog::read`) takes `self.base.red` rows as observations, keyed by a digest of the test (so one
test is one cause on every night and in every branch's gate, folded as any cause is, and no word of its name can read
as a keel class). Its item says: repair this red test; it is in scope for editing; nothing else of a test is.

**What that scope changes, and nothing else**: the fixer's `tests` bound (`join::fix::bounds::tests`) lets the lines of
that one test function change, **every hunk wholly inside it**, and every line it adds or removes a **plain statement**: no
brace, block comment, `return`, `if`, `match`, loop, `fn`, `mod`, attribute or `cfg`, no `use` or ` as `, no closure bar, no string
left open or raw string opened, no `(` or `[` left open, and no name that a check of the file reads (`bounds::plain_edit`).
Among the routes it refuses (examples, not a closed list): an early return, a test closed early to start other code, a boundary hidden in a
comment, a check made string data or a macro's ignored input, a macro or a function renamed onto a check, the checked value or a called function rebound.
**It narrows what a fix can do; it does not prove the edited test still tests anything**: an alias made before the edit,
a value one binding away from the check (`let out = ...; let code = out...; assert_eq!(code, ...)`: `out` is
editable), a line of a multi-line string a check compares against, global state or an environment variable can still
change what a check sees, and only the review of the fix's diff
reads that. A fix that needs more is the owner's; the rest of its file, a helper, an import, a constant, a neighbour, stays closed. The
test is named by its package and its whole module ancestry (`backlog::base_red::file_of`), and only a test in a module
of its own file (`a/b/tests_c.rs`, `a/b/tests.rs`) is resolved: an inline module is never (a file can hold several), nor
an integration test binary, a `#[path]` module or two functions of one name; another package's or directory's file of the
same name is not it, and a `#[cfg(test)]` module is never what a scope names. The scope is read
from the item's own evidence, written by the night that filed it: the item must be the backlog's own filing, the
evidence its producer's own (`by = self-backlog`; a model's call to `task.close` records its own session there),
the digest must agree with the title, and one test is the most it can name (`base_red::scope_of`). The two files that
decide what is waived and what is granted (`rsi/base_red.rs`, `rsi/backlog/base_red.rs`) are in the fixer's JUDGE list:
no fix may edit them. Still refused whatever the scope: an assertion changed or removed anywhere, an
`#[ignore]`, every other test of every file, and the keel guard on the fix's commit alone. **A fix never carries a
test edit for a failure it did not cause**: the only fix that may edit a base red's test is the fix on the item that was
filed for that red. This binds the fixer alone (`bounds::tests` is the fixer's bound): a builder on any item can still
edit an existing test, held by the keel guard and the reviews only, as before this issue.

## Line 4: the view's own faults

What the 2026-11-27 and 2026-12-03 reds were, and what is repaired. All 19 were gone on main when they were classified:
fourteen join tests met the view's older git (a merge-tree option it lacks; the test helper now merges in a throwaway
tree on every git), three sign-in tests read the host's kernel (they now say whether their host is WSL), one was a flake
that did not recur in three full runs, and one test assumed a developer's directory the view does not hold (it now sets
its own). `crates/theseus-core/src/sandbox/self_build.rs`'s record of what the view holds summarises it.

## Residual risks, stated

- **Reach is a name-based reading.** `reach::apart` is weaker than true reach (a change to module A can break module B's
  test; its own doc says so). A branch that does that to a test that is *already* red on main, with exactly the same
  panic place and message, would be read as main's. The base run, the equal words and the join's input hold narrow it;
  nothing here closes it. A fully conservative reading (any edit in the test's package, or one it depends on, reaches
  it) would stop this ever rescuing a `theseus-core` test, which is nearly every test: the owner's call (below).
- **The base shares the item's build folder**, which arbitrary branch build and test code could write: poisoned
  artifacts or registry build outputs, not only a marker a test reads, could make a base fail for the branch's reason.
  The base's workspace crates have other paths (their units are separate); the registry's are shared. Nothing here
  isolates it. A private folder is a cold
  build of every dependency per red gate (about 20 GB of disk on a host whose disk has frozen it once).

## What is not decided here

- The base red's item is filed by the nightly read, so an item appears the night after a red, not at the gate.
- A base run costs a build of the base's workspace crates (their paths differ from the branch's, so they are built
  again; the packages are shared) and the failed tests, once per red gate, never for a reached failure.

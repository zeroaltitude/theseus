# The self loop tells main's red from its branch's (issue 80)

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
the same code that runs a second look (`tree::rerun_tests_named`). The tree is removed when the run ends, whatever
way it ends, and a tree an earlier call left is cleared first.

A failed test is a **base red** only when all of this holds; anything less leaves it counted against the branch:

- the base run's log reads whole (one summary, no timeout, signal or leak, every `FAIL` counted): a base that did not
  build proves nothing;
- the test fails there **in the same words**: the location of its first panic and the panic's message, with a
  temporary directory, a loopback port and a long hexadecimal run left out (`base_red::signature`). A test that fails
  on the base for one reason and on the branch for another is the branch's: its own cause does not hide behind main's;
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
that one test change, and its file. The scope is read from the item's own evidence, written by the night that filed
it, only when the evidence's cause digest says the title is that test's (`base_red::scope_of`), so no model's word
and no branch's file widens it. Still refused whatever the scope: an assertion changed or removed anywhere, an
`#[ignore]`, every other test of every file, and the keel guard on the fix's commit alone. **A branch never carries a
test edit for a failure it did not cause**: the only branch that may edit a base red's test is the item that was filed
for that red.

## Line 4: the view's own faults

What the 2026-11-27 and 2026-12-03 reds were, and what is repaired: `~/reports/theseus-b232-selfheal/step1.md` (the
classification), summarised in `crates/theseus-core/src/sandbox/self_build.rs`'s record of what the view holds.

## What is not decided here

- The base red's item is filed by the nightly read, so an item appears the night after a red, not at the gate.
- A base run costs a build of the base's workspace crates (their paths differ from the branch's, so they are built
  again; the packages are shared) and the failed tests, once per red gate, never for a reached failure.

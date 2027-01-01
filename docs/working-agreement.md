# The working agreement: how Theseus is developed

This page holds the rules the agents who build Theseus work by, stated as rules. It was written for issue 104 from
the agents' own working notes, which are a dated log full of private detail and stay private. Where a rule needs a
private value (a machine's address, a vault item, a script that lives outside the repository), this page states the
rule and says that the value lives in the operator's private notes.

Read it after the root [`AGENTS.md`](../AGENTS.md). [`development.md`](development.md) goes deeper on the gate, the
keel, joins, installing and self-improvement. Where the two disagree, this page is the newer one: fix the other in
the same change.

**Words.** *The owner* is the person whose Theseus this is: he decides releases, signs keel acknowledgements and
says when to install. *The coordinator* is the agent session working with him (it dispatches the others and is the
only one that writes to GitHub). **In a session the owner drives himself (a Claude Code or Codex session he
opened), that session is the coordinator**: it keeps the issue up to date, and every go this page reserves for him
is asked of him there. A *builder* writes code, a *reviewer* reads it, a *finisher* runs a land train.
*The workstation* is the machine Theseus serves from. *The worker machine* is the ARM build box beside it. *The
self loop* is Theseus building its own `self/*` branches (see [Self-improvement](development.md#self-improvement)).

## One way of working, small and often

The owner's two rules of 2026-12-31. Where a page says otherwise, these hold and that page is mended.

- **One way of working for all work.** Who thought of a piece of work, he or Theseus, changes nothing about how it is built, tested,
  reviewed, paused, paid for, shown or landed. Self-improvement finds work and files an ordinary task, and ends there. One thing
  differs, at the start: what he did not ask for needs his yes, and from then on it is his request like any other. (The separate
  road of Theseus's own changes, which [development.md](development.md#self-improvement) describes, stands until it is taken out.)
- **Care follows the work, not where it came from.** Small and easy to take back: its tests, and it lands. Large, risky, or about
  money, data, permissions or privacy: one independent review, and one look at the mends ([§6](#6-review-and-done-judged-by-impact)).
  Whoever does the work judges that, and says in one line what it chose and why.
- **Small and often.** One piece of work, one branch, landed by itself as soon as it is right. Nothing waits for a bundle, a
  neighbour or a free landing.
- **Nothing finished lies about.** A branch that is right is landed in the same turn. One that is not landed a day later is named in
  the status, with its reason.
- **Nothing lives on one machine alone.** An unfinished branch has a copy off the machine it is built on, in a private place. The
  public repository gets what is landed.

## Contents

1. [GitHub issues are the sole record](#1-github-issues-are-the-sole-record)
2. [Bugs, features and releases](#2-bugs-features-and-releases)
3. [Branches, lanes and worktrees](#3-branches-lanes-and-worktrees)
4. [The two machines](#4-the-two-machines)
5. [Proof and gates](#5-proof-and-gates)
6. [Review, and done judged by impact](#6-review-and-done-judged-by-impact)
7. [The keel and the owner's signed acknowledgement](#7-the-keel-and-the-owners-signed-acknowledgement)
8. [Land trains, builds and installs](#8-land-trains-builds-and-installs)
9. [Budgets are never loosened to fit](#9-budgets-are-never-loosened-to-fit)
10. [Judgment packs and benchmarks](#10-judgment-packs-and-benchmarks)
11. [Commits and signing](#11-commits-and-signing)
12. [The public repository](#12-the-public-repository)
13. [Asking the owner](#13-asking-the-owner)
14. [Models and roles](#14-models-and-roles)
15. [Removed rules](#15-removed-rules)
16. [A first session's checklist](#16-a-first-sessions-checklist)

## 1. GitHub issues are the sole record

- **Open work lives in this repository's GitHub issues and nowhere else.** No other tracker, follow-ups file, board
  of your own or planning document holds work. Older documents name Beads ids (`theseus-xxxx`): those rows are
  closed history, not open work.
- **An issue holds its lines.** One issue per piece of work the owner would name. Its body says what is wrong or
  wanted, the owner's decisions, and the work as checkbox lines, each ticked when its work lands. Don't file one
  issue per small task.
- **Something found while working an open issue goes into that issue**: fixed in the same branch, or added as a line.
  New work that comes up after an issue has closed (a new ruling, a fault a fix uncovered, a measurement someone must
  run) is a **new** issue. It is never appended to a closed one.
- **The owner's decisions are written into the issue**, quoted, with the date, time and time zone: as a line of the
  body or a comment that begins "The owner's decision, <date time>:". A decision that lives only in a chat is lost to
  the next session.
- **An issue has two statuses, and both are kept in step.** One is the issue's own status (shown on the issue: Todo,
  In progress, Done). The other is the `Status` field of the project board named "Theseus" on the owner's account.
  The moment work on an issue starts (a lane opened, a builder dispatched), set both to *In progress*. When it closes,
  both read *Done*. If work stops with lines left, set both back to *Todo* and say why on the issue. After every
  change, **read both back in one query** before telling anyone what the status is. Use `gh api graphql`
  (`setIssueStatus` for the issue's own, `updateProjectV2ItemFieldValue` for the board's), and read the ids from the
  board each time, never from memory. To find the board:
  `gh api graphql -f query='{user(login:"zeroaltitude"){projectsV2(first:20){nodes{number title}}}}'`.
- **An issue closes when its work is done**: built, landed, and installed where that applies. These never close an
  issue: a period of the owner's use, a benchmark number, his own check, or a command that is his to run. Tell him
  those in chat, and don't hold the issue open for them.
- **Only the coordinator writes to GitHub issues.** Builders, reviewers and finishers never create, edit, comment on
  or close an issue. They report to the coordinator. The coordinator scrubs the text first ([§12](#12-the-public-repository))
  and signs it ([§11](#11-commits-and-signing)).

## 2. Bugs, features and releases

- **Labels say the kind**: `bug` (it does something wrong, or fails to do what it promises), `enhancement` or
  `feature` (new capability), `documentation`. A version label (`v2.0.1`, `v3.0.0`, ...) and the **milestone** of the
  same name say which release the issue is in.
- **Only the owner puts work into a release.** An agent proposes a milestone and never pulls work into a version
  itself. It never leaves an item out of a release plan without putting that to him.
- **Deferral is one item at a time, and only on his yes.** Bring him the one item. Don't batch deferrals or decide
  them yourself.
- **Release lines by major version**: odd majors (1.x, 3.x) are feature lines, even majors (2.x) refinement lines
  (benchmarks, hardening, cuts, docs). Patch releases share their line's purpose. A bug fix goes in the current
  refinement milestone unless the owner says otherwise. A new capability goes in the next feature line.
- **Tags and the status page** follow [Version cuts and releases](development.md#version-cuts-and-releases). The gate's
  `status page` phase holds `docs/status.md`'s first line to the workspace version and the newest tag.

## 3. Branches, lanes and worktrees

- **The main working tree is the install tree. Nobody develops in it.** It stays on `main`, clean, equal to
  `origin/main`. Never check out another branch there (a hook puts it back), and never build a release there while
  something else edits it.
- **Work goes in three stages: code, integrate, land** (the owner, 2026-12-30; [§8](#8-land-trains-builds-and-installs)).
  Many changes are written at once, each on its own branch, and built and tested together. One batch of small related
  issues may still be one branch, with one signed commit or more per issue, so a stuck item can be reverted out
  without holding the rest. Commit after each item, so a worker cut off loses little and a fresh one continues on the
  same branch. A live breakage is the exception: it goes alone.
- **A lane is a worktree of your own, outside the main tree**, on a branch of your own, with its own build directory:
  the worktree's own `target/`, or a `CARGO_TARGET_DIR` named for the branch with a `target` symlink to it (the gate runs
  `target/debug/theseus-sim` by a relative path). Each try, fix and review of the branch is built there, in that one
  worktree: a directory for each filled a disk with 2.6 TB. One shared by two worktrees poisons both.
- **Branch names** follow the issue's label: `fix/<slug>` for a bug, `feat/<slug>` for a feature or enhancement
  (a new pack version included, unless it fixes a wrong judgment), `docs/<slug>` for docs,
  `integrate/<date>-<n>` for an integration branch, `land/train-<date>` for a land train. Theseus's own branches are `self/<date>-<slug>`, and
  cloud sessions use `cloud/<date>-<slug>`. Name the issue in each commit subject, `(issue N)`.
- **Branch from a fresh `origin/main`.** Fetch first: the self loop lands on `main` by itself, several times a day.
- **Check the namespace before you start.** Another session may already hold the work. Look for an open branch, a
  pushed ref, a standing worktree or uncommitted changes:
  `gh pr list --state all --search "<issue or slug>"`, `git ls-remote --heads origin '*<slug>*'`, `git worktree list`,
  and `git -C <lane> status --short`. Someone else's uncommitted work in a lane means stop.
- **Never remove a worktree or branch you did not create**, and never check out over someone else's tree. Clean up
  your own when your work has landed. Reporting what is left is fine; removing it is not.
- **Branch hygiene**: GitHub shows `main` and work in flight, nothing else. A landed branch is deleted, remote and
  local. An unmerged branch that will not land is archived first (`git tag archive/<branch>-<YYYYMMDD> <sha>`, pushed),
  then deleted, with a note on its issue saying why. Unmerged work the owner may still want goes to him by name,
  with a reason, and he decides. A branch the owner has said to keep (shelved work) is neither landed nor deleted.
- **Shared files change only at a land**: `scripts/gate.sh`, `deny.toml`, the cockpit's routes and
  `cockpit/src/protocol.ts`, the CLI's `main.rs`, and any dispatch `match`. Two lanes editing one of them is resolved
  at the merge, by what each side meant.

## 4. The two machines

**The workstation** runs the owner's own daemon and his other agents. On it:

- edit, make signed commits, run the keel guard, the scrub and the precheck ([§5](#5-proof-and-gates));
- run the timing benches (lifecycle, jobs, turn) on a land train's final tree;
- run the x86 rerun of the test groups the worker machine skips, and the x86 release build for an install;
- **never run the full suite**, and never more than a couple of cargo builds at once: it is shared with a live
  daemon, and four compiling lanes once filled its swap and stalled everything on it;
- **never touch the owner's daemon**: no signal, no connection to its socket or web port, no copy of its bindings
  file (two daemons would both answer on Discord), no test run that could reach it ([§5](#5-proof-and-gates)). A
  live check uses your own scratch daemon with its own `--config`, `--socket` and `--state-dir`. Kill only the pids
  you started, never by name.

**The worker machine** (an aarch64 build box on the owner's network) does the heavy work: every build, clippy run,
targeted test run and lane gate goes there.

- **It holds no secret**: no vault token, no API key, no GitHub credential, no signing key. Work reaches it as a
  pushed ref into a repository on the box: that is not publishing (the scrub is owed before the first push to
  GitHub), and it needs the ref committed first. It fetches the public origin itself. Results come back as one-line
  summaries, and commits made there come back as remote-tracking refs the workstation fetches. It cannot push to
  GitHub, and nothing that needs a secret runs on it.
- **A secret may reach it only on the owner's explicit yes for one named run**, and only into memory (never a file or a
  command line). He is told each time.
- **No direct-IO benchmark on it, ever.** It hard-reset during one.
- **Its gate skips what it cannot run, and says so.** There is no scrubber on it by design, so its gate sets
  `THESEUS_GATE_NO_SCRUB=1`. It skips a few test groups known to fail only on that host, and a land train reruns
  those on x86. A gate that ran a partial set is evidence for a branch, never the verdict for a land
  ([§8](#8-land-trains-builds-and-installs)).
- It runs a few cargo units at once and one gate at a time, with a disk floor its helper enforces. The helper, its
  address and its commands live in the operator's private notes.

## 5. Proof and gates

What every change carries (failing test first, planted revert, live check on a scratch daemon, hermetic tests,
invented names) is in [Proof](development.md#proof-what-every-change-carries). The gate's phases are in
[`scripts/AGENTS.md`](../scripts/AGENTS.md). On top of those:

- **Run tests only through the gate's isolation.** A targeted run is `scripts/routine-test.sh <nextest args>`, never a
  bare `cargo nextest run` or `cargo test`. A bare run once switched the owner's live profile and sent a turn to his
  daemon, because a test shelled the real CLI with the developer's own `HOME`.
- **The precheck, before a push, before calling a branch done, and before any gate**: every fast check of the gate at
  once, listing every failure (the gate stops at its first). It runs main's keel guard over the branch, then
  `cargo fmt --all -- --check`, `scripts/shape.sh`, `python3 scripts/context-ceiling.py --quiet`, the script tests
  (a warning), the cockpit's lint, tests and types, and the scrub where the scrubber is present. The operator's
  script for it is private. Running those commands by hand is the same check.
- **What each stage runs** ([§8](#8-land-trains-builds-and-installs)). A coding lane runs `cargo check`, the new tests
  of its own change, and formatting; a test of a safety rule or a fixed fault is seen to fail without the fix. An
  integration branch runs the precheck, clippy, and the tests of every area its changes touch, on one fast (debug)
  build. The full gate runs once, on the tree that lands. No lane runs a whole crate's suite, a release build, the
  gate, or a comparison run of its own on `main`.
- **The gate on another machine** takes committed refs only, and the signing key stays on the workstation: commit
  signed, send the ref, gate it there. A red is fixed by a new commit, never by amending a pushed one.
  `THESEUS_GATE_NO_BENCH=1 scripts/gate.sh` is the gate without the timing benches. `scripts/gate.sh && git commit` is
  the form for a machine that both gates and signs, as at a land.
- **The keel guard on your own range**: `python3 scripts/keel-guard.py --base origin/main` (or the branch's base). It
  must say `ok`, or list only findings already acked ([§7](#7-the-keel-and-the-owners-signed-acknowledgement)).
- **A red is a finding, never a reason to rerun until green.** Before calling a red "not mine", prove it: it fails
  alone on plain `origin/main` too (a paired control, the same hour), or it passes alone repeatedly and fails only
  under load. Record the control's numbers in the report. (The self loop's own gates follow a rule of their own since
  issue 112: a red suite's failures, ten at most, run again alone once; all passing is green over a flake that is
  recorded and filed as an item to fix ([design/self-one-press.md](design/self-one-press.md)). That rule is the
  loop's, not a session's: an agent still proves a red as above.)
- **Size the proof to the change.** A docs-only, comment-only, move-only or tests-only change needs the precheck and
  the docs checks (the context ceiling, the status page), not a live check. A comment or help-text change in Rust
  still goes through an integration branch.
- **Goldens are regenerated, never hand-edited**, with the crate's own switch: `THESEUS_GOLDEN=write` in most
  crates, `UPDATE_GOLDEN=1` for the judge's request goldens. On a land train, goldens are regenerated only once, on
  the merged tree.

## 6. Review, and done judged by impact

- **A review is a decision, not a step** (the owner, 2026-12-30: reviews are tactical, not mandatory).
  The model in charge of the work decides, for each branch, whether an independent review is worth its cost, and says which
  and why in one line of the branch's report. What to weigh, with no threshold among them:
  - **skip it** for a change that is trivial, reversible and low in risk, that a strong model made and is happy with;
  - **have one** for a large volume of code from a cheap, fast model, and for work that is truly novel or risky.

  With nothing said, the branch is reviewed. No review skips the reviewer and nothing else: the proof, the gate, the keel, the
  scrub and the owner's yes stand as they did. A branch that had none is never called reviewed or accepted, and an earlier
  review is named with the commit it read.
- **An independent review** is by a different session from the author's, on a **different model** (by default another
  provider's). The reviewer reads only: it writes no code and runs nothing that changes the tree, except the mechanical fixes
  below.
- **A build that changes consent, permissions or safety gets one review by Opus** (about $2), whichever model built it.
  This one is not skipped.
- **The impact rule** (the owner's, in force since 2026-11-14). A finding is **BLOCKING** only if it is one of these:
  - wrong behaviour a person would meet, or lost data;
  - a safety hole: the sandbox, trust, approvals, the keel, or a secret or a person's name in public;
  - a broken build or a failing test;
  - a false "Closes": an issue line called done whose closing condition is plainly not met.

  Everything else is a NOTE. A note never causes another round.
- **One review, then one look at the mends, and no more** (the owner, 2026-12-31). The second looks at the blocking fixes alone. After
  it only what breaks the order of things, loses money or data, leaks, or acts without permission holds a branch; the rest becomes
  tickets. Still held then: one question to the owner, in two sentences, and no third round. `task.create { review_of }` counts them.
- **Mechanical fixes don't go back to the builder.** A stale comment, a wrong word, a rename or a list entry that
  follows from the change: the reviewer applies it as one signed commit, or the coordinator fixes it at landing.
- **Done is judged by impact, not by rigour.** A branch is done when it does what its issue asked, its tests prove it,
  its review, where it had one, has no open blocking finding and its gate is green. Polish, an open question with an obvious answer, or
  "it could be more thorough" never holds a branch. The builder decides small choices itself and records them in its
  report under "Choices I made".

## 7. The keel and the owner's signed acknowledgement

The keel is what no agent, Theseus included, may erode alone. `scripts/keel-guard.py` (the gate's first phase) and
[The keel](development.md#the-keel) define it. The rules a session must hold to:

- **Never sign for the owner.** An agent never writes or signs an acknowledgement of his class, and never adds a key
  to `scripts/keel-signers`.
- **What needs his acknowledgement**: every guard finding.
  So: a lint level lowered, a budget, cap or ceiling raised, CI loosened,
  any edit to a keel file (`KEEL_FILES` in the guard: the guard itself, the scrub driver, the
  routing decision, the data rule's chokepoints and the rest of the list), the locked Discord task flow, and the
  owner-reach functions. The hard keel outside the guard needs his yes too: a one-way store format bump, security, policy, secret, permission and IAM changes, spend limits, a dependency change in the self
  loop, and resuming after the kill switch. (For the self loop's own changes these are named on its publish card, and
  his press there is the yes; see the next rules.)
- **The guard is the authority on what it holds.** The guarded files are `KEEL_FILES`, `KEEL_PREFIXES` and
  `LOCKED_FLOW_PREFIXES` in `scripts/keel-guard.py` (read the whole list, not its first screen), and its header
  names every limit it reads. Run `python3 scripts/keel-guard.py --base origin/main` early: it names every
  finding and the trailer each would need.
- **A changed test is the reviewer's to answer for** (issue 174), and with no review the author's own (§6). The guard names every test a range removes or changes
  (`keel: test: …`) and fails nothing for it. The branch's reviewer is given that list and says of each, by name, whether
  what it held is still held; the answers go in the branch's report, and a "no" is a blocking finding. The self loop's
  reviewer answers on his form, and the join refuses an accept that leaves one out. Where the author answers, the report and
  the owner's card say that the answers are its own.
- **First, avoid the finding.** Cut the words, split the file, put new logic in a module the list
  does not hold. Ask only when the change he asked for forces it.
- **When a finding needs him, stop.** Write `OWNER NEEDED: keel ack` with the guard's exact finding lines, the paths,
  and why the change forces each one. Then end your run with that as your report ([§13](#13-asking-the-owner)).
- **How he gives it.** He says yes in his private DM. The coordinator runs `scripts/keel-ack.sh` with his words
  quoted and the message's id. That writes one empty commit of `Keel:` trailers signed with his key, and his own
  device asks him to approve the signature. A prompt he did not expect is his alarm, so never run anything that
  reaches his key except at his word. Never amend, rebase or squash that commit. This is how every agent's and
  person's branch, and every land train, is acknowledged.
- **The self loop's joins are acknowledged by his press** (issue 111). The self loop's one publish card names every
  protected thing its head touches, each keel finding included, and only his own press in his DM answers it. The join
  then runs main's gate on its merge with `THESEUS_KEEL_PRESSED` naming that head, and the guard counts the press as
  the acknowledgement for that merge alone, for files exactly as the pressed head had them. Nothing in the self loop
  is held before that press. The press counts only with a fresh code from his authenticator app (build 307). A session cannot make
  one: the daemon sets the variable only on the gate it runs on the
  merge it is about to push ([design/self-one-press.md](design/self-one-press.md)).
- **What the owner asked Theseus for is acknowledged by his request** (build 325): `work.land` carries it to the running program with no
  card ([design/handed-in.md](design/handed-in.md)), and its note names the guarded files afterwards. This holds for the work of
  Theseus's own conversations and tasks alone.
- **A builder's branch may take that road too** (build 307). Its builder hands it in (`theseus self hand-in`,
  [design/handed-in.md](design/handed-in.md)); the owner gets one card, and his press with a code stands for his signature on that
  commit. Theseus then gates, merges and installs it. Hand in once the review, if it has one, is complete and every check but the keel is green, and
  never both hand a branch in and ask for its signature.
- **Some files take his signature alone**, whatever he pressed: who may sign, the guard and its tests, the scripts that ask for his
  signature, and the code of the proof (`SIGNATURE_ALONE` in `scripts/keel-guard.py`).
- **The ack comes last, and the gate after it.** The keel guard is the gate's first phase, so no gate goes green while
  a finding is open. Finish the change first: its commits, its targeted tests and the precheck's other checks, and its
  review if it has one. Then ask. The owner's empty ack commit goes on top, its tree holding the exact bytes he is acking, and the
  lane gate runs after it. The guard counts an ack only while the acked file is as it was at the ack, so a later edit
  to that file (a review fix included) needs a fresh ack.
- **A merge can void an ack.** The guard counts an ack only while the file's content equals what was acked. When two
  branches both edit a keel file, the merged tree needs a fresh ack: one empty ack commit on the land train.
- **Never ack across a batch.** When a finding names a file the change never touched, prove where the change
  really is first. A trailer that says he authorised an erosion that does not exist
  is a false statement, and is never written.

## 8. Land trains, builds and installs

The three stages (the owner, 2026-12-30). A Rust build and the whole suite are the slow part, so each runs once for
many changes, and code that did not change is not tested again for each one. They make building and testing cheap. They are no
reason to hold what is finished: a branch that is right goes alone, and Theseus lands his own with `work.land`, at once.

- **Stage 1, code.** Start as many changes at once as there are, each in its own lane (§3), without long builds or
  tests (§5 has what a lane does run). A builder commits signed, reports the branch and commit and what it did not
  run, and stops. It never merges to `main`, pushes `main`, installs or restarts anything. A risky change (secrets,
  private text, approvals, money, stored data) shows its safety tests failing without the fix here, where that is
  cheap.
- **Stage 2, integrate.** Merge 6 to 12 finished branches, signed, `--no-ff`, into a temporary
  `integrate/<date>-<n>` branch from a fresh `origin/main`. Then one fast build, the precheck, clippy, the tests of
  every area touched, and an independent review of the changes that need one (§6). A fault is fixed here by a new
  commit. A change that will not go right is left out and joins a later one: it never holds the rest. Fewer than 6 is
  fine when they are wanted now.
- **Stage 3, land.** Several integration branches (or one, when it is wanted now) go to `main` as a **land train: one
  merge, one full gate, one release build, one install**. The coordinator chooses the branches and their order (a
  branch others build on goes first). The release build is the long one, so it is made once, of the commit that lands.
  1. A new branch `land/train-<date>` from a fresh `origin/main`. Each integration branch merged in, signed, `--no-ff`, in a
     stated order. Never rebase, cherry-pick or squash a reviewed branch: what lands must be what was reviewed.
     Conflicts are resolved by what each side meant. `Cargo.lock`, the generated TypeScript and the shape marks are
     regenerated, never hand-merged.
  2. The keel guard over the train: `ok`, with exactly the acks the branches carry. Any other finding stops the
     train for the owner. Then the precheck and the scrub.
  3. The worker machine: build, goldens once, clippy, the gate. On the workstation: the x86 rerun of the skipped
     groups, and the timing benches.
  4. Fetch `origin/main` again. If it moved (the self loop), merge it in, signed, re-run the keel guard and re-gate
     what changed.
  5. **The verdict comes from the full test set, on the exact tree that lands**: the worker machine's gate, plus the
     x86 rerun of exactly the groups it skipped, both on that tree, with both results recorded in the finisher's
     report. Fast-forward `main` to it and push (never forced), then confirm `origin/main` is the gated commit.
  6. **One release build** of that commit (`scripts/build.sh --profile release`), kept ready and not installed.
- **Sequence with the Theseus agent.** Theseus lands its own work on `main` too. Before pushing `main`, check that no
  self landing is under way (its gate running, or its merge not yet on `main`). If one is, wait, then merge and
  re-gate. Fast-forward only.
- **An install happens only on the owner's go.** One install per train, run by the coordinator, agreed with the owner
  and the Theseus agent, and never while a turn is running. A builder or finisher never installs, restarts the
  daemon or edits the live config. The steps (back up the store, bindings, unit, config and binaries; copy then
  rename; check the config with the new binary; restart; verify) are in [Installing](development.md#installing).
- **The live config is the owner's.** A value he has not approved is not changed. Secrets stay vault references.

## 9. Budgets are never loosened to fit

- **The first request's token budgets, the lifecycle, jobs and turn budgets, the binary-growth limit, the tool
  families' token ceilings, the file and function ceilings, and the context-file ceiling are never raised to make a
  change fit.** Cut words, defer a tool, split a file, or move depth out of an `AGENTS.md`.
- When a change the owner asked for cannot fit, **ask him with the numbers**: the measured figure, the bound, what
  was cut already, and the options (a raise, or less scope). A raise he grants is written into the test's comment
  and its design note with his quoted yes. Most such bounds are keel findings anyway.
- **Nobody adds prose to `crates/theseus-core/AGENTS.md`.** A session sees only its first 64 KiB. Core notes go to
  `docs/design/<topic>.md`, indexed in [`design/README.md`](design/README.md), with one line in the crate guide at
  most. The same goes for any context file near its ceiling: `python3 scripts/context-ceiling.py` prints the room.

## 10. Judgment packs and benchmarks

- **A judgment pack is never edited in place once shipped.** A change is a new version (`route.v15`, `classify.v6`).
  The old one is kept byte for byte, embedded while it may be replayed or under `packs/retired/` once retired, and
  its judgments stay under its own name. It goes live on landing,
  with no trial period (as `security.v6` did, issue 105). **A judgment decides something, or it is not asked** (the
  owner, 2026-12-24, issue 176): nothing is asked only to be recorded. A new version is measured on labelled cases and
  by a replay, before it lands. The mechanics are under
  [Self-improvement](development.md#self-improvement). Retired versions are recorded in
  [`design/retired-judge-questions.md`](design/retired-judge-questions.md).
- **The issue is the mandate.** A pack change the owner put in a release needs no further yes, unless it moves a keel
  file or a budget, or its measurement spends money beyond what the issue already allows.
- **A labelled case set for a pack is measured before and after**, and the numbers go in the issue and the design
  note. The wiring of a new version (every place that names the old one) is in
  [`crates/theseus-judge/AGENTS.md`](../crates/theseus-judge/AGENTS.md).
- **Holdouts are frozen.** Choose the rule before the data runs, ask held-out data once, and never tune on it. A branch
  is measured on the labelled cases. (The sealed holdout sets that once scored Theseus's own self branches at their
  join are gone: issue 124.)
- **Every benchmark run spends money only under a cap set before it starts**, per run and per host, with the owner's
  yes for the spend. Hosts stop themselves at a deadline.
- **Every run ends in a report** under [`benchmarks/`](benchmarks/README.md) (`<date>-<suite>[-<slug>].md`, its data and
  plots beside it), including the runs that disappoint. A docs pass leaves those reports alone. How to run them is in
  [`bench/README.md`](../bench/README.md), and the report's shape is under [Benchmarks](development.md#benchmarks).
- **The router never chooses a GPT model.** GPT profiles are for the owner's pins and for subagents he asks for. No
  route pack and no router option may name one, and a standing test holds that.

## 11. Commits and signing

- **Every commit is signed** (`git commit -S`), one per green sub-step. A land's merges are signed too. Cloud
  sessions' commits may be unsigned, and their merge is signed.
- **Subject** `area: what changed (issue N)`, the area in lower case. **Body**: what changed and why, in plain words.
  Write the message in a file and commit with `-F`, never a heredoc on the command line.
- **A trailer names the agent that wrote the commit, under its own name**: `Co-Authored-By: Tabitha/Claude
  <noreply@anthropic.com>` is the trailer of the agent that builds Theseus today, and a Claude Code or Codex session
  writes its own (`Co-Authored-By: Claude Code (<model>) <noreply@anthropic.com>`, or Codex's equivalent). Never sign
  as another agent. A `Keel:` trailer goes in the message's last paragraph, beside it.
- **Prose an agent writes for GitHub or the docs ends with its own attribution line**, the agent's name and its
  model's: `*— written by Tabitha/Claude*` for the agent that builds Theseus today, `*— written by Claude Code
  (<model>)*` for a Claude Code session.
- **Times come from `date`**, never a guess, with the time zone.

## 12. The public repository

This repository is public. Everything committed, every commit message, every branch name and every issue or comment
is published the moment it is pushed. Deleting a branch makes it unreachable, not unpublished.

- **No person's name**: write "the owner", "the maintainer" or "a collaborator". The owner's GitHub handle may appear
  only where an identity string is needed. The agents keep their own names.
- **No private paths, hostnames or machine names, IP addresses, account or instance ids, vault or vault-item names,
  channel, message or session ids, and never a secret.** Use placeholders (`op://<vault>/<item>/<field>`) and invented
  names in fixtures and tests.
- **The scrub.** The scrubber lives outside the repository on purpose, because its patterns are the names. Where it
  is present, the gate's `scrub` phase runs it over the lines a branch adds and its commit messages. Where it is
  absent, the phase says `scrub skipped`, which is not a pass. **Before a branch's first push**, run the range scrub
  with the head ref first and the base second, and **read its output** (files and added lines scanned, the base it
  named), not only its exit code: reversed arguments can scan the wrong tree and still exit 0. A hit is fixed by
  rewording, never by skipping the phase.
- **Word an unfixed security hole neutrally** in an issue, and keep its exploit out of public text.
- **Verbatim copies of private scripts don't go in the repository**, even harmless ones: they carry addresses and
  shapes. Describe the procedure instead.
- **One id is published by design:** `scripts/keel-ack.sh` writes the id of the owner's chat message into the ack's
  trailer, so his yes can be traced. No other message, channel or session id goes in public text.

## 13. Asking the owner

- **Ask only when the choice changes what he sees or is told, costs money, or changes a safety setting.** A keel
  finding always needs his quoted yes. Otherwise decide, and record the choice. No FYI questions, and nothing that
  follows from the change he asked for.
- **A worker that needs him stops.** It writes `OWNER NEEDED: <what>` with the exact question, the options and its
  recommendation in its report, and ends its run. It doesn't wait in place: its ending is what tells the coordinator,
  who takes the question to him within minutes. A note that says "for the owner", "NEEDED" or "STOP" is never left
  sitting.
- **Keep a recovery note** (what is done, what is next, the lane and its head commit) so a successor can resume.
- **Long work runs in the background with a log, checked in short polls.** Never block a session for minutes on one
  command: an idle session is cut, and its work stranded.

## 14. Models and roles

- **Builders**: a strong coding model. Routine work (applying a known fix, running gates, docs passes, mechanical
  merges) goes on a mid-tier model, and hard work (an unexplained red, a race, a design question, a conflicted
  integration) on the strongest. When unsure, start on the mid-tier model with "stop and report if this needs
  judgment".
- **Reviewers**, where the work is reviewed: a different model from the author's, by default another provider's ([§6](#6-review-and-done-judged-by-impact)):
  a Codex session reviews a Claude author's branch, and a Claude session a Codex author's.
- **A Codex-led session** uses Codex workers, at a tier chosen by the task's difficulty.
- **The coordinator** keeps its own turns for rulings, ambiguous findings, the owner, and the final read before a
  land. It delegates long reading and long runs.

## 15. Removed rules

These were rules once and are not now. They are listed so that an older document that still says them is read as
history. Correct it where you meet it.

- **Beads for Theseus work** (retired 2026-11-14): GitHub issues are the record.
- **Review until a reviewer accepts** (retired 2026-11-14): two rounds under the impact rule.
- **A review of every branch that changes behaviour** (retired 2026-12-30): the model in charge decides
  ([§6](#6-review-and-done-judged-by-impact)).
- **A standing yes for installs; every joined build installed promptly** (retired in December 2026): installs wait for
  the owner's go, one per train, sequenced with the Theseus agent.
- **Lanes named `lane/<name>` under a shared worktrees directory, joined one at a time under join locks timed to the
  clock**: branches are `fix/`, `feat/` or `docs/` in worktrees of their own, and land in trains.
- **A branch per issue, merged by a land train** (retired 2026-12-12): coding work is bundled by default, one branch
  for a batch of issues ([§3](#3-branches-lanes-and-worktrees)). A train still joins branches that exist apart.
- **The full suite or every build on the workstation**: heavy work goes to the worker machine.
- **"Every step adds a Part III item and moves the status page's Updated line"**: Part III runs to the spec's v0.92.
  Since the move to issues, a step's record is its issue and its design note under `docs/design/`. The spec is
  amended where a step changes what it specifies, and the status page moves at a release cut.
- **Benchmarks parked** (2026-10-30): superseded by the refinement line. A benchmark needs the owner's go and a
  spend cap ([§10](#10-judgment-packs-and-benchmarks)).

## 16. A first session's checklist

1. Read the root `AGENTS.md`, this page, and the `AGENTS.md` of each directory you will touch.
2. Find the issue. Read its body and every comment: the owner's decisions are there. Check the namespace
   ([§3](#3-branches-lanes-and-worktrees)), then set both statuses to In progress and read them back.
3. `git fetch`. Make a worktree on the batch's `bundle/<build>` (or, alone, `fix/<slug>`, `feat/`, `docs/`) from
   `origin/main`, with its own build directory.
4. Write the failing test, make the fix, plant the revert. Run the precheck and the keel guard, and commit signed with
   `(issue N)`.
5. Send the committed ref to the worker machine and run the targeted tests there through `scripts/routine-test.sh`.
   Scrub the range, then push your branch only.
6. Decide whether it needs a review ([§6](#6-review-and-done-judged-by-impact)) and say why. If it does, get one on a
   different model and apply its blocking fixes. Then run the lane gate (after the owner's ack, if a
   keel finding needed one).
7. Report ready to the coordinator, or to the owner if you are the coordinator. Merging, building and installing
   follow [§8](#8-land-trains-builds-and-installs). An install waits for his go.

*— written by Tabitha/Claude*

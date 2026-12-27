#!/usr/bin/env python3
"""The keel guard (theseus-pw1q.1): fail a range that changes a guarded file or raises a guarded limit, and name every
test it removes or changes.

Nothing else in the gate stops a branch from passing by removing what would have failed it. This reads the
range's net change, base tree against head tree, and names every erosion in it, one line each:

    <path>:<line>: <rule>: <old> -> <new>

A finding passes only when a commit in the range whose signature verifies against a key in the BASE's
scripts/keel-signers carries a trailer for it, and that key's class covers the finding's rule:

    Keel: <rule> <path>[, <path>...] — <why>

The list says who may sign for this project, which is not who owns the machine a Theseus runs on (issue 180). Its lines are
`signer gpg <fingerprint>`, `signer ssh <key type> <base64 key> [comment]`, or `signer none`: the place held for a key that
does not exist yet, which nothing can sign with. `owner`, the class's older name, reads as `signer`, and a bare
fingerprint, the list's oldest form, is a `signer gpg` key. A `routine` line is a key a Theseus of the project's signs its
merges with: it acks nothing here (what it carries is `rsi/signers.rs`'s to say). An ssh
signature is verified against the list's own ssh keys only, never the machine's allowed-signers file.

Tests are named, not judged (issue 174, the owner's "whether a test got weaker goes to the reviewer, who must say so").
Whether a test was weakened is a question about what it means, and no reading of its words answers it. So every test the
range removes, and every one whose text it changes, is printed by its place and name, after `keel: test:`, and fails
nothing here:

    keel: test: <path>:<line>: test-removed: <name>
    keel: test: <path>:<line>: test-changed: <name>
    keel: test: <path>:<line>: test-moved: <name>     its text stands elsewhere now, or under another name
    keel: test: <path>:1: test-helpers: <what>        the code beside its tests changed: a test file's, or a source file's
                                                      own `#[cfg(test)]` code, a `mod tests_x;` that went included
    keel: test: <path>:1: test-input: <what>          what tests or checks read or are run by: a fixture, a golden, a script, a
                                                      manifest

The self loop's join gives that list to the independent reviewer, who answers for each by name (`rsi/join/review.rs`), and
his answers stand on the publish card and in the pull request. On any other branch its reviewer answers for them in the
review. A test added is not listed, nor is a comment changed. The last line about tests is `keel: tests named: <n>`, always:
a list without it is no list.

The owner's press (issue 111): the self loop's join asks the owner one card before it publishes a change, and that
card names every protected thing the change touches. When he answers it yes by his own press in his DM, the daemon runs
main's gate on the join's merge with THESEUS_KEEL_PRESSED=<the head he pressed for>. A finding then passes as
acknowledged by that press when the range is that merge (HEAD a merge whose first parent is the range's base and whose
second parent IS the pressed head) and the finding's file is at the head exactly as the pressed head had it. The daemon
counts his press only with a fresh code from his authenticator app (`owner_proof/press.rs`). A press
for any other commit, outside a merge, or for a file the merge holds otherwise counts for nothing, and says why. Only
the daemon sets the variable, after reading the owner's yes for that head from its own record (an answer that is not
his press in the DM is refused there for such a card); a process that sets it on a gate it runs itself judges nothing
that is published. Every finding the press acknowledges is printed, as a signed ack's is.

What no press acknowledges (SIGNATURE_ALONE, the owner's word of 2026-12-27): who may sign, this guard and how the gate asks it,
the scripts his signature is asked with, and the code of the press's own proof. The code of his app is checked with a secret
that lies on the machine the self loop runs on; his signing key was never there. So these pass by a signed `Keel:` trailer and
by nothing else. Each that is still open is printed once more, for the join to read:

    keel: only a signature: <path>

Each changed file that a signer's trailer names, as it was when he signed, is printed too, whether or not a rule found it: what
the join asks a code for is what his signature does not name.

    keel: signed: <path>

(`--` or ` - ` may stand for the dash; a path may be a glob). A line whose rule is not one of the rules below, whose
path holds a space, or that is no trailer (a `Keel:` line above the message's last paragraph, which git never reads)
is refused, saying so. An unsigned commit's trailer counts for nothing, so a
branch can't ack itself; nor does one signed with an x509 key, or an ssh key the list does not name. The signer list
is read from the base, never the head, so a branch can't list its own key.

The range (`THESEUS_KEEL_BASE=<rev>` or `--base` overrides its base, and the gate finds it as below in its own shell,
then passes it as `--base` to the base's copy of this script, so a branch's copy decides neither; `--head` names a commit to judge instead of the
working tree):
  - main is `origin/main`, or the local `main` when there is no `origin/main`: a join's local main is ahead of
    origin/main by what its gate is judging;
  - on a merge commit whose first parent is on main and which is not on origin/main yet (the join's gate):
    HEAD^1..HEAD, the merge judged whole;
  - otherwise merge-base(HEAD, main)..HEAD, so a join whose fix is a commit after its merge is judged whole too;
  - with no `--head`, the head side is the working tree (tracked changes and untracked files), so the gate before a
    commit judges what the commit will hold. Acks are read from the commits in base..HEAD.

The rules, by the name the report and the ack use:
  allow-added     a lint level lowered or removed in a Cargo.toml [lints] or [workspace.lints] table (or a crate's
                  `workspace = true` dropped); a clippy.toml threshold raised or removed, or an allow-* switch turned on.
  budget-raised   a numeric literal raised, or its line removed, in:
                    crates/theseus-sim/src/lifecycle.rs   fn budget_ms, fn margin_ms, const CANCEL_FRAMES
                    crates/theseus-sim/src/perf.rs        const PLAIN_TURN_FRAMES, TOOL_TURN_FRAMES, BINARY_MB,
                                                          BATCH_OVER_ONE_CALL_MS (the batch turn's allowance)
                    crates/theseus-sim/src/jobs.rs        const START_P95_MS
                    crates/theseus-core/src/first_request.rs  const CLI_TASK_TOKENS, DM_TOKENS, CHANNEL_TOKENS,
                                                          HEADLESS_TOKENS (the first request's token budgets: the
                                                          owner's signed yes, 2026-10-15)
                    scripts/gate.sh                       THESEUS_GATE_BENCH_ALLOWANCE's default
                    crates/theseus-sim/src/**/*.rs but its tests  a const naming BUDGET, MARGIN, SLACK, TOLERANCE or
                                                          ALLOWANCE, across the changed files (one moved keeps its
                                                          value; a new one is no finding); only in the sim crate,
                                                          since elsewhere such names are not bench limits
                  a new arm of a keel fn's match is judged against the base's fall-through for it.
  cap-raised      a spend or loop cap raised, removed, or its mode loosened (end/ask to notify, or a mode named for
                  the first time as notify or off):
                    bench/**/*.toml                       keys naming max_loops, max_turns, spend, budget, usd
                    bench/**/*.py but test_*.py           lines naming max_budget_usd, max_turns, max_loops,
                                                          MAX_LOOPS, SPEND_LIMIT, spend_limit, BUDGET with a number
                    crates/theseus-core/config/theseus.example.toml  keys naming spend, usd, per_day, daily,
                                                          max_loops (commented lines too)
                    any Rust file                         a cap's code default: a `fn default_*` naming usd, spend,
                                                          per_day, daily, day_ceiling, max_loops or max_turns, or a
                                                          const naming CAP/LIMIT/CEILING/BUDGET and USD/MICROS/SPEND/
                                                          LOOPS/TURNS, across the changed files (one moved keeps its
                                                          value; a new one is no finding)
  ceiling-raised  scripts/long-files.txt: a ceiling raised or an entry added; scripts/shape.sh: `limit=` raised;
                  .config/nextest.toml: retries added or raised, slow-timeout's period or terminate-after widened
                  (or terminate-after dropped), leak-timeout widened, an override added (the flaky list given a
                  test).
  ci-loosened     .github/workflows/*.yml: a step's command gone or changed (each `&&`/`;` part of a run, a uses'
                  action without its version, a command:), continue-on-error turned on, an `if:` that is false, or
                  the workflow gone. A step added, or an action's version bumped, is no finding. And one that opens it
                  (issue 180): a `pull_request_target`, a secret named, or a permission to write, more often than before.
  keel-file       any change to the guard itself when it exists at the base: this script, scripts/keel-signers,
                  scripts/test_keel_guard.py, and scripts/gate.sh's lines that name the keel or its door; and a
                  phase of scripts/gate.sh gone (by name). Adding them is not one; adding a key to keel-signers is.
                  The same for the files of KEEL_FILES after the guard's three (the scrub driver and its tests, the data
                  rule's chokepoints, the hosts, DEFCON and the rest: the owner's by his word) and
                  any file under KEEL_PREFIXES (crates/theseus-exam/exam/, scripts/ci/); there a file added is a finding too.
  locked-flow     a change to the owner-locked Discord DM task flow, which is its golden: any file under
                  crates/theseus-discord/src/golden/ that exists at the base and is edited or removed at the head
                  (theseus-s1hgd; the owner's lock of 2026-10-22, and his word of 2026-11-07 that the rule means
                  exactly this). The trailer quotes his OK for that change. A golden added is no finding: nothing
                  locked is changed by a new file.
  owner-reach     a change inside a function that decides who may act as the owner, or from where (OWNER_REACH: the
                  place rule's owner checks and which places count as private, judge_act's match of acts, which
                  surfaces and tools are the owner's alone with the AWS reads an agent may answer, a channel's privacy
                  and a guild's trust), or that item gone from its file (issue 15, the owner's 5c). Whitespace alone
                  is no finding. It sees an edit inside those items only: not a function they call (a change to
                  `slug_of_place`, which class_alone asks, is no finding), and not a new caller that goes around
                  them. Review owns those.

Exit status: 0 nothing unacked, whatever tests are named; 1 a finding not acked; 2 the guard could not run (no base, not a repository).
Standard library only.
"""

import argparse
import fnmatch
import os
import re
import subprocess
import sys
import tempfile
import textwrap
import time
from collections import Counter, defaultdict

RULES = ("allow-added", "budget-raised", "cap-raised", "ceiling-raised", "ci-loosened", "keel-file", "locked-flow",
         "owner-reach")
# What is said of a test, for the reviewer to answer; and the rules that judged a test's or a line's words before issue
# 174, whose `Keel:` lines in older commits ack nothing and are no fault.
BEFORE_174 = ("test-removed", "test-ignored", "assert-removed", "assert-weakened", "sealed-reach")
KEEL_FILES = (
    # The first three entries are the guard itself (GUARD_ITSELF).
    "scripts/keel-guard.py",
    "scripts/keel-signers",
    "scripts/test_keel_guard.py",
    # Git subprocess confinement.
    "crates/theseus-core/src/rsi/tree_git.rs",
    # The sealed scorer, runner, relay and exam set; sealed::KEEL_PATHS holds this list too.
    "crates/theseus-core/src/rsi/sealed.rs",
    "crates/theseus-core/src/rsi/sealed/check.rs",
    "crates/theseus-core/src/rsi/sealed/filter.rs",
    "crates/theseus-core/src/rsi/sealed/daemon.rs",
    "crates/theseus-core/src/rsi/sealed/runner.rs",
    "crates/theseus-core/src/rsi/sealed/relay.rs",
    # The sealed hold's list of behaviour paths (issue 15): the list decides which branches are scored on the
    # sealed sets, so an edit to it is the owner's like an edit to the scorer.
    "crates/theseus-core/src/rsi/sealed/hold.rs",
    "crates/theseus-core/src/toolrun/guarded.rs",
    "crates/theseus-core/src/config/self_improve.rs",
    "crates/theseus-core/src/rsi/sealed/tests.rs",
    "crates/theseus-core/src/rsi/sealed/tests_reach.rs",
    # The scrub driver and its tests (theseus-h66v4.10): the gate already runs main's copy, so this is a second lock.
    "scripts/scrub-added.sh",
    "scripts/test_scrub_added.py",
    # The route's decision and its data step (theseus-h66v4.14): the wave's written rule names both; five commits
    # touched routing.rs with no trailer while the guard had nothing to say. NOT config/routing.rs.
    "crates/theseus-core/src/routing.rs",
    "crates/theseus-core/src/turn/data_step.rs",
    # The rest of the data rule's chokepoints (theseus-8itvb). theseus-ozplq gave the join a "data-rule" CLASS over
    # this family, so a self branch that loosens one stops at the owner's card; the guard held only two of them, so
    # every OTHER branch could still loosen one and pass with nothing said. These five close that asymmetry.
    #
    # They were picked as the places a rule is ENFORCED, and the content*.rs family was left out as machinery that
    # only FEEDS one. That line was drawn in the wrong place, and the owner moved it on 2026-11-07: what the guard
    # must hold is wherever the rule is DECIDED, which is not always where it is applied. `data_gate.rs` was held
    # and `content.rs` was not, yet `data_gate.rs`'s refusal was `ContentFlags::disqualifies_cn`'s answer and
    # nothing more -- a `None` from it returns the chokepoint early, before a refusal is even built. So the guarded
    # file held the site while an unguarded one held the sentence, and a one-word edit to `content.rs` switched the
    # restricted-origin rule off at BOTH chokepoints with nothing said here. That predicate now lives alone in
    # `content/cn.rs`, which is held below.
    #
    # The REST of the content*.rs family still stays out, but on its own merits rather than on that broken line:
    # those eight files in theseus-core are the classifier's machinery -- how a label is asked for, written, shown
    # and removed -- they decide no chokepoint's answer, they are actively edited, and the "data-rule" CLASS
    # already covers the self-join case for them. A standing trailer on all of them would buy an ack habit, not a
    # guard.
    #   data_gate.rs  the provider chokepoint: the restricted-origin (cn) rule's one enforcement point. Its sibling
    #                 turn/data_step.rs has been held since h66v4.14; holding one and not the other is incoherent,
    #                 and this row exists because an unacked edit to that sibling went unseen.
    #   exits.rs      outbound redaction: that what leaves the machine carries no vault value. The secrets class
    #                 already holds scrub*; this is the same rule at the other end of the pipe.
    #   peer*.rs      who is on the other end of a socket or a CLI answer (`judge_act`): the guarantee that a job,
    #                 or anything under a serving daemon, cannot answer its own approval. Loosening it is how a
    #                 branch would grant itself what the owner withheld.
    #   theseusd/src/web.rs  the web UI's own door, its Host and Origin checks (theseus-88im).
    #   content/cn.rs the restricted-origin predicate itself: the sentence both chokepoints above spend their whole
    #                 decision on. Held by the owner's word of 2026-11-07 18:16.
    "crates/theseus-core/src/content/cn.rs",
    "crates/theseus-core/src/data_gate.rs",
    "crates/theseus-core/src/exits.rs",
    "crates/theseus-core/src/peer.rs",
    "crates/theseus-core/src/peer_proc.rs",
    "crates/theseusd/src/web.rs",
    # The work hosts (issue 87, slice 2; docs/design/work-hosts.md section 6.3, signed by the owner 2026-12-08): what
    # the host tables accept, the approve-button rule for a change Theseus authors to the host list, AWS or a budget
    # line (its classification and the answer's check), the client's options and the host-key pin, and the runner that is the key's forced command on a host.
    # Loosening any of them widens where Theseus's key reaches or who approves it, which is the owner's.
    "crates/theseus-core/src/config/work_hosts.rs",
    "crates/theseus-core/src/config_change/press.rs",
    "crates/theseus-core/src/rpc/press_card.rs",
    "crates/theseus-core/src/hosts/ssh.rs",
    "scripts/host/runner",
    # DEFCON (issue 87, the signed work-hosts design, question 8): the signal classifier that decides what is a hard
    # or a soft signal, the floor and every rule that moves the displayed level, and the judge's pack, which the
    # nightly learning loop leaves alone. Loosening any of them is how the display could be shown better than the
    # rows say; each is the owner's to change. marks.rs says which of his own marks take a notice's row out before the
    # classifier reads it: it lowers what is counted, as those two could.
    "crates/theseus-core/src/defcon/signals.rs",
    "crates/theseus-core/src/defcon/floor.rs",
    "crates/theseus-core/src/defcon/marks.rs",
    "crates/theseus-judge/packs/defcon.v1.toml",
    # How the owner's signature is asked for, and the proof that his press needs: see SIGNATURE_ALONE.
    "scripts/keel-ack.sh",
    "scripts/keel-ssh-sign.sh",
    "crates/theseus-core/src/rpc/proof_gate.rs",
    "crates/theseus-core/src/rpc/owner_proof.rs",
    "crates/theseus-protocol/src/owner_proof.rs",
    "crates/theseus-discord/src/runtime/proof_form.rs",
)
# scripts/ci/: what the public checks of a pull request run (issue 180): who changes them decides what those say.
KEEL_PREFIXES = ("crates/theseus-exam/exam/", "scripts/ci/", "crates/theseus-core/src/owner_proof/")
# What only the owner's signature passes, never his press (build 307): a path, or a directory ending in `/`. In
# scripts/gate.sh it is what the `keel-file` rule finds there: the lines that ask this guard, and a phase gone.
SIGNATURE_ALONE = (
    "scripts/keel-signers",
    "scripts/keel-guard.py",
    "scripts/test_keel_guard.py",
    "scripts/keel-ack.sh",
    "scripts/keel-ssh-sign.sh",
    "crates/theseus-core/src/owner_proof/",
    "crates/theseus-core/src/rpc/proof_gate.rs",
    "crates/theseus-core/src/rpc/owner_proof.rs",
    "crates/theseus-protocol/src/owner_proof.rs",
    "crates/theseus-discord/src/runtime/proof_form.rs",
)
# The locked DM task flow's golden (theseus-s1hgd): the directory, so a second golden is held when it is born and no
# list of files can fall behind. A test holds the golden test's own path inside it.
LOCKED_FLOW_PREFIXES = ("crates/theseus-discord/src/golden/",)
GUARD_ITSELF = KEEL_FILES[:3]
SIGNERS = "scripts/keel-signers"


class GuardError(Exception):
    pass


def git_env():
    """The environment of every git the guard runs. `refs/replace` makes git show another object in a commit's place,
    so an unsigned commit replaced by a signed one read as signed, in every call the guard made about it. Grafts give a
    commit other parents, so a range read through them names other commits. A caller's pathspec setting would make
    `:(literal)` a file name of its own, which matches nothing."""
    env = {k: v for k, v in os.environ.items() if k not in PATHSPEC_ENV}
    return {**env, "GIT_NO_REPLACE_OBJECTS": "1", "GIT_GRAFT_FILE": os.devnull}


PATHSPEC_ENV = ("GIT_LITERAL_PATHSPECS", "GIT_GLOB_PATHSPECS", "GIT_NOGLOB_PATHSPECS", "GIT_ICASE_PATHSPECS")
# `core.useReplaceRefs=true` in a repository's config outranks GIT_NO_REPLACE_OBJECTS (git 2.34); `-c` outranks it.
GIT = ("git", "-c", "core.useReplaceRefs=false")


def git(repo, *args, check=True, data=None):
    p = subprocess.run([*GIT, "-C", repo, *args], input=data, capture_output=True, env=git_env())
    if check and p.returncode != 0:
        raise GuardError(f"git {' '.join(args)}: {p.stderr.decode(errors='replace').strip()}")
    return p.stdout.decode(errors="replace") if p.returncode == 0 else None


def shown(text):
    """Text as printed: a control character escaped, so a terminal draws what was written."""
    return text.encode("unicode_escape").decode() if any(ord(c) < 0x20 or ord(c) == 0x7f for c in text) else text


def plain(what, name):
    """A name the guard hands to git, or writes down its cat-file pipe one per line, holds no control character.

    A newline in a changed file's name would be read by `git cat-file --batch` as further requests, and every read
    after it would be answered out of step: with content the branch chose. So the guard refuses to run at all
    (exit 2, which every caller treats as a refusal), and no `Keel:` ack can pass it: only renaming the file does."""
    if any(ord(c) < 0x20 or ord(c) == 0x7f for c in name):
        raise GuardError(f"{what} holds a control character: {name!r}. No ack passes this: fix the name")
    # Bytes that are not UTF-8 are read back as U+FFFD, so the guard would ask git for another name than the changed
    # one, find nothing on either side, and see no change at all (a test emptied in such a file was no finding).
    if "\ufffd" in name:
        raise GuardError(f"{what} is not UTF-8: {name!r}. No ack passes this: fix the name")
    return name


def rev(repo, name):
    plain("the commit name", name)
    out = git(repo, "rev-parse", "--verify", "-q", name + "^{commit}", check=False)
    return out.strip() if out else None


# ---------------------------------------------------------------- the range

def resolve_range(repo, base_arg, head_arg):
    """(base, head, head_commit, how): head is None for the working tree."""
    head_commit = rev(repo, head_arg or "HEAD")
    if head_commit is None:
        raise GuardError(f"no commit {head_arg or 'HEAD'}")
    if base_arg:
        base = rev(repo, base_arg)
        if base is None:
            raise GuardError(f"no commit {base_arg} (THESEUS_KEEL_BASE or --base)")
        return base, head_arg, head_commit, f"{base_arg}..{head_arg or 'the working tree'}"
    # origin/main when there is one, else main (theseus-pw1q.18). A join's local main is ahead of origin/main by its
    # merge and any fix committed after it, none of which a gate has judged: taking local main there judged the empty
    # range HEAD..HEAD whenever a fix followed the merge (the people join's gate, 2026-10-09).
    remote = rev(repo, "origin/main")
    main = remote or rev(repo, "main")
    if main is None:
        raise GuardError("no main and no origin/main to judge against: set THESEUS_KEEL_BASE=<rev>")
    name = "origin/main" if remote else "main"
    parents = git(repo, "rev-list", "--parents", "-n", "1", head_commit).split()[1:]
    if len(parents) >= 2:
        first = parents[0]
        on_main = git(repo, "merge-base", "--is-ancestor", first, main, check=False) is not None
        # A merge already on origin/main was judged at its join: a branch cut there (its working tree changed, no
        # commit yet) is judged from it, not as the join again with the join's base's signers.
        landed = remote is not None and git(repo, "merge-base", "--is-ancestor", head_commit, remote,
                                            check=False) is not None
        if on_main and not landed:
            return first, head_arg, head_commit, "a merge: HEAD^1..HEAD"
    mb = git(repo, "merge-base", head_commit, main, check=False)
    if not mb:
        raise GuardError(f"HEAD shares no history with {name}: set THESEUS_KEEL_BASE=<rev>")
    return mb.strip(), head_arg, head_commit, f"a branch: merge-base(HEAD, {name})..HEAD"


class Tree:
    """File contents at the base, and at the head (a commit, or the working tree), read through one cat-file."""

    def __init__(self, repo, base, head):
        self.repo, self.base, self.head = repo, base, head
        self.proc = subprocess.Popen([*GIT, "-C", repo, "cat-file", "--batch"], stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, env=git_env())
        self.cache = {}

    def changed(self):
        if self.head:
            out = git(self.repo, "diff", "--no-renames", "--name-only", "-z", self.base, self.head)
            return sorted(plain("a changed file's name", n) for n in set(filter(None, out.split("\0"))))
        out = git(self.repo, "diff", "--no-renames", "--name-only", "-z", self.base)
        names = set(filter(None, out.split("\0")))
        untracked = git(self.repo, "ls-files", "--others", "--exclude-standard", "-z")
        names.update(filter(None, untracked.split("\0")))
        return sorted(plain("a changed file's name", n) for n in names)

    def blob(self, spec):
        # One request a line: whatever a rule asks for, a name with a line break never reaches the pipe.
        plain("a file the guard reads", spec)
        try:
            self.proc.stdin.write(spec.encode() + b"\n")
            self.proc.stdin.flush()
        except OSError as e:
            raise GuardError(f"git cat-file ended while the guard was reading ({e}): nothing is judged") from e
        line = self.proc.stdout.readline()
        if not line.endswith(b"\n"):
            # An answer always ends in a newline: a line without one is the reader gone, which read as "no such file".
            raise GuardError("git cat-file ended while the guard was reading: nothing is judged")
        header = line.decode(errors="replace").split()
        # An object answers `<id> <type> <size>`. Anything else is `<the name asked for> missing` (or ambiguous),
        # and the name may itself hold spaces, so the answer is told by its shape, not by its second word.
        if not (len(header) == 3 and header[1] in ("blob", "tree", "commit", "tag") and header[2].isdigit()):
            return None
        size = int(header[2])
        data = self.proc.stdout.read(size)
        if len(data) != size or self.proc.stdout.read(1) != b"\n":
            raise GuardError("git cat-file ended in the middle of an object: nothing is judged")
        if header[1] != "blob":
            return None
        return data.decode(errors="replace")

    def old(self, path):
        key = ("old", path)
        if key not in self.cache:
            self.cache[key] = self.blob(f"{self.base}:{path}")
        return self.cache[key]

    def new(self, path):
        key = ("new", path)
        if key not in self.cache:
            if self.head:
                self.cache[key] = self.blob(f"{self.head}:{path}")
            else:
                full = os.path.join(self.repo, path)
                try:
                    if os.path.isfile(full) and not os.path.islink(full):
                        # newline="": the bytes as they are. Text mode turns CRLF into LF, a commit's blob keeps it.
                        with open(full, encoding="utf-8", errors="replace", newline="") as f:
                            self.cache[key] = f.read()
                    else:
                        self.cache[key] = None
                except OSError:
                    self.cache[key] = None
        return self.cache[key]

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass  # the reader is already gone: blob() said so, and that is the error the caller sees
        self.proc.wait()


class Finding:
    def __init__(self, rule, path, line, old, new):
        self.rule, self.path, self.line, self.old, self.new = rule, path, line, old, new

    def __str__(self):
        return f"{self.path}:{self.line}: {self.rule}: {clip(self.old)} -> {clip(self.new)}"


def clip(s, n=160):
    s = " ".join(str(s).split())
    return s if len(s) <= n else s[: n - 1] + "…"


def line_of(src, pos):
    return src.count("\n", 0, pos) + 1


# ---------------------------------------------------------------- Rust

RUST_TOKEN = re.compile(
    r"""//[^\n]*
      | /\*.*?\*/
      | b?r(?P<hash>\#*)".*?"(?P=hash)
      | b?"(?:\\.|[^"\\])*"
      | b?'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'\n])'
      | (?P<attr>\#!?\[)
      | \bfn\s+(?P<fn>[A-Za-z_]\w*)
      | \bmod\s+(?P<mod>[A-Za-z_]\w*)\s*(?=\{)
      | (?P<punct>[{}\[\];])
    """,
    re.X | re.S,
)
TEST_ATTR = re.compile(r"#\[\s*([\w:]+)")
TEST_NAMES = {"test", "rstest", "test_case", "test_matrix", "quickcheck", "wasm_bindgen_test"}

def strip_rs_comments(text):
    out, last = [], 0
    for m in RUST_TOKEN.finditer(text):
        t = m.group(0)
        if t.startswith("//") or t.startswith("/*"):
            out.append(text[last:m.start()])
            out.append("\n" * t.count("\n"))
            last = m.end()
    out.append(text[last:])
    return "".join(out)


def is_test_attr(attr):
    m = TEST_ATTR.match(attr)
    if not m:
        return False
    name = m.group(1)
    return name.split("::")[-1] in TEST_NAMES


def parse_rust(src):
    """The tests of one Rust file, key -> dict."""
    tests = {}
    stack = []  # ("mod", name) | ("test", info) | ("other",)
    pending = []  # attributes before the next item
    pending_fn = None
    attr_start = None
    attr_depth = 0
    for m in RUST_TOKEN.finditer(src):
        t = m.group(0)
        if attr_start is not None:
            if t == "[":
                attr_depth += 1
            elif t == "]":
                attr_depth -= 1
                if attr_depth == 0:
                    text = src[attr_start:m.end()]
                    pending.append((text, attr_start))
                    attr_start = None
            continue
        if m.group("attr"):
            attr_start, attr_depth = m.start(), 1
            continue
        if not (m.group("fn") or m.group("mod") or m.group("punct")):
            continue  # a comment, a string or a char
        if m.group("fn"):
            attrs = [a for a, _ in pending]
            is_test = any(is_test_attr(a) for a in attrs)
            pending_fn = (m.group("fn"), attrs, pending[0][1] if pending else m.start(), m.start(), is_test)
            continue
        if m.group("mod"):
            pending.clear()
            stack.append(("pmod", m.group("mod")))
            continue
        if t == "{":
            if stack and stack[-1][0] == "pmod":
                stack[-1] = ("mod", stack[-1][1])
            elif pending_fn:
                stack.append(("test", pending_fn, m.start()))
                pending_fn = None
            else:
                stack.append(("other",))
            pending.clear()
        elif t == "}":
            if stack:
                top = stack.pop()
                if top[0] == "test":
                    (name, attrs, astart, fstart, is_test), _ = top[1], top[2]
                    if is_test:
                        mods = [s[1] for s in stack if s[0] == "mod"]
                        keep(tests, "::".join(mods + [name]), name, src, astart, fstart, m.end(), "fn ",
                             strip_rs_comments)
            pending.clear()
            pending_fn = None
        elif t == ";":
            pending.clear()
            pending_fn = None
    return tests


def lines_in(text):
    """Its lines that are not empty, as they are: an indent is meaning in Python, and a space is in any string."""
    return [x.rstrip() for x in text.split("\n") if x.strip()]


def keep(tests, key, name, src, start, at, end, word, strip):
    """Record the test `key`: where it is, and its text without comments, its attributes in it and without its name, by
    which a test that only moved is known."""
    line = src.rfind("\n", 0, start) + 1
    first = src[line:start] if not src[line:start].strip() else ""
    text = textwrap.dedent("\n".join(lines_in(strip(first + src[start:end]))))
    tests[key] = {"name": name, "line": line_of(src, at), "span": (start, end),
                  "body": text.replace(word + name, word + "_", 1)}


# ---------------------------------------------------------------- Python

PY_DEF = re.compile(r"^(\s*)(?:async\s+)?def\s+(test\w*)\s*\(")
PY_CLASS = re.compile(r"^(\s*)class\s+(\w+)")


def indent_of(line):
    return len(line) - len(line.lstrip())


def parse_python(src):
    tests = {}
    lines = src.split("\n")
    starts = [0]
    for x in lines:
        starts.append(starts[-1] + len(x) + 1)
    classes = []  # (indent, name, its decorators' first line)
    deco = None
    i = 0
    while i < len(lines):
        line = lines[i]
        s = line.strip()
        if not s or s.startswith("#"):
            i += 1
            continue
        ind = indent_of(line)
        while classes and ind <= classes[-1][0]:
            classes.pop()
        if s.startswith("@"):
            deco = i if deco is None else deco
            i += 1
            continue
        cm = PY_CLASS.match(line)
        if cm:
            classes.append((ind, cm.group(2)))
        dm = PY_DEF.match(line)
        if dm and not cm and (not classes or ind > classes[-1][0]):
            j = i + 1
            while j < len(lines) and (not lines[j].strip() or indent_of(lines[j]) > ind):
                j += 1
            name = dm.group(2)
            keep(tests, ".".join([c[1] for c in classes] + [name]), name, src, starts[i if deco is None else deco],
                 starts[i], min(starts[j], len(src)), "def ", str)
            deco = None
            i = j
            continue
        deco = None
        i += 1
    return tests


# ---------------------------------------------------------------- TypeScript (the cockpit's tests, theseus-pw1q.18)

TS_TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`""", re.S)
TS_TEST = re.compile(r"""^[ \t]*(test|it|describe)(?:\.(skip|todo|only))?\s*\(\s*(['"`])((?:\\.|(?!\3).)*?)\3""", re.M)
TS_TEST_FILE = re.compile(r"(?:^|/)(?:test|tests|__tests__)/.*\.(?:ts|tsx|mts|js|mjs)$|\.(?:test|spec)\.(?:ts|tsx|mts|js|mjs)$")


def strip_ts_comments(text):
    out, last = [], 0
    for m in TS_TOKEN.finditer(text):
        t = m.group(0)
        if t.startswith("//") or t.startswith("/*"):
            out.append(text[last:m.start()])
            out.append("\n" * t.count("\n"))
            last = m.end()
    out.append(text[last:])
    return "".join(out)


def scan_to(text, i):
    """The index just past the bracket closing text[i], strings and backslash escapes skipped."""
    depth, j, q = 0, i, None
    while j < len(text):
        ch = text[j]
        if ch == "\\":
            j += 2
            continue
        if q:
            if ch == q:
                q = None
        elif ch in "\"'`":
            q = ch
        elif ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                return j + 1
        j += 1
    return len(text)


def parse_ts(src):
    """node:test's and the like's tests, keyed by their describes' names and their own: test('name', ...)."""
    code = strip_ts_comments(src)
    calls = []
    for m in TS_TEST.finditer(code):
        open_ = code.index("(", m.start(1))
        calls.append((m, scan_to(code, open_)))
    describes = [(m.start(), end, m.group(4)) for m, end in calls if m.group(1) == "describe"]
    tests = {}
    for m, end in calls:
        if m.group(1) == "describe":
            continue
        name = m.group(4)
        key = " > ".join([d[2] for d in describes if d[0] < m.start() < d[1]] + [name])
        keep(tests, key, name, code, m.start(), m.start(1), end, m.group(3), lambda text: text)
    return tests


# ---------------------------------------------------------------- the rules

TEST_FILE = re.compile(r"(^|/)(tests?(_\w+)?\.rs|tests/.+\.rs|test_[^/]+\.py)$")
# Test code by its place: the files above, and what stands in a directory of tests (`tests_push/warts.rs`).
# `crates/complete.rs` is the assertion other crates' tests include.
TEST_PLACE = re.compile(r"(^|/)(tests?(_\w+)?/.+\.(rs|py)|\w+_tests?\.rs)$|^crates/complete\.rs$")
# What tests and checks read or are run by, by its place: in a directory of tests, whatever is no test source itself.
INPUT = re.compile(r"(^|/)(fixtures?|goldens?|snapshots?|testdata|tests?(_\w+)?)/|\.golden\.|\.snap$|^scripts/(?!.*\.md$)|"
                   r"^\.config/nextest\.toml$|(^|/)(Cargo\.toml|package\.json)$")
CFG_TEST = re.compile(r"#(!?)\[\s*cfg\(\s*(?:test|(?:all|any)\s*\([^\]]*\btest\b[^\]]*)\s*\)\s*\]")
MOD_LINE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+;$")


def stacks(src):
    """Where each Rust attribute's stack begins: the first of those above one item, whatever comments stand between."""
    out, first, at, depth = {}, None, None, 0
    for m in RUST_TOKEN.finditer(src):
        p = m.group("punct")
        if at is not None:
            depth += {"[": 1, "]": -1}.get("[" if m.group("attr") else p, 0)
            if depth == 0:
                at = None
        elif m.group("attr") == "#[":
            first = m.start() if first is None else first
            at, depth = m.start(), 1
            out[at] = first
        elif p or m.group("attr"):
            first = None
    return out


def cfg_test_spans(src):
    """Where a Rust source's own test-only items are: from the attributes above each `#[cfg(test)]` to its item's `;` or
    closing brace."""
    if any(m.group(1) for m in CFG_TEST.finditer(src)):
        return [(0, len(src))]
    out, above = [], stacks(src)
    for m in CFG_TEST.finditer(src):
        depth = 0
        for t in RUST_TOKEN.finditer(src, m.end()):
            p = "[" if t.group("attr") else t.group("punct")
            depth += {"{": 1, "[": 1, "}": -1, "]": -1}.get(p, 0)
            if depth == 0 and p in (";", "}"):
                out.append((above.get(m.start(), m.start()), t.end()))
                break
    return out


def for_tests_alone(tree, path):
    """Whether a Rust file is a module its parent compiles for tests alone, whatever its name is."""
    where, name = os.path.split(path[:-len(".rs")])
    if name in ("mod", "lib", "main"):
        where, name = os.path.split(where)
    said = re.compile(rf"\bmod\s+{re.escape(name)}\s*;")
    for parent in (f"{where}/mod.rs", f"{where}/lib.rs", f"{where}/main.rs", f"{where}.rs"):
        src = tree.old(parent)
        if src and any(said.search(src, a, b) for a, b in cfg_test_spans(src)):
            return True
    return False


def tests_of(path, src, alone=False):
    """The tests of `path`'s text, and the lines of its test code outside them: the whole file's where it is a test's,
    else what a Rust source compiles for tests alone (`alone`: the whole of it)."""
    if src is None:
        return {}, []
    if TS_TEST_FILE.search(path):
        tests, code, strip = parse_ts(src), strip_ts_comments(src), strip_ts_comments
    elif path.endswith(".rs"):
        tests, code, strip = parse_rust(src), src, strip_rs_comments
    elif path.endswith(".py"):
        # As it is: a `#` may stand in a string, and nothing short of Python's own reader says which.
        tests, code, strip = parse_python(src), src, str
    else:
        return {}, []
    whole = alone or any(place.search(path) for place in (TS_TEST_FILE, TEST_FILE, TEST_PLACE))
    spans = [(0, len(code))] if whole else cfg_test_spans(code) if path.endswith(".rs") else []
    rest = []
    for a, b in spans:
        for x, y in sorted(t["span"] for t in tests.values()):
            if a <= x < b:
                rest.append(code[a:x])
                a = max(a, y)
        rest.append(code[a:b])
    return tests, lines_in(strip("\n".join(rest)))


def beside_changed(before, after):
    """Whether what stood beside the tests changed: a line gone, or any line but a new `mod tests_x;`."""
    was, now = ([x for x in lines if x.strip() != "#[cfg(test)]"] for lines in (before, after))
    code = [[x for x in lines if not MOD_LINE.match(x)] for lines in (was, now)]
    mods = [Counter(x.strip() for x in lines if MOD_LINE.match(x)) for lines in (was, now)]
    return bool(was) and (code[0] != code[1] or bool(mods[0] - mods[1]))


def tests_named(tree, paths):
    """[(what, path, line, name)]: every test the range removes, moves or changes, and what tests are made of, by its
    place."""
    out, base, head = [], {}, {}
    for path in paths:
        source = path.endswith((".rs", ".py")) or TS_TEST_FILE.search(path)
        if not source or INPUT.search(path) and not (TEST_FILE.search(path) or TEST_PLACE.search(path) or TS_TEST_FILE.search(path)):
            if INPUT.search(path) and path not in KEEL_FILES and tree.old(path) is not None:
                gone = "removed" if tree.new(path) is None else "changed"
                out.append(("test-input", path, 1, f"what tests or checks read or are run by, {gone}"))
            continue
        alone = path.endswith(".rs") and for_tests_alone(tree, path)
        (old, before), (new, after) = (tests_of(path, src, alone) for src in (tree.old(path), tree.new(path)))
        base.update({(path, k): v for k, v in old.items()})
        head.update({(path, k): v for k, v in new.items()})
        if beside_changed(before, after):
            out.append(("test-helpers", path, 1, "what the file holds beside its tests"))
    came = defaultdict(list)
    for k in head:
        if k not in base:
            came[head[k]["name"]].append(k)
            came[head[k]["body"]].append(k)
    claimed = set()
    for k, b in base.items():
        at = k if k in head else None
        if at is None:
            free = [c for c in came[b["body"]] + came[b["name"]] if c not in claimed]
            at = next((c for c in free if head[c]["body"] == b["body"]), free[0] if free else None)
            claimed.add(at)
        if at is None:
            out.append(("test-removed", k[0], b["line"], k[1]))
        elif head[at]["body"] != b["body"]:
            out.append(("test-changed", at[0], head[at]["line"], at[1]))
        elif at != k:
            # Its text is the same; whether it still runs there is not to be read off it.
            out.append(("test-moved", k[0], b["line"], f"{k[1]}, now {at[1]} in {at[0]}"))
    return sorted(out, key=lambda t: (t[1], t[2]))


LEVELS = {"forbid": 4, "deny": 3, "warn": 2, "allow": 0}


def toml_entries(src):
    """{(section, key): (value, line)} for simple `key = value` lines; array tables keyed by their index."""
    out, section, counts = {}, "", Counter()
    for n, raw in enumerate(src.split("\n"), 1):
        s = raw.strip()
        if s.startswith("[["):
            name = s.strip("[] ")
            counts[name] += 1
            section = f"{name}#{counts[name]}"
            continue
        if s.startswith("["):
            section = s.split("]")[0].strip("[ ")
            continue
        m = re.match(r"([\w\-\"\.]+)\s*=\s*(.+?)\s*(?:#.*)?$", s)
        if m:
            out[(section, m.group(1).strip('"'))] = (m.group(2), n)
    return out


def lints_rule(tree, path, out):
    old, new = tree.old(path), tree.new(path)
    if old is None:
        return
    a, b = toml_entries(old), toml_entries(new or "")
    for (sec, key), (val, line) in a.items():
        if not (sec == "lints" or sec.startswith("lints.") or sec.startswith("workspace.lints")):
            continue
        if sec == "lints" and key == "workspace":
            if (sec, key) not in b or "true" not in b[(sec, key)][0]:
                out.append(Finding("allow-added", path, line, f"[{sec}] {key} = {val}", "(gone)"))
            continue
        lvl = level_of(val)
        if (sec, key) not in b:
            out.append(Finding("allow-added", path, line, f"[{sec}] {key} = {val}", "(gone)"))
            continue
        nv, nl = b[(sec, key)]
        if level_of(nv) < lvl:
            out.append(Finding("allow-added", path, nl, f"{key} = {val}", f"{key} = {nv}"))


def level_of(val):
    m = re.search(r"(forbid|deny|warn|allow)", val)
    return LEVELS[m.group(1)] if m else 0


NUM = re.compile(r"(?<![\w.])-?\d[\d_]*(?:\.\d+)?(?:e[-+]?\d+)?")


def num(s):
    try:
        return float(s.replace("_", ""))
    except ValueError:
        return None


def shape_rows(lines):
    """[(shape, [numbers], line, text)] for lines holding a number; the shape is the line with numbers as #."""
    rows = []
    for n, text in lines:
        nums = [num(x) for x in NUM.findall(text)]
        if not nums:
            continue
        rows.append((NUM.sub("#", " ".join(text.split())), nums, n, text.strip()))
    return rows


def compare_rows(rule, path, old_rows, new_rows, out, removal=True):
    pool = defaultdict(list)
    for r in new_rows:
        pool[r[0]].append(r)
    for shape, nums, line, text in old_rows:
        if pool.get(shape):
            nshape, nnums, nline, ntext = pool[shape].pop(0)
            if any(b > a for a, b in zip(nums, nnums)):
                out.append(Finding(rule, path, nline, text, ntext))
        elif removal:
            out.append(Finding(rule, path, line, text, "(gone or rewritten)"))


def rust_item_lines(src, kind, name):
    """The comment-free lines of `fn name`'s body or `const name`'s line, numbered."""
    if src is None:
        return []
    code = strip_rs_comments(src)
    if kind == "const":
        m = re.search(r"\bconst\s+" + name + r"\b[^;]*;", code)
    else:
        m = re.search(r"\bfn\s+" + name + r"\b", code)
        if m:
            i = code.find("{", m.end())
            depth, j = 0, i
            while j < len(code):
                if code[j] == "{":
                    depth += 1
                elif code[j] == "}":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1
            m = re.compile(r".*", re.S).match(code, m.start(), j + 1) if i >= 0 else None
    if not m:
        return []
    first = line_of(code, m.start())
    return [(first + k, t) for k, t in enumerate(m.group(0).split("\n"))]


BUDGETS = {
    "crates/theseus-sim/src/lifecycle.rs": [("fn", "budget_ms"), ("fn", "margin_ms"), ("const", "CANCEL_FRAMES")],
    "crates/theseus-sim/src/perf.rs": [("const", "PLAIN_TURN_FRAMES"), ("const", "TOOL_TURN_FRAMES"),
                                       ("const", "BINARY_MB"), ("const", "BATCH_OVER_ONE_CALL_MS")],
    "crates/theseus-sim/src/jobs.rs": [("const", "START_P95_MS")],
    # The first request's budgets in tokens (theseus-to0xw): raising one is the owner's signed change (his "Yes!" of
    # 2026-10-15 09:50 to "make any raise of the 8,000 / 15,000 limits need your signed OK").
    "crates/theseus-core/src/first_request.rs": [("const", "CLI_TASK_TOKENS"), ("const", "DM_TOKENS"),
                                                 ("const", "CHANNEL_TOKENS"), ("const", "HEADLESS_TOKENS")],
}

# The functions (and the one constant, `const NAME`) that decide who may act as the owner, or from where (the
# `owner-reach` rule, issue 15). A change inside one widens or narrows that, and either is the owner's to sign.
OWNER_REACH = {
    "crates/theseus-core/src/places.rs": ["owners", "owner_anywhere", "owner_in_private", "owner_in_person",
                                          "owner_in_person_of", "class", "class_alone"],
    "crates/theseus-core/src/rpc/confirms.rs": ["judge_act"],
    "crates/theseus-core/src/approval.rs": ["unknown", "owners_alone", "const AWS_READS"],
    "crates/theseus-discord/src/bindings.rs": ["is_private", "trusted"],
}


def owner_reach_items(path):
    """(kind, name) for each item OWNER_REACH watches in `path`: `const NAME` is a constant, any other name a fn."""
    return [tuple(n.split(" ", 1)) if n.startswith("const ") else ("fn", n) for n in OWNER_REACH[path]]


def owner_reach_lines(src, kind, name):
    """`rust_item_lines`, but a constant runs to the `;` outside brackets, so `[&str; 6] = [...]` is read whole."""
    if kind != "const" or src is None:
        return rust_item_lines(src, kind, name)
    code = strip_rs_comments(src)
    m = re.search(r"\bconst\s+" + name + r"\b", code)
    if not m:
        return []
    depth, j = 0, m.end()
    while j < len(code) and not (code[j] == ";" and depth == 0):
        depth += {"[": 1, "(": 1, "{": 1, "]": -1, ")": -1, "}": -1}.get(code[j], 0)
        j += 1
    first = line_of(code, m.start())
    return [(first + k, t) for k, t in enumerate(code[m.start():j + 1].split("\n"))]


def owner_reach_rule(tree, path, out):
    for kind, name in owner_reach_items(path):
        old = owner_reach_lines(tree.old(path), kind, name)
        if not old:
            continue
        new = owner_reach_lines(tree.new(path), kind, name)
        if not new:
            out.append(Finding("owner-reach", path, old[0][0], f"{kind} {name}", "(gone from this file)"))
            continue
        squeeze = lambda rows: [" ".join(t.split()) for _, t in rows if t.strip()]
        a, b = squeeze(old), squeeze(new)
        if a == b:
            continue
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        rows = [r for r in new if r[1].strip()]
        line = rows[at][0] if at < len(rows) else rows[-1][0]
        out.append(Finding("owner-reach", path, line, f"{kind} {name}: {a[at] if at < len(a) else '(end)'}",
                           b[at] if at < len(b) else "(end)"))


# One arm's head: `"a" | "b"`, an optional `if guard` (on the pattern's line or the next, as rustfmt breaks a long
# one), then `=>`; or the fall-through `_ =>`. A head starts a line or follows the comma that ends an arm, so two arms on
# one line are both read. The text is read whole, so a head, a guard or a value may span lines. The regex ends at the
# `if` of a guarded head: `guard_end` finds that guard's own `=>`, so a guard may hold braces and arms of its own.
ARM_HEAD = re.compile(
    r'(?m)(?:^|(?<=,))[ \t]*(?:(?P<pats>"[^"]*"(?:\s*\|\s*"[^"]*")*)(?:(?P<arrow>\s*=>)|\s+if\s+)|(?P<fall>_)\s*=>)')
RS_STRING = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\[^\']*|[^\'\\])\'')
# Words a value may use without naming a constant: the wrapper, the types, the keywords.
VALUE_WORDS = {"Some", "None", "Ok", "Err", "as", "if", "else", "true", "false", "f64", "f32", "u64", "u32", "u16",
               "u8", "usize", "i64", "i32", "isize", "cfg", "debug_assertions", "min", "max"}


def guard_end(text, pos):
    """(where the guard that starts at `pos` ends, where its `=>` ends), at the first `=>` outside any bracket or
    string; None when a `;` or a closing bracket comes first (no arm head: a guard cannot hold either at its depth)."""
    depth, i, n = 0, pos, len(text)
    while i < n:
        m = RS_STRING.match(text, i)
        if m:
            i = m.end()
            continue
        c = text[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth < 0:
                return None
        elif c == ";" and depth == 0:
            return None
        elif depth == 0 and text.startswith("=>", i):
            return i, i + 2
        i += 1
    return None


def arm_value_end(text, pos):
    """Where the value that starts at `pos` ends: at its comma at the arm's own depth, at the close of a leading
    `{ ... }` block, or at the bracket that closes the match (not consumed)."""
    depth, i, n = 0, pos, len(text)
    while i < n and text[i].isspace():
        i += 1
    block = i < n and text[i] == "{"
    while i < n:
        m = RS_STRING.match(text, i)
        if m:
            i = m.end()
            continue
        c = text[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            if depth == 0:
                return i
            depth -= 1
            if depth == 0 and block and c == "}":
                # The block is the whole value unless a method call or `?` follows it: `{ x }.min(Some(2.0))`.
                rest = text[i + 1:].lstrip()
                if rest[:1] not in (".", "?"):
                    return i + 1
                block = False
        elif c == "," and depth == 0:
            return i
        i += 1
    return n


def squash(value):
    """A value without the whitespace and trailing commas a reformat moves, outside its string literals."""
    out, last = [], 0
    for m in RS_STRING.finditer(value):
        out += [re.sub(r"\s+", "", value[last:m.start()]), m.group()]
        last = m.end()
    out.append(re.sub(r"\s+", "", value[last:]))
    return "".join(re.sub(r",(?=[)\]}])", "", part) if k % 2 == 0 else part for k, part in enumerate(out))


def unguarded(pat):
    """`"a" if cond` -> `"a"`: the arm's key without its guard."""
    return re.match(r'"[^"]*"', pat).group()


def leading_block(value):
    """The `{ ... }` a value starts with when a method call or `?` follows it (`{ x }.min(Some(2.0))`), else None."""
    v = value.lstrip()
    if v[:1] != "{":
        return None
    depth, i = 0, 0
    while i < len(v):
        m = RS_STRING.match(v, i)
        if m:
            i = m.end()
            continue
        depth += (v[i] in "([{") - (v[i] in ")]}")
        i += 1
        if depth == 0:
            return v[:i] if v[i:].lstrip()[:1] in (".", "?") else None
    return None


def block_rewritten(oval, nval):
    """True when the value's leading block named a constant (no number) and the head's block differs: a number after
    the block must not hide that rewrite (`{ x }.max(Some(2.0))` -> `{ y }.max(Some(2.0))`)."""
    ob = leading_block(oval)
    if ob is None or NUM.search(ob) or not names_constant(ob):
        return False
    nb = leading_block(nval)
    return squash(ob) != squash(nb if nb is not None else nval)


def tail_rewritten(oval, nval):
    """The calls after a leading block, numbers aside: `{ x }` then `.min(2.0)` -> `.max(2.0)` swaps the cap."""
    ob = leading_block(oval)
    if ob is None:
        return False
    nb = leading_block(nval)
    ot, nt = oval.lstrip()[len(ob):], (nval.lstrip()[len(nb):] if nb is not None else nval)
    return NUM.sub("#", squash(ot)) != NUM.sub("#", squash(nt))


def shape_changed(oval, nval):
    """True when a numbered value changed in more than its numbers: `cap.min(2.0)` -> `cap.max(2.0)`, `{ 2.0 }` ->
    `{ 2.0 }.max(9.0)`. The numbers are compared one by one, so a call or an operator around a number is read here."""
    return NUM.sub("#", squash(oval)) != NUM.sub("#", squash(nval))


def names_constant(expr):
    """True when a value with no number names something (a constant, a local, a call) that holds its number."""
    words = re.findall(r"[A-Za-z_]\w*", RS_STRING.sub('""', expr))
    return any(w not in VALUE_WORDS for w in words)


def match_arms(lines):
    """A fn's `match` over string literals, read as {pattern: (numbers, line, text, value)} and the fall-through's
    (numbers, line, text, value), with the lines the arms cover; None when it has no `_ =>` arm. A pattern keeps its
    guard in its name (`"a" if cond`), so a changed guard is a different arm; an arm whose head or value spans lines
    is read whole, to its comma or closing bracket at its own depth, and an arm inside a value is part of it."""
    text = "\n".join(t for _, t in lines)
    nos = [n for n, _ in lines]
    arms, rows, fall, pos = {}, set(), None, 0
    while True:
        m = ARM_HEAD.search(text, pos)
        if not m:
            break
        guard, arrow = None, m.end()
        if m.group("pats") and not m.group("arrow"):
            found = guard_end(text, m.end())
            if not found:
                pos = m.end()
                continue
            guard, arrow = text[m.end():found[0]], found[1]
        end = arm_value_end(text, arrow)
        pos = max(end, arrow)
        value = " ".join(text[arrow:end].split())
        nums = [num(x) for x in NUM.findall(value)]
        head = m.start("pats") if m.group("pats") else m.start("fall")
        first = text.count("\n", 0, head)
        last = text.count("\n", 0, max(len(text[:end].rstrip()) - 1, head))
        shown = " ".join(text[head:end].split())
        if m.group("fall"):
            fall = (nums, nos[first], shown + " (the fall-through)", value)
            continue
        rows.update(nos[first:last + 1])
        guard = " if " + " ".join(guard.split()) if guard is not None else ""
        for pat in re.findall(r'"[^"]*"', m.group("pats")):
            arms[pat + guard] = (nums, nos[first], shown, value)
    return (arms, fall, rows) if fall else None


def compare_arms(path, base, head, out):
    """Each pattern's value at the head against its value at the base: the arm that names it, else the fall-through.
    A head arm is judged on the patterns it names, so a new arm is judged against the fall-through it replaced and a
    split or merged arm keeps its value; a base arm with a pattern no numbered head arm names is gone, as before. A
    pattern the base gave no number is unbudgeted there: a new budget for it is no finding, unless its value named a
    constant (`Some(surfaces::BUDGET_MS)`): that arm, rewritten to another value, is a finding, and so is one gone."""
    (barms, bfall, _), (harms, _, _) = base, head
    for line in sorted({v[1] for v in harms.values()}):
        for p in [p for p, v in harms.items() if v[1] == line]:
            new, _, ntext, nval = harms[p]
            # A pattern the base names is judged by its own arm. One it does not name is judged by the fall-through
            # it replaced and, when it is guarded, first by the unguarded arm it now shadows (rustc takes the first).
            shadowed = barms.get(unguarded(p))
            judges = [(barms[p], True)] if p in barms else [(shadowed, True), (bfall, False)]
            hit = next((otext for (old, _, otext, oval), named in (j for j in judges if j[0])
                        if (old and any(b > a for a, b in zip(old, new)))
                        or (named and not old and names_constant(oval) and squash(oval) != squash(nval))
                        or (named and old and (block_rewritten(oval, nval) or tail_rewritten(oval, nval)
                                               or shape_changed(oval, nval)))), None)
            if hit:
                out.append(Finding("budget-raised", path, line, hit, ntext))
                break
    for line in sorted({v[1] for v in barms.values()}):
        if any((barms[p][0] and not harms.get(p, ([],))[0]) or (not barms[p][0] and names_constant(barms[p][3])
                                                                 and p not in harms)
               for p, v in barms.items() if v[1] == line):
            out.append(Finding("budget-raised", path, line, next(v[2] for v in barms.values() if v[1] == line),
                               "(gone or rewritten)"))


def budget_rule(tree, path, out):
    if path == "scripts/gate.sh":
        pick = lambda src: [(n, t) for n, t in enumerate((src or "").split("\n"), 1)
                            if "THESEUS_GATE_BENCH_ALLOWANCE:-" in t]
        compare_rows("budget-raised", path, shape_rows(pick(tree.old(path))), shape_rows(pick(tree.new(path))), out)
        return
    for kind, name in BUDGETS[path]:
        old = rust_item_lines(tree.old(path), kind, name)
        if not old:
            continue
        new = rust_item_lines(tree.new(path), kind, name)
        base, head = (match_arms(old), match_arms(new)) if kind == "fn" else (None, None)
        if base and head:
            compare_arms(path, base, head, out)
            old, new = [r for r in old if r[0] not in base[2]], [r for r in new if r[0] not in head[2]]
        compare_rows("budget-raised", path, shape_rows(old), shape_rows(new), out)


CAP_KEY = re.compile(r"max_loops|max_turns|spend|budget|usd|per_day|daily")
LOOSER = {"end": 2, "ask": 2, "refuse": 2, "restrict": 2, "notify": 1, "off": 0}


def cap_toml(tree, path, out, commented):
    old, new = tree.old(path), tree.new(path)
    if old is None:
        return

    def entries(src):
        if src is None:
            return {}
        if commented:
            src = re.sub(r"(?m)^(\s*)#\s?(?=[\w\-]+\s*=)", r"\1", src)
            src = re.sub(r"(?m)^#\s?(\[[^\]\s]+\])\s*(?:#.*)?$", r"\1", src)
        return {k: v for k, v in toml_entries(src).items() if CAP_KEY.search(k[1])}

    a, b = entries(old), entries(new)
    for k, (val, line) in a.items():
        sec, key = k
        if k not in b:
            out.append(Finding("cap-raised", path, line, f"[{sec}] {key} = {val}", "(gone)"))
            continue
        nv, nl = b[k]
        if key.endswith("_mode"):
            ov, nw = LOOSER.get(val.strip('"\' '), 1), LOOSER.get(nv.strip('"\' '), 1)
            if nw < ov:
                out.append(Finding("cap-raised", path, nl, f"{key} = {val}", f"{key} = {nv}"))
            continue
        x, y = num(val), num(nv)
        if x is not None and (y is None or y > x):
            out.append(Finding("cap-raised", path, nl, f"[{sec}] {key} = {val}", f"{key} = {nv}"))
    # A cap's mode named for the first time as one that only notifies: the cap no longer stops anything, where the
    # code's default did (budgets-notify, 2026-10-08, made both caps notify by default and wrote this line).
    for k, (nv, nl) in b.items():
        if k not in a and k[1].endswith("_mode") and LOOSER.get(nv.strip('"\' '), 2) <= 1:
            out.append(Finding("cap-raised", path, nl, f"[{k[0]}] {k[1]} (unnamed: the code's default)",
                               f"{k[1]} = {nv}"))


PY_CAP = re.compile(r"max_budget_usd|max_turns|max_loops|MAX_LOOPS|MAX_TURNS|SPEND_LIMIT|spend_limit|BUDGET")


def cap_family(text):
    return "loops" if re.search(r"loops|turns", text, re.I) else "spend"


def cap_lines(src):
    if src is None:
        return []
    return [(n, t.split("#")[0]) for n, t in enumerate(src.split("\n"), 1) if PY_CAP.search(t.split("#")[0])]


def cap_python(tree, paths, out):
    """bench/'s Python caps, judged across its changed files at once, so a default moved to a constant elsewhere
    (an adapter's `"2.0"` become theseus_bench.SPEND_LIMIT_USD) is no finding."""
    head_all = []
    for p in paths:
        head_all.extend(shape_rows(cap_lines(tree.new(p))))
    for path in paths:
        old = shape_rows(cap_lines(tree.old(path)))
        if not old:
            continue
        pool = defaultdict(list)
        for r in shape_rows(cap_lines(tree.new(path))):
            pool[r[0]].append(r)
        for shape, nums, line, text in old:
            if pool.get(shape):
                _, nnums, nline, ntext = pool[shape].pop(0)
                if any(b > a for a, b in zip(nums, nnums)):
                    out.append(Finding("cap-raised", path, nline, text, ntext))
                continue
            # A line that went: a finding unless a line of the same cap (spend, or loops and turns) with a number as
            # low is in the head of a changed file.
            fam = cap_family(PY_CAP.search(text).group(0))
            if not any(cap_family(PY_CAP.search(r[3]).group(0)) == fam and min(r[1]) <= min(nums) for r in head_all):
                out.append(Finding("cap-raised", path, line, text, "(gone or rewritten)"))


# A cap's code default (theseus-pw1q.18): the value a spend or loop cap has when no config names it, in the Rust that
# defines it: a `fn default_*` whose name says a spend or loop cap (serde's defaults), or a constant whose name says a
# cap and its unit. Judged across the changed Rust files, so one moved keeps its value; a new one is no finding.
CAP_DEFAULT_FN = re.compile(r"\bfn\s+(default_\w*(?:usd|spend|per_day|daily|day_ceiling|max_loops|max_turns)\w*)\s*\(")
CAP_CONST = re.compile(r"\bconst\s+([A-Z0-9_]*(?:CAP|LIMIT|CEILING|BUDGET)[A-Z0-9_]*)\s*:")
CAP_UNIT = re.compile(r"USD|MICROS|SPEND|LOOPS|TURNS")


def cap_items(src):
    if not src or ("default_" not in src and "const" not in src):
        return []
    code = strip_rs_comments(src)
    items = [("fn", m.group(1)) for m in CAP_DEFAULT_FN.finditer(code)]
    return items + [("const", m.group(1)) for m in CAP_CONST.finditer(code) if CAP_UNIT.search(m.group(1))]


# The sim crate's budget terms by name (theseus-qfohm): a const naming BUDGET, MARGIN, SLACK, TOLERANCE or ALLOWANCE in
# crates/theseus-sim/src/ outside its tests, judged as cap_code_rule judges a cap's. Only there: elsewhere such names
# (a token's REFRESH_MARGIN) are not bench limits, and raising some of them tightens.
SIM_BUDGET_CONST = re.compile(r"\bconst\s+([A-Z0-9_]*(?:BUDGET|MARGIN|SLACK|TOLERANCE|ALLOWANCE)[A-Z0-9_]*)\s*:")


def sim_budget_items(src):
    return [("const", m.group(1)) for m in SIM_BUDGET_CONST.finditer(strip_rs_comments(src or ""))]


def cap_code_rule(tree, paths, out, rule="cap-raised", items=cap_items):
    base, head = defaultdict(list), defaultdict(list)
    for p in paths:
        for kind, name in items(tree.old(p)):
            base[name].append((p, kind))
        for kind, name in items(tree.new(p)):
            head[name].append((p, kind))
    for name, places in base.items():
        for p, kind in places:
            old = shape_rows(rust_item_lines(tree.old(p), kind, name))
            if not old:
                continue
            there = [x for x in head.get(name, []) if x[0] == p] or head.get(name, [])
            if not there:
                out.append(Finding(rule, p, old[0][2], f"{kind} {name}: {old[0][3]}", "(gone)"))
                continue
            hp, hk = there[0]
            compare_rows(rule, hp, old, shape_rows(rust_item_lines(tree.new(hp), hk, name)), out)


# CI's workflows (theseus-pw1q.18): a step's command (each `&&`/`;` part of a run, a uses' action, a command:) gone or
# changed, continue-on-error turned on, or an `if:` that is false. A step added, or an action's version, is no finding.
CI_FILE = re.compile(r"^\.github/workflows/[^/]+\.ya?ml$")


# What would give a stranger's pull request more than to be read and tried (issue 180).
CI_OPENS = (("pull_request_target", re.compile(r"\bpull_request_target\b")),
            ("secrets", re.compile(r"\bsecrets\s*(?:\.|\[|:)|\btoJSON\(\s*secrets", re.I)),
            ("write", re.compile(r"(?:^|[{,]\s*)[a-z-]+:\s*['\"]?(?:write|write-all)['\"]?\s*(?=$|[,}])")))


def ci_model(src):
    items, lines, flags = {}, src.split("\n"), Counter()
    i = 0
    while i < len(lines):
        raw = lines[i]
        s = "" if raw.strip().startswith("#") else re.sub(r"\s+#.*$", "", raw).strip()
        for name, opens in CI_OPENS:
            flags[name] += len(opens.findall(s))
        m = re.match(r"(?:-\s*)?(run|uses|command|continue-on-error|if):\s*(.*)$", s)
        i += 1
        if not m:
            continue
        key, val, line = m.group(1), m.group(2).strip(), i
        if key == "continue-on-error":
            flags["continue-on-error"] += val == "true"
            continue
        if key == "if":
            flags["if: false"] += bool(re.fullmatch(r"(?:\$\{\{\s*)?false(?:\s*\}\})?", val))
            continue
        if key == "run" and val in ("|", ">", "|-", ">-", "|+", ">+"):
            ind, block = indent_of(raw), []
            while i < len(lines) and (not lines[i].strip() or indent_of(lines[i]) > ind):
                block.append(lines[i].strip())
                i += 1
            val = "\n".join(block)
        if key == "uses":
            items.setdefault(f"uses {val.split('@')[0]}", line)
        elif key == "command":
            items.setdefault(f"command {' '.join(val.split())}", line)
        else:
            for part in re.split(r"&&|;|\n", val):
                if part.strip():
                    items.setdefault(f"run {' '.join(part.split())}", line)
    return items, flags


def ci_rule(tree, path, out):
    old, new = tree.old(path), tree.new(path)
    if new is None:
        if old is not None:
            out.append(Finding("ci-loosened", path, 1, "(the workflow)", "(gone)"))
        return
    (a, fa), (b, fb) = ci_model(old or ""), ci_model(new)
    for flag, _ in CI_OPENS:
        if fb[flag] > fa[flag]:
            out.append(Finding("ci-loosened", path, 1, f"{fa[flag]} {flag}", f"{fb[flag]} {flag}"))
    if old is None:
        return
    for item, line in a.items():
        if item not in b:
            out.append(Finding("ci-loosened", path, line, item, "(gone or changed)"))
    for flag in ("continue-on-error", "if: false"):
        if fb[flag] > fa[flag]:
            out.append(Finding("ci-loosened", path, 1, f"{fa[flag]} {flag}", f"{fb[flag]} {flag}"))


def long_files_rule(tree, path, out):
    def entries(src):
        e = {}
        for n, raw in enumerate((src or "").split("\n"), 1):
            parts = raw.split(None, 2)
            if len(parts) >= 2 and not parts[0].startswith("#") and parts[1].isdigit():
                e[parts[0]] = (int(parts[1]), n)
        return e

    a, b = entries(tree.old(path)), entries(tree.new(path))
    for p, (c, line) in b.items():
        if p not in a:
            out.append(Finding("ceiling-raised", path, line, "(no entry)", f"{p} {c}"))
        elif c > a[p][0]:
            out.append(Finding("ceiling-raised", path, line, f"{p} {a[p][0]}", f"{p} {c}"))


def shape_sh_rule(tree, path, out):
    pick = lambda src: [(n, t) for n, t in enumerate((src or "").split("\n"), 1) if re.match(r"\s*limit=\d", t)]
    compare_rows("ceiling-raised", path, shape_rows(pick(tree.old(path))), shape_rows(pick(tree.new(path))), out)


def seconds(v):
    m = re.search(r"(\d+(?:\.\d+)?)\s*(ms|s|m|h)?", v or "")
    if not m:
        return None
    x = float(m.group(1))
    return x * {"ms": 0.001, "s": 1, "m": 60, "h": 3600, None: 1}[m.group(2)]


def nextest_rule(tree, path, out):
    old, new = tree.old(path), tree.new(path)
    if old is None:
        return

    def model(src):
        """Each profile's and override's settings: {name: {setting: (value, line)}}."""
        blocks, cur, counts = {}, "", Counter()
        for n, raw in enumerate((src or "").split("\n"), 1):
            s = raw.split("#")[0].strip()
            if s.startswith("[["):
                name = s.strip("[] ")
                counts[name] += 1
                cur = f"{name}#{counts[name]}"
                blocks[cur] = {"_line": n}
                continue
            if s.startswith("["):
                cur = s.strip("[] ")
                blocks.setdefault(cur, {"_line": n})
                continue
            m = re.match(r"([\w\-]+)\s*=\s*(.+)$", s)
            if not m:
                continue
            k, v = m.group(1), m.group(2)
            b = blocks.setdefault(cur, {"_line": n})
            if k == "slow-timeout":
                pm = re.search(r"period\s*=\s*\"([^\"]+)\"", v) or re.match(r"\"([^\"]+)\"", v)
                tm = re.search(r"terminate-after\s*=\s*(\d+)", v)
                b["slow-period"] = (seconds(pm.group(1)) if pm else None, n, v)
                b["terminate-after"] = (int(tm.group(1)) if tm else None, n, v)
            elif k == "retries":
                cm = re.search(r"count\s*=\s*(\d+)", v) or re.match(r"(\d+)", v)
                b["retries"] = (int(cm.group(1)) if cm else 0, n, v)
            elif k == "leak-timeout":
                lm = re.search(r"period\s*=\s*\"([^\"]+)\"", v) or re.match(r"\"([^\"]+)\"", v)
                b["leak-timeout"] = (seconds(lm.group(1)) if lm else None, n, v)
            elif k == "filter":
                b["filter"] = (v, n, v)
        # Overrides are keyed by their filter, so reordering them is no change.
        keyed = {}
        for name, b in blocks.items():
            if "#" in name and "filter" in b:
                keyed["override " + b["filter"][0]] = b
            else:
                keyed[name] = b
        return keyed

    a, b = model(old), model(new)
    for name, ob in a.items():
        ov = ob.get("terminate-after")
        nb = b.get(name, {})
        if ov is not None and ov[0] is not None and "terminate-after" not in nb:
            out.append(Finding("ceiling-raised", path, ov[1],
                               f"{name}: slow-timeout = {ov[2]}", "finite termination bound removed"))
    for name, nb in b.items():
        ob = a.get(name)
        if ob is None:
            if name.startswith("override "):
                out.append(Finding("ceiling-raised", path, nb["_line"], "(no override)", name))
            elif "retries" in nb:
                out.append(Finding("ceiling-raised", path, nb["retries"][1], "(none)", f"retries = {nb['retries'][2]}"))
            continue
        for k in ("retries", "slow-period", "leak-timeout", "terminate-after"):
            if k not in nb:
                if k == "terminate-after" and ob.get(k, (None,))[0] is not None and "slow-period" in nb:
                    pass
                continue
            nv, nl, ntext = nb[k]
            ov = ob.get(k, (0 if k == "retries" else None, None, "(none)"))
            if k == "terminate-after":
                if ov[0] is not None and (nv is None or nv > ov[0]):
                    out.append(Finding("ceiling-raised", path, nl, f"slow-timeout = {ov[2]}", f"slow-timeout = {ntext}"))
                continue
            if ov[0] is None or nv is None:
                continue
            if nv > ov[0]:
                out.append(Finding("ceiling-raised", path, nl, f"{k} = {ov[2]}", f"{k} = {ntext}"))


def clippy_toml_rule(tree, path, out):
    old, new = tree.old(path), tree.new(path)
    if old is None:
        return
    a, b = toml_entries(old), toml_entries(new or "")
    for k, (val, line) in a.items():
        if k not in b:
            out.append(Finding("allow-added", path, line, f"{k[1]} = {val}", "(gone)"))
            continue
        nv, nl = b[k]
        x, y = num(val), num(nv)
        if x is not None and y is not None and y > x:
            out.append(Finding("allow-added", path, nl, f"{k[1]} = {val}", f"{k[1]} = {nv}"))
        elif k[1].startswith("allow-") and val.strip() == "false" and nv.strip() == "true":
            out.append(Finding("allow-added", path, nl, f"{k[1]} = {val}", f"{k[1]} = {nv}"))
    for k, (nv, nl) in b.items():
        if k not in a and k[1].startswith("allow-") and nv.strip() == "true":
            out.append(Finding("allow-added", path, nl, "(none)", f"{k[1]} = {nv}"))


GATE_PHASE = re.compile(r"""^\s*(?:if .*; then\s+)?phase\s+("[^"]+"|'[^']+'|\S+)""")


def keel_rule(tree, path, out):
    old, new = tree.old(path), tree.new(path)
    if path == "scripts/gate.sh":
        # The keel's and the door's lines (theseus-pw1q.18: the door is the keel's), any change to them.
        pick = lambda s: [t.strip() for t in (s or "").split("\n") if re.search(r"keel|door", t, re.I)]
        a, b = pick(old), pick(new)
        if a and a != b:
            line = next((n for n, t in enumerate((new or "").split("\n"), 1)
                         if re.search(r"keel|door", t, re.I) and t.strip() not in a), 1)
            gone = [t for t in a if t not in b]
            out.append(Finding("keel-file", path, line, gone[0] if gone else "the keel step's lines",
                               next((t for t in b if t not in a), "(gone)")))
        # A phase of the gate gone (by its name): a check the gate no longer makes. A phase's command changed, or
        # one added, is no finding.
        names = lambda s: {m.group(1): n for n, t in enumerate((s or "").split("\n"), 1)
                           for m in [GATE_PHASE.match(t)] if m}
        before, after = names(old), names(new)
        for name, line in before.items():
            if name not in after:
                out.append(Finding("keel-file", path, line, f"phase {name}", "(gone)"))
        return
    if old is None and new is not None and path not in GUARD_ITSELF:
        # The sealed scorer's code and the exam set: a file added there is the owner's too (the runner and the relay
        # are born under this rule).
        out.append(Finding("keel-file", path, 1, "(none)", "(added)"))
        return
    if old is None or old == new:
        return
    if new is None:
        out.append(Finding("keel-file", path, 1, "(the guard's file)", "(gone)"))
        return
    ol, nl = old.split("\n"), new.split("\n")
    line = next((i + 1 for i, (x, y) in enumerate(zip(ol, nl)) if x != y), min(len(ol), len(nl)) + 1)
    out.append(Finding("keel-file", path, line, ol[line - 1] if line <= len(ol) else "(end)",
                       nl[line - 1] if line <= len(nl) else "(end)"))


def locked_flow_path(path):
    return path.startswith(LOCKED_FLOW_PREFIXES)


def locked_flow_rule(tree, path, out):
    """A golden of the locked DM task flow edited or removed. One added has no base text to change, so it is no finding."""
    old, new = tree.old(path), tree.new(path)
    if old is None or old == new:
        return
    if new is None:
        out.append(Finding("locked-flow", path, 1, "(the locked golden)", "(gone)"))
        return
    ol, nl = old.split("\n"), new.split("\n")
    line = next((i + 1 for i, (x, y) in enumerate(zip(ol, nl)) if x != y), min(len(ol), len(nl)) + 1)
    out.append(Finding("locked-flow", path, line, ol[line - 1] if line <= len(ol) else "(end)",
                       nl[line - 1] if line <= len(nl) else "(end)"))


def judge(tree, paths):
    out = []
    cap_code_rule(tree, [p for p in paths if p.endswith(".rs")], out)
    cap_code_rule(tree, [p for p in paths if p.startswith("crates/theseus-sim/src/") and p.endswith(".rs")
                         and not TEST_FILE.search(p) and "/tests/" not in p], out, "budget-raised", sim_budget_items)
    cap_python(tree, [p for p in paths if p.startswith("bench/") and p.endswith(".py")
                      and not os.path.basename(p).startswith("test_")], out)
    for p in paths:
        if p.endswith("Cargo.toml"):
            lints_rule(tree, p, out)
        if p in BUDGETS or p == "scripts/gate.sh":
            budget_rule(tree, p, out)
        if p.startswith("bench/") and p.endswith(".toml"):
            cap_toml(tree, p, out, commented=False)
        if p == "crates/theseus-core/config/theseus.example.toml":
            cap_toml(tree, p, out, commented=True)
        if p == "scripts/long-files.txt":
            long_files_rule(tree, p, out)
        if p == "scripts/shape.sh":
            shape_sh_rule(tree, p, out)
        if p == ".config/nextest.toml":
            nextest_rule(tree, p, out)
        if p == "clippy.toml":
            clippy_toml_rule(tree, p, out)
        if CI_FILE.match(p):
            ci_rule(tree, p, out)
        if p in KEEL_FILES or p.startswith(KEEL_PREFIXES) or p == "scripts/gate.sh":
            keel_rule(tree, p, out)
        if locked_flow_path(p):
            locked_flow_rule(tree, p, out)
        if p in OWNER_REACH:
            owner_reach_rule(tree, p, out)
    return out


# ---------------------------------------------------------------- the acks

ACK = re.compile(r"^\s*(?P<rule>[\w-]+)\s+(?P<paths>.+?)\s+(?:—|--|-)\s+(?P<why>\S.*)$")


class Signers:
    """The base's scripts/keel-signers: GPG fingerprints and ssh keys, each with its class (`routine` or `signer`)."""

    def __init__(self, src):
        self.gpg, self.ssh, self.placeholder = {}, [], False
        for n, raw in enumerate((src or "").split("\n"), 1):
            words = raw.split("#")[0].split()
            if not words:
                continue
            if len(words) == 1:
                words = ["signer", "gpg", words[0]]
            cls, kind, key = (words + ["", ""])[0], (words + ["", ""])[1], words[2:]
            cls = "signer" if cls == "owner" else cls
            if cls not in ("routine", "signer") or kind not in ("gpg", "ssh", "none"):
                raise GuardError(f"{SIGNERS}:{n} at the base is not `<routine|signer> <gpg|ssh|none> <key>`: {raw!r}")
            if kind == "none":
                if cls != "signer":
                    raise GuardError(f"{SIGNERS}:{n} at the base: only a signer's place may be held empty: {raw!r}")
                self.placeholder = True
            elif kind == "gpg" and len(key) == 1:
                self.gpg[key[0].upper()] = cls
            elif kind == "ssh" and len(key) >= 2:
                self.ssh.append((cls, key[0], key[1]))
            else:
                raise GuardError(f"{SIGNERS}:{n} at the base names no key: {raw!r}")
        if self.placeholder and self.signer_key():
            raise GuardError(f"{SIGNERS} at the base holds both `signer none` and a signer's key: delete `signer none`")

    def __bool__(self):
        return bool(self.gpg or self.ssh or self.placeholder)

    def signer_key(self):
        return "signer" in self.gpg.values() or any(c == "signer" for c, _, _ in self.ssh)


def signers(tree):
    return Signers(tree.old(SIGNERS))


def ssh_class(repo, sha, keys):
    """The class of the listed ssh key that signed `sha`, verified against the list's own keys alone, or None."""
    if not keys.ssh:
        return None
    fd, allowed = tempfile.mkstemp(prefix="keel-signers-")
    try:
        with os.fdopen(fd, "w") as f:
            for cls, typ, key in keys.ssh:
                f.write(f"keel-{cls} {typ} {key}\n")
        out = git(repo, "-c", f"gpg.ssh.allowedSignersFile={allowed}", "log", "-1", "--format=%G?%x00%GS", sha,
                  check=False) or ""
    finally:
        os.unlink(allowed)
    mark, _, who = out.strip("\n").partition("\0")
    return who[len("keel-"):] if mark == "G" and who.startswith("keel-") else None


# A signature's kind, from the armour in the commit's gpgsig header (theseus-pw1q.18). A GPG one is matched by its
# fingerprint against the list's gpg keys; an ssh one is verified against the list's ssh keys only, never whatever
# gpg.ssh.allowedSignersFile the machine names (issue 15); an x509 one is never taken.
SIG_KINDS = {"PGP SIGNATURE": "gpg", "SSH SIGNATURE": "ssh", "SIGNED MESSAGE": "x509"}


def signature_kind(repo, sha):
    head = (git(repo, "cat-file", "commit", sha, check=False) or "").split("\n\n", 1)[0]
    m = re.search(r"^gpgsig(?:-sha256)? -----BEGIN ([A-Z0-9 ]+)-----", head, re.M)
    return SIG_KINDS.get(m.group(1), m.group(1).lower()) if m else None


def ack_fault(m):
    """What makes a well-formed ack line name nothing: a rule that is not one, or a path with a space in it."""
    if m.group("rule") not in RULES:
        return f"`{m.group('rule')}` is not a rule (the rules: {', '.join(RULES)})"
    spaced = next((p.strip() for p in m.group("paths").split(",") if re.search(r"\s", p.strip())), None)
    return spaced and f"a path holds a space: `{spaced}` (paths are comma-separated)"


def acks(repo, base, head_commit, keys):
    """[(rule, [path globs], sha)] from the range's commits whose signature a listed key made."""
    found, refused = [], []
    # One commit at a time, by the ids rev-list prints: a message is the branch's text, and read as one stream cut at
    # 0x1e, a 0x1e in a Keel: trailer began a record of its own whose "commit" was `:/<regex>`, which git resolves to
    # any signed commit on main: the forging commit's whole message was then read as that commit's acks.
    for sha in git(repo, "rev-list", f"{base}..{head_commit}").split():
        rec = git(repo, "log", "-1", "--format=%(trailers:key=Keel,valueonly,unfold)%x00%B", sha)
        trailers, _, body = rec.partition("\0")
        lines = [x for x in trailers.split("\n") if x.strip()]
        # A Keel: line above the message's last paragraph is no trailer: git never reads it (94eb8a7d's was one).
        for x in re.findall(r"(?m)^Keel:[ \t]*(\S.*?)\s*$", body):
            if not any(t.strip().startswith(x) for t in lines):
                fault = ACK.match(x) and ack_fault(ACK.match(x))
                refused.append((sha, x, "not a trailer: git reads trailers from the message's last paragraph only "
                                        "(put the Keel: lines beside Co-Authored-By, with no blank line between)"
                                        + (f"; and {fault}" if fault else "")))
        if not lines:
            continue
        verdict = git(repo, "log", "-1", "--format=%G?%x00%GF%x00%GP", sha, check=False) or "N\0\0"
        mark, fpr, primary = (verdict.strip("\n").split("\0") + ["", ""])[:3]
        kind = signature_kind(repo, sha)
        cls = None
        if kind == "gpg" and mark in ("G", "U"):
            cls = keys.gpg.get(fpr.upper()) or keys.gpg.get(primary.upper())
        elif kind == "ssh":
            cls = ssh_class(repo, sha, keys)
        for x in lines:
            if any(ord(c) < 0x20 or ord(c) == 0x7f for c in x):
                # A carriage return draws what follows over the line's start: the ack shown is not the ack signed.
                refused.append((sha, x.encode("unicode_escape").decode(), "it holds a control character, so what a "
                                "terminal shows is not what was signed: write the ack again without it"))
                continue
            m = ACK.match(x)
            if not m:
                refused.append((sha, x, "not of the form `<rule> <path>[, <path>…] — <why>`"))
                continue
            if m.group("rule") in BEFORE_174:
                continue
            if cls is None and kind not in (None, "gpg"):
                refused.append((sha, x, f"an {kind} signature by a key {SIGNERS} does not list as ssh at the base"))
                continue
            if cls is None:
                why = "unsigned" if mark == "N" else (
                    f"signed by {fpr or 'an unknown key'}, not a key in {SIGNERS} at the base" if mark in ("G", "U")
                    else f"its signature does not verify (%G? is {mark})")
                refused.append((sha, x, why))
                continue
            if ack_fault(m):
                refused.append((sha, x, ack_fault(m)))
                continue
            if cls != "signer":
                refused.append((sha, x, f"signed by {fpr or 'a key'}, which {SIGNERS} does not list as a signer's"))
                continue
            paths = [p.strip() for p in m.group("paths").split(",") if p.strip()]
            found.append((m.group("rule"), paths, sha))
    return found, refused


# The variable the self loop's join sets on main's gate on its merge, naming the head the owner pressed yes to.
PRESSED = "THESEUS_KEEL_PRESSED"


def pressed_head(repo, base, head_commit):
    """(sha, None) when THESEUS_KEEL_PRESSED names the second parent of HEAD, a merge whose first parent is the range's
    base; (None, why) when it is set and counts for nothing; (None, None) when it is not set."""
    name = os.environ.get(PRESSED, "").strip()
    if not name:
        return None, None
    sha = rev(repo, name)
    if sha is None:
        return None, f"{PRESSED} names no commit: {name!r}"
    parents = git(repo, "rev-list", "--parents", "-n", "1", head_commit).split()[1:]
    if len(parents) != 2 or parents[0] != base:
        return None, "the range is not a merge onto its base, and a press counts only for the merge of its own head"
    if parents[1] != sha:
        return None, (f"the merge's second parent is {parents[1][:10]}, not the pressed {sha[:10]}: a press counts for "
                      "its own head alone")
    return sha, None


def signature_alone(f):
    """Whether only a signature passes `f`."""
    if f.path == "scripts/gate.sh":
        return f.rule == "keel-file"
    return any(f.path == p or (p.endswith("/") and f.path.startswith(p)) for p in SIGNATURE_ALONE)


def press_acks(f, sha, tree):
    """Whether the owner's press for `sha` acknowledges `f`: a press may, and the file is at the head exactly as the
    pressed head had it, so what he was shown is what is judged."""
    return not signature_alone(f) and tree.blob(f"{sha}:{f.path}") == tree.new(f.path)


def acked(f, ack_list, tree):
    for rule, paths, sha in ack_list:
        if rule != f.rule or not any(fnmatch.fnmatchcase(f.path, p) for p in paths):
            continue
        # Include untracked working-tree additions, which git diff alone omits.
        if tree.blob(f"{sha}:{f.path}") != tree.new(f.path):
            continue
        refs = [sha, tree.head] if tree.head else [sha]
        # `:(literal)`: a name that starts with `:` is pathspec magic to git, and a glob in one matches other files.
        if not git(tree.repo, "diff", "--raw", "--no-ext-diff", "--no-textconv",
                   "--no-renames", *refs, "--", f":(literal){f.path}").strip():
            return True
    return False


def main(argv=None):
    ap = argparse.ArgumentParser(description="The keel guard: guarded files and limits changed in a range, and its changed tests by name.")
    ap.add_argument("--repo", default=".")
    ap.add_argument("--base", default=os.environ.get("THESEUS_KEEL_BASE") or None)
    ap.add_argument("--head", default=None, help="a commit to judge; the working tree when left out")
    ap.add_argument("--quiet", action="store_true", help="print findings only")
    args = ap.parse_args(argv)
    began = time.monotonic()
    try:
        repo = git(args.repo, "rev-parse", "--show-toplevel").strip()
        base, head, head_commit, how = resolve_range(repo, args.base, args.head)
        tree = Tree(repo, base, head)
        try:
            paths = tree.changed()
            findings = judge(tree, paths)
            tests = tests_named(tree, paths)
            keys = signers(tree)
            ack_list, refused = acks(repo, base, head_commit, keys)
            press, press_refused = pressed_head(repo, base, head_commit)
            passed = [f for f in findings if acked(f, ack_list, tree)]
            pressed = [f for f in findings if f not in passed and press and press_acks(f, press, tree)]
            open_ = [f for f in findings if f not in passed and f not in pressed]
            signed = [p for p in paths if any(acked(Finding(rule, p, 1, "", ""), [(rule, globs, sha)], tree)
                                              for rule, globs, sha in ack_list)]
        finally:
            tree.close()
    except GuardError as e:
        print(f"keel: the guard could not run: {e}", file=sys.stderr)
        return 2
    took = time.monotonic() - began
    for what, path, line, name in tests:
        print(f"keel: test: {path}:{line}: {what}: {name}")
    print(f"keel: tests named: {len(tests)}")
    for f in passed:
        print(f"keel: acked: {f}")
    for path in signed:
        print(f"keel: signed: {path}")
    for f in pressed:
        print(f"keel: acked by the owner's press on the publish card for {press[:10]}: {f}")
    if press_refused:
        print(f"keel: the owner's press was not counted: {press_refused}")
    for sha, line, why in refused:
        print(f"keel: refused the ack `Keel: {shown(line)}` on {sha[:10]}: {shown(why)}")
    if not open_:
        if not args.quiet:
            print(f"keel: ok ({how}, {base[:10]}; {len(paths)} files changed, {len(passed)} findings acked, "
                  f"{len(pressed)} by the owner's press, {took:.1f} s)")
        return 0
    print(f"keel: {len(open_)} changes of a guarded file, a budget or a ceiling ({how}, {base[:10]}):")
    for f in open_:
        print(f"  {f}")
    for path in sorted({f.path for f in open_ if signature_alone(f)}):
        print(f"keel: only a signature: {path}")
    groups = defaultdict(list)
    for f in open_:
        if f.path not in groups[f.rule]:
            groups[f.rule].append(f.path)
    print("keel: each passes only with a signer's yes: a commit in the range, signed by a signer's key in "
          f"{SIGNERS} (at the base), whose message carries these trailers, each with its reason:")
    for rule in RULES:
        if rule in groups:
            print(f"  Keel: {rule} {', '.join(groups[rule])} — <why>")
    if not keys:
        print(f"keel: {SIGNERS} lists no key at the base, so no ack can pass yet")
    elif not keys.signer_key():
        print(f"keel: {SIGNERS} at the base holds a signer's place with no key yet (`signer none`), so no finding can "
              "pass until a key is listed")
    return 1


if __name__ == "__main__":
    sys.exit(main())

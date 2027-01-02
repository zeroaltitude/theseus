# Landing: from a commit to the running program

Finished work on Theseus himself goes live by one tool, `work.land`. The turn that did the work calls it. It merges the commit
with main, tests the merge once, pushes main, installs the new build, and goes back by itself when that build is not healthy.

The owner's word is the authority for all of it. Nobody is asked and there is no card. His word is his request, his yes to what
Theseus proposed, a project that he gave him, or his standing wish that Theseus [improves himself](improve.md).

Code: `crates/theseus-core/src/landing/`. The push is in `crates/theseus-core/src/owner_proof/door.rs`.

## The call

`work.land { title, review, dir?, agreed? }`

| Field | What it holds |
|---|---|
| `title` | the change in one plain line, 120 characters at most. It is public |
| `review` | who reviewed it, or why it needs no review, in one line. The owner reads it |
| `dir` | the worktree whose checked-out commit lands. Without it, the working directory |
| `agreed` | only after a finding that something may be private: the id of the question the owner answered with yes |

The call is refused, with the reason, when:

- the turn is not shown to be the work of the owner's word (`his_word` in `tool.rs`). The record is followed from the turn to his own
  message, through each task between, or to the project he gave. A guest's turn, a routine, an agent's process and a connected client
  are not his;
- it is no request of his own, and something that the work read is marked as steering it ([improve.md](improve.md#words-of-others)).
  This is asked once more before the push;
- the worktree holds changes that are not committed;
- the landing clone has no `user.signingkey`;
- the same commit is landing already.

Otherwise it answers at once, and the landing goes on behind the turn. Its end comes back to the caller as a wake.

## The steps

Landings are merged one at a time. The book (`book.rs`) is written before each step that must not be done twice.

1. **The lock** (`lock.rs`). One directory on disk. Whoever lands by hand takes the same one.
2. **The merge** (`git.rs`). Main is fetched, and no other branch. The commit is merged into it in one fresh tree. The lines are
   counted into `STATS.md` with main's own `scripts/stats.py`.
3. **What becomes public** (`public.rs`). The title, the messages, the paths and every added line are read.
4. **The signature, then main's gate** (`gate.rs`) on that signed merge, whole. What runs is main's copy of `scripts/gate.sh`,
   never the branch's. Beside it goes the release build of the same commit (`ahead.rs`), in a tree of its own and at the lowest
   weight. A gate that is not green throws it away.
5. **The door** (`owner_proof/door.rs`). Main's guard reads that merge, then main is pushed, never by force.
6. **The install** (`install/`), when `[landing] install` is true. Several landings that wait share one install.

When main moved meanwhile, it starts again at step 2, up to three times in one pass, and again in the next pass.

## What each part protects from

The figures are from the maintainer's own install, over the seven weeks before this code was written: 41 landings and 36 installs.

| Part | What it protects from | What happened |
|---|---|---|
| The gate on the merge | a red main | 14 merges were red. Main stayed clean each time |
| Merging again | a good branch lost because a neighbour landed first | 4 of 41 needed a second try |
| Failed tests once more, alone | a good branch stopped by a flaky test | 2 landings went in by it |
| The lock | two landings at once | landings by hand and by Theseus fell on the same days |
| One fresh tree | leftovers of an earlier try | it is deleted and made again each time |
| Git that runs nothing the tree names (`tree_git.rs`) | a branch that starts a program through git's own settings | never seen; the check is cheap |
| The door and the signature | a guarded change that nobody allowed | see below |
| The look at what becomes public | a secret or a private matter on a public main | two findings on one day, both false alarms |
| The install that goes back | a Theseus that does not start any more | 1 of 36 went back by itself. 5 stopped before anything changed |

**The release build beside the gate** is used only when main holds the very commit it was built of. If it fails there, it is made
once more after the push. The build directory stays for the next landing while its disk has 150 GB free. The tree is fresh each
time, so every crate of ours is compiled again, and only the packages from outside are not.

**Tests run again.** When the gate is red only in its suite, with at most ten failed tests, those tests run once more, one at a
time. If all pass, the merge counts as green and the row names them. If the merge changes `Cargo.lock`, `deny.toml` or
`scripts/gate.sh`, the whole gate runs once more, because its last checks had not run.

**A lock whose owner is gone** is free at once when a Theseus held it. Anybody else's lock stands until the last line of its
`owner` file begins with `done:`.

## What becomes public

Main is public, and it keeps every commit, also the lines that a later commit takes out. So every commit is read.

- **The values of the vault.** One that is found stops the landing. Take it out of every commit, and change that secret.
- **One question to Jev** (`private.v1`): does this tell strangers something private about a person or an organization? A yes stops
  the landing and says where. If it is harmless, the caller asks the owner with `owner_ask`. That question names the commit and
  has the answer "Publish it". After his yes the same commit lands with `agreed`. All of it is judged before he is asked, and every
  finding is named, because his yes lets the whole commit go.
- **"Not sure" stops nothing, and he is told.** The line that says it is live names where, never the words, and that he can have it taken
  out again. Main's history keeps what was pushed.
- **A file that is no text** (a picture, a database) cannot be read by Jev. It goes as well, and the same line names it. The vault's values
  are looked for in it too, as far as they stand in it uncompressed.
- **How often Jev is wrong.** Measured on invented cases with Jev 1.16: 49 of 52 private texts were found, 2 were "not sure" and
  1 was let through. Of 54 harmless ones none was called private. So it is a second look, and not a wall.
- **Jev does not answer:** the landing waits and asks again each minute. With Jev turned off or without a key it stops and says so.
- **Names** are the gate's to find (`scripts/scrub-added.sh`).

## Guarded files

Main's own `scripts/keel-guard.py` names the guarded files that a change touches
([development.md](../development.md#the-keel)).

- **The owner's request counts as his word on them.** A project he gave and his standing wish do not. `owner_proof/press.rs` reads it from the record again before the gate runs.
  It counts for that one commit, and for a file only as that commit has it. The line he gets names each such file.
- **Where he was asked first, his yes is to what he was told.** A landing stops as a question where something its work read may steer it,
  and where a guarded file in it is not covered by his word. The daemon puts that question to him itself, in its own words and with the
  files by name: what a model was told counts for nothing. One question stands for a piece of work, by its title or its commit: nothing
  new is asked while the guarded files are as he was told, a changed one is asked about in the older message's place, and five a day are the
  most. Past them he is asked only about what he himself called for, where he has said so since the last question about that work, and
  whoever called reads that he is not. As the work lands, a file is covered if that question
  named it (the work's own question; another work's with a file of it only where it has none), it is the same still, and he has answered between the question and the call, with a message or with "Land it" to an
  `owner_ask` that names the file (`landing_word` in `pass.rs`). Else he is asked once more. What else came with later commits lands.
  Work he asked for himself, with no such question, is covered by his request as above.
- **The clone's key must be on main's list of signers** (`scripts/keel-signers`, `signers.rs`). Owning an install does not make
  somebody a signer of the project it pushes to. If you keep a project of your own from this code, put your key on your list, in one
  commit on your own main. A main with no list asks no such question.
- **A few files pass by his signature alone**: who may sign, the guard, and the code of the proof and of the door. They are
  `SIGNATURE_ALONE` in the guard, and [owner-proof.md](owner-proof.md) says why. Without the signature the landing stops.
- **The door asks once more.** It runs main's guard over the very merge it pushes, whatever the gate said. A main without a guard takes
  nothing. An unsigned merge never goes.

- **An install asks too.** It brings all of main since the program that serves, also what somebody pushed by hand. So the guard of the
  program that serves reads that whole range first (`unsigned` in `pass.rs`). A guarded change in it with neither a signature nor a landing that passed
  it stops the install, and the owner is told. He signs for it on main, or installs it by hand. The same where the range cannot be
  read, as when the clone does not know the commit that serves.

## The install

Root's directory, the helper and the way back are in [root-install.md](../root-install.md). In short:

1. The merge is built as a release, and its four programs are staged.
2. The helper copies them into `/usr/local/lib/theseus/<commit8>/`.
3. The service's start command is pointed at them, and systemd is asked whether it will run exactly that.
4. The service restarts. The new daemon gives its word once it is healthy.
5. Without that word within four minutes, the old start command comes back and the service restarts onto the build before.

Where the service does not run a build that the helper put in, nothing is installed. The change is on main, and you install it by
hand ([setup.md](../setup.md)).

## What stops it, and who hears it

| How it ends | Who hears it |
|---|---|
| The new program serves | the owner, in one line: `✅ Live: …`, with the review, the guarded files and what nobody could say of it (above). The caller too |
| It is on main and does not run | the owner: `⚠️ On main, not live: …`, with the reason. The caller too |
| The same two, called for in his own DM | live: the line alone, no turn, and the conversation has it on record. Not live: the caller's turn alone, which tells him with what comes next |
| It conflicts, the gate is red, the guard says no, or something may be private | the caller, who mends it and lands again. Main is as it was |
| The same, and the caller's task has ended | the owner, since nobody else is there to hear it |

The status lists what landed today, what is finished and not live, and why one waits: all work is paused, somebody holds the lock,
or Jev has not answered. One that waits, or cannot go on, holds no other back.
One that cannot even be looked at for an hour, as when the remote does not answer, is over, and its caller hears why. Logs are under `self/gates/` in the state directory; a red
gate's message names its log. Each landing on main is a row in the ledger, and so is each step of an install (`self.root_install`).

## How to call it off

- Cancel the wake that the call set (`wake_cancel`), or cancel or stop the task that called. This works until main is pushed.
- "Pause everything" holds landings that have not begun to merge. They begin when you let work go on.
- After the push there is nothing to call off. To take a change back, make a `git revert` of its merge and land that.

## Settings

```toml
[landing]
repo = "~/theseus-landing"           # a clone that nobody works in. Without it there is no work.land
remote = "origin"                    # the remote whose main is read and pushed
install = true                       # install what landed; false by default
lock = "~/.theseus/self/join.lock"   # the lock on main; whoever lands by hand takes the same one
improve = true                       # Theseus mends himself, too (improve.md)
improve_day_usd = 30.0               # for at most that much a day
min_free_gb = 40                     # free space that builds leave on the disk of [judge] build_root
```

They are read at the start. The section is sensitive: a change that Theseus proposes needs the owner's second proof, and turning
`install` on needs a fresh code.

**From the old `[self]` section:**

| Old | New |
|---|---|
| `[self] repo`, `remote` | `[landing] repo`, `remote` |
| `[self] install = "auto"` | `[landing] install = true` |
| `[self] install = "ask"` or `"off"` | leave `install` out. There is no card any more |
| `[self] join_lock` | `[landing] lock` |
| `[self] min_free_gb` | `[landing] min_free_gb` |
| everything else in `[self]`, and `[self_issues]`, `[self_fix]`, `[contribute]` | nothing. Remove it |

An old file still loads. Each old section is ignored with one line of warning, and none of its values carry over. So without a
`[landing]` section nothing lands.

## Setting it up, once

1. Make a clone of the project that nobody works in. Its remote has one address, for reading and for pushing.
2. In the clone, set `user.name`, `user.email` and `user.signingkey`. The daemon's account must be able to sign with that key and to
   push main.
3. Put the key on `scripts/keel-signers`, in one commit on main, if guarded files are to land by request.
4. Write `[landing]` and restart.
5. For `install = true`, the administrator sets up the helper once: [root-install.md](../root-install.md).

## In the morning note

One line (`day.rs`): what went live since yesterday, the hours from `work.land` to live, the dollars for each piece, and what is
open and why. It comes from the book and from what the tasks spent, and no model is asked. With nothing to say there is no line. A
piece that a conversation landed has no dollars, because its spend is not that piece's alone.

## After a stop

A stop loses nothing. The next start reads the book and goes on.

- **Before the push:** the merge and the gate are made again from the start.
- **During the push:** the merge was written down first. If main holds it, the landing goes on from there. If not, it is tried again.
- **During a release build,** beside the gate or after it: it is built again.
- **During the restart:** a unit of its own waits for the new daemon and goes back without it. If nothing is heard for 15
  minutes, the owner is told that the change is on main and not live.
- **While a new program is on trial, the owner is not told that anything it holds is live.** It may yet go back.
- **A reboot during that trial** has no way back: the unit that waits is gone. If the new program does not start then, somebody has to
  point the service at the build before by hand ([root-install.md](../root-install.md)).
- **A build that went back is not tried again.** Mend it and land the mend; that install holds both.
- **A lock left by somebody else** has to be released by hand: add a last line `done:` to its `owner` file, once you are sure that
  nobody is landing.

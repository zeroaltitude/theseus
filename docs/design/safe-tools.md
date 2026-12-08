# Default safe tools for common looks (issue 72, the owner's amendment to #230, 2026-12-05)

The owner, 2026-12-05: "I don't think it's possible to actually close all holes in shell tricks. Shouldn't we instead
focus on offering tools to replace common shell commands to improve both the performance and manageability of usual
tool calls?" and, amending the build: "adds default safe tools for common use cases".

**The evidence** is the ledger's 155 approval asks since 2026-09-26: 52 were `proc.run`, about 24 of them plain reads,
listings and counts, 15 cargo or gate runs, a few git, its own command line or `sleep`, and 2 daemon lookups; at least 19
asked only because the session was tightened. A shell line is the wrong way to look at a file, a repository, a process or
the machine: it costs a process and a card, and no rule about its words can be complete. A tool is typed, fast, bounded,
and never asks to run a program.

## What a safe tool is here

Every tool in this note is class `read`, and:

- **It is in the default loaded set**, not behind `tools.find`: its family is `files` or `commands`, which
  `[tools.defer] always_loaded` loads in every place, and its wire name is in `first_request::ALWAYS_LOADED` with the
  evidence that put it there (a test fails a loaded tool that is not named, and a name nothing loads).
- **It follows its family's place rules.** The file and git tools (`fs.stat`, `git.status`, `git.show`) are offered in a
  shared place only under `[places] public_paths`, as `fs.read` and `git.log` are, and the gate judges the paths they name
  as it judges those. The tools that map the machine (`proc.list`, `host.info`) keep `look.*`'s wall: the owner's own turn
  in a private place only they write in.
- **It is bounded, and says where it stopped.** A cap is a number in the tool and a sentence in its answer ("at least",
  "the first 200 of 313"), never a smaller number given as if it were the whole.
- **Every string it shows is cleaned and cut.** Text that came from the machine (a name, a path, a command line, a
  journal line) has its control characters turned to spaces, so it cannot add a line or move a cursor, and is cut through
  the call's cutter, which never falls inside a value the scrubber knows; the runtime masks every known secret value at
  every exit as for any tool.
- **It never shows a process's environment.** `proc.list` reads `stat` and `cmdline` of a process and no other file of
  it; a test holds the sources to that.

## What they cost, and what that moved (measured 2026-12-05)

The six tools in the default loaded set (`fs.stat`, `git.status`, `git.show`, `proc.list`, `host.info`, `time.wait`) and
`proc.run`'s pointer to them add **1,369 tokens** to every first request of the owner's cli, a DM, a task and a headless run
(`tests_tasks_wake`'s pinned figures: a DM's person turn 10,668 to 12,037, the cli's 8,051 to 9,420; a daemon started from a
file registers `proc.list` and `host.info` too, which that rig does not, and the deferred looks). By the bytes of their definitions the
file and git tools are `fs.stat` 696, `git.status` 770, `git.show` 1,065 and `time.wait` 505, each about the size of the tool
it sits beside (`fs.edit` 768, `git.diff` 989, `job.wait` 525). A shared place is offered the three file and git tools only.

That is inside the first-request budgets read as guidelines (the budget and the 4,000 of headroom the owner gave on 2026-11-22),
and `every_kind_of_place_is_within_its_budget` passes. A daemon started from a file, as the owner's is, with his shape, reads a
cli 9,910 tokens (budget 9,500), a DM 15,817 (15,000), a shared channel 12,468 (9,700) and a headless run 11,171 (10,100).

It was not inside the **tool-loading budgets** (`first_request::TOOLS_*`, which learned families are held to,
`tools_defer/fit.rs`), and three things moved:

- **The cli and a task had no room left for a learned family.** Their request was about 9,430 tokens against a tool-loading
  budget of 8,000, so even `projects` (153 tokens) was demoted, one search away. Two `tests_defer` tests that promote a learned
  family did it in the DM, which had room, until the budgets were raised (below).
- **The owner's DM, with his personas, read 15,337 tokens** (budget 15,000), and its learned `aws` family (1,194 tokens) was
  demoted. Without the personas the DM read 13,197 and `aws` fitted, which is how `tests_trim_tokens` kept its case until the
  budgets were raised (below).
- **The look family's tripwire** (`tests_look`: a family loaded by default only if it costs under 400 tokens, its cost bounded
  above) read 1,350; `look.theseus`'s two parts brought it to 1,523, so the bound is 1,550. **That is a ceiling raised, and
  the owner said yes to it: "Option 1, all yes here", 2026-12-05 17:00 MST.** The keel guard does not see a range literal, so
  that yes, and this line, are the record (there is no `Keel:` trailer for it). **Raised again, 1,550 to 1,800, with the owner's
  yes of 2026-12-08 08:48 MST ("A: yes")**: `look.work`'s new filters (digest, task search, `since`, `ended`, `all`, `id`,
  routine `runs`; data-gap lane 3, issue 86) measured the family at 1,654, and the rule is the figure and a tenth over, to the
  hundred. The family stays deferred (it adds 0 to every first request; `first_request.rs`'s budgets are untouched), and the
  keel guard does not see the literal, so this line is the record. **Raised a third time, 1,800 to 2,100, with the owner's yes
  of 2026-12-08 12:49 MST**: `look.theseus`'s `ledger` and `spend` parts (data-gap lane 4, issue 86), with lanes 2 and 3,
  measured the family at about 1,869 (the merged tree: 1,879), and the rule is the figure and a tenth over, to the hundred.
  Still deferred; the first requests' budgets are untouched.

**Decided (issue 77, line 4; the owner's "a) yes" of 2026-12-06 00:29):** the tool-loading budgets are raised by what the
tools cost and a tenth over, to the nearest hundred, which is the rule the first request's own budgets follow
(`first_request.rs`: today's figure and a tenth over). The tools cost 1,369 tokens (a shared channel's three, about 850), and
a tenth over is 1,506 (935), so 1,500 (900): `TOOLS_CLI_TASK_TOKENS` 8,000 to 9,500, `TOOLS_DM_TOKENS` 15,000 to 16,500,
`TOOLS_CHANNEL_TOKENS` 8,900 to 9,800 and `TOOLS_HEADLESS_TOKENS` 8,600 to 10,100. It gives back the room each place had before
the tools, and no more: a learned family of 153 tokens (`projects`) fits the cli and a task again, the owner's DM keeps its
learned `aws` (1,194 tokens) with his personas, and the owner's cli still demotes `aws`. The two `tests_defer` tests and the
case in `tests_trim_tokens` are back in the cli and the owner shape, as they were before the tools; four tests in
`tools_defer/want.rs` that read the cli's budget as 8,000 are scaled to the figure it has now (`scaled`).

## `fs.stat` (`theseus-tools/src/fs_stat.rs`, `sys.rs`)

`fs.stat` takes `path`, or `paths` (at most 20), and answers each in a block: the path as resolved, then

- **a file**: its kind and size (with the bytes beyond a kilobyte), and for text its lines, counted as an editor counts
  them through `Limits::line_bytes` (16 MiB, the whole of what `fs.read` reads) and, for the call, `call_bytes` (64 MiB).
  A NUL in the first 8 KiB makes it binary, as `fs.read` takes it, and it is given no line count. A count that stopped
  early says "at least N lines (counted the first X of the file)"; one whose budget was spent on earlier files says so;
- **a directory**: its entries (every file, directory and link under it, hidden and ignored ones too, links never
  followed), those directly inside it, and the bytes of its regular files, by a walk that stops at 50,000 entries or 3 s
  and says which. What is under the gate's floor is not entered and is counted as left out;
- **its modified time** in UTC with its age, its mode, and, when the path as named is a link, where it points;
- **the free and total space** of its filesystem (`statvfs`; "free" is what a user who is not root can still use), asked
  on a probe of its own that is given two seconds: `statvfs` of a stale network mount blocks for good, so a probe that did not
  answer is said in this place ("filesystem: space not read: it did not answer in time"), and keeps its place until its thread
  returns: at most 64 probes are alive in the daemon at once (`sys::LIVE_MAX`, taken atomically before a thread starts), whoever
  asks and however many ask together, and past that none starts. (The path's own first `stat`
  can still block on such a mount, as every file tool's does: that is the runtime's deadline to bound, not this tool's.)

A path that is not there is answered ("does not exist") in its place among the others, not refused: asking whether a
path exists is the commonest use. A FIFO, a socket and a device are described and never opened. Its plan names every
path as a read, so the gate's path checks (the roots, the floor, the guarded paths, the sealed directory) apply to each
exactly as they do to `fs.read`.

The shell lines it replaces: `ls -l`, `stat`, `wc -l`, `du -s`, `df`, and `test -e`.

## `git.status` (`theseus-tools/src/git_status.rs`)

`git.status` takes `path` (a directory inside the repository), `max` (files per group; 50, at most 500) and `untracked`
(false skips the walk of a large tree). It answers, in this order: the branch, or `HEAD detached at <commit>`, or a branch
with no commits yet; the upstream, as the repository's own config names it (`branch.<name>.remote` and `.merge`, mapped
through the remote's fetch refspecs), with the commits ahead and behind, "at least" past 10,000, and "its tracking ref is
not here" for one never fetched; a merge, rebase, cherry-pick, revert or bisect in progress; and the groups **Conflicted**,
**Staged**, **Unstaged** and **Untracked**, each with its count, its first `max` files in path order and what it left out.

Native, through gitoxide, and no `git status` process: `git status` reads `core.fsmonitor`, which can run a program, and
this reads nothing that runs. **Not the same bytes as git's own answer in these cases**: renames are an add and a delete, a
changed mode (the executable bit) is not seen, the global ignore file is not read (as `fs.list`), and a repository whose
checkout converts line endings or runs a filter shows those files as changed. The check of tracked files is git's own
shortcut, whole: a file is clean without being read only when its size, its modified and changed times to the nanosecond and
its inode are the ones the index recorded and the entry is older than the index (a file changed in the second the index was
written cannot be told by its stat); any other file is compared by its bytes up to 4 MiB (`git_state`'s limit), and a larger
one is marked `?`, never clean. A conflicted path is the index's: it is in **Conflicted** and never also in **Untracked**, nor is
its directory. It stays under the root that holds
the call's path, reads no path on the floor (counted as left out), and takes no lock and writes nothing, so it can run
while a build or a commit runs.

## `git.show` (`theseus-tools/src/git_show.rs`)

`git.show` takes `rev` (a hash, a branch, a tag, `HEAD~2`; HEAD by default), `path`, and either of two forms.

- **A commit** (the default): `commit <hash>`, its parents (eight characters each), the author and date and, when it is
  someone else, the committer and date (UTC, to the minute), its message indented, and the changed files with their +/-
  counts against the first parent (`(a merge: against its first parent)`, `(a root commit: against the empty tree)`). The
  stat covers 300 files, and says how many more. `diff: true` adds the diffs, whole files first up to 40,000 characters, one
  file's diff cut at 8,000 with a line that says so, and names the `git_diff` call (`PARENT..REV`, with paths) that reads
  what was left out. **What it reads of the changed files is bounded**: only the first 300 files' blobs are read, a side
  over 256 KiB is not (asked of the object's header first), and all the files of one call are read to 16 MiB; a file past
  either is "not counted" in the stat and "not shown" in the diff, with the reason, and `not_counted` in the meta, so a
  commit that imports a tree is never read whole into the daemon.
- **A file at the revision** (`file`, with `offset` and `limit`): as `fs.read` gives a working file, with the same rows
  (`{n:>6}\t{line}`), the same line cut (through the call's cutter, which never falls inside a value the runtime knows),
  the same mask before the rows are numbered (below) and the same footer
  (`[showing lines 1-400 of 1,200; pass offset=401 to read on]`),
  so a model reads one as it reads the other. The blob's size is read first, and a blob over 16 MiB is refused with the way to
  see what changed in it. A binary, a link (its target's path, never what it points at) and a submodule are said in words; a
  directory is refused. The working tree is never consulted.

**A value across the rows (issue 77, line 5).** A row puts its number before each line, so a value the runtime knows that
spans lines is split by the rows, and the exit mask, which reads them, never sees it whole. Every numbered reader asks the
call's cut to mask what it shows first (`Cut::mask`, the runtime's `Cuts::mask`): each known value, in every form the exits
find it in, becomes `[redacted:<name>]` on each of its lines, so the rows keep their numbers. `fs.read` and this file form
hold the whole text (16 MiB at most) and mask all of it before numbering it, so a value is found however long its form is
(an escape of an escape takes 36 bytes a character; YAML's folded escape runs over any number of lines), and a long row is
cut before a stand-in, never through it. The window of a file over the cap holds only part of it: it masks its lines with a
margin of the text before and after them (eight times the longest value's length, at least 64 KiB); a long line is kept as
its head and its last margin of bytes, and its row ends where its raw head does; rows within a margin of the scan's bound
are not shown. A known value whose form is longer than that margin and crosses a big file's window edge is not seen there.
Knowing no value, the rows are as they were. `crates/theseus-tools/src/rows.rs`.

It stays under the root that holds the call's path, checks every path against the floor **before** its blob is read (a file
on the floor is refused by name; a commit's floor paths are left out of the stat and the diff and counted), and every name and
message line is one line. A result is cut at `fs.read`'s own cap through `Tool::result_max_chars`, at the last whole line.

## `proc.list` (`theseus-core/src/look/machine.rs`, `theseus-tools/src/sys.rs`)

`proc.list` takes `name` (a program's name, exact: the kernel's name for it, or the base name of its first argument, so a
name the kernel cut at 15 characters is still found), `match` (text in its arguments) and `limit` (50, at most 200). Each
row is the pid, the parent's pid, how long it has run, its resident memory, its state and its arguments; with neither
filter the rows are the largest by resident memory, with either they are in pid order; what was left out is counted.

**It is a look.** It keeps `look.*`'s wall (`look::refusal`): the owner's own turn, in a private place only they write in;
a job, a task, the self loop, an MCP client's session and a shared place are refused in the tool's own words. A clean turn is
told (an FYI note, once a span), not asked; a turn that has read text from outside since the owner's last message, or that
carries the injection label, is asked first at `[content_based_security] outside = "ask"` and the card offers "Approve and
clear" (`config_change/hold.rs`: `CLEARS`, `QUIET`, `call_words`). It is in `routine::grant::NEVER`. The family is `commands`
(`first_request::ALWAYS_LOADED` names it for the cli, the DM, a task and a headless run; a shared channel is not offered it).
Its `[policy.tools]` line is the config's: the template lists no line for a look, and this is one.

**Never a process's environment.** Each process is read through `/proc/<pid>/stat` and `/proc/<pid>/cmdline` and no other file
of it (`sys::processes_in`). A test describes a copy of `/proc` with a canary in an `environ` and a FIFO named `environ` that
a reader which opened it would wait on, a second holds the source of `sys.rs` to the two file names, a third spawns a child
with a canary in its environment and lists it, and the whole-core test looks for the canary in the answer, the nodes and
the ledger.

**What it shows of a command line is cut at a known value's edge, masked and then cleaned.** The runtime's scrubber masks
every value the vault has given, verbatim and in each encoding it reads, on the raw text (a known value that holds a tab or a
line break is found only there); control characters then become spaces, so an argument cannot add a line or move a cursor; the
row is cut at 200 characters at a known value's edge (`scrub::safe`). **`match` is read on the
masked text** (to 4,096 characters), so it cannot be used to find out, one character at a time, whether a command line holds
a known value: the value is not in the text it searches. What the scrubber does not know (a secret the vault never gave,
typed on a command line) is not masked, as for every tool; that is what an environment-free listing and the owner's own wall
are for.

## `host.info` (`theseus-core/src/look/machine.rs`, `theseus-tools/src/sys.rs`)

`host.info` takes no input (an input with anything in it is refused) and answers in five parts and a line for each disk:
the time (the daemon's clock in its own zone, with the zone's name when the system gives one, and in UTC), the host (name, OS
and kernel, architecture, CPUs), uptime and load, memory and swap, and the mounted disks with their free and total space and
how full each is. It is what `date`, `uname`, `uptime`, `free` and `df` were run for.

It has the same wall as `proc.list` and the other looks, the same hold and the same place in `routine::grant::NEVER`. Every
part is read from a small file of the kernel's (`/proc/sys/kernel/hostname`, `osrelease`, `/etc/os-release`, `/proc/uptime`,
`loadavg`, `meminfo`, `/proc/self/mounts`) by a parser in `sys.rs` that is total over any text, and a part the machine will not
give is said ("unknown", "none found"), never guessed. A name from the machine is one line, cut at 120 characters.

**Disks.** A mount is a disk when its type is one `df` lists besides memory-backed and kernel ones (`sys::is_disk`: the local
file systems, the network ones, `overlay`, and `9p`, which is how a WSL machine's `C:` is mounted: that disk's free space is
what a build must check, never `df /`). A device shows once, at its shortest mount point. **`statvfs` of a stale network mount
blocks for good**, so each disk is asked on a thread of its own and given two seconds in all; a disk that did not answer says
so ("space not read: it did not answer in time") and the call goes on. Each is a probe that keeps its place until it returns, and
at most 64 probes are alive at once (`sys::LIVE_MAX`, a place taken before a thread starts and given back when it returns; a disk past it says "earlier reads of disks that did not answer
are still waiting"): a hung mount costs at most that many threads, however often it is asked about. At most 30 disks are shown, and a cut
is said ("Disks (30 of 41; the others are not shown)").

## `time.wait` (`theseus-tools/src/time_wait.rs`, `theseus-core/src/toolrun/time_wait.rs`)

`time.wait` takes `secs` (at least 1) and an optional `why` (what it waits for, in a few words), pauses, and says how long it
waited. It is what `sleep N` was run in a shell for, as a tool that holds no job, no process and no card.

**The name.** The amendment says "a bounded pause that returns early when a message arrives, like `job.wait`" and leaves the
name to this lane. Theseus's tools are `family.verb`, the family the thing waited on or the thing acted on: `job.wait` waits
for a job, `task.wait` for tasks, `wake.at` sets a wake. A pause waits for time, so `time.wait`; its family `time` has the one
tool, and `tools_defer::family` puts it in `commands`, beside `job.wait`. Renaming it is the constant `time_wait::WAIT`, the
family table's row and the template's line.

**Bounded, and ended at once.** It waits as long as the call asked and at most `[tools] job_wait_max_secs` (1,800 s by default:
the longest one `job.wait` waits), never less than a second, and says when it cut the ask ("Waited 1800 s (the longest one wait
lasts; 5000 s was asked)"). A person's message queued behind the turn ends it at once (`Steer`, as it ends a `job.wait`):
"Waited 2.3 s of 60: a message arrived, so the wait returned early", with `interrupted_by: "message"` in its meta, the message
in the very next request and no second turn. A stop aborts it (the call is a task of its own). It looks at nothing while it
waits: to wait for something that changes on its own, `job.wait` on that job ends when the job does.

**To the rest of the turn it is a loop like any other.** The repeat guard counts a loop in which nothing ran, and a wait runs;
the progress step counts a loop that read nothing new, as it counts one that ran `sleep`. Neither is changed.

## `look.theseus`: `process` and `log` (`theseus-core/src/look/theseus/`: `process.rs`, `journal.rs`, `system.rs`)

`look.theseus` gains two parts, named in `what` and in no default look (a call that names neither is as it was). They keep
the tool's wall (the owner's own turn in a private place only they write in; told, and asked first when the turn has read
outside text), and answer, in the order of the parts, after the words of the others.

**`process`** is the daemon as a process, for `pgrep theseusd`, `ps -o rss`, `ls -l` of the installed binary and `systemctl
--user status`: its pid; how long it has run and since when; its memory now and at most (`sys::own_rss` reads its own `stat`
and `sys::own_peak_rss` its resource usage); the binary it runs, with "that file has been replaced since this daemon started:
a restart runs another build" when the kernel says its file is gone; its build (version and the first 12 characters of the
commit); and its user unit's state, last start and how many times systemd restarted it. The unit is the `.service` that this
process's own cgroup names (`/proc/self/cgroup`: the deepest such component that is not the user manager's `user@N.service`),
and only when its name is plain (letters, digits and `:_.@\-`, 128 characters, none starting with `-`), because it is the one
word handed to a program. A process a shell or a session started says so and asks nothing.

**`log`** is the journal of the theseus user units, for `journalctl --user -u 'theseus*'`, with three arguments:

- `since`: a span (`90s`, `30m`, `2h`, `1d`, `1w`) or a time in UTC (`2026-12-05`, `2026-12-05 09:00`, `2026-12-05T09:00:30Z`);
  anything else is refused, in words that give the shapes back. It is worded in the answer as the instant it was and how
  long ago.
- `match`: a substring of the line (case matters; at most 200 characters; an empty one is refused rather than read as none).
- `limit`: 1 to 500 lines, 100 by default. **`limit` is also `proposals`' page** (1 to 100, 25), so a call that names both
  parts and gives it is refused, in words that say to ask twice; and `since`, `match`, `limit` and `min_confidence` without
  their part are refused, as `limit` and `min_confidence` already were without `proposals`.

It reads the newest 5,000 lines of the units since `since`, and says so when there were that many ("the newest 5,000, which is
all it reads: `since` narrows it"). The whole output is masked by the scrubber for every value the vault has given **before** it is split into lines or
cleaned (a known value that holds a line break or a tab is one value over two lines, and is found only in the raw text); each
line is then cleaned (a control character is a space, so a line cannot add a line or move a cursor) and cut. **`match` is read on the
masked text**, so it cannot be used to find out, one character at a time, whether a line holds a known value: the echo of the
`match` in the header is masked too. The newest `limit` matching lines are shown oldest first, each to 500 characters and all
to 40,000 (the older ones go first, and the footer says how many and why), and the answer says how many lines it read, how many
matched and how many it showed, and puts the three in the result's meta (`log: {read, matched, shown}`). The program's own
banners ("-- No entries --") are not lines.

**No shell, no `PATH`, one fixed program for each** (`system.rs`). `systemctl --user --no-pager show -p ActiveState -p SubState
-p ActiveEnterTimestamp -p NRestarts -- <unit>` and `journalctl --user --no-pager --quiet --output=short-iso -u 'theseus*' -n
5000 [--since '<UTC>']` are run by absolute path (`/usr/bin`, else `/bin`) with an argument list built from parts the code
checked: the unit's validated name, an instant it computed, a count. Nothing a model typed is a word of it; `match` is applied
here, to what came back. The child gets **none of the daemon's environment** (`env_clear`) but `XDG_RUNTIME_DIR`,
`DBUS_SESSION_BUS_ADDRESS` and `HOME`, which a user's tools need to find their bus, and `LC_ALL=C`; its standard input is
`/dev/null`; it is killed when the call is dropped; it has eight seconds to answer; and its answer is read to 4 MiB, past which
its pipe is closed and it is stopped. A program that gave no answer is **said in the part's place, in one line**, by class
(not on this machine, did not answer in time, stopped with its first line of complaint, said too much), and costs the rest of
the call nothing.

**Never the daemon's environment, arguments, files or sockets.** `process` asks for four properties of one unit by name, never
`Environment` or `ExecStart`; the daemon's own numbers come from its `stat` and its resource usage, not from `status` or
`environ`; the journal's lines are what the daemon logged, scrubbed. A test hands each program a canary in the daemon's
environment and holds that it never arrives and is in no answer, node or ledger row.

Tests: the parser, the program's argument list, the words (order, `match` before `limit`, masking, control characters, cuts,
the cap, banners, the 5,000 note), the unit's name and its refusals, and the program runner (answer, complaint, missing, slow,
over the cap without waiting for the child, no environment) are `look/theseus/tests_parts.rs`; the whole core, behind the wall,
with stand-ins for the two programs, is `config_change/tests_look_parts.rs`.


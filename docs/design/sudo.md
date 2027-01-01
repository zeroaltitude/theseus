# A command as root, through its own tool: `proc.sudo` (lane D of the amendment to build 230)

The owner, 2026-12-05: "we do have to have a way to sudo, but we should bring that back independently of shell
commands", and "a sudo tool looks like the normal shell tool, but here we can put up an approve button
deterministically". The amendment took every reading of a command line out of the gate's decisions (lane A), and shell
children now run with the floor's paths hidden by the OS, in a user namespace where a setuid sudo cannot become root.
So root's work has one road, and it is this tool's: what runs as root is never decided by reading a shell line, and the
owner sees every command that runs as root.

**Since build 325 the shell has sudo too where the work is his:** a `proc.run` command of a turn that his request led to runs with no
mask and no namespace of its own, as in his terminal (`config_change::wall::his`). The mask stays on everybody else's, on a turn of his
that has read outside text (that turn alone; a command that fails there says so), and on terminals, which outlive their turn. What
he gives up: such a command can read the vault's token, the store and his app's secret, as `proc.sudo` could before.

## The principle: it runs, and he is told

Until 2026-12-30 every call waited for the owner's own press, and no setting lowered that. He changed it that day. Asked
whether these commands could tell him instead of asking, he answered: "Yes, I think notify is OK there. You have other
intellgent thoughts about whether something is dangerous you can always trust, but the mechanics rely on our principle of
'theseus is in a trusted environment with a savvy operator'". And, just before: "you have sudo on entire vms that have
essentially nothing critical but theseus and that which theseus works on".

So the machine holds essentially nothing critical but Theseus and what it works on, its operator knows what he runs, and
a fixed press on every call protected little. Whether one command is dangerous is the existing judge's to say (`undo.v1`,
below), not a rule about the tool, and never a list of dangerous commands: the gate still reads no command line.

## The tool

`proc.sudo` (`crates/theseus-core/src/sudo.rs`; its own deferred family, `sudo`) takes what `proc.run` takes, less what
does not belong under sudo:

- `argv` (one program, no shell) or `command` (a line, run as `/bin/bash -c <line>`), exactly one;
- `cwd`, `timeout_secs` and `background`, as `proc.run`'s;
- no `env` (sudo resets the environment anyway), no `steps` (one call is one program, told or pressed as one), no
  `sandbox` (L1's user namespace is exactly where sudo cannot work).

Its jobs are `proc.run`'s: a run past its time limit goes on in the background and `job_read`, `job_wait` and `job_stop`
take it; `background` starts one so at once.

## The posture: `notify`, or `approve` where he says so

- **`notify` is the default.** With no `[policy.tools] "proc.sudo"` line the tool takes `[policy] enforcement`, as every
  tool does, but never quieter than `notify`: `enforcement = "open"` still tells (`ToolPolicy::posture`).
- **`approve`** (that line, `enforcement = "approve"`, or a "should have asked" tightening) has every call wait for his own
  press, as every call did before. `ToolRuntime::sudo_asks` applies it at the end of the gate's order
  (`toolrun/order.rs`), after every layer that may lower a decision (a mode, a routine's grant, the self loop's
  fail-open), so `policy.explain` shows it; and again in the gate itself, to what the order and `undo.v1` returned.
- **`open` is refused at load**: a command as root is always told.

**The notice** (`sudo/told.rs`) goes to the owner where approvals go, whatever conversation asked. It has the exact
command in a code block, its directory, its time limit and the conversation, with every known secret masked and every
unseen character written out. It is no FYI by its head, so a DM that folds its notes shows it open. A command too long for
one message is cut, says so, and names the command that reads the whole of it from the `tool.notified` row. It is written
in a frame of its own under the launch's last check, just before the spawn: a notice that cannot be written starts
nothing, and a call refused before that (the wall, the password, a full disk) is not told as run. The terminal, the web UI
and the conversation's own tool line show the gate's `policy.notified` as for any tool. A call he pressed Approve for is
not told again.

**What `undo.v1` does** is what it does to a `proc.run` call (`toolrun/reversible.rs`), which it always was asked about,
though the fixed ask hid half of it:

- a command that would lose something a reshaped one would keep is **held**: no card, nothing runs, and the model plans it
  again. `theseus undo allow`, or his word in chat, lets that exact call run once;
- one that nothing would bring back, whatever its shape, **waits for his press**, in every mode;
- **no answer** (the judge off or unreachable, or slower than its 300 ms) lets it run, with its notice. That is
  `proc.run`'s rule too, and here there is no longer a press behind it.

What stays as it was:

- **No second yes is offered.** A card offers a grant only for `plan.present` (edits mode) and for the held looks
  ("Approve and clear"); neither names this tool, and a call group (issue 98) neither
  covers nor is offered for it. Earned autonomy and scoped "don't ask again" grants no longer exist.
- **One press is one call.** A press binds one action, which is one call (`authorize`), and the tool has no `steps`.
  Two calls in one response raise two cards.
- **No sandbox.** `rsi::own_tree::l1_of` never binds this tool to L1, so `[sandbox] default = "l1"` or an `l1_argv` entry
  cannot move it there (an L1 decision is made without the floor), and the job refuses to
  start if a call ever arrived bound for it.
- **No broker.** The gate's `brokered` and the launch give a sudo job no grant: sudo is given its password and nothing
  else. `[broker]` may not name the sudo password.
- **No grant.** The tool is in `routine::grant::NEVER` and in the self-improvement miner's `NEVER`.

## Who may call it, and who may answer

**The call** is refused at the gate, before the judge or any card (`sudo::refusal`), unless all of these hold:

1. the settings' wall (`config_change::wall`): a private place (his DM, his terminal, the web UI, or a guild channel he
   bound `private = true`), his own conversation or a task that his request led to, at any depth (build 325; not another task's session, a routine's run, the self-improvement loop's or
   an MCP client's), and, since issue 91, his own turn: the wall itself refuses another participant's (below);
2. no agent's or job's process submitted the turn's input (`EventSink::agent`, kept per session for the turns that go
   on after an approval, as `mcp.attach`'s wall keeps it): a `theseus ask` from a job, or an agent at the terminal;
3. the turn is not another participant's (`TurnCtx::others_turn`, asked by the wall since issue 91): a guest's message,
   a bot's addressed to Theseus (issue 76), a job's, or an MCP prompt the owner did not choose.

A continuation of the owner's own turn (after a card is answered, a job ends, or a wake or a report comes) may call it
too, with no message of his since. It runs unasked there only when the turn is **shown to be his doing**
(`sudo::unowned`, `exchange/cause.rs`): each wake, report and late result the turn took is followed to the call that
made it, that call to its turn, and that turn to its own message, however many lie between, and every one must end at
his. A turn left unfinished (parked on a question, failed, stopped) counts with the one after it, which goes on with
its work. A wake a guest's turn set, a task it led to, or a wake whose origin was not kept (an older build's, or one
set by hand rather than in a turn) waits for his press, whatever he has written since; so does his own wake once a
guest's turn has moved it, or an agent (or anyone not shown to be him in person) has moved it or let it go on. The
origin is the wake's or the task's own record of what made it, kept as it is set (`cause.<wake>`) and beside its node
(`cause.<node>`).
The wall is asked once more at the launch (issues 91 and 93): another participant's
message that came after the call keeps it from starting.

**The answer** to a sudo card counts only from the owner's own hand (`rpc/sudo_card.rs`, a check after `judge_act`, as
`mcp_card.rs` keeps an MCP server's card; `places::owner_in_person_of`):
never from an agent's or a job's process on the CLI or the web socket, never from a channel, and never as a yes typed or
spoken in words (`judge_typed_settings`, `by_press_only`). A decline is anyone's who may answer at all.

## How it runs

The daemon runs sudo itself, through its own job wrapper, at L0, and outside the mask a shell child gets: lane A's mask
wraps `proc.run` and the terminals, never this tool.

- **Which sudo.** The first `sudo` on the job's PATH that root owns (`sudo/program.rs`): a regular, setuid file owned by
  root, writable by no one else, in directories that are root's alone. A job runs as the owner and may write in a
  directory early on the PATH (`~/.local/bin`), so a `sudo` planted there would be handed the password; it is passed
  over. A debug build runs no real sudo at all: only the stand-in `THESEUS_TEST_SUDO` names (a test's), or none.
- **The argv.** Without a password: `sudo -n -k -- <argv>` (ignore any remembered password, never ask), so only what
  sudoers lets run without a password runs, and sudo's own "a password is required" is the result, with one line saying
  how the owner names a password. With one, one shell (`/bin/sh`, by its path, never looked for on a PATH, and a file
  root owns that no one else may write, or nothing runs) runs sudo three times (`sudo::CHECK_THEN_RUN`; ruling (a) on review r1's first finding):
  1. `sudo -S -p '' -v` reads the password from the input (no prompt), checks it, and has sudo remember it for this
     shell: sudo's default `timestamp_type` keys that on the parent's pid when there is no terminal, so it is this
     shell's alone. If it fails, nothing else runs, and its status is the job's.
  2. `exec </dev/null`, then `sudo -n -- <argv> </dev/null` runs the command on what step 1 left remembered. Its input
     is /dev/null, so the command never reads the password, whatever sudoers asks for: where every rule is `NOPASSWD`,
     `-v` reads nothing, and the line it leaves is in no process's input (the shell's own is /dev/null from then on).
  3. `sudo -k` forgets it, and the shell ends with the command's status. Where sudoers remembers nothing between two
     calls (`timestamp_timeout = 0`), step 2 refuses with "a password is required" and the tool fails closed; the result
     then says why the password did not reach the command.
  The record's argv is the shell's, the script, the sudo and the command.
- **The password** (`[sudo] password`, the name of a `[secrets]` entry; unset by default) is read from the secrets board
  at the spawn, waited for as a turn waits for its secrets, and refused if it did not resolve, is shorter than the
  scrubber's 8 characters, or holds a line break. It goes into a pipe that becomes the wrapper's input
  (`kernel::job::spawn_detached_fed`, at most 4 KiB, written and closed before the wrapper starts); the wrapper hands
  its input to the shell above and points its own at /dev/null, and only `sudo -v` reads it. So it is never in the
  call's input, its plan, an argv, an environment, the command's input, the spool, a row or the store. The scrubber
  knows it as any `[secrets]` value is known, every exit (the model's request, Discord) substitutes it, and a sudo
  job's own result is scrubbed of it besides, by the action's own tool, should the command print it from anywhere
  else; a sudo job keeps no raw copy of a cut result.

## The record

One correlation id joins three rows: `tool.notified` (the command, its directory and time limit, written with the call's
dispatch: a call that cannot be recorded does not run) or, for one he pressed for, `action.confirm_answered` (who pressed,
through what); `tool.job_started` (the
argv as it ran, sudo's flags included, its directory and time limit) and `action.succeeded` or `action.failed`, which
now carry every job's `exit_code` beside `duration_ms`. Known secrets in the command and its directory are masked in
these rows, in Jev's judgment of the call and in a notice of its labels, each word before it is quoted for reading; the job itself is given them as they are. A command too long for the
note is read whole with `theseus --json ledger -k tool.notified --call <its id>`, which the note says. Jev's gate
judges the call as it judges every call that acts.

## What it does not do

- It does not keep a root command from Theseus's own files. The light mask, the floor's asks and the settings' second proof
  bind `proc.run`, the file tools and the settings tools; root passes all of them, and only his press stood before it. A
  root command may read the vault's token or write the settings, the store or the owner's proof, and is told, not held,
  unless `undo.v1` holds it. The output is masked of the secrets Theseus knows, and of no others.
- A command never reads the password; but should it print it from anywhere else (a root-only file that holds it), the
  job's raw output file in the private spool holds it until the result, which is scrubbed, is written: that file is the
  record of what the job printed (`kernel/redact.rs`), as for any job.
- Where sudoers remembers a password per user rather than per parent (`timestamp_type = global`, not the default), it
  is the user's while the command runs, between `-v` and `-k`, as after the owner's own sudo at a terminal: any
  process of his may run sudo without one meanwhile, and, should a stop or a time limit kill the shell before `-k`,
  until sudo's `timestamp_timeout` passes. `-k` forgets his own terminal's remembered sudo too. Under the default (per
  parent, with no terminal) the record is this shell's alone, and no process can match it once the shell is gone.
- `job_stop` and a time limit reach sudo, which passes the signal to the command; a root command that ignores it can
  outlive the job's stop, which says so in its verdict.
- `sudoers`' `requiretty` makes sudo refuse: the job has no terminal.

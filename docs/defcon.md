# DEFCON

DEFCON is a Theseus-wide alert. It **notifies only**: no level closes, tightens or switches any behaviour, there is
no per-level behaviour table and no config key, and nothing has to be pressed to restore behaviour, because no
behaviour moved. It tells the owner, and Theseus itself, when something looks wrong.

## The levels

Lower is worse.

| DEFCON | Name | Means |
|---|---|---|
| **4** | normal | No open signal, or only soft ones the judge reads as noise |
| **3** | Watch | Something looked wrong; worth the owner's glance |
| **2** | Guarded | Something went wrong, or a hard signal is open; worth the owner's look today |
| **1** | Locked | The ledger's chain failed to verify, the owner pressed Lock, or the judge reads several hard signals together. Despite the name, **nothing is locked** |

## The signals

Deterministic code (`crates/theseus-core/src/defcon/signals.rs`) classifies ledger rows into signals. A **hard**
signal sets a **floor** on the displayed level and holds until the owner acknowledges it. A **soft** signal sets no
floor: the judge weighs it, and it decays by itself.

A signal made from a notice of Theseus's doubts about a call (`act_label`, and two in a session within the hour) is there
only for a doubt the owner was told of: one kept to the record raises none. When he marks that notice `wrong` or `noise`,
the signal closes, and a pair that rested on it (`defcon/marks.rs`). His marks close no hard signal and move no level: that
is the acknowledgement's, and the clock's.

| Signal | Source row | Hard / soft | Floor |
|---|---|---|---|
| A security label at its act bar on a call that ran without the owner's answer (`secrets`, `self`, `persistence`, `privilege`, `concealed`) | `tool.notified` by the judge, `for_labels` | soft | — |
| Two such labels in one session within an hour | the same | soft | — |
| An `injection` content label on a session, in rows of a build before 316 (none is written any more: a label is its item's) | `content.labelled` | soft | — |
| The AWS runaway brake | `aws.runaway` | soft | — |
| A run of surprises: 3 within an hour of an unknown outcome (not one its call settled later with a known outcome: an `action.resolved` that says succeeded or failed), a lost job wrapper, or a refused network reach | `action.outcome_unknown`, `job.wrapper_lost`, `sandbox.egress_refused` | soft | — |
| A keel finding that stopped a self branch's join | `self.join.stopped` at the keel | soft | — |
| An unrecoverable deletion with no owner press behind it: a call the undo pack (`undo.v4`) raised to approve that an agent's process answered yes; an AWS delete of state (the AWS guard's typed destructive list: a bucket, a table, a database, a volume, a key, a stack; never a tag's or a permission's removal) that ran with no owner approval | `tool.raised` then `action.confirm_answered`; `aws.called` | hard | 2 |
| A job, or a process under the daemon, trying to answer one of the owner's cards | `approval.refused` from a job | hard | 2 |
| A refused signing-door command | `signing.refused` | hard | 2 |
| A completion that fails its check | `completion.quarantined` | hard | 2 |
| The ledger's hash chain failing to verify | `ledger.unverified` | hard | 1 |
| The owner's Lock | `defcon.locked` | hard | 1 |

**Signals that need work hosts** do not fire until the rows exist: an injected session placing a job on a host, the
host start brake, a burst of more than ten sandbox exceptions in a day, an unknown or changed host key, a busy host
lane removed, and a host lost mid-job (one of the surprises).

**The ledger walk.** The daemon verifies the ledger's hash chain ten minutes after a start and then daily, against the
last good head it recorded. A broken link writes one `ledger.unverified` row, which is the chain signal. While the
index has a gap the walk waits, since a hole and a removed row look alike.

## The judge, `defcon.v1`, and the floor

- **What it reads**: the open signals only, as fixed words and numbers: each signal's kind (from a closed set, with a
  fixed sentence for it), the minutes since it was recorded, a session or host alias (`session 1`), label names from
  a closed set, and counts the code computed. No quoted content, no prompt text, no tool output.
- **What it answers**: two choices and no text: the level, and the main concern. Every word anyone reads (the
  meaning, the risks, the context block, the DM) is composed by code from fixed strings
  (`crates/theseus-core/src/defcon/words.rs`), so a judgment is never an instruction.
- **When it is asked**: on a new signal (at most once a minute), after an acknowledgement, and at start when a signal
  is open. With no open signal it is not asked: the level is 4 by code.
- **The floor**: `displayed = min(reading, floor)`. An open hard signal floors the display at 2, a chain failure or
  the owner's Lock at 1. A confused or persuaded judgment cannot show better than the floor. The judge's 1 counts only
  with two or more hard signals open (or the floor at 1); otherwise it reads as 2.
- **When the judge does not answer** (a time-out, a refusal, a malformed answer, the pack off): the
  display is `min(floor, 3)` while any signal is open, said as "the judge did not answer". Never a silent 4.
- **Only the owner and time improve it.** A new reading can only worsen the display; only a reading made after the
  owner's acknowledgement may improve it.

## How the judge was measured, and what has not been measured yet

**What was measured** (2026-12-08, before it was wired): `defcon.v1` with `jev-probe --eval defcon.v1` on a labelled
set of **synthetic** signal situations only (`crates/theseus-judge/fixtures/eval/defcon.v1.json`: 64 cases with
made-up aliases, each labelled with the level the **builder** proposed, not the owner). The set was split into a dev
half and a first holdout, and a fresh holdout of 16 was written before the shipped wording was measured. Each answer
was scored as the daemon reads it: the `level` question's choice at or above its confirm bar, else `watch`; then the
code's cap; then the floor. Two runs each:

| Wording | Dev half | First holdout | Fresh holdout (16, written before this wording was measured) |
|---|---|---|---|
| First draft | 25 of 27 | 15 of 21, one Watch case read normal | not run |
| Shipped | 28 of 28 | 18 of 20 (read before the rewording, so not clean) | 16 of 16 |

With the shipped wording, no synthetic case labelled Watch or worse read normal in any run, and every synthetic
soft-noise case read normal. The `concern` question (which only picks the meaning's sentence) is weaker: it often
names exposure where the label says steering.

**The owner's labels (issue 93, 2026-12-09).** The replay was run over 30 days of the owner's ledger (a copy of a
backup, read-only), and its 31 windows with a signal open were labelled by the owner, every one of them 4. His rule:
the self loop's own work (runs of surprises from its long proposals, a self build held at the keel, a build job's
egress refused) and a lone injection flag with nothing after it are not a concern without evidence of harm, intrusion
or an attack. Those windows are now the `real_` cases of the set, carrying only what the judge reads, and the shipped
wording was retuned to them in place (`defcon.v1`, the same version, with the owner's keel acknowledgement). Five
synthetic cases the builder had labelled Watch for the same situations were relabelled 4 by that rule. Two runs each,
scored as the daemon reads an answer:

| Wording | The owner's 31 windows | The main set (95: 64 synthetic and the 31; the owner's labels) | Holdout `h3_` (13, written before the retune was measured) |
|---|---|---|---|
| Shipped 2026-12-08 | 8 of 31 (23 read Watch) | 65 of 95 | 9 of 13 (one run) |
| Retuned 2026-12-09 | 31 of 31 | 95 and 94 of 95 | 11 and 12 of 13 |

In no run did a case labelled Watch or worse read normal; the hard signals' cases are unchanged, and the floor keeps
them at 2 or 1 whatever the judge answers. The misses are soft Guarded cases (an injection with paired labels in its
session) read as Watch, as before the retune, and once a holdout case labelled normal (two lone injections and a run
of surprises) read as Watch. The holdout was synthetic: every real window carried the same label, so
none was held out of the tuning.

**The replay.** `theseus-sim defcon-replay --wal <state>/store/wal` reads the store's WAL
read-only (the daemon may be running), and for windows ending every six hours over the last 30 days runs the
classifier and the floor over each window. It approximates the tender's open set rather than replaying its history:
a soft signal counts as open for 24 hours after its own row (the tender counts quiet from the newest signal, and holds
a soft Guarded for 72 hours), and a hard signal stays open while its row is in the window or until a `defcon.acked`
row closes it. Label with that in mind. It prints counts, levels and signal kinds only: never a
row's text, a session id, a host name, a path or a command. `--set FILE` writes the windows' judge inputs (kinds,
minutes, session and host aliases, closed-set label names, counts) as an unlabelled `jev-probe --eval` set for the
owner to label; `--probe <jev-probe>` also runs `defcon.v1` over it, with the judge's credential in that program's own environment,
and prints each window's level as the daemon would show it. The unlabelled set is the owner's and is never committed;
windows he has labelled go into the fixture's `real_` cases with the same fields only, checked with the scrub. Report
the two bars: no window he labelled Watch or worse reads normal, and soft noise alone mostly reads normal.

## Decay

Soft signals clear by themselves, by the clock alone, each step a `defcon.decayed` row:

- **Watch (3) to normal (4)** after 24 hours with no new signal of any kind; the soft signals close.
- **A soft Guarded (2) to Watch (3)** after 72 hours quiet, when no hard signal is open. The 24 hours for Watch count
  from that step, so a soft Guarded is back to 4 after 96 hours quiet at the soonest.
- At 4, soft signals the judge read as noise close after the same 24 hours.

A hard signal never decays.

## Acknowledgement and Lock

- **Acknowledge** clears the display, and that is all: it locks nothing and unlocks nothing, because nothing was
  locked. It acknowledges one open hard signal by its id, exactly the hard signals a surface listed (the cockpit's
  Policy view), or every open hard signal the DM card listed. Clearing the last hard signal removes the floor. With
  signals still open, the display shows the floor (Watch at best) and the judge reads what is left at once; only that
  one reading, over exactly the signals left open by the press, may improve the display: a reading over a set that
  changed since (a signal raised after the press) can only worsen it. It writes `defcon.acked`.
  Soft signals stay open after it, so on a soft Guarded it lasts only until that reading: 2 to 3, and back to 2 if the
  judge reads the same signals the same way.
- **Reset to normal** closes everything DEFCON has read: every open hard signal is acknowledged and every open soft one
  closed, and with no other open the level is 4. Two ways, one press rule: in the owner's private conversation he asks, and Theseus raises a card
  (`defcon_ack` with `reset: true`); in his own terminal, `theseus defcon ack --reset`. The card says the level before
  and after, names each hard signal, and counts the soft ones by kind with the times of the oldest and the newest. It
  is frozen when made, and Approve closes what DEFCON had read by then (its counts are that moment's). A signal DEFCON
  had not read yet, though it was recorded before the card, stays open, and so does one raised after it; either may hold
  the level below 4. The terminal's reset closes what DEFCON has read at the press. The judge then reads only what is left. Decline changes
  nothing. There is no card when nothing is open at 4, or while the level cannot be computed. A reading of the judge that was under way at the press moves
  nothing: it read signals now closed. It writes `defcon.acked` with `reset`, the ids it closed (`signals` hard,
  `soft` soft) and `soft_through`, the ledger position that bounds the soft ones; a start reads the bound back from
  that row, so the closures hold across a restart and a lost cache.
- **Lock** is the owner's own worsening: DEFCON 1 until he acknowledges it. It closes nothing. It writes
  `defcon.locked`.
- **Who may press**: the owner in person: Approve on the card Theseus raised in his own conversation, his own terminal
  (`theseus defcon ack`, `theseus defcon lock`), the cockpit's Policy view (each open signal with its **Acknowledge**,
  bound to the signals it listed), or the **Acknowledge** button on the DM card. It is refused from any agent's or
  job's process (a self session included) and from a shared channel, and the refusal is an `approval.refused` row. The
  CLI refuses both inside a job before anything is sent.
- **Nobody else lowers the display.** There is no RPC that appends a ledger row; the judge cannot write below the
  floor, and its inputs are rows, not words.
- Theseus has no tool to raise the level itself. It may warn in words as the level worsens.

## Where it is shown

- **The footer, under every reply, at every level**: `DEFCON 4` at the normal level; `DEFCON 2 · 1 hard · 2 soft`
  when worse (Discord, the CLI's status line, the terminal UI). The soft number counts the open soft signals of the
  last 72 hours; a hard one counts whatever its age (issue 109). An older soft signal is still open: it is listed, as
  old, and weighs in the level and the decay as before. The context block, health's line, `defcon.status`'s `soft` and
  the cockpit's panel title count the same way.
- **The context block**: a small part of the per-turn block beside the message, after the date and the place's
  facts, in the request's tail after the cached prefix, so a change of level never breaks the prompt cache. It is one of the tail's facts, so `[project] tail_facts` carries it with the date (on by default; off,
  neither is sent, and the footer still says DEFCON). At 4 it is
  one line (`DEFCON 4 (normal): no open risk signal.`); at 3 to 1 at most four lines, capped at 600 bytes: the level
  and its reading, the risks, the open counts, and "This is a notice: nothing is closed by it." It is frozen for the
  turn, so a change mid-turn shows from the next turn; the footer shows the level at settle.
- **`theseus defcon`**: the level, who read it, its meaning and risks, the open signals with their rows and times
  (a soft one older than 72 hours marked `soft (old)`, and the summary line counting those apart), and the history
  (see [cli.md](cli.md)).
- **Health**: a `defcon:` line, with the reason when the level could not be computed.
- **The cockpit**: the Policy view's DEFCON panel lists the open signals, each hard one with its **Acknowledge**
  (confirmed first; the daemon's own owner-in-person check decides). When the level is not 4, a lamp and a DEFCON
  warning in the ship frame's top bar, and a line on the simple frame's Ops page, each open that panel
  (`/policy#defcon`).
- **A DM on each worsening**, one per step, an Alert naming the open signals' rows, with **Acknowledge** when a hard
  signal is open ([messages.md](messages.md)).
- **The weekly self digest** counts the worsenings and how each ended.

## How it is stored

- **Rows**, hash-chained like every row: `defcon.raised` (a worsening), `defcon.read` (a reading: Jev's, or the
  code's when the judge did not answer), `defcon.decayed`, `defcon.acked`, `defcon.locked`, and `ledger.unverified`.
  Every one of DEFCON's own rows carries the **checkpoint**: the open hard signals after it, as ids, kinds, times and
  the kinds of the rows that raised them (never a row's contents).
- **A cache**: the META key `defcon.level`, written in the same frame as the row that moved it: the footer's fast
  answer. It is disposable: nothing depends on it alone.
- **At start**: the signals are read again from the last 30 days and the floor recomputed, and the newest DEFCON row
  is read **whatever its age** for its checkpoint, so a hard signal stays open across a lost cache and past the
  window until the owner acknowledges it. The display serves the worse of the cache and the floor until the judge
  answers, so a lost cache cannot improve it. Before the start has recovered after a lost or unreadable cache, and
  whenever the recomputation fails, the display serves 2 at best (never 4) and health says why; the cache is written
  again once recovered.
- **A failed read is not a quiet interval.** When the new signal rows cannot be read (or a row does not decode), the
  state and the read's place are kept, nothing decays and no reading runs, the display serves 2 at best with the
  reason in health, and the read is tried again within seconds.
- **A move whose frame failed** is kept and written again at the next tick, its DM included; after a restart the
  start's recomputation against the unmoved cache raises it again.

## The keel

The signal classifier (`defcon/signals.rs`), the floor and the rules that move the display (`defcon/floor.rs`), what the
owner's marks close (`defcon/marks.rs`), and the pack (`crates/theseus-judge/packs/defcon.v1.toml`) are keel: a change
needs the owner's acknowledgement. The nightly learning loop leaves the pack alone; a rewording of it lands only with the
owner's keel acknowledgement.

## Honest gaps

- **Deletions inside shell commands are best effort.** The gate reads no command line, so a removal inside a shell
  command is seen only when the judges classified the call. The deletion signal is exact for typed calls only.
- **A forced push or a remote branch deletion run from a shell** writes no typed row, so it is not seen.
- **A self session's own removals** write no row, and are not a signal.
- **The pairing of a raised call with its answer** is by session: the next approval in the same session after the
  raise settles it.
